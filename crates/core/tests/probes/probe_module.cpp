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

static DWORD WINAPI ProbeSleep5000Worker(LPVOID param)
{
    ProbeDeadlockArgs* args = static_cast<ProbeDeadlockArgs*>(param);
    InterlockedIncrement(&args->started_sleepers);
    Sleep(5000);
    InterlockedIncrement(&args->sleep5000_returned);
    return 0;
}

static DWORD WINAPI ProbeSleepExInfiniteWorker(LPVOID param)
{
    ProbeDeadlockArgs* args = static_cast<ProbeDeadlockArgs*>(param);
    InterlockedIncrement(&args->started_sleepers);
    SleepEx(INFINITE, TRUE);
    return 0;
}

static DWORD WINAPI ProbeConcurrentClockWorker(LPVOID param)
{
    ProbeDeadlockArgs* args = static_cast<ProbeDeadlockArgs*>(param);
    for (int round = 0; round < 6; ++round)
    {
        DWORD tick = GetTickCount();
        ULONGLONG tick64 = GetTickCount64();
        LARGE_INTEGER qpc = {0};
        BOOL qpcOk = QueryPerformanceCounter(&qpc);
        DWORD mm = timeGetTime();
        FILETIME ft = {0};
        GetSystemTimeAsFileTime(&ft);
        if (tick == 0 || tick64 == 0 || !qpcOk || qpc.QuadPart <= 0 ||
            mm == 0 || (ft.dwLowDateTime == 0 && ft.dwHighDateTime == 0))
        {
            InterlockedIncrement(&args->clock_errors);
        }
        Sleep(10);
        InterlockedIncrement(&args->rounds_completed);
    }
    InterlockedIncrement(&args->workers_finished);
    return 0;
}

extern "C" __declspec(dllexport) DWORD WINAPI ProbeDeadlockConcurrency(LPVOID param)
{
    ProbeDeadlockArgs* args = static_cast<ProbeDeadlockArgs*>(param);
    HANDLE sleeperA = CreateThread(nullptr, 0, ProbeSleep5000Worker, args, 0, nullptr);
    HANDLE sleeperB = CreateThread(nullptr, 0, ProbeSleepExInfiniteWorker, args, 0, nullptr);
    if (sleeperA == nullptr || sleeperB == nullptr)
    {
        if (sleeperA) CloseHandle(sleeperA);
        if (sleeperB) CloseHandle(sleeperB);
        return 2;
    }

    for (int spin = 0; spin < 1000000 && args->started_sleepers < 2; ++spin)
    {
        SwitchToThread();
    }
    if (args->started_sleepers < 2)
    {
        CloseHandle(sleeperA);
        CloseHandle(sleeperB);
        return 3;
    }

    // Unhooked kernel wait: guarantees both sleepers are inside realSleep/realSleepEx
    // (and holding the old global mutex on unfixed builds) without calling hooked APIs.
    HANDLE neverSignaled = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    if (neverSignaled != nullptr)
    {
        WaitForSingleObject(neverSignaled, 40);
        CloseHandle(neverSignaled);
    }

    HANDLE workers[8] = {};
    int created = 0;
    for (; created < 8; ++created)
    {
        workers[created] = CreateThread(nullptr, 0, ProbeConcurrentClockWorker, args, 0, nullptr);
        if (workers[created] == nullptr)
        {
            break;
        }
    }
    args->ready = 1;
    if (created != 8)
    {
        CloseHandle(sleeperA);
        CloseHandle(sleeperB);
        return 4;
    }

    DWORD wait = WaitForMultipleObjects(created, workers, TRUE, 10000);
    for (int i = 0; i < created; ++i)
    {
        CloseHandle(workers[i]);
    }
    CloseHandle(sleeperA);
    CloseHandle(sleeperB);
    return wait == WAIT_OBJECT_0 ? 0 : 5;
}
