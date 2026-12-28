---
name: verify-dzsspeedy
description: "Drive and verify the real 32-bit single-process DzsSpeedy Windows desktop app (Slint GUI + in-process speedpatch32.dll injection) end to end. Use whenever proving speed control, 32-bit hook injection, architecture gating, process monitoring, settings persistence, or clean shutdown."
---

# Verify DzsSpeedy

DzsSpeedy is a single 32-bit native Windows process: a Slint GUI binary (`DzsSpeedy.exe`) linked with `dzs-core`, which loads `speedpatch32.dll` in-process and injects it into **32-bit target processes only** via `SetWindowsHookExW(WH_GETMESSAGE)`. Control and status use the shared-memory regions `DzsSpeedy.SpeedFactor` and `DzsSpeedy.<pid>` plus the `DzsSpeedyHookComplete.<pid>` handshake event — there are no helper processes, no RPC channels, and no embedded browser runtime.

## Elevation & Architecture Rules

- `installer/app.manifest` embeds `level="requireAdministrator"`, and `crates/app/Cargo.toml` sets `test = false` on the binary target so `cargo test` never tries to execute an elevated GUI binary.
- From a non-elevated shell, launching `DzsSpeedy.exe` fails immediately with Win32 error `740` (`ERROR_ELEVATION_REQUIRED`). Report GUI journeys as `BLOCKED (requires Administrator shell, os error 740)` rather than bypassing elevation.
- Only 32-bit target processes (e.g. `_tools/hooktest/fixture32.exe`) can be accelerated. 64-bit targets (e.g. `_tools/hooktest/fixture64.exe`) must be rejected with `UnsupportedArchitecture` both in `dzs-core` and in the UI.

## Build & Automated Tests (Prerequisite)

Run from the repository root on Windows with Rust (`i686-pc-windows-msvc` target), Visual Studio 2022 C++ tools, and CMake available:

```powershell
rustup target add i686-pc-windows-msvc
cargo test -j 4 --target i686-pc-windows-msvc --workspace -- --test-threads=1
cargo build --release -j 4 --target i686-pc-windows-msvc
```

The workspace tests run unit tests plus `crates/core/tests/controller_e2e.rs` against the real `speedpatch32.dll` and the real 32-bit fixture `_tools/hooktest/fixture32.exe`. Keep `--test-threads=1` because injected hooks and `DzsSpeedy.SpeedFactor` are machine-wide shared state.

Expected release outputs in `target/i686-pc-windows-msvc/release/`:
- `DzsSpeedy.exe` (PE machine `0x014C`, i386)
- `speedpatch32.dll` (PE machine `0x014C`, i386)
- No helper executables or 64-bit patch DLLs.

## GUI Smoke Check (Administrator Shell)

1. Confirm no user-owned `DzsSpeedy` instance is already running; never kill a process by name without confirming its executable path.
2. Start the release binary and verify the window and process stay alive without crashing:

```powershell
$proc = Start-Process -FilePath 'target\i686-pc-windows-msvc\release\DzsSpeedy.exe' -PassThru
Start-Sleep -Seconds 5
if ($proc.HasExited) { throw "DzsSpeedy exited early with code $($proc.ExitCode)" }
$proc.Refresh()
"alive pid=$($proc.Id) title=$($proc.MainWindowTitle)"
```

3. Drive the real Slint UI manually or via Windows UI Automation (inspectable native HWND / Slint accessibility tree, not a browser):
   - Search for and select `fixture32.exe` (start `_tools/hooktest/fixture32.exe` first), enable speed-up, and switch gears (`1.0`, `2.0`, etc.).
   - Confirm the target's shared state reports `Enabled` and accelerated timing inside `fixture32.exe` changes.
   - Confirm selecting or attempting to inject a 64-bit target (`fixture64.exe`) is refused with a clear message.
   - Open Settings: verify language switching across all 7 locales (`assets/locales/`), global hotkeys, always-on-top, and tray icon behavior.
   - Settings persist to `%APPDATA%\DzsSpeedy\settings.json`. Back up this file before verification and restore it afterwards; avoid toggling `autoStart` unless you clean up the registry Run entry.
4. Disable speed-up before closing DzsSpeedy, or close the app and confirm injected targets revert to normal speed and release their hooks.

## Evidence Standards

- Record exact commands, exit codes, PE machine values, PID lists before/after, and whether the shell was elevated.
- For injection proof, confirm `speedpatch32.dll` from this workspace's `target/` directory appears in the 32-bit target's module list and that disabling/closing restores baseline timing.
- For a launch smoke check without hanging a non-interactive session, use a bounded PowerShell loop (`Start-Sleep -Seconds 5`, check `HasExited`, then `CloseMainWindow()` / `Stop-Process -Id $proc.Id`) rather than an unbounded foreground run.
