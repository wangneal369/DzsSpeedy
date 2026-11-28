# Bridge injection lifecycle

Bridge injection lifecycle attaches `speedpatch64.dll` or `speedpatch32.dll` to a target Windows GUI process through the matching arch bridge (`bridge64.exe` or `bridge32.exe`), transitions it through `ENABLED` and `DISABLED`, confirms the DLL is loaded and initialized, and cleanly disables targets on shutdown.

## Sub-features

- `inject-x64` injects `speedpatch64.dll` into a 64-bit Win32 GUI process and reaches `OK ENABLED`.
- `inject-x86` injects `speedpatch32.dll` into a 32-bit/WOW64 Win32 GUI process and reaches `OK ENABLED`.
- `toggle-disable-enable` switches an injected process between `OK DISABLED` and `OK ENABLED` without re-injecting.
- `eject-and-status` unhooks/cleans up an injected target and reports accurate `STATUS <pid>` / `ISENABLED <pid>`.
- `graceful-shutdown` responds `OK shutting down`, drains cleanly, and exits bridge PIDs without force-killing.

## How to get to it (user POV)

- Toggle the `加速` switch on a target process row in the `变速` tab (`ProcessManager`) to trigger `bridge_inject`, `bridge_disable`, or `bridge_enable`.
- Inspect the `加速状态` and `注入状态` badges plus `已加载模块` list in `ProcessDetail`.
- Issue the underlying named-pipe commands (`INJECT`, `STATUS`, `ISENABLED`, `DISABLE`, `ENABLE`, `EJECT`, `SHUTDOWN`) against `\\.\pipe\DzsSpeedyBridge64` or `\\.\pipe\DzsSpeedyBridge32`.

## Driving it with control-dzsspeedy

Preconditions:

- Build artifacts are up to date (`control-dzsspeedy.ps1 build`).
- Run is launched in `-Mode bridge -Arch both` (or `-Mode gui` when elevated) with `-RunId <run-id>`.
- `control-dzsspeedy.ps1 doctor -RunId <run-id>` returns `"healthy": true`.

- **Start a real 64-bit GUI target.** Run `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 fixture-start -RunId <run-id> -Arch x64`. Record the returned `pid` (`<pid64>`); `windowTitle` reads `hooktest-fixture`.
- **Confirm clean baseline before injection.** Run `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 pipe -RunId <run-id> -Arch x64 -Cmd "STATUS <pid64>"` and `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 fixture-modules -TargetPid <pid64>`. `STATUS` returns `OK NOT_INJECTED` and `speedpatchLoaded` is `false`.
- **Inject 64-bit target.** Run `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 pipe -RunId <run-id> -Arch x64 -Cmd "INJECT <pid64>"`. Response is `OK`.
- **Verify status and real DLL presence.** Run `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 pipe -RunId <run-id> -Arch x64 -Cmd "STATUS <pid64>"`, `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 pipe -RunId <run-id> -Arch x64 -Cmd "ISENABLED <pid64>"`, and `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 fixture-modules -TargetPid <pid64>`. `STATUS` returns `OK ENABLED`, `ISENABLED` returns `OK 1`, and `speedpatchModules` lists `speedpatch64.dll` from `src-tauri\target\debug\`.
- **Disable and re-enable acceleration.** Run `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 pipe -RunId <run-id> -Arch x64 -Cmd "DISABLE <pid64>"`, confirm `STATUS <pid64>` returns `OK DISABLED` and `ISENABLED <pid64>` returns `OK 0`; then run `ENABLE <pid64>` and confirm `STATUS <pid64>` returns `OK ENABLED` and `ISENABLED <pid64>` returns `OK 1`.
- **Capture x64 proof.** Run `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 evidence -RunId <run-id> -Name bridge-injection-x64 -TargetPid <pid64>`. Verify `summary.json`, `modules-pid-<pid64>.json`, `speedpatch-pid-<pid64>.utf8.log`, and `bridge-tail.log` exist under `debug/verify-dzsspeedy/<run-id>/evidence/bridge-injection-x64/`.
- **Repeat for 32-bit/WOW64 target.** Run `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 fixture-start -RunId <run-id> -Arch x86` to get `<pid32>`, then run `INJECT <pid32>`, `STATUS <pid32>` (`OK ENABLED`), `fixture-modules -TargetPid <pid32>` (`speedpatch32.dll` loaded), `DISABLE <pid32>` (`OK DISABLED`), `ENABLE <pid32>` (`OK ENABLED`), and `evidence -RunId <run-id> -Name bridge-injection-x86 -TargetPid <pid32>`.
- **GUI toggle path (elevated `-Mode gui` only).** Search for `fixture64` in the process table, click the row switch, and run `node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs wait-text --port 9222 --text "加速已启用" --timeout 15000` followed by `snapshot` and `screenshot`.
- **Clean teardown proof.** Run `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 cleanup -RunId <run-id>`. Verify `cleanup-report.json` shows `exitedGracefully: true` and `stillAlive: false` for all bridges and fixtures, and `evidence/` remains intact.

## Gotchas

- `SetWindowsHookExW(WH_GETMESSAGE)` requires the target process to have a message-pumping thread; headless console processes without a message loop will time out or stay `INITIALIZING` until the 8s probe / 30s deadline. Always use `fixture64.exe` / `fixture32.exe` for positive controls.
- `speedpatch.cpp` writes `%TEMP%\dzsspeedy-speedpatch-<pid>.log` as UTF-16LE without BOM; use `control-dzsspeedy.ps1 evidence` to decode it cleanly into UTF-8.
- Never run `INJECT` against a 32-bit PID on `bridge64` (or vice versa); `bridge` validates target architecture via `IsWow64Process2` and rejects mismatches.
- In a non-elevated shell, GUI toggle verification via `DzsSpeedy.exe` is blocked by `os error 740`; report that entry point as blocked rather than skipping silently.
