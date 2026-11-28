---
name: verify-dzsspeedy
description: "Drive and verify the real DzsSpeedy (OpenSpeedy) Windows desktop app, dual-arch native bridges (bridge64.exe / bridge32.exe), and speedpatch DLLs (speedpatch64.dll / speedpatch32.dll) end to end. Use whenever proving speed control, hook-based DLL injection, process monitoring, settings persistence, or bridge shutdown behavior."
---

# Verify DzsSpeedy

Drive the real DzsSpeedy binary stack (`bridge64.exe`, `bridge32.exe`, `speedpatch64.dll`, `speedpatch32.dll`, and `DzsSpeedy.exe`) and collect durable proof artifacts.

## Surfaces & Elevation Boundary

DzsSpeedy has two real user-facing runtime planes on Windows:

1. **Dual-Arch Native Bridge + Speedpatch Control Plane (`-Mode bridge`, works in both normal and elevated shells)**
   - Runs the compiled `src-tauri/target/debug/bridge64.exe` and `bridge32.exe` alongside `speedpatch64.dll` and `speedpatch32.dll`.
   - Exercises the real named pipes (`\\.\pipe\DzsSpeedyBridge64`, `\\.\pipe\DzsSpeedyBridge32`), shared memory (`DzsSpeedy.SpeedFactor`, `DzsSpeedy.<pid>`), `SetWindowsHookExW(WH_GETMESSAGE)` DLL injection into real Win32 GUI targets (`_tools/hooktest/fixture64.exe` and `_tools/hooktest/fixture32.exe`), MinHook initialization, `ENABLE` / `DISABLE` / `STATUS` / `EJECT` transitions, and bounded `SHUTDOWN` drain.
2. **Full Tauri v2 Desktop GUI (`-Mode gui`, requires Administrator shell)**
   - Runs `src-tauri/target/debug/DzsSpeedy.exe` (Edge WebView2 + React/MUI frontend + Rust Tauri backend) with `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=<port>` and a disposable `WEBVIEW2_USER_DATA_FOLDER`, driven via CDP (`scripts/cdp-drive.mjs`).
   - **Elevation rule:** `src-tauri/windows/app.manifest` embeds `level="requireAdministrator"`. Launching `DzsSpeedy.exe` (or running `cargo test --bin dzsspeedy`) from a non-elevated shell fails immediately with Win32 error `740` (`ERROR_ELEVATION_REQUIRED`).
   - **Never fake GUI verification** by opening `npm run dev` (`http://localhost:1420`) in a plain browser without the Tauri runtime (`invoke()` commands are absent there). When not elevated, report GUI journeys as `BLOCKED (requires Administrator shell, os error 740)`.

## Isolation Rule (Machine-Wide Singletons)

`bridge64.exe` (`Global\DzsSpeedyBridge64Mutex`, `\\.\pipe\DzsSpeedyBridge64`), `bridge32.exe` (`Global\DzsSpeedyBridge32Mutex`, `\\.\pipe\DzsSpeedyBridge32`), and `DzsSpeedy.SpeedFactor` are **machine-wide singletons**. Two instances cannot run side by side.

- `launch` and `doctor` refuse to proceed if an unowned `DzsSpeedy.exe`, `bridge64.exe`, or `bridge32.exe` process (or live bridge pipe) already exists.
- Never kill pre-existing user instances or kill by process name. Stop and report the conflict instead.

## Build (Prerequisite)

Run once after code changes to produce fresh frontend bundles, `speedpatch32/64.dll`, `bridge32/64.exe`, and `DzsSpeedy.exe`, plus unit tests:

```powershell
pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 build
```

What `build` runs:
- `npm run build` (`tsc && vite build` -> `dist/`)
- `cargo test --manifest-path src-bridge/Cargo.toml`
- `cargo test --manifest-path src-tauri/Cargo.toml --lib` (`--lib` avoids os error 740 on the elevated `--bin` test harness)
- `cargo build --manifest-path src-tauri/Cargo.toml` (also invokes `build.rs` to build `speedpatch32/64.dll` via CMake and `bridge32/64.exe` via Cargo)

## Launch

Start an isolated verification run with a unique `-RunId` (e.g. `verify-20261128-01`):

- **Bridge + Speedpatch mode (works in any shell):**
  ```powershell
  pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 launch -RunId <run-id> -Mode bridge -Arch both
  ```
- **Full Desktop GUI mode (requires Administrator shell):**
  ```powershell
  pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 launch -RunId <run-id> -Mode gui -CdpPort 9222
  ```

Readiness criteria enforced by `launch`:
- No foreign `DzsSpeedy.exe` / `bridge64.exe` / `bridge32.exe` or live bridge pipe exists before startup.
- Every started bridge answers `PING` with `OK bridge-filemap-v3` and `GETSPEED` with `OK <float>`.
- In `gui` mode, `http://127.0.0.1:<cdp-port>/json/list` exposes a `page` target whose title/URL belongs to DzsSpeedy AND both `B64`/`B32` pipes answer `PING`.
- Recorded PIDs and paths are saved to `debug/verify-dzsspeedy/<run-id>/scratch/state.json`.

## Doctor

Run before driving any feature (and whenever anything looks off). Read-only; exits `0` only if this run's instance is healthy and worth driving:

```powershell
pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 doctor -RunId <run-id>
```

`doctor` checks:
- Elevation status (`isAdmin`) and whether `gui` mode is usable in this shell.
- Owned bridge/app PIDs from `scratch/state.json` are alive and point to this workspace's `src-tauri/target/debug/` binaries.
- Named pipes answer `PING` (`OK bridge-filemap-v3`) and `GETSPEED`.
- No unowned foreign `DzsSpeedy` / `bridge32` / `bridge64` processes exist.
- Fixture binaries (`_tools/hooktest/fixture64.exe`, `_tools/hooktest/fixture32.exe`) exist.
- In `gui` mode, CDP endpoint responds and the `斗战神游戏加速器` WebView2 page is attached.

## Drive

Use the helper script and feature map in [`features/README.md`](./features/README.md):

- **Start a real Win32 GUI target fixture (x64 or x86/WOW64):**
  ```powershell
  pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 fixture-start -RunId <run-id> -Arch x64
  pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 fixture-start -RunId <run-id> -Arch x86
  ```
- **Send a literal command over the bridge named pipe (logged to `evidence/pipe-transcript.jsonl`):**
  ```powershell
  pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 pipe -RunId <run-id> -Arch x64 -Cmd "INJECT <pid>"
  ```
- **Inspect real loaded Win32 modules of a target PID (works for both x64 and WOW64 x86):**
  ```powershell
  pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 fixture-modules -TargetPid <pid>
  ```
- **Drive the real Tauri WebView2 UI over CDP (elevated `gui` mode only):**
  ```powershell
  node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs snapshot --port 9222 --out debug/verify-dzsspeedy/<run-id>/evidence/<feature>/ui.json
  node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs screenshot --port 9222 --out debug/verify-dzsspeedy/<run-id>/evidence/<feature>/ui.png
  node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs click --port 9222 --role tab --name "设置"
  node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs fill --port 9222 --placeholder "搜索进程名、PID 或窗口标题…" --value "fixture64"
  node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs wait-text --port 9222 --text "加速已启用" --timeout 15000
  ```

## Evidence

Proof artifacts are stored under:

```text
debug/verify-dzsspeedy/<run-id>/evidence/
```

Capture structured proof for a feature:

```powershell
pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 evidence -RunId <run-id> -Name <feature-name> -TargetPid <pid>
```

Proof standards:
- Exercise the real user path (real bridge named pipes, real Win32 GUI fixture process, real DLL load, or real Tauri WebView2 window via CDP). Never substitute internal test setters or a standalone Vite browser preview.
- Capture both the action and the resulting state (`pipe-transcript.jsonl`, `status.json`, `modules.json`, `%TEMP%\dzsspeedy-bridge.log` tail, decoded UTF-16LE `%TEMP%\dzsspeedy-speedpatch-<pid>.log`, and CDP `ui.png` + `ui.json` when in `gui` mode).
- Verify side effects alongside visible output: confirm `speedpatch64.dll` / `speedpatch32.dll` is mapped from `src-tauri\target\debug\` in the target process's Win32 module list, confirm `GETSPEED` reflects `SETSPEED` on each arch while a target keeps its DLL mapped, and confirm settings writes land in `settings.json`.
- If a path is blocked (e.g. non-elevated shell cannot launch `DzsSpeedy.exe`), record the exact attempted command and error (`os error 740`) instead of weakening the test.

## Cleanup

Always run cleanup after every verification run (including failed runs):

```powershell
pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 cleanup -RunId <run-id>
```

What `cleanup` guarantees:
- Kills **only** exact PIDs recorded in `debug/verify-dzsspeedy/<run-id>/scratch/state.json` (never by process name).
- Sends `SHUTDOWN` to owned bridges first and waits for graceful exit (exit code `0`) before falling back to PID termination only if hung.
- Resets global speed factor back to `1.0` before shutting down bridges.
- Removes `debug/verify-dzsspeedy/<run-id>/scratch/` (temp WebView2 profile and state file).
- **Never removes** `debug/verify-dzsspeedy/<run-id>/evidence/` — all proof artifacts plus `evidence/cleanup-report.json` survive teardown.

## Helpers

- [`scripts/control-dzsspeedy.ps1`](./scripts/control-dzsspeedy.ps1): build, launch, doctor, fixture-start, fixture-modules, pipe, evidence, cleanup.
- [`scripts/cdp-drive.mjs`](./scripts/cdp-drive.mjs): zero-dependency Node 24 CDP driver (`snapshot`, `screenshot`, `click`, `fill`, `wait-text`, `eval`) for driving the real Edge WebView2 window in `gui` mode.
- [`features/README.md`](./features/README.md): maintained feature verification map.
