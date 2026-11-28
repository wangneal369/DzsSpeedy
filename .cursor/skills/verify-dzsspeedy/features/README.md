# DzsSpeedy verification map

This directory is the maintained source for verifying the user-facing behavior of DzsSpeedy (`斗战神游戏加速器`). Read this index before driving the app, then follow the matching feature file as the recipe.

## Baseline preconditions

- Run `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 build` after code changes so `dist/`, `DzsSpeedy.exe`, `bridge64.exe`, `bridge32.exe`, `speedpatch64.dll`, and `speedpatch32.dll` are fresh.
- Confirm no user-owned `DzsSpeedy.exe`, `bridge64.exe`, or `bridge32.exe` is running (bridges and shared memory are machine-wide singletons).
- Pick a unique `-RunId` per run (e.g. `verify-20261128-01`) so proof artifacts live under `debug/verify-dzsspeedy/<run-id>/evidence/`.
- Launch in `-Mode bridge -Arch both` for native bridge/speedpatch journeys (works in any shell) or `-Mode gui -CdpPort 9222` from an elevated Administrator shell for full desktop UI journeys.
- Run `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 doctor -RunId <run-id>` and require `"healthy": true`.
- Never drive an instance that was not started by this verification run.

## Driving conventions

- Start every recipe from the baseline healthy state unless its preconditions say otherwise.
- Treat every command as literal. Keep quoted names, command verbs, and flags unchanged.
- Drive the bridge plane through `control-dzsspeedy.ps1 pipe -RunId <run-id> -Arch <x64|x86> -Cmd "<CMD>"` so every request/response is recorded to `evidence/pipe-transcript.jsonl`.
- Drive the GUI plane through `node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs` against the real `DzsSpeedy.exe` WebView2 CDP port; prefer ARIA roles, button text, and placeholders over coordinates.
- Restore global speed to `1.0` and run `control-dzsspeedy.ps1 cleanup -RunId <run-id>` at the end of every run. Do not remove `debug/verify-dzsspeedy/<run-id>/evidence/` during cleanup.

## Proof and skip reporting

- Capture both the action and the resulting state, not only the final output.
- Bridge/injection proof includes `evidence/pipe-transcript.jsonl`, `evidence/<feature>/summary.json`, `modules-pid-<pid>.json` showing `speedpatch{32,64}.dll` loaded from `src-tauri\target\debug\`, and decoded `speedpatch-pid-<pid>.utf8.log` + `bridge-tail.log`.
- GUI proof includes a CDP DOM/role snapshot (`ui.json`) and a PNG screenshot (`ui.png`) showing the real `斗战神游戏加速器` window.
- Mutation proof includes a read-only second view (e.g. `GETSPEED` after `SETSPEED` on each arch while a target keeps `speedpatch{64,32}.dll` mapped, `STATUS <pid>` after `INJECT`/`DISABLE`/`ENABLE`, or `settings.json` / reload check).
- Record the feature ID and entry point used with every artifact.
- Report any unreachable path (such as GUI journeys in a non-elevated shell hitting Win32 `os error 740`) with the exact attempted command and unmet precondition. Do not claim a GUI entry point is verified through the bridge plane alone.

## Feature entry contract

Each feature file starts with an H1 title and one paragraph describing the user-visible behavior. It then uses exactly four H2 sections in this order:

1. `Sub-features` lists short IDs with one line for each behavior.
2. `How to get to it (user POV)` lists every user entry point.
3. `Driving it with control-dzsspeedy` starts with `Preconditions:` and uses labeled bullets that pair each user action with an exact command and observable result.
4. `Gotchas` lists traps that can waste or invalidate a verification run.

## Features

- [Bridge injection lifecycle](./bridge-injection-lifecycle.md) covers x64 and x86/WOW64 hook-based injection, DLL presence verification, enable/disable toggling, ejection, and bounded graceful shutdown.
- [Speed control](./speed-control.md) covers per-arch speed multiplier updates (`SETSPEED`/`GETSPEED` on `bridge64` and `bridge32`), UI slider/nudge/reset/gear buttons, and persistence.
- [Process list and detail](./process-list-and-detail.md) covers process enumeration, search and `Asura` quick filter, process detail inspection, status badges, and sortable loaded modules list.
- [Settings and shortcuts](./settings-and-shortcuts.md) covers custom step sizes, gear presets, global shortcut recording/clearing, always-on-top, and language switching.
