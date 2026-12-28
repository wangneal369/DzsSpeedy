#include "probe_abi.h"
#include <mmsystem.h>

static unsigned long long FileTimeToU64(const FILETIME& ft)
{
    ULARGE_INTEGER u;
    u.LowPart = ft.dwLowDateTime;
    u.HighPart = ft.dwHighDateTime;
    return u.QuadPart;
}

extern "C" __declspec(dllexport) DWORD WINAPI ProbeSleep(LPVOID param)
{
    ProbeArgs* args = static_cast<ProbeArgs*>(param);
    Sleep(args->ms);
    return 0;
}

extern "C" __declspec(dllexport) DWORD WINAPI ProbeSleepRepeat(LPVOID param)
{
    ProbeArgs* args = static_cast<ProbeArgs*>(param);
    ProbeResult result = {};
    for (unsigned long i = 0; i < args->count; ++i)
    {
        Sleep(args->ms);
        ++result.completed;
    }
    args->flag = result.completed;
    return result.completed;
}

extern "C" __declspec(dllexport) DWORD WINAPI ProbeSleepExRepeat(LPVOID param)
{
    ProbeArgs* args = static_cast<ProbeArgs*>(param);
    unsigned long completed = 0;
    for (unsigned long i = 0; i < args->count; ++i)
    {
        DWORD rc = SleepEx(args->ms, args->flag ? TRUE : FALSE);
        if (rc != 0)
        {
            break;
        }
        ++completed;
    }
    args->ms = completed;
    return completed;
}

static unsigned long RunTimeSetEventOnce(unsigned long delayMs)
{
    HANDLE hEvent = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    if (hEvent == nullptr)
    {
        return 0;
    }
    MMRESULT id = timeSetEvent(
        delayMs,
        1,
        reinterpret_cast<LPTIMECALLBACK>(hEvent),
        0,
        TIME_ONESHOT | TIME_CALLBACK_EVENT_SET);
    unsigned long ok = 0;
    if (id != 0)
    {
        if (WaitForSingleObject(hEvent, 10000) == WAIT_OBJECT_0)
        {
            ok = 1;
        }
        timeKillEvent(id);
    }
    CloseHandle(hEvent);
    return ok;
}

extern "C" __declspec(dllexport) DWORD WINAPI ProbeTimeSetEventRepeat(LPVOID param)
{
    ProbeArgs* args = static_cast<ProbeArgs*>(param);
    unsigned long completed = 0;
    for (unsigned long i = 0; i < args->count; ++i)
    {
        if (!RunTimeSetEventOnce(args->ms))
        {
            break;
        }
        ++completed;
    }
    args->flag = completed;
    return completed;
}

extern "C" __declspec(dllexport) DWORD WINAPI ProbeSetWaitableTimer(LPVOID param)
{
    ProbeArgs* args = static_cast<ProbeArgs*>(param);
    args->ms = 0;
    args->flag = 0;
    HANDLE hTimer = CreateWaitableTimerW(nullptr, TRUE, nullptr);
    if (hTimer == nullptr)
    {
        args->count = GetLastError();
        return 0;
    }
    LARGE_INTEGER dueTime;
    unsigned long delayMs = args->count;
    dueTime.QuadPart = -static_cast<LONGLONG>(delayMs) * 10000LL;
    BOOL ok = FALSE;
    if (args->reserved == 1)
    {
        ok = SetWaitableTimerEx(hTimer, &dueTime, 0, nullptr, nullptr, nullptr, 0);
    }
    else
    {
        ok = SetWaitableTimer(hTimer, &dueTime, 0, nullptr, nullptr, FALSE);
    }
    args->flag = ok ? 1 : 0;
    if (ok)
    {
        args->ms = WaitForSingleObject(hTimer, 10000);
    }
    CloseHandle(hTimer);
    return ok ? 1 : 0;
}

static void ReadClocks(ProbeClockDeltas& out)
{
    out.tick_count = GetTickCount();
    out.tick_count64 = GetTickCount64();
    LARGE_INTEGER qpc = {0};
    LARGE_INTEGER freq = {1};
    qpc.QuadPart = 0;
    QueryPerformanceCounter(&qpc);
    QueryPerformanceFrequency(&freq);
    out.qpc_ms = static_cast<unsigned long long>(
        static_cast<long double>(qpc.QuadPart) * 1000.0L / static_cast<long double>(freq.QuadPart));
    out.time_get_time = timeGetTime();
    FILETIME ft1 = {0}, ft2 = {0};
    GetSystemTimeAsFileTime(&ft1);
    GetSystemTimePreciseAsFileTime(&ft2);
    out.system_time_ms = FileTimeToU64(ft1) / 10000ULL;
    out.system_time_precise_ms = FileTimeToU64(ft2) / 10000ULL;
}

extern "C" __declspec(dllexport) DWORD WINAPI ProbeReadClocks(LPVOID param)
{
    ProbeClockDeltas* out = static_cast<ProbeClockDeltas*>(param);
    ReadClocks(*out);
    return 1;
}
