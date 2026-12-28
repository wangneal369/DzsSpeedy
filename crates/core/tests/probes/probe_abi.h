#pragma once
#include <windows.h>

#pragma pack(push, 8)
typedef struct ProbeArgs {
    unsigned long ms;
    unsigned long count;
    unsigned long flag;
    unsigned long reserved;
} ProbeArgs;

typedef struct ProbeClockDeltas {
    unsigned long long tick_count;
    unsigned long long tick_count64;
    unsigned long long qpc_ms;
    unsigned long long time_get_time;
    unsigned long long system_time_ms;
    unsigned long long system_time_precise_ms;
} ProbeClockDeltas;

typedef struct ProbeResult {
    unsigned long completed;
    unsigned long wait_status;
    unsigned long last_error;
    unsigned long api_ok;
    ProbeClockDeltas clocks;
} ProbeResult;

typedef struct ProbeDeadlockArgs {
    volatile long started_sleepers;
    volatile long ready;
    volatile long workers_finished;
    volatile long rounds_completed;
    volatile long clock_errors;
    volatile long sleep5000_returned;
} ProbeDeadlockArgs;
#pragma pack(pop)
