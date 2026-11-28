---
name: verify-bridge-lifecycle
description: "Formally verify the DzsSpeedy cross-process bridge injection, shutdown drain, and singleton takeover protocol (src-bridge/src/main.rs and src-bridge/speedpatch/speedpatch.cpp) using TLA+ / TLC. Use whenever changing hook injection, handshake classification, pending-injection monitoring, shutdown draining, health gating, or bridge singleton takeover."
---

# Verify Bridge Lifecycle (Formal Verification)

This skill runs an exhaustive TLA+ / TLC model check (686 distinct reachable states, ~1 second) plus Rust conformance tests over DzsSpeedy's highest-risk concurrency boundary: the cross-process handshake between `bridge{64,32}.exe`, `speedpatch{64,32}.dll` inside the target process, and a fresh replacement bridge taking over the singleton pipe.

## Covered Code & Sync Commit

- **Last confirmed sync commit:** `1810d26e43c28e47fd775064d6923ba49e5e2f9b`
- **Covered files and functions:**
  - `src-bridge/src/main.rs`:
    - `REMOTE_OPERATION_STATE`, `try_acquire_operation_slot`, `RemoteOperationLease`, `shutdown_requested`, `request_shutdown`, `wait_for_operations_drain`, `command_is_shutdown_gated`
    - `finish_injection_success`, `disable_tracked_targets`, `classify_handshake`
    - `wait_for_hook_callback`, `inject_via_windows_hook`, `monitor_pending_injection`, `do_inject`
    - `handle_command`, `shutdown_bridge`, `existing_bridge_pipe_alive`, `acquire_bridge_singleton`, `main`
  - `src-bridge/speedpatch/speedpatch.cpp`:
    - `SP_HookProc`, `SP_Install`, `SP_Initialize`, `SP_CompareAndSetState`, `SP_MarkHookCompleted`

**Did your change touch covered code?** Run:

```powershell
git diff 1810d26e43c28e47fd775064d6923ba49e5e2f9b -- src-bridge/src/main.rs src-bridge/speedpatch/speedpatch.cpp
```

If that diff touches any function listed above, re-run this verification and audit whether the TLA+ model still matches the atomic steps in the code. **Move the sync commit above forward only after you confirm that `formal/BridgeLifecycle.tla` accurately describes the code at the new commit.**

## Properties Verified (Plain Words)

| Invariant | Promise (plain sentence) | Harm if broken | Status at `1810d26e` |
| --- | --- | --- | --- |
| `NoZombieDeferral` | A freshly launched bridge never defers (`exit 0`) to an old bridge that is already shutting down. | GUI restarts bind to a dying zombie bridge that refuses every `INJECT` until manually killed. | **PASS** (686 states) |
| `NoAdmitAfterShutdown` | Once `request_shutdown()` sets `OPERATION_SHUTDOWN_BIT`, no new `INJECT` acquires a lease. | New injections start mid-teardown and race exit. | **PASS** (686 states) |
| `NoPrematureComplete` | Bridge never declares injection `Complete` (or unhooks on the happy path) before `SP_HookProc` publishes `SP_HOOK_COMPLETED`. | `UnhookWindowsHookEx` races an active callback inside the target process. | **PASS** (686 states) |
| `NoLeakedHooksAfterTerminal` | When an injection ends (`complete`, `failed`, or `abandoned`), no `WH_GETMESSAGE` hook handles remain held. | Target keeps stale hooks and pins the local DLL handle. | **PASS** (686 states) |
| `NoAcceleratedTargetAfterShutdown` | Once Bridge A exits (`std::process::exit(0)`), the target process is never left in `SP_STATE_ENABLED` (explicit promise at `src-bridge/src/main.rs:651-654`). | Game remains accelerated after DzsSpeedy exits, with no bridge owning it. | **FAIL (real finding)** |
| Deadlock freedom | Every interleaving reaches a clean terminal state (no stuck `INITIALIZING` or wedged singleton). | Eternal UI spinner or permanently stuck bridge takeover. | **PASS** (686 states) |

### Known Finding at `1810d26e` (`NoAcceleratedTargetAfterShutdown`)

The current code violates `NoAcceleratedTargetAfterShutdown` (shortest path: 9 steps):

1. Bridge A (`do_inject`) acquires `RemoteOperationLease`, tracks `pid`, and installs `WH_GETMESSAGE`.
2. Windows delivers the callback into the target process (`SP_HookProc` entered), before `SP_Install()` creates `DzsSpeedy.<pid>`.
3. Bridge A starts `shutdown_bridge()` -> sets `OPERATION_SHUTDOWN_BIT` -> runs first `disable_tracked_targets()` (mapping does not exist yet, so `write_speedpatch_enabled(pid, false)` fails).
4. Either `SHUTDOWN_DRAIN_DEADLINE` (8s) expires OR `monitor_pending_injection`'s `SHUTDOWN_PENDING_GRACE` (2s) expires (calling `untrack_target(pid)` and dropping the lease).
5. Second `disable_tracked_targets()` runs while `DzsSpeedy.<pid>` still does not exist (or after `pid` was untracked).
6. In the separate target OS process (unaffected by `UnhookWindowsHookEx` or Bridge A's exit), `SP_HookProc` runs `SP_Install()` (`INITIALIZING`) and `SP_Initialize()` (`CAS(INITIALIZING -> ENABLED)` -> **`ENABLED`**).
7. Bridge A calls `std::process::exit(0)`, killing its own completion threads before `finish_injection_success` can ever disable the target. Result: Bridge A has exited while the target is **`ENABLED`**.

Do **not** weaken `NoAcceleratedTargetAfterShutdown` to make TLC pass. It stays failing until the cross-process handshake checks a shutdown signal/tombstone visible to `SP_HookProc` (for example, checking the bridge shutdown event or a bridge-created mapping before transitioning to `SP_STATE_ENABLED`).

## Run the Check

Run the combined code-conformance + TLA+ model check:

```powershell
pwsh -NoProfile -File .cursor/skills/verify-bridge-lifecycle/scripts/check-model.ps1
```

To also verify that every passing invariant fails on its broken mutation (regression check of the verifier itself):

```powershell
pwsh -NoProfile -File .cursor/skills/verify-bridge-lifecycle/scripts/check-model.ps1 -VerifyMutations
```

### Reading Results with `/statechart`

Read every TLA+ check result with the pstack `/statechart` skill (passing `formal/BridgeLifecycle.tla`, `formal/BridgeLifecycle.cfg`, and `formal/BridgeLifecycle.view.mjs`). `/statechart` turns each invariant violation into its shortest path in plain words, and when all invariants hold, draws a Mermaid statechart of how the protocol moves between states.

## Telling a Real Bug from a Modeling Error

When TLC reports a counterexample:

1. **Replay every step against the real code** line by line in `src-bridge/src/main.rs` and `src-bridge/speedpatch/speedpatch.cpp`.
2. Check whether any precondition in the real code prevents one of the steps (e.g. an atomic CAS, a mutex, or a check performed earlier in the same loop iteration).
   - If the real code **actually prevents** that transition, you found a **modeling error**: tighten the TLA+ action guard so it matches the real atomic step, cite the exact file/line in the TLA+ comment, and re-run TLC.
   - If every step is **possible in the real code** (or reproducible in a unit/live test), it is a **real bug**: report the counterexample in the code's terms and never weaken the invariant.

## Updating the Verification After an Intended Change

1. Update the matching action(s) in [`formal/BridgeLifecycle.tla`](./formal/BridgeLifecycle.tla) and keep every action comment pointing to the exact file, function, and line numbers.
2. Update [`formal/BridgeLifecycle.view.mjs`](./formal/BridgeLifecycle.view.mjs) if you added or renamed actions or states.
3. Run `check-model.ps1` and `check-model.ps1 -VerifyMutations` to confirm every invariant still catches broken variants.
4. Read the new result with `/statechart`.
5. Only after confirming the model describes the updated code, update the **Last confirmed sync commit** in this file and in `scripts/check-model.ps1`.

## Scope, Bounds & What Is Left Out

- **Verified within bounds:** 1 primary bridge (`Bridge A`), 1 fresh replacement bridge (`Bridge B`), 1 target process (`pid`), single-hook `SetWindowsHookExW -> SP_HookProc` lifecycle, 1 shutdown sequence, and all possible interleavings across the 4 concurrent execution contexts (Bridge A pipe/inject thread, pending monitor thread, shutdown thread, Target `SP_HookProc`, and Bridge B startup loop).
- **Not covered by this model:**
  - Multiple simultaneous target PIDs contending on `TRACKED_TARGETS` or pipe serialization.
  - Multi-arch (`bridge64` vs `bridge32`) routing or `IsWow64Process2` mismatches.
  - Win32 OS kernel internals (SDDL ACLs, anti-cheat Authenticode signature gates, `MinHook` binary patching safety inside `speedpatch.cpp`).
  - Frontend React state reconciliation (`ProcessManager.tsx` polling vs optimistic toggle races) — see close second target in the handoff notes.
