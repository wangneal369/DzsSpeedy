/*
 * DzsSpeedy (斗战神游戏加速器) — Windows 时间感知加速控制器
 * Copyright (C) 2026 wangneal
 *
 * This program is free software: you can redistribute it
 * and/or modify it under the terms of the GNU General
 * Public License as published by the Free Software
 * Foundation, either version 3 of the License, or (at your
 * option) any later version.
 *
 * This program is distributed in the hope that it will be
 * useful, but WITHOUT ANY WARRANTY; without even the
 * implied warranty of MERCHANTABILITY or FITNESS FOR A
 * PARTICULAR PURPOSE.  See the GNU General Public License
 * for more details.
 *
 * You should have received a copy of the GNU General Public
 * License along with this program.  If not, see
 * <https://www.gnu.org/licenses/>.
 */
#include <windows.h>
#include <winternl.h>
#include <intrin.h>
#include <limits.h>
#include "Minhook.h"
#include "speedpatch.h"
#include <atomic>
#include <mmsystem.h>
#include <psapi.h>
#include <sddl.h>
#include <shared_mutex>
#include <sstream>
#include <vector>
#include <mutex>
#pragma comment(lib, "winmm.lib")
#pragma comment(lib, "advapi32.lib")
#pragma data_seg("shared")
__declspec(align(8)) static volatile LONG64 factorBits = 0x3FF0000000000000LL;
#pragma data_seg()
#pragma comment(linker, "/section:shared,RWS")

static std::shared_mutex mutex;
static std::atomic<double> pre_factor = 1.0;
static std::atomic<LONG> initState = 0;
static std::atomic<LONG> hookCallbackState = 0;
static HANDLE hFileMap;
static LONG* pState;
static LONG* pInitResult;
static LONG* pHookThreadId;
static HMODULE selfReference;
static DWORD installErrorCode;

static constexpr LONG SP_STATE_INITIALIZING = 0x49;
static constexpr LONG SP_STATE_DISABLED = 0x44;
static constexpr LONG SP_STATE_ENABLED = 0x45;
static constexpr LONG SP_STATE_FAILED = 0x46;
static constexpr LONG SP_HOOK_COMPLETED = static_cast<LONG>(0x80000000);

static LONG SP_ReadState(volatile LONG* state)
{
    return InterlockedCompareExchange(state, 0, 0);
}

static void SP_WriteState(volatile LONG* state, LONG value)
{
    InterlockedExchange(state, value);
}

static void SP_MarkHookCompleted()
{
    if (pHookThreadId != nullptr)
    {
        InterlockedOr(pHookThreadId, SP_HOOK_COMPLETED);
    }
}

static bool SP_CompareAndSetState(volatile LONG* state, LONG expected, LONG value)
{
    return InterlockedCompareExchange(state, value, expected) == expected;
}

static constexpr DWORD SP_INIT_MINHOOK_ERROR = 0x01000000;
static constexpr DWORD SP_INIT_HOOK_CREATE_ERROR = 0x02000000;
static constexpr DWORD SP_INIT_HOOK_ENABLE_ERROR = 0x03000000;
static constexpr DWORD SP_INIT_MAPPING_CREATE_ERROR = 0x04000000;
static constexpr DWORD SP_INIT_MAPPING_VIEW_ERROR = 0x05000000;
static constexpr DWORD SP_INIT_ROLLBACK_ERROR = 0x06000000;
static constexpr DWORD SP_INIT_RESTART_REQUIRED = 0x07000000;
static constexpr DWORD SP_INIT_SELF_REFERENCE_ERROR = 0x08000000;
static constexpr DWORD SP_INIT_COMPLETION_EVENT_ERROR = 0x09000000;

static DWORD SP_EncodeMhError(DWORD kind, MH_STATUS status, DWORD hookId = 0)
{
    return kind | ((hookId & 0xff) << 16) |
           (static_cast<DWORD>(status) & 0xffff);
}

// ── 诊断日志 ──────────────────────────────────────────────────────────────
// 写入 DebugView (https://learn.microsoft.com/sysinternals/downloads/debugview)
// 必须在 Release 构建时也能输出，因此用 OutputDebugStringW 而不是 OutputDebugStringA
// 用前缀 [DzsSpeedy] 方便过滤
static void SP_DbgLog(const wchar_t* fmt, ...)
{
    wchar_t buf[1024];
    wchar_t prefix[] = L"[DzsSpeedy][pid=";
    // 把 pid 与 msg 拼到 buf
    int n = 0;
    n += wsprintfW(buf, L"%s%lu]", prefix, GetCurrentProcessId());
    va_list ap;
    va_start(ap, fmt);
    n += _vsnwprintf_s(buf + n, _countof(buf) - n, _TRUNCATE, fmt, ap);
    va_end(ap);
    // 同时输出到 OutputDebugString 与文件（写文件跨进程也能取证）
    OutputDebugStringW(buf);

    // 写文件: %TEMP%\dzsspeedy-speedpatch-<pid>.log
    wchar_t tmpPath[MAX_PATH];
    DWORD len = GetTempPathW(_countof(tmpPath), tmpPath);
    if (len > 0 && len < _countof(tmpPath))
    {
        wchar_t filePath[MAX_PATH];
        _snwprintf_s(filePath, _countof(filePath), _TRUNCATE,
                     L"%sdzsspeedy-speedpatch-%lu.log", tmpPath, GetCurrentProcessId());
        HANDLE hf = CreateFileW(filePath, FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE,
                                nullptr, OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
        if (hf != INVALID_HANDLE_VALUE)
        {
            DWORD wrote = 0;
            // 补换行（snwprintf 不会自动加）
            if (n < (int)_countof(buf) - 1) { buf[n++] = L'\n'; buf[n] = L'\0'; }
            WriteFile(hf, buf, (DWORD)(n * sizeof(wchar_t)), &wrote, nullptr);
            CloseHandle(hf);
        }
    }
}

static const wchar_t* SP_MhStatusName(MH_STATUS s)
{
    switch (s)
    {
        case MH_OK:                       return L"MH_OK";
        case MH_ERROR_ALREADY_INITIALIZED:return L"MH_ERROR_ALREADY_INITIALIZED";
        case MH_ERROR_NOT_INITIALIZED:    return L"MH_ERROR_NOT_INITIALIZED";
        case MH_ERROR_ALREADY_CREATED:    return L"MH_ERROR_ALREADY_CREATED";
        case MH_ERROR_NOT_CREATED:        return L"MH_ERROR_NOT_CREATED";
        case MH_ERROR_ENABLED:            return L"MH_ERROR_ENABLED";
        case MH_ERROR_DISABLED:           return L"MH_ERROR_DISABLED";
        case MH_ERROR_NOT_EXECUTABLE:     return L"MH_ERROR_NOT_EXECUTABLE";
        case MH_ERROR_UNSUPPORTED_FUNCTION:return L"MH_ERROR_UNSUPPORTED_FUNCTION";
        case MH_ERROR_MEMORY_ALLOC:       return L"MH_ERROR_MEMORY_ALLOC";
        case MH_ERROR_FUNCTION_NOT_FOUND: return L"MH_ERROR_FUNCTION_NOT_FOUND";
        default:                          return L"MH_STATUS_UNKNOWN";
    }
}

typedef VOID (WINAPI* SLEEP) (DWORD);
typedef DWORD (WINAPI* SLEEPEX) (DWORD, BOOL);

typedef UINT_PTR (WINAPI* SETTIMER) (
    HWND,
    UINT_PTR,
    UINT,
    TIMERPROC
    );
typedef DWORD (WINAPI* TIMEGETTIME) (VOID);
typedef MMRESULT (WINAPI* TIMESETEVENT) (
    UINT,
    UINT,
    LPTIMECALLBACK,
    DWORD_PTR,
    UINT
    );

typedef LONG (WINAPI* GETMESSAGETIME) (VOID);
typedef DWORD (WINAPI* GETTICKCOUNT) (VOID);
typedef ULONGLONG (WINAPI* GETTICKCOUNT64) (VOID);

typedef BOOL (WINAPI* QUERYPERFORMANCECOUNTER) (LARGE_INTEGER*);
typedef BOOL (WINAPI* QUERYPERFORMANCEFREQUENCY) (LARGE_INTEGER*);

typedef VOID (WINAPI* GETSYSTEMTIMEASFILETIME) (LPFILETIME);
typedef VOID (WINAPI* GETSYSTEMTIMEPRECISEASFILETIME) (LPFILETIME);

typedef BOOL (WINAPI* SETWAITABLETIMER) (
    HANDLE,
    const LARGE_INTEGER*,
    LONG,
    PTIMERAPCROUTINE,
    LPVOID,
    BOOL);

typedef BOOL (WINAPI* SETWAITABLETIMEREX) (
    HANDLE,
    const LARGE_INTEGER*,
    LONG,
    PTIMERAPCROUTINE,
    LPVOID,
    PREASON_CONTEXT,
    ULONG);

inline VOID shouldUpdateAll();

static double SP_LoadSharedFactorBits()
{
    LONG64 bits = InterlockedCompareExchange64(&factorBits, 0, 0);
    double value = 1.0;
    memcpy(&value, &bits, sizeof(value));
    return value;
}

static void SP_StoreSharedFactorBits(double value)
{
    LONG64 bits = 0x3FF0000000000000LL;
    memcpy(&bits, &value, sizeof(bits));
    InterlockedExchange64(&factorBits, bits);
}

static void SP_LoadFactorFromMapping()
{
    HANDLE mapHandle = OpenFileMappingW(FILE_MAP_READ, FALSE, L"DzsSpeedy.SpeedFactor");
    if (mapHandle == NULL)
    {
        return;
    }
    double* view = static_cast<double*>(MapViewOfFile(mapHandle, FILE_MAP_READ, 0, 0, sizeof(double)));
    if (view != nullptr)
    {
        double value = *view;
        if (value >= 0.001 && value <= 1000.0)
        {
            SP_StoreSharedFactorBits(value);
        }
        UnmapViewOfFile(view);
    }
    CloseHandle(mapHandle);
}

static SLEEP realSleep = NULL;

static SLEEPEX realSleepEx = NULL;

static SETTIMER realSetTimer = NULL;

static TIMEGETTIME realTimeGetTime = NULL;

static TIMESETEVENT realTimeSetEvent = NULL;

static GETMESSAGETIME realGetMessageTime = NULL;

static GETTICKCOUNT realGetTickCount = NULL;

static GETTICKCOUNT64 realGetTickCount64 = NULL;

static QUERYPERFORMANCECOUNTER realQueryPerformanceCounter = NULL;

static QUERYPERFORMANCEFREQUENCY realQueryPerformanceFrequency = NULL;

static GETSYSTEMTIMEASFILETIME realGetSystemTimeAsFileTime = NULL;

static GETSYSTEMTIMEPRECISEASFILETIME realGetSystemTimePreciseAsFileTime = NULL;

static SETWAITABLETIMER realSetWaitableTimer = NULL;

static SETWAITABLETIMEREX realSetWaitableTimerEx = NULL;

SPEEDPATCH_API void SP_SetSpeed(double factor_)
{
    SP_StoreSharedFactorBits(factor_);
}

SPEEDPATCH_API double SP_GetSpeed()
{
    return SP_LoadSharedFactorBits();
}

static HANDLE SP_OpenHookCompletionEvent()
{
    wchar_t eventName[96];
    _snwprintf_s(eventName, _countof(eventName), _TRUNCATE,
                 L"DzsSpeedyHookComplete.%lu", GetCurrentProcessId());
    return OpenEventW(EVENT_MODIFY_STATE, FALSE, eventName);
}

SPEEDPATCH_API LRESULT CALLBACK SP_HookProc(int code, WPARAM wParam, LPARAM lParam)
{
    bool callbackEntered = false;
    HANDLE completionEvent = nullptr;
    if (code >= 0)
    {
        LONG expected = 0;
        if (hookCallbackState.compare_exchange_strong(expected, 1))
        {
            callbackEntered = true;
            DWORD result = ERROR_SUCCESS;
            if (pState == nullptr)
            {
                SP_Install();
            }
            if (pHookThreadId != nullptr)
            {
                SP_WriteState(pHookThreadId, static_cast<LONG>(GetCurrentThreadId()));
            }
            completionEvent = SP_OpenHookCompletionEvent();
            if (completionEvent == nullptr)
            {
                DWORD error = GetLastError();
                result = SP_INIT_COMPLETION_EVENT_ERROR | (error & 0x00ffffff);
                if (pInitResult != nullptr)
                {
                    SP_WriteState(pInitResult, static_cast<LONG>(result));
                }
                if (pState != nullptr)
                {
                    SP_WriteState(pState, SP_STATE_FAILED);
                }
                hookCallbackState.store(3);
                SP_DbgLog(L"SP_HookProc: OpenEventW(completion) FAILED err=%lu", error);
            }
            else
            {
                HMODULE module = nullptr;
                if (!GetModuleHandleExW(
                    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
                    reinterpret_cast<LPCWSTR>(&SP_HookProc),
                    &module))
            {
                DWORD error = GetLastError();
                result = SP_INIT_SELF_REFERENCE_ERROR | (error & 0x00ffffff);
                SP_DbgLog(L"SP_HookProc: GetModuleHandleExW(self) FAILED err=%lu", error);
            }
            else
            {
                selfReference = module;
                if (pHookThreadId != nullptr)
                {
                    SP_WriteState(pHookThreadId, static_cast<LONG>(GetCurrentThreadId()));
                }
                result = pState != nullptr
                           ? SP_Initialize(nullptr)
                           : (installErrorCode != ERROR_SUCCESS
                                  ? installErrorCode
                                  : (SP_INIT_MAPPING_CREATE_ERROR | ERROR_GEN_FAILURE));
            }
                if (pInitResult != nullptr)
                {
                    SP_WriteState(pInitResult, static_cast<LONG>(result));
                }
                if (pState != nullptr)
                {
                    if (result == ERROR_SUCCESS)
                    {
                        SP_CompareAndSetState(pState, SP_STATE_INITIALIZING, SP_STATE_ENABLED);
                    }
                    else
                    {
                        SP_WriteState(pState, SP_STATE_FAILED);
                    }
                }
                hookCallbackState.store(result == ERROR_SUCCESS ? 2 : 3);
                SP_DbgLog(L"SP_HookProc: initialization finished result=0x%08lx", result);
            }
        }
    }

    // The bridge may unhook as soon as this marker is visible. Publish it only
    // after the downstream hook chain has returned, so UnhookWindowsHookEx
    // cannot race the callback's own work.
    LRESULT next = CallNextHookEx(nullptr, code, wParam, lParam);
    if (callbackEntered)
    {
        if (completionEvent != nullptr)
        {
            if (!SetEvent(completionEvent))
            {
                SP_DbgLog(L"SP_HookProc: SetEvent(completion) FAILED err=%lu", GetLastError());
            }
            CloseHandle(completionEvent);
        }
        SP_MarkHookCompleted();
    }
    return next;
}

void SP_Install()
{
    installErrorCode = ERROR_SUCCESS;
    DWORD processId = GetCurrentProcessId();
    std::wstring filemapName = GetProcessFileMapName(processId);
    SP_DbgLog(L"SP_Install: enter, filemap=%s", filemapName.c_str());

    HANDLE token = NULL;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token))
    {
        DWORD err = GetLastError();
        installErrorCode = SP_INIT_MAPPING_CREATE_ERROR | (err & 0x00ffffff);
        SP_DbgLog(L"SP_Install: OpenProcessToken FAILED err=%lu (0x%08lx)",
                  err, err);
        return;
    }

    DWORD tokenUserLength = 0;
    GetTokenInformation(token, TokenUser, nullptr, 0, &tokenUserLength);
    std::vector<BYTE> tokenUserBuffer(tokenUserLength);
    if (tokenUserLength == 0 ||
        !GetTokenInformation(token, TokenUser, tokenUserBuffer.data(), tokenUserLength,
                             &tokenUserLength))
    {
        DWORD err = GetLastError();
        CloseHandle(token);
        installErrorCode = SP_INIT_MAPPING_CREATE_ERROR | (err & 0x00ffffff);
        SP_DbgLog(L"SP_Install: GetTokenInformation(TokenUser) FAILED err=%lu (0x%08lx)",
                  err, err);
        return;
    }

    TOKEN_USER* tokenUser = reinterpret_cast<TOKEN_USER*>(tokenUserBuffer.data());
    LPWSTR sidString = nullptr;
    if (!ConvertSidToStringSidW(tokenUser->User.Sid, &sidString))
    {
        DWORD err = GetLastError();
        CloseHandle(token);
        installErrorCode = SP_INIT_MAPPING_CREATE_ERROR | (err & 0x00ffffff);
        SP_DbgLog(L"SP_Install: ConvertSidToStringSidW FAILED err=%lu (0x%08lx)",
                  err, err);
        return;
    }

    std::wstring sddl = L"D:(A;;GRGW;;;";
    sddl += sidString;
    sddl += L")S:(ML;;NW;;;LW)";
    LocalFree(sidString);
    CloseHandle(token);

    PSECURITY_DESCRIPTOR securityDescriptor = nullptr;
    if (!ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.c_str(), SECURITY_DESCRIPTOR_REVISION, &securityDescriptor, nullptr))
    {
        DWORD err = GetLastError();
        installErrorCode = SP_INIT_MAPPING_CREATE_ERROR | (err & 0x00ffffff);
        SP_DbgLog(L"SP_Install: security descriptor setup FAILED err=%lu (0x%08lx)",
                  err, err);
        return;
    }

    SECURITY_ATTRIBUTES sa;
    sa.nLength = sizeof(sa);
    sa.lpSecurityDescriptor = securityDescriptor;
    sa.bInheritHandle = FALSE;

    hFileMap = CreateFileMapping(
        INVALID_HANDLE_VALUE,
        &sa,
        PAGE_READWRITE,
        0,
        sizeof(LONG) * 3,
        filemapName.c_str()
        );
    if (hFileMap == NULL)
    {
        DWORD err = GetLastError();
        LocalFree(securityDescriptor);
        installErrorCode = SP_INIT_MAPPING_CREATE_ERROR | (err & 0x00ffffff);
        SP_DbgLog(L"SP_Install: CreateFileMapping FAILED err=%lu (0x%08lx) name=%s",
                  err, err, filemapName.c_str());
        return;
    }
    LocalFree(securityDescriptor);
    pState = static_cast<LONG*>(MapViewOfFile(
        hFileMap,
        FILE_MAP_ALL_ACCESS,
        0,
        0,
        sizeof(LONG) * 3
        ));
    if (pState == NULL)
    {
        DWORD err = GetLastError();
        installErrorCode = SP_INIT_MAPPING_VIEW_ERROR | (err & 0x00ffffff);
        SP_DbgLog(L"SP_Install: MapViewOfFile FAILED err=%lu (0x%08lx)", err, err);
        CloseHandle(hFileMap);
        hFileMap = NULL;
        return;
    }
    pInitResult = pState + 1;
    pHookThreadId = pState + 2;
    SP_WriteState(pInitResult, ERROR_IO_PENDING);
    SP_WriteState(pHookThreadId, 0);
    SP_WriteState(pState, SP_STATE_INITIALIZING);
    SP_DbgLog(L"SP_Install: OK, hFileMap=%p pState=%p pInitResult=%p pHookThreadId=%p",
              hFileMap, (void*)pState, (void*)pInitResult, (void*)pHookThreadId);
}

void SP_Uninstall()
{
    if (hFileMap != NULL)
    {
        if (pState != nullptr)
        {
            UnmapViewOfFile(pState);
        }
        CloseHandle(hFileMap);
        pState = nullptr;
        pInitResult = nullptr;
        pHookThreadId = nullptr;
        hFileMap = NULL;
    }
}
SPEEDPATCH_API DWORD WINAPI SP_Shutdown(LPVOID)
{
    if (pState != nullptr)
    {
        while (true)
        {
            LONG current = SP_ReadState(pState);
            if (current == SP_STATE_FAILED || current == SP_STATE_DISABLED)
            {
                break;
            }
            if (SP_CompareAndSetState(pState, current, SP_STATE_DISABLED))
            {
                break;
            }
        }
    }
    SP_DbgLog(L"SP_Shutdown: acceleration disabled; DLL remains resident until process exit");
    return ERROR_SUCCESS;
}

BOOL SP_IsEnabled()
{
    return pState != nullptr && SP_ReadState(pState) == SP_STATE_ENABLED;
}

SPEEDPATCH_API BOOL SP_IsEnabledById(DWORD processId)
{
    std::wstring filemapName = GetProcessFileMapName(processId);
    HANDLE hFileMap_ = OpenFileMapping(FILE_MAP_READ,
                                     FALSE,
                                     filemapName.c_str()
                                     );
    if (hFileMap_ == NULL)
    {
        return FALSE;
    }
    LONG* pStatus = static_cast<LONG*>(MapViewOfFile(hFileMap_,
                                                     FILE_MAP_READ,
                                                     0,
                                                     0,
                                                     sizeof(LONG)));
    if (pStatus == NULL)
    {
        CloseHandle(hFileMap_);
        return FALSE;
    }
    BOOL enabled = SP_ReadState(pStatus) == SP_STATE_ENABLED;
    UnmapViewOfFile(pStatus);
    CloseHandle(hFileMap_);
    return enabled;
}

static void SP_WriteProcessState(DWORD processId, LONG desiredState)
{
    std::wstring filemapName = GetProcessFileMapName(processId);
    HANDLE hFileMap_ = OpenFileMapping(FILE_MAP_READ | FILE_MAP_WRITE,
                                     FALSE,
                                     filemapName.c_str()
                                     );
    if (hFileMap_ == NULL)
    {
        return;
    }
    LONG* pStatus = static_cast<LONG*>(MapViewOfFile(hFileMap_,
                                                     FILE_MAP_READ | FILE_MAP_WRITE,
                                                     0,
                                                     0,
                                                     sizeof(LONG)));
    if (pStatus == NULL)
    {
        CloseHandle(hFileMap_);
        return;
    }
    if (SP_ReadState(pStatus) != SP_STATE_FAILED)
    {
        SP_WriteState(pStatus, desiredState);
    }
    UnmapViewOfFile(pStatus);
    CloseHandle(hFileMap_);
}

void SP_Enable(DWORD processId)
{
    SP_WriteProcessState(processId, SP_STATE_ENABLED);
}

void SP_Disable(DWORD processId)
{
    SP_WriteProcessState(processId, SP_STATE_DISABLED);
}

std::wstring GetCurrentProcessName()
{
    wchar_t processPath[MAX_PATH];
    GetModuleFileName(NULL, processPath, MAX_PATH);
    std::wstring fullPath(processPath);
    size_t lastSlash = fullPath.find_last_of(L"\\");
    if (lastSlash != std::wstring::npos)
    {
        fullPath = fullPath.substr(lastSlash + 1);
    }
    return fullPath;
}

std::wstring GetProcessFileMapName(DWORD processId)
{
    std::wstringstream wss;
    wss << L"DzsSpeedy." << processId;
    return wss.str();
}

double SpeedFactor()
{
    if (SP_IsEnabled())
    {
        return SP_LoadSharedFactorBits();
    }
    else
    {
        return 1.0;
    }
}

static DWORD SP_ScaleSleepDuration(DWORD dwMilliseconds)
{
    if (dwMilliseconds == 0 || dwMilliseconds == INFINITE)
    {
        return dwMilliseconds;
    }
    double scaled = static_cast<double>(dwMilliseconds) / SpeedFactor();
    if (!(scaled >= 1.0))
    {
        return 1;
    }
    if (scaled >= static_cast<double>(INFINITE - 1))
    {
        return INFINITE - 1;
    }
    return static_cast<DWORD>(scaled);
}

static UINT SP_ScaleTimeSetEventDelay(UINT uDelay)
{
    if (uDelay == 0)
    {
        return 0;
    }
    double scaled = static_cast<double>(uDelay) / SpeedFactor();
    if (!(scaled >= 1.0))
    {
        return 1;
    }
    if (scaled >= static_cast<double>(UINT_MAX))
    {
        return UINT_MAX;
    }
    return static_cast<UINT>(scaled);
}

static bool SP_StreqI(const wchar_t* a, const wchar_t* b)
{
    while (*a && *b)
    {
        wchar_t ca = *a;
        wchar_t cb = *b;
        if (ca >= L'A' && ca <= L'Z') ca = ca - L'A' + L'a';
        if (cb >= L'A' && cb <= L'Z') cb = cb - L'A' + L'a';
        if (ca != cb) return false;
        ++a;
        ++b;
    }
    return *a == L'\0' && *b == L'\0';
}

static bool SP_StartsWithI(const wchar_t* s, const wchar_t* prefix, size_t prefixLen)
{
    for (size_t i = 0; i < prefixLen; ++i)
    {
        wchar_t ca = s[i];
        wchar_t cb = prefix[i];
        if (ca >= L'A' && ca <= L'Z') ca = ca - L'A' + L'a';
        if (cb >= L'A' && cb <= L'Z') cb = cb - L'A' + L'a';
        if (ca != cb) return false;
    }
    return true;
}

static bool SP_EndsWithI(const wchar_t* s, const wchar_t* suffix)
{
    size_t slen = 0;
    while (s[slen]) ++slen;
    size_t tlen = 0;
    while (suffix[tlen]) ++tlen;
    if (slen < tlen) return false;
    return SP_StartsWithI(s + (slen - tlen), suffix, tlen);
}

static bool SP_IsAudioModuleName(const wchar_t* name)
{
    if (name == nullptr || *name == L'\0')
    {
        return false;
    }
    static const wchar_t* const exactNames[] = {
        L"audioses.dll",
        L"mmdevapi.dll",
        L"dsound.dll",
        L"winmm.dll",
        L"winmmbase.dll",
        L"wdmaud.drv",
        L"avrt.dll",
        L"ksuser.dll",
        L"msacm32.dll",
        L"openal32.dll",
        L"bass.dll",
    };
    for (const wchar_t* candidate : exactNames)
    {
        if (SP_StreqI(name, candidate))
        {
            return true;
        }
    }
    if (!SP_EndsWithI(name, L".dll"))
    {
        return false;
    }
    if (SP_StartsWithI(name, L"xaudio2_", 8))
    {
        return true;
    }
    if (SP_StartsWithI(name, L"fmod", 4))
    {
        return true;
    }
    return false;
}

// Lock-free caller-module cache. Fast path checks a direct-mapped 4KB page cache
// (no syscalls, no locks). On a page miss, resolves AllocationBase via VirtualQuery
// (which does NOT take Loader Lock) and consults an AllocationBase cache; only on
// an unknown module does it call K32GetMappedFileNameW and publish atomically.
// Entries are published once and never overwritten in place for the same base:
// writers store isAudio before publishing base with release ordering, and readers
// re-check base after reading isAudio so they never observe a torn pair.
struct SP_AllocCacheEntry
{
    std::atomic<uintptr_t> base;
    std::atomic<uint32_t> isAudio;
};

static SP_AllocCacheEntry g_allocCache[512] = {};
static std::atomic<uint64_t> g_pageCache[16384];

static void SP_ClearAudioModuleCaches()
{
    for (size_t i = 0; i < 16384; ++i)
    {
        g_pageCache[i].store(0, std::memory_order_relaxed);
    }
    for (size_t i = 0; i < 512; ++i)
    {
        g_allocCache[i].isAudio.store(0, std::memory_order_relaxed);
        g_allocCache[i].base.store(0, std::memory_order_release);
    }
}

static void SP_StorePageCacheEntry(const void* address, bool isAudio)
{
    uint64_t key = (static_cast<uint64_t>(reinterpret_cast<uintptr_t>(address) >> 12) << 1) | (isAudio ? 1ULL : 0ULL);
    size_t slot = (static_cast<size_t>(reinterpret_cast<uintptr_t>(address) >> 12) * 2654435761u) & 16383u;
    g_pageCache[slot].store(key, std::memory_order_relaxed);
}

__declspec(noinline)
static bool SP_ResolveIsAudioAddressSlow(const void* address)
{
    MEMORY_BASIC_INFORMATION mbi = {};
    if (VirtualQuery(address, &mbi, sizeof(mbi)) == 0 || mbi.AllocationBase == nullptr)
    {
        SP_StorePageCacheEntry(address, false);
        return false;
    }
    uintptr_t allocBase = reinterpret_cast<uintptr_t>(mbi.AllocationBase);
    size_t allocSlot = (static_cast<size_t>(allocBase >> 12) * 2654435761u) & 511u;
    for (size_t probe = 0; probe < 8; ++probe)
    {
        const SP_AllocCacheEntry& entry = g_allocCache[(allocSlot + probe) & 511u];
        if (entry.base.load(std::memory_order_acquire) == allocBase)
        {
            bool isAudio = entry.isAudio.load(std::memory_order_acquire) != 0;
            if (entry.base.load(std::memory_order_acquire) != allocBase)
            {
                continue;
            }
            SP_StorePageCacheEntry(address, isAudio);
            return isAudio;
        }
    }

    wchar_t path[MAX_PATH] = {};
    DWORD len = K32GetMappedFileNameW(GetCurrentProcess(), mbi.AllocationBase, path, MAX_PATH);
    bool isAudio = false;
    if (len > 0 && len <= MAX_PATH)
    {
        if (len < MAX_PATH)
        {
            path[len] = L'\0';
        }
        else
        {
            path[MAX_PATH - 1] = L'\0';
        }
        const wchar_t* baseName = path;
        for (const wchar_t* p = path; *p; ++p)
        {
            if (*p == L'\\' || *p == L'/')
            {
                baseName = p + 1;
            }
        }
        isAudio = SP_IsAudioModuleName(baseName);
    }

    for (size_t probe = 0; probe < 8; ++probe)
    {
        size_t idx = (allocSlot + probe) & 511u;
        uintptr_t existing = g_allocCache[idx].base.load(std::memory_order_acquire);
        if (existing == allocBase)
        {
            isAudio = g_allocCache[idx].isAudio.load(std::memory_order_acquire) != 0;
            break;
        }
        if (existing == 0)
        {
            // Claim the slot with a non-zero sentinel so concurrent writers cannot
            // publish conflicting flags, then publish isAudio and base in order.
            uintptr_t sentinel = ~static_cast<uintptr_t>(0);
            uintptr_t expected = 0;
            if (g_allocCache[idx].base.compare_exchange_strong(expected, sentinel, std::memory_order_acquire))
            {
                g_allocCache[idx].isAudio.store(isAudio ? 1u : 0u, std::memory_order_relaxed);
                g_allocCache[idx].base.store(allocBase, std::memory_order_release);
            }
            else if (expected == allocBase)
            {
                isAudio = g_allocCache[idx].isAudio.load(std::memory_order_acquire) != 0;
            }
            break;
        }
    }

    SP_StorePageCacheEntry(address, isAudio);
    return isAudio;
}

static bool SP_IsAudioModuleAddress(const void* address)
{
    if (address == nullptr)
    {
        return false;
    }
    uintptr_t pageNumber = reinterpret_cast<uintptr_t>(address) >> 12;
    size_t pageSlot = (static_cast<size_t>(pageNumber) * 2654435761u) & 16383u;
    uint64_t packed = g_pageCache[pageSlot].load(std::memory_order_relaxed);
    if ((packed >> 1) == pageNumber && packed != 0)
    {
        return (packed & 1) != 0;
    }
    return SP_ResolveIsAudioAddressSlow(address);
}

VOID WINAPI DetourSleep(DWORD dwMilliseconds)
{
    void* caller = _ReturnAddress();
    if (SP_IsAudioModuleAddress(caller))
    {
        realSleep(dwMilliseconds);
        return;
    }
    std::unique_lock<std::shared_mutex> lock(mutex);
    realSleep(SP_ScaleSleepDuration(dwMilliseconds));
}

DWORD WINAPI DetourSleepEx(DWORD dwMilliseconds, BOOL bAlertable)
{
    void* caller = _ReturnAddress();
    if (SP_IsAudioModuleAddress(caller))
    {
        return realSleepEx(dwMilliseconds, bAlertable);
    }
    std::unique_lock<std::shared_mutex> lock(mutex);
    return realSleepEx(SP_ScaleSleepDuration(dwMilliseconds), bAlertable);
}

UINT_PTR WINAPI DetourSetTimer(HWND      hWnd,
                               UINT_PTR  nIDEvent,
                               UINT      uElapse,
                               TIMERPROC lpTimerFunc)
{
    std::unique_lock<std::shared_mutex> lock(mutex);
    double speed = SpeedFactor();
    if (!(speed > 0.0)) speed = 1.0;
    UINT_PTR scaled = 0;
    if (uElapse != 0)
    {
        double candidate = static_cast<double>(uElapse) / speed;
        if (!(candidate >= 1.0))
            scaled = 1;
        else if (candidate >= static_cast<double>(USER_TIMER_MAXIMUM))
            scaled = USER_TIMER_MAXIMUM;
        else
            scaled = static_cast<UINT_PTR>(candidate);
    }
    return realSetTimer(hWnd, nIDEvent, static_cast<UINT>(scaled), lpTimerFunc);
}

static DWORD baselineKernelTimeGetTime = 0;
static DWORD baselineDetourTimeGetTime = 0;
static DWORD prevcallKernelTimeGetTime = 0;
static DWORD prevcallDetourTimeGetTime = 0;
static std::atomic<bool> shouldUpdateTimeGetTime = false;

DWORD WINAPI DetourTimeGetTime(VOID)
{
    void* caller = _ReturnAddress();
    if (SP_IsAudioModuleAddress(caller))
    {
        return realTimeGetTime();
    }
    std::unique_lock<std::shared_mutex> lock(mutex);
    if (pre_factor != SpeedFactor())
    {
        pre_factor = SpeedFactor();
        shouldUpdateAll();
    }
    bool expected = true;
    if (shouldUpdateTimeGetTime.compare_exchange_weak(expected, false))
    {
        baselineKernelTimeGetTime = prevcallKernelTimeGetTime;
        baselineDetourTimeGetTime = prevcallDetourTimeGetTime;
    }
    DWORD now = realTimeGetTime();
    prevcallKernelTimeGetTime = now;
    DWORD delta = SpeedFactor() * (now - baselineKernelTimeGetTime);
    prevcallDetourTimeGetTime = baselineDetourTimeGetTime + delta;
    return baselineDetourTimeGetTime + delta;
}

MMRESULT WINAPI DetourTimeSetEvent(UINT           uDelay,
                                   UINT           uResolution,
                                   LPTIMECALLBACK lpTimeProc,
                                   DWORD_PTR      dwUser,
                                   UINT           fuEvent)
{
    void* caller = _ReturnAddress();
    if (SP_IsAudioModuleAddress(caller))
    {
        return realTimeSetEvent(uDelay, uResolution, lpTimeProc, dwUser, fuEvent);
    }
    return realTimeSetEvent(
        SP_ScaleTimeSetEventDelay(uDelay),
        uResolution,
        lpTimeProc,
        dwUser,
        fuEvent);
}

static LONG baselineKernelGetMessageTime = 0;
static LONG baselineDetourGetMessageTime = 0;
static LONG prevcallKernelGetMessageTime = 0;
static LONG prevcallDetourGetMessageTime = 0;
static std::atomic<bool> shouldUpdateGetMessageTime = false;
LONG WINAPI DetourGetMessageTime(VOID)
{
    std::unique_lock<std::shared_mutex> lock(mutex);
    if (pre_factor != SpeedFactor())
    {
        pre_factor = SpeedFactor();
        shouldUpdateAll();
    }
    bool expected = true;
    if (shouldUpdateGetMessageTime.compare_exchange_weak(expected, false))
    {
        baselineKernelGetMessageTime = prevcallKernelGetMessageTime;
        baselineDetourGetMessageTime = prevcallDetourGetMessageTime;
    }
    LONG now = realGetMessageTime();
    prevcallKernelGetMessageTime = now;
    DWORD delta = SpeedFactor() * (now - baselineKernelGetMessageTime);
    prevcallDetourGetMessageTime = baselineDetourGetMessageTime + delta;
    return baselineDetourGetMessageTime + delta;
}

static DWORD baselineKernelGetTickCount = 0;
static DWORD baselineDetourGetTickCount = 0;
static DWORD prevcallKernelGetTickCount = 0;
static DWORD prevcallDetourGetTickCount = 0;
static std::atomic<bool> shouldUpdateGetTickCount = false;
DWORD WINAPI DetourGetTickCount(VOID)
{
    void* caller = _ReturnAddress();
    if (SP_IsAudioModuleAddress(caller))
    {
        return realGetTickCount();
    }
    std::unique_lock<std::shared_mutex> lock(mutex);
    if (pre_factor != SpeedFactor())
    {
        pre_factor = SpeedFactor();
        shouldUpdateAll();
    }
    bool expected = true;
    if (shouldUpdateGetTickCount.compare_exchange_weak(expected, false))
    {
        baselineKernelGetTickCount = prevcallKernelGetTickCount;
        baselineDetourGetTickCount = prevcallDetourGetTickCount;
    }
    DWORD now = realGetTickCount();
    prevcallKernelGetTickCount = now;
    DWORD delta = SpeedFactor() * (now - baselineKernelGetTickCount);
    prevcallDetourGetTickCount = baselineDetourGetTickCount + delta;
    return baselineDetourGetTickCount + delta;
}

static ULONGLONG baselineKernelGetTickCount64 = 0;
static ULONGLONG baselineDetourGetTickCount64 = 0;
static ULONGLONG prevcallKernelGetTickCount64 = 0;
static ULONGLONG prevcallDetourGetTickCount64 = 0;
std::atomic<bool> shouldUpdateGetTickCount64 = false;
ULONGLONG WINAPI DetourGetTickCount64(VOID)
{
    void* caller = _ReturnAddress();
    if (SP_IsAudioModuleAddress(caller))
    {
        return realGetTickCount64();
    }
    std::unique_lock<std::shared_mutex> lock(mutex);
    if (pre_factor != SpeedFactor())
    {
        pre_factor = SpeedFactor();
        shouldUpdateAll();
    }
    bool expected = true;
    if (shouldUpdateGetTickCount64.compare_exchange_weak(expected, false))
    {
        baselineKernelGetTickCount64 = prevcallKernelGetTickCount64;
        baselineDetourGetTickCount64 = prevcallDetourGetTickCount64;
    }
    ULONGLONG now = realGetTickCount64();
    prevcallKernelGetTickCount64 = now;
    ULONGLONG delta = SpeedFactor() * (now - baselineKernelGetTickCount64);
    prevcallDetourGetTickCount64 = baselineDetourGetTickCount64 + delta;
    return baselineDetourGetTickCount64 + delta;
}

static LARGE_INTEGER baselineKernelQueryPerformanceCounter = { 0 };
static LARGE_INTEGER baselineDetourQueryPerformanceCounter = { 0 };
static LARGE_INTEGER prevcallKernelQueryPerformanceCounter = { 0 };
static LARGE_INTEGER prevcallDetourQueryPerformanceCounter = { 0 };
static std::atomic<bool> shouldUpdateQueryPerformanceCounter = false;
BOOL WINAPI DetourQueryPerformanceCounter(LARGE_INTEGER* lpPerformanceCount)
{
    void* caller = _ReturnAddress();
    if (SP_IsAudioModuleAddress(caller))
    {
        return realQueryPerformanceCounter(lpPerformanceCount);
    }
    std::unique_lock<std::shared_mutex> lock(mutex);
    if (lpPerformanceCount == NULL)
    {
        return FALSE;
    }
    if (pre_factor != SpeedFactor())
    {
        pre_factor = SpeedFactor();
        shouldUpdateAll();
    }
    // 更新基准时间点
    bool expected = true;
    if (shouldUpdateQueryPerformanceCounter.compare_exchange_weak(expected,
                                                                  false))
    {
        baselineKernelQueryPerformanceCounter = prevcallKernelQueryPerformanceCounter;
        baselineDetourQueryPerformanceCounter = prevcallDetourQueryPerformanceCounter;
    }
    BOOL rtncode = realQueryPerformanceCounter(
        &prevcallKernelQueryPerformanceCounter);
    if (rtncode == TRUE)
    {
        *lpPerformanceCount = prevcallKernelQueryPerformanceCounter;
    }
    LONGLONG delta =
        SpeedFactor() * (lpPerformanceCount->QuadPart -
                         baselineKernelQueryPerformanceCounter.QuadPart)
    ;
    lpPerformanceCount->QuadPart = baselineDetourQueryPerformanceCounter.QuadPart + delta;
    prevcallDetourQueryPerformanceCounter = *lpPerformanceCount;
    return rtncode;
}

static LARGE_INTEGER baselineKernelQueryPerformanceFrequency = { 0 };
BOOL WINAPI DetourQueryPerformanceFrequency(LARGE_INTEGER* lpFrequency)
{
    std::unique_lock<std::shared_mutex> lock(mutex);
    if (lpFrequency == NULL)
    {
        return FALSE;
    }
    else
    {
        BOOL rtncode = realQueryPerformanceFrequency(lpFrequency);
        lpFrequency->QuadPart = SpeedFactor() * lpFrequency->QuadPart;
        return rtncode;
    }
}

static std::atomic<FILETIME> baselineKernelGetSystemTimeAsFileTime({ 0 });
static std::atomic<FILETIME> baselineDetourGetSystemTimeAsFileTime({ 0 });
static std::atomic<FILETIME> prevcallKernelGetSystemTimeAsFileTime({ 0 });
static std::atomic<FILETIME> prevcallDetourGetSystemTimeAsFileTime({ 0 });
static std::atomic<bool> shouldUpdateGetSystemTimeAsFileTime = false;
VOID WINAPI DetourGetSystemTimeAsFileTime(LPFILETIME lpSystemTimeAsFileTime)
{
    void* caller = _ReturnAddress();
    if (SP_IsAudioModuleAddress(caller))
    {
        realGetSystemTimeAsFileTime(lpSystemTimeAsFileTime);
        return;
    }
    std::unique_lock<std::shared_mutex> lock(mutex);
    if (lpSystemTimeAsFileTime == NULL)
    {
        return;
    }
    if (pre_factor != SpeedFactor())
    {
        pre_factor = SpeedFactor();
        shouldUpdateAll();
    }
    bool expected = true;
    if (shouldUpdateGetSystemTimeAsFileTime.compare_exchange_weak(expected,
                                                                  false))
    {
        baselineKernelGetSystemTimeAsFileTime.store(
            prevcallKernelGetSystemTimeAsFileTime.load());
        baselineDetourGetSystemTimeAsFileTime.store(
            prevcallDetourGetSystemTimeAsFileTime.load());
    }
    // 从全局变量读取基准点快照到线程栈
    FILETIME baselineKernelSnapshot = baselineKernelGetSystemTimeAsFileTime.load();
    ULARGE_INTEGER baselineKernel = { baselineKernelSnapshot.dwLowDateTime,
                                      baselineKernelSnapshot.dwHighDateTime
    };
    FILETIME baselineDetourSnapshot = baselineDetourGetSystemTimeAsFileTime.load();
    ULARGE_INTEGER baselineDetour = { baselineDetourSnapshot.dwLowDateTime,
                                      baselineDetourSnapshot.dwHighDateTime
    };
    FILETIME ftNow = { 0 };
    realGetSystemTimeAsFileTime(&ftNow);
    prevcallKernelGetSystemTimeAsFileTime.store(ftNow);
    ULARGE_INTEGER ulNow = { ftNow.dwLowDateTime, ftNow.dwHighDateTime };
    ULONGLONG delta = SpeedFactor() * (ulNow.QuadPart - baselineKernel.QuadPart);
    ULARGE_INTEGER ulRtn = { 0 };
    ulRtn.QuadPart = baselineDetour.QuadPart + delta;
    prevcallDetourGetSystemTimeAsFileTime.store(
        { ulRtn.LowPart, ulRtn.HighPart });
    (*lpSystemTimeAsFileTime) = { ulRtn.LowPart, ulRtn.HighPart };
}

static std::atomic<FILETIME> baselineKernelGetSystemTimePreciseAsFileTime({ 0 });
static std::atomic<FILETIME> baselineDetourGetSystemTimePreciseAsFileTime({ 0 });
static std::atomic<FILETIME> prevcallKernelGetSystemTimePreciseAsFileTime({ 0 });
static std::atomic<FILETIME> prevcallDetourGetSystemTimePreciseAsFileTime({ 0 });
static std::atomic<bool> shouldUpdateGetSystemTimePreciseAsFileTime = false;
VOID WINAPI
DetourGetSystemTimePreciseAsFileTime(LPFILETIME lpSystemTimeAsFileTime)
{
    void* caller = _ReturnAddress();
    if (SP_IsAudioModuleAddress(caller))
    {
        realGetSystemTimePreciseAsFileTime(lpSystemTimeAsFileTime);
        return;
    }
    std::unique_lock<std::shared_mutex> lock(mutex);
    if (lpSystemTimeAsFileTime == NULL)
    {
        return;
    }
    if (pre_factor != SpeedFactor())
    {
        pre_factor = SpeedFactor();
        shouldUpdateAll();
    }
    bool expected = true;
    if (shouldUpdateGetSystemTimePreciseAsFileTime.compare_exchange_weak(
            expected, false))
    {
        baselineKernelGetSystemTimePreciseAsFileTime.store(
            prevcallKernelGetSystemTimePreciseAsFileTime.load());
        baselineDetourGetSystemTimePreciseAsFileTime.store(
            prevcallDetourGetSystemTimePreciseAsFileTime.load());
    }
    // 从全局变量读取基准点快照到线程栈
    FILETIME baselineKernelSnapshot = baselineKernelGetSystemTimePreciseAsFileTime.load();
    ULARGE_INTEGER baselineKernel = { baselineKernelSnapshot.dwLowDateTime,
                                      baselineKernelSnapshot.dwHighDateTime
    };
    FILETIME baselineDetourSnapshot = baselineDetourGetSystemTimePreciseAsFileTime.load();
    ULARGE_INTEGER baselineDetour = { baselineDetourSnapshot.dwLowDateTime,
                                      baselineDetourSnapshot.dwHighDateTime
    };
    FILETIME ftNow = { 0 };
    realGetSystemTimePreciseAsFileTime(&ftNow);
    prevcallKernelGetSystemTimePreciseAsFileTime.store(ftNow);
    ULARGE_INTEGER ulNow = { ftNow.dwLowDateTime,
                             ftNow.dwHighDateTime
    };
    ULONGLONG delta = SpeedFactor() * (ulNow.QuadPart - baselineKernel.QuadPart);
    ULARGE_INTEGER ulRtn = { 0 };
    ulRtn.QuadPart = baselineDetour.QuadPart + delta;
    prevcallDetourGetSystemTimePreciseAsFileTime.store({ ulRtn.LowPart, ulRtn.HighPart });
    (*lpSystemTimeAsFileTime) = { ulRtn.LowPart, ulRtn.HighPart };
}

BOOL WINAPI DetourSetWaitableTimer(
    HANDLE               hTimer,
    const LARGE_INTEGER* lpDueTime,
    LONG                 lPeriod,
    PTIMERAPCROUTINE     pfnCompletionRoutine,
    LPVOID               lpArgToCompletionRoutine,
    BOOL                 fResume
    )
{
    void* caller = _ReturnAddress();
    if (SP_IsAudioModuleAddress(caller))
    {
        return realSetWaitableTimer(hTimer, lpDueTime, lPeriod, pfnCompletionRoutine,
                                    lpArgToCompletionRoutine, fResume);
    }
    if (lpDueTime == NULL)
    {
        return FALSE;
    }
    LARGE_INTEGER dueTime = {0};
    dueTime.QuadPart = lpDueTime->QuadPart / SpeedFactor();
    return realSetWaitableTimer(hTimer,
                                &dueTime,
                                lPeriod,
                                pfnCompletionRoutine,
                                lpArgToCompletionRoutine,
                                fResume);
}

BOOL WINAPI DetourSetWaitableTimerEx(
    HANDLE               hTimer,
    const LARGE_INTEGER* lpDueTime,
    LONG                 lPeriod,
    PTIMERAPCROUTINE     pfnCompletionRoutine,
    LPVOID               lpArgToCompletionRoutine,
    PREASON_CONTEXT      WakeContext,
    ULONG                TolerableDelay
    )
{
    void* caller = _ReturnAddress();
    if (SP_IsAudioModuleAddress(caller))
    {
        return realSetWaitableTimerEx(hTimer, lpDueTime, lPeriod, pfnCompletionRoutine,
                                      lpArgToCompletionRoutine, WakeContext, TolerableDelay);
    }
    if (lpDueTime == NULL)
    {
        return FALSE;
    }
    LARGE_INTEGER dueTime = {0};
    dueTime.QuadPart = lpDueTime->QuadPart / SpeedFactor();
    return realSetWaitableTimerEx(hTimer,
                                       &dueTime,
                                       lPeriod,
                                       pfnCompletionRoutine,
                                       lpArgToCompletionRoutine,
                                       WakeContext,
                                       TolerableDelay);
}

inline VOID shouldUpdateAll()
{
    shouldUpdateTimeGetTime = true;
    shouldUpdateGetMessageTime = true;
    shouldUpdateGetTickCount = true;
    shouldUpdateGetTickCount64 = true;
    shouldUpdateQueryPerformanceCounter = true;
    shouldUpdateGetSystemTimeAsFileTime = true;
    shouldUpdateGetSystemTimePreciseAsFileTime = true;
}

static DWORD SP_CreateHookAddr(DWORD hookId,
                               const wchar_t* hookName,
                               LPVOID pTarget,
                               LPVOID pDetour,
                               LPVOID* ppOriginal)
{
    MH_STATUS status = MH_CreateHook(pTarget, pDetour, ppOriginal);
    if (status != MH_OK)
    {
        SP_DbgLog(L"MH_CreateHook name=%s target=%p FAILED status=%s",
                  hookName, (void*)pTarget, SP_MhStatusName(status));
        return SP_EncodeMhError(SP_INIT_HOOK_CREATE_ERROR, status, hookId);
    }
    return ERROR_SUCCESS;
}

template <typename S, typename T>
inline DWORD SP_CreateHook(DWORD hookId,
                           const wchar_t* hookName,
                           S* pTarget,
                           S* pDetour,
                           T** ppOriginal)
{
    return SP_CreateHookAddr(
        hookId,
        hookName,
        reinterpret_cast<LPVOID>(pTarget),
        reinterpret_cast<LPVOID>(pDetour),
        reinterpret_cast<LPVOID*>(ppOriginal));
}

SPEEDPATCH_API DWORD WINAPI SP_Initialize(LPVOID)
{
    LONG expected = 0;
    if (!initState.compare_exchange_strong(expected, 1))
    {
        if (expected == 2)
            return ERROR_SUCCESS;
        if (expected == 3)
            return SP_INIT_RESTART_REQUIRED;
        return ERROR_BUSY;
    }

    // Publish INITIALIZING before any potentially slow hook work. The bridge
    // can distinguish this from DISABLED and can cancel enablement on shutdown.
    {
        std::unique_lock<std::shared_mutex> lock(mutex);
        SP_ClearAudioModuleCaches();
        SP_LoadFactorFromMapping();
        pre_factor.store(SP_GetSpeed());
        shouldUpdateAll();
    }
    if (pState == nullptr)
    {
        SP_Install();
    }
    if (pState == nullptr)
    {
        MH_STATUS rollback = MH_Uninitialize();
        if (rollback != MH_OK && rollback != MH_ERROR_NOT_INITIALIZED)
        {
            initState.store(3);
            return SP_EncodeMhError(SP_INIT_ROLLBACK_ERROR, rollback);
        }
        initState.store(0);
        SP_DbgLog(L"SP_Initialize: shared mapping initialization failed");
        return installErrorCode != ERROR_SUCCESS
                   ? installErrorCode
                   : (SP_INIT_MAPPING_CREATE_ERROR | ERROR_GEN_FAILURE);
    }

    SP_DbgLog(L"SP_Initialize: begin");
    MH_STATUS status = MH_Initialize();
    SP_DbgLog(L"SP_Initialize: MH_Initialize status=%s", SP_MhStatusName(status));
    if (status != MH_OK)
    {
        initState.store(0);
        return SP_EncodeMhError(SP_INIT_MINHOOK_ERROR, status);
    }

    FILETIME now = { 0 };
    baselineKernelTimeGetTime = timeGetTime();
    prevcallKernelTimeGetTime = baselineKernelTimeGetTime;
    baselineDetourTimeGetTime = baselineKernelTimeGetTime;
    prevcallDetourTimeGetTime = baselineKernelTimeGetTime;

    baselineKernelGetMessageTime = GetMessageTime();
    prevcallKernelGetMessageTime = baselineKernelGetMessageTime;
    baselineDetourGetMessageTime = baselineKernelGetMessageTime;
    prevcallDetourGetMessageTime = baselineKernelGetMessageTime;

    baselineKernelGetTickCount = GetTickCount();
    prevcallKernelGetTickCount = baselineKernelGetTickCount;
    baselineDetourGetTickCount = baselineKernelGetTickCount;
    prevcallDetourGetTickCount = baselineKernelGetTickCount;

    baselineKernelGetTickCount64 = GetTickCount64();
    prevcallKernelGetTickCount64 = baselineKernelGetTickCount64;
    baselineDetourGetTickCount64 = baselineKernelGetTickCount64;
    prevcallDetourGetTickCount64 = baselineKernelGetTickCount64;

    QueryPerformanceCounter(&baselineKernelQueryPerformanceCounter);
    prevcallKernelQueryPerformanceCounter = baselineKernelQueryPerformanceCounter;
    baselineDetourQueryPerformanceCounter = baselineKernelQueryPerformanceCounter;
    prevcallDetourQueryPerformanceCounter = baselineKernelQueryPerformanceCounter;
    QueryPerformanceFrequency(&baselineKernelQueryPerformanceFrequency);

    GetSystemTimeAsFileTime(&now);
    baselineKernelGetSystemTimeAsFileTime.store(now);
    prevcallKernelGetSystemTimeAsFileTime.store(now);
    baselineDetourGetSystemTimeAsFileTime.store(now);
    prevcallDetourGetSystemTimeAsFileTime.store(now);

    GetSystemTimePreciseAsFileTime(&now);
    baselineKernelGetSystemTimePreciseAsFileTime.store(now);
    prevcallKernelGetSystemTimePreciseAsFileTime.store(now);
    baselineDetourGetSystemTimePreciseAsFileTime.store(now);
    prevcallDetourGetSystemTimePreciseAsFileTime.store(now);

    DWORD hookError = SP_CreateHook(1, L"Sleep", &Sleep, &DetourSleep, &realSleep);
    if (hookError == ERROR_SUCCESS)
        hookError = SP_CreateHook(2, L"SleepEx", &SleepEx, &DetourSleepEx, &realSleepEx);
    HMODULE kernel32Module = GetModuleHandleW(L"kernel32.dll");
    SETWAITABLETIMER kernel32SetWaitableTimer = reinterpret_cast<SETWAITABLETIMER>(
        GetProcAddress(kernel32Module, "SetWaitableTimer"));
    SETWAITABLETIMEREX kernel32SetWaitableTimerEx = reinterpret_cast<SETWAITABLETIMEREX>(
        GetProcAddress(kernel32Module, "SetWaitableTimerEx"));
    if (kernel32SetWaitableTimer == nullptr || kernel32SetWaitableTimerEx == nullptr)
    {
        hookError = SP_INIT_HOOK_CREATE_ERROR | ERROR_PROC_NOT_FOUND;
    }
    if (hookError == ERROR_SUCCESS)
        hookError = SP_CreateHookAddr(3, L"SetWaitableTimer",
                                      reinterpret_cast<LPVOID>(kernel32SetWaitableTimer),
                                      reinterpret_cast<LPVOID>(&DetourSetWaitableTimer),
                                      reinterpret_cast<LPVOID*>(&realSetWaitableTimer));
    if (hookError == ERROR_SUCCESS)
        hookError = SP_CreateHookAddr(4, L"SetWaitableTimerEx",
                                      reinterpret_cast<LPVOID>(kernel32SetWaitableTimerEx),
                                      reinterpret_cast<LPVOID>(&DetourSetWaitableTimerEx),
                                      reinterpret_cast<LPVOID*>(&realSetWaitableTimerEx));
    if (hookError == ERROR_SUCCESS)
        hookError = SP_CreateHook(5, L"SetTimer", &SetTimer, &DetourSetTimer, &realSetTimer);
    if (hookError == ERROR_SUCCESS)
        hookError = SP_CreateHook(6, L"timeGetTime", &timeGetTime,
                                  &DetourTimeGetTime, &realTimeGetTime);
    if (hookError == ERROR_SUCCESS)
        hookError = SP_CreateHook(7, L"timeSetEvent", &timeSetEvent,
                                  &DetourTimeSetEvent, &realTimeSetEvent);
    if (hookError == ERROR_SUCCESS)
        hookError = SP_CreateHook(8, L"GetMessageTime", &GetMessageTime,
                                  &DetourGetMessageTime, &realGetMessageTime);
    if (hookError == ERROR_SUCCESS)
        hookError = SP_CreateHook(9, L"GetTickCount", &GetTickCount,
                                  &DetourGetTickCount, &realGetTickCount);
    if (hookError == ERROR_SUCCESS)
        hookError = SP_CreateHook(10, L"GetTickCount64", &GetTickCount64,
                                  &DetourGetTickCount64, &realGetTickCount64);
    if (hookError == ERROR_SUCCESS)
        hookError = SP_CreateHook(11, L"QueryPerformanceCounter", &QueryPerformanceCounter,
                                  &DetourQueryPerformanceCounter, &realQueryPerformanceCounter);
    if (hookError == ERROR_SUCCESS)
        hookError = SP_CreateHook(12, L"GetSystemTimeAsFileTime", &GetSystemTimeAsFileTime,
                                  &DetourGetSystemTimeAsFileTime,
                                  &realGetSystemTimeAsFileTime);
    if (hookError == ERROR_SUCCESS)
        hookError = SP_CreateHook(13, L"GetSystemTimePreciseAsFileTime",
                                  &GetSystemTimePreciseAsFileTime,
                                  &DetourGetSystemTimePreciseAsFileTime,
                                  &realGetSystemTimePreciseAsFileTime);

    if (hookError != ERROR_SUCCESS)
    {
        MH_STATUS rollback = MH_Uninitialize();
        if (rollback != MH_OK)
        {
            initState.store(3);
            return SP_EncodeMhError(SP_INIT_ROLLBACK_ERROR, rollback);
        }
        initState.store(0);
        return hookError;
    }

    status = MH_EnableHook(MH_ALL_HOOKS);
    if (status != MH_OK)
    {
        MH_STATUS disableStatus = MH_DisableHook(MH_ALL_HOOKS);
        // Some hooks may have become active before MinHook reported the
        // failure. Keep the DLL and status mapping resident, and make the
        // failure non-retryable until the target process is restarted.
        initState.store(3);
        SP_DbgLog(L"SP_Initialize: MH_EnableHook(MH_ALL_HOOKS) FAILED status=%s rollback=%s",
                  SP_MhStatusName(status), SP_MhStatusName(disableStatus));
        if (disableStatus != MH_OK && disableStatus != MH_ERROR_DISABLED)
        {
            return SP_EncodeMhError(SP_INIT_ROLLBACK_ERROR, disableStatus);
        }
        // Keep MinHook's disabled trampolines allocated. A thread may already
        // have entered a detour before rollback; unloading in that state is unsafe.
        return SP_EncodeMhError(SP_INIT_HOOK_ENABLE_ERROR, status);
    }

    initState.store(2);
    SP_DbgLog(L"SP_Initialize: all hooks installed");
    return ERROR_SUCCESS;
}

BOOL APIENTRY DllMain(HMODULE hModule, DWORD reason, LPVOID)
{
    if (reason == DLL_PROCESS_ATTACH)
    {
        DisableThreadLibraryCalls(hModule);
        SP_LoadFactorFromMapping();
    }
    return TRUE;
}
