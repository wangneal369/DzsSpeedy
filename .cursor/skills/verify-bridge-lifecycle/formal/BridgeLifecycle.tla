--------------------------- MODULE BridgeLifecycle ---------------------------
(*
 * Formal TLA+ specification of the DzsSpeedy cross-process bridge injection,
 * shutdown drain, and singleton takeover protocol.
 *
 * Sync commit: 1810d26e43c28e47fd775064d6923ba49e5e2f9b
 *
 * Covered code:
 *   - src-bridge/src/main.rs:
 *       try_acquire_operation_slot (608-624), request_shutdown (643-645),
 *       command_is_shutdown_gated (676-678), finish_injection_success (680-695),
 *       disable_tracked_targets (697-710), classify_handshake (889-921),
 *       wait_for_hook_callback (1090-1276), inject_via_windows_hook (1278-1552),
 *       monitor_pending_injection (1581-1855), do_inject (1858-1985),
 *       handle_command (2420-2518), shutdown_bridge (2542-2558),
 *       existing_bridge_pipe_alive (2673-2719), acquire_bridge_singleton (2722-2746),
 *       main (2776-2824)
 *   - src-bridge/speedpatch/speedpatch.cpp:
 *       SP_HookProc (245-343), SP_Install (345-445),
 *       SP_Initialize, SP_CompareAndSetState (73-76), SP_MarkHookCompleted (65-71)
 *)

VARIABLES
    bridgeA,                \* "running" | "shutting_down" | "exited"
    shutdownPass,           \* "none" | "first_disable" | "draining" | "second_disable" | "done"
    leaseHeld,              \* BOOLEAN: REMOTE_OPERATION_STATE active count > 0
    tracked,                \* BOOLEAN: TRACKED_TARGETS contains pid
    hooksHeld,              \* BOOLEAN: InstalledWindowsHooks holds WH_GETMESSAGE
    injPc,                  \* "idle" | "waiting" | "pending_monitor" | "complete" | "failed" | "abandoned"
    spPc,                   \* "none" | "entered" | "installed" | "initialized" | "done"
    spMapExists,            \* BOOLEAN: DzsSpeedy.<pid> shared memory exists
    spState,                \* "NONE" | "INITIALIZING" | "ENABLED" | "DISABLED" | "FAILED"
    spInitResult,           \* "none" | "pending" | "ok" | "err"
    spCallbackCompleted,    \* BOOLEAN: SP_HOOK_COMPLETED bit published in pHookThreadId
    bridgeB,                \* "not_started" | "waiting_takeover" | "deferred_exit0" | "owner"
    deferredToShuttingDown, \* BOOLEAN: TRUE if Bridge B deferred while Bridge A was shutting_down
    admittedAfterShutdown   \* BOOLEAN: TRUE if Bridge A admitted INJECT while shutting_down

vars == <<
    bridgeA, shutdownPass, leaseHeld, tracked, hooksHeld, injPc,
    spPc, spMapExists, spState, spInitResult, spCallbackCompleted,
    bridgeB, deferredToShuttingDown, admittedAfterShutdown
>>

Init ==
    /\ bridgeA = "running"
    /\ shutdownPass = "none"
    /\ leaseHeld = FALSE
    /\ tracked = FALSE
    /\ hooksHeld = FALSE
    /\ injPc = "idle"
    /\ spPc = "none"
    /\ spMapExists = FALSE
    /\ spState = "NONE"
    /\ spInitResult = "none"
    /\ spCallbackCompleted = FALSE
    /\ bridgeB = "not_started"
    /\ deferredToShuttingDown = FALSE
    /\ admittedAfterShutdown = FALSE

\* write_speedpatch_enabled(pid, false) in src-bridge/src/main.rs:468-524.
WriteDisabledIfMapped ==
    IF spMapExists /\ spState \in {"INITIALIZING", "DISABLED", "ENABLED"}
    THEN "DISABLED"
    ELSE spState

\* command_is_shutdown_gated("GETSPEED") in src-bridge/src/main.rs:676-678, 2432.
HealthProbeOk == (bridgeA = "running")

\* ── Bridge A: Injection & Pending Monitor ────────────────────────────────

\* do_inject (src-bridge/src/main.rs:1858-1937) + try_acquire_operation_slot (608-624).
StartInject ==
    /\ bridgeA = "running"
    /\ injPc = "idle"
    /\ ~leaseHeld
    /\ leaseHeld' = TRUE
    /\ tracked' = TRUE
    /\ hooksHeld' = TRUE
    /\ injPc' = "waiting"
    /\ admittedAfterShutdown' = (bridgeA # "running")
    /\ UNCHANGED <<bridgeA, shutdownPass, spPc, spMapExists, spState, spInitResult,
                   spCallbackCompleted, bridgeB, deferredToShuttingDown>>

\* wait_for_hook_callback (1115-1178) + inject_via_windows_hook (1423-1470)
\* + finish_injection_success (680-695).
WaitObserveComplete ==
    /\ bridgeA # "exited"
    /\ injPc = "waiting"
    /\ spMapExists
    /\ spCallbackCompleted
    /\ spInitResult = "ok"
    /\ spState \in {"ENABLED", "DISABLED"}
    /\ hooksHeld' = FALSE
    /\ leaseHeld' = FALSE
    /\ tracked' = TRUE
    /\ injPc' = "complete"
    /\ spState' = IF bridgeA = "shutting_down" THEN WriteDisabledIfMapped ELSE spState
    /\ UNCHANGED <<bridgeA, shutdownPass, spPc, spMapExists, spInitResult,
                   spCallbackCompleted, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* wait_for_hook_callback (1129-1138) + do_inject (1977-1983).
WaitObserveFailed ==
    /\ bridgeA # "exited"
    /\ injPc = "waiting"
    /\ spMapExists
    /\ spCallbackCompleted
    /\ spInitResult = "err"
    /\ spState = "FAILED"
    /\ hooksHeld' = FALSE
    /\ leaseHeld' = FALSE
    /\ injPc' = "failed"
    /\ UNCHANGED <<bridgeA, shutdownPass, tracked, spPc, spMapExists, spState, spInitResult,
                   spCallbackCompleted, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* wait_for_hook_callback -> Pending -> monitor_pending_injection (1190-1265, 1396-1421, 1954-1975).
WaitHandOffToMonitor ==
    /\ bridgeA # "exited"
    /\ injPc = "waiting"
    /\ ~spCallbackCompleted
    /\ injPc' = "pending_monitor"
    /\ UNCHANGED <<bridgeA, shutdownPass, leaseHeld, tracked, hooksHeld,
                   spPc, spMapExists, spState, spInitResult, spCallbackCompleted,
                   bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* monitor_pending_injection (1642-1805): normal completion after callback_completed.
MonitorObserveComplete ==
    /\ bridgeA # "exited"
    /\ injPc = "pending_monitor"
    /\ spMapExists
    /\ spCallbackCompleted
    /\ spInitResult = "ok"
    /\ spState \in {"ENABLED", "DISABLED"}
    /\ hooksHeld' = FALSE
    /\ leaseHeld' = FALSE
    /\ tracked' = TRUE
    /\ injPc' = "complete"
    /\ spState' = IF bridgeA = "shutting_down" THEN WriteDisabledIfMapped ELSE spState
    /\ UNCHANGED <<bridgeA, shutdownPass, spPc, spMapExists, spInitResult,
                   spCallbackCompleted, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* monitor_pending_injection (1674-1805): Failed handshake observed after callback_completed.
MonitorObserveFailed ==
    /\ bridgeA # "exited"
    /\ injPc = "pending_monitor"
    /\ spMapExists
    /\ spCallbackCompleted
    /\ spInitResult = "err"
    /\ spState = "FAILED"
    /\ hooksHeld' = FALSE
    /\ leaseHeld' = FALSE
    /\ tracked' = TRUE
    /\ injPc' = "failed"
    /\ UNCHANGED <<bridgeA, shutdownPass, spPc, spMapExists, spState, spInitResult,
                   spCallbackCompleted, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* monitor_pending_injection (1808-1827): write_speedpatch_enabled(pid, false) during shutdown.
MonitorShutdownDisable ==
    /\ bridgeA = "shutting_down"
    /\ injPc = "pending_monitor"
    /\ spMapExists
    /\ spState \in {"INITIALIZING", "ENABLED"}
    /\ spState' = "DISABLED"
    /\ UNCHANGED <<bridgeA, shutdownPass, leaseHeld, tracked, hooksHeld, injPc,
                   spPc, spMapExists, spInitResult, spCallbackCompleted,
                   bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* monitor_pending_injection (1808-1850):
\* SHUTDOWN_PENDING_GRACE (2s) expires -> attempts write_speedpatch_enabled(pid, false)
\* first (line 1812), then cleans hooks, untracks target, drops lease, returns.
MonitorShutdownGraceExpire ==
    /\ bridgeA = "shutting_down"
    /\ injPc = "pending_monitor"
    /\ spState' = WriteDisabledIfMapped
    /\ hooksHeld' = FALSE
    /\ tracked' = FALSE
    /\ leaseHeld' = FALSE
    /\ injPc' = "abandoned"
    /\ UNCHANGED <<bridgeA, shutdownPass, spPc, spMapExists, spInitResult,
                   spCallbackCompleted, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* monitor_pending_injection (1745-1804):
\* PENDING_INJECTION_DEADLINE (30s) expires while running -> releases hooks, records failure, drops lease.
MonitorPendingDeadlineExpire ==
    /\ bridgeA = "running"
    /\ injPc = "pending_monitor"
    /\ ~spCallbackCompleted
    /\ hooksHeld' = FALSE
    /\ leaseHeld' = FALSE
    /\ injPc' = "failed"
    /\ UNCHANGED <<bridgeA, shutdownPass, tracked, spPc, spMapExists, spState, spInitResult,
                   spCallbackCompleted, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* ── Target Process: SP_HookProc (separate OS process, speedpatch.cpp) ────

\* Windows delivers WH_GETMESSAGE while hooksHeld = TRUE.
\* Once entered, UnhookWindowsHookEx in Bridge A cannot abort the callback in the target.
TargetHookEnter ==
    /\ hooksHeld
    /\ spPc = "none"
    /\ spPc' = "entered"
    /\ UNCHANGED <<bridgeA, shutdownPass, leaseHeld, tracked, hooksHeld, injPc,
                   spMapExists, spState, spInitResult, spCallbackCompleted,
                   bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* SP_Install (speedpatch.cpp:258, 345-445): creates DzsSpeedy.<pid>.
TargetSpInstall ==
    /\ spPc = "entered"
    /\ spPc' = "installed"
    /\ spMapExists' = TRUE
    /\ spState' = "INITIALIZING"
    /\ spInitResult' = "pending"
    /\ UNCHANGED <<bridgeA, shutdownPass, leaseHeld, tracked, hooksHeld, injPc,
                   spCallbackCompleted, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* SP_Initialize succeeds (speedpatch.cpp:300-314): CAS(INITIALIZING -> ENABLED).
TargetSpInitializeOk ==
    /\ spPc = "installed"
    /\ spPc' = "initialized"
    /\ spInitResult' = "ok"
    /\ spState' = IF spState = "INITIALIZING" THEN "ENABLED" ELSE spState
    /\ UNCHANGED <<bridgeA, shutdownPass, leaseHeld, tracked, hooksHeld, injPc,
                   spMapExists, spCallbackCompleted, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* SP_Initialize fails (speedpatch.cpp:305-318): writes FAILED.
TargetSpInitializeFail ==
    /\ spPc = "installed"
    /\ spPc' = "initialized"
    /\ spInitResult' = "err"
    /\ spState' = "FAILED"
    /\ UNCHANGED <<bridgeA, shutdownPass, leaseHeld, tracked, hooksHeld, injPc,
                   spMapExists, spCallbackCompleted, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* CallNextHookEx + SetEvent + SP_MarkHookCompleted (speedpatch.cpp:329-341).
TargetMarkHookCompleted ==
    /\ spPc = "initialized"
    /\ spPc' = "done"
    /\ spCallbackCompleted' = TRUE
    /\ UNCHANGED <<bridgeA, shutdownPass, leaseHeld, tracked, hooksHeld, injPc,
                   spMapExists, spState, spInitResult, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* ── Bridge A: Shutdown Drain (src-bridge/src/main.rs:2542-2558) ──────────

\* Step 1: request_shutdown() atomically sets OPERATION_SHUTDOWN_BIT.
StartShutdown ==
    /\ bridgeA = "running"
    /\ shutdownPass = "none"
    /\ bridgeA' = "shutting_down"
    /\ shutdownPass' = "first_disable"
    /\ UNCHANGED <<leaseHeld, tracked, hooksHeld, injPc, spPc, spMapExists, spState,
                   spInitResult, spCallbackCompleted, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* Step 2: first disable_tracked_targets().
ShutdownFirstDisable ==
    /\ bridgeA = "shutting_down"
    /\ shutdownPass = "first_disable"
    /\ spState' = IF tracked THEN WriteDisabledIfMapped ELSE spState
    /\ shutdownPass' = "draining"
    /\ UNCHANGED <<bridgeA, leaseHeld, tracked, hooksHeld, injPc, spPc, spMapExists,
                   spInitResult, spCallbackCompleted, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* Step 3a: wait_for_operations_drain returns true (active_ops == 0).
ShutdownDrainComplete ==
    /\ bridgeA = "shutting_down"
    /\ shutdownPass = "draining"
    /\ ~leaseHeld
    /\ shutdownPass' = "second_disable"
    /\ UNCHANGED <<bridgeA, leaseHeld, tracked, hooksHeld, injPc, spPc, spMapExists,
                   spState, spInitResult, spCallbackCompleted, bridgeB,
                   deferredToShuttingDown, admittedAfterShutdown>>

\* Step 3b: SHUTDOWN_DRAIN_DEADLINE (8s) expires with a lease still held (main.rs:2546-2551).
ShutdownDrainDeadline ==
    /\ bridgeA = "shutting_down"
    /\ shutdownPass = "draining"
    /\ leaseHeld
    /\ shutdownPass' = "second_disable"
    /\ UNCHANGED <<bridgeA, leaseHeld, tracked, hooksHeld, injPc, spPc, spMapExists,
                   spState, spInitResult, spCallbackCompleted, bridgeB,
                   deferredToShuttingDown, admittedAfterShutdown>>

\* Step 4: second disable_tracked_targets().
ShutdownSecondDisable ==
    /\ bridgeA = "shutting_down"
    /\ shutdownPass = "second_disable"
    /\ spState' = IF tracked THEN WriteDisabledIfMapped ELSE spState
    /\ shutdownPass' = "done"
    /\ UNCHANGED <<bridgeA, leaseHeld, tracked, hooksHeld, injPc, spPc, spMapExists,
                   spInitResult, spCallbackCompleted, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* Step 5: std::process::exit(0) — OS reclaims Bridge A's mutex, pipe, hooks, and threads.
ShutdownExit ==
    /\ bridgeA = "shutting_down"
    /\ shutdownPass = "done"
    /\ bridgeA' = "exited"
    /\ leaseHeld' = FALSE
    /\ hooksHeld' = FALSE
    /\ injPc' = IF injPc \in {"waiting", "pending_monitor"} THEN "abandoned" ELSE injPc
    /\ UNCHANGED <<shutdownPass, tracked, spPc, spMapExists, spState, spInitResult,
                   spCallbackCompleted, bridgeB, deferredToShuttingDown, admittedAfterShutdown>>

\* ── Fresh Bridge B: Singleton Takeover (src-bridge/src/main.rs:2797-2817) ─

BridgeBStart ==
    /\ bridgeB = "not_started"
    /\ bridgeA # "exited"
    /\ bridgeB' = "waiting_takeover"
    /\ UNCHANGED <<bridgeA, shutdownPass, leaseHeld, tracked, hooksHeld, injPc,
                   spPc, spMapExists, spState, spInitResult, spCallbackCompleted,
                   deferredToShuttingDown, admittedAfterShutdown>>

\* existing_bridge_pipe_alive() sends GETSPEED to Bridge A.
BridgeBProbeHealth ==
    /\ bridgeB = "waiting_takeover"
    /\ bridgeA # "exited"
    /\ IF HealthProbeOk
       THEN /\ bridgeB' = "deferred_exit0"
            /\ deferredToShuttingDown' = (bridgeA = "shutting_down")
       ELSE /\ bridgeB' = "waiting_takeover"
            /\ UNCHANGED deferredToShuttingDown
    /\ UNCHANGED <<bridgeA, shutdownPass, leaseHeld, tracked, hooksHeld, injPc,
                   spPc, spMapExists, spState, spInitResult, spCallbackCompleted,
                   admittedAfterShutdown>>

\* Once Bridge A exits, kernel releases BRIDGE_MUTEX and Bridge B acquires it.
BridgeBAcquireSingleton ==
    /\ bridgeB \in {"not_started", "waiting_takeover"}
    /\ bridgeA = "exited"
    /\ bridgeB' = "owner"
    /\ UNCHANGED <<bridgeA, shutdownPass, leaseHeld, tracked, hooksHeld, injPc,
                   spPc, spMapExists, spState, spInitResult, spCallbackCompleted,
                   deferredToShuttingDown, admittedAfterShutdown>>

\* Terminal stuttering action for deadlock checking.
Done ==
    /\ bridgeA = "exited"
    /\ bridgeB \in {"deferred_exit0", "owner"}
    /\ spPc \in {"none", "done"}
    /\ UNCHANGED vars

Next ==
    \/ StartInject
    \/ WaitObserveComplete
    \/ WaitObserveFailed
    \/ WaitHandOffToMonitor
    \/ MonitorObserveComplete
    \/ MonitorObserveFailed
    \/ MonitorShutdownDisable
    \/ MonitorShutdownGraceExpire
    \/ MonitorPendingDeadlineExpire
    \/ TargetHookEnter
    \/ TargetSpInstall
    \/ TargetSpInitializeOk
    \/ TargetSpInitializeFail
    \/ TargetMarkHookCompleted
    \/ StartShutdown
    \/ ShutdownFirstDisable
    \/ ShutdownDrainComplete
    \/ ShutdownDrainDeadline
    \/ ShutdownSecondDisable
    \/ ShutdownExit
    \/ BridgeBStart
    \/ BridgeBProbeHealth
    \/ BridgeBAcquireSingleton
    \/ Done

Spec == Init /\ [][Next]_vars

\* ── Safety Invariants ────────────────────────────────────────────────────

NoZombieDeferral == ~deferredToShuttingDown

NoAdmitAfterShutdown == ~admittedAfterShutdown

NoPrematureComplete ==
    (injPc = "complete") => spCallbackCompleted

NoLeakedHooksAfterTerminal ==
    (injPc \in {"complete", "failed", "abandoned"}) => ~hooksHeld

\* Explicit promise from src-bridge/src/main.rs:651-654:
\* "In-flight completions observe the shutdown bit and disable speedpatch,
\*  so exiting early is safe: it can never leave a target accelerated."
NoAcceleratedTargetAfterShutdown ==
    (bridgeA = "exited") => (spState # "ENABLED")

=============================================================================
