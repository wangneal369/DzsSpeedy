# Speed control

Speed control updates the acceleration multiplier on both 64-bit and 32-bit bridges (`bridge64` and `bridge32`, matching `bridge_set_speed` in `src-tauri/src/lib.rs`), reflects the active mode (`SLOW` / `原速` / `FAST`) in `SpeedPanel`, and persists the chosen factor in `settings.json`.

## Sub-features

- `speed-set-get-per-arch` writes a speed factor to `bridge64` and `bridge32` and reads the updated value back via `GETSPEED` while a target holds `speedpatch{64,32}.dll` mapped.
- `speed-gear-presets` applies the G1–G5 preset buttons (`1.0×`, `2.0×`, `5.0×`, `10×`, `100×` by default) and commits to both bridges.
- `speed-nudge-and-reset` increments/decrements speed by `±0.5` and resets to `1.00×` (`原速`).
- `speed-slow-mode` accepts fractional multipliers below `1.0` (e.g. `0.50×`) and labels them `SLOW`.

## How to get to it (user POV)

- Click a gear button (`G1`–`G5`) at the bottom of `SpeedPanel` in the `变速` tab.
- Click the `-` / `+` nudge buttons or drag the speed slider in `SpeedPanel`.
- Click the `▲ 原速` reset control under the slider.
- Trigger global speed shortcuts (`Ctrl+Alt+ArrowUp`, `Ctrl+Alt+ArrowDown`, `Ctrl+Alt+0`, `Shift+1/2/3`).
- Send `SETSPEED <factor>` / `GETSPEED` over both `\\.\pipe\DzsSpeedyBridge64` and `\\.\pipe\DzsSpeedyBridge32`.

## Driving it with control-dzsspeedy

Preconditions:

- Run is launched (`-Mode bridge -Arch both` or elevated `-Mode gui`) and `doctor -RunId <run-id>` returns `"healthy": true`.
- At least one target is injected on each arch you test (e.g. `fixture64.exe` injected on `x64` and `fixture32.exe` injected on `x86`) so each arch's `speedpatch{64,32}.dll` `.shared` section remains mapped.

- **Verify initial speed.** Run `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 pipe -RunId <run-id> -Arch x64 -Cmd "GETSPEED"` and the same with `-Arch x86`. Both return `OK 1.000000`.
- **Set accelerated multiplier on both arches (matching `bridge_set_speed`).** Run `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 pipe -RunId <run-id> -Arch x64 -Cmd "SETSPEED 2.5"` and `-Arch x86 -Cmd "SETSPEED 2.5"`. Both return `OK`. Read back with `-Arch x64 -Cmd "GETSPEED"` and `-Arch x86 -Cmd "GETSPEED"` — both return `OK 2.500000`.
- **Set slow-motion multiplier on both arches.** Run `-Arch x64 -Cmd "SETSPEED 0.5"` and `-Arch x86 -Cmd "SETSPEED 0.5"`. Read back `GETSPEED` on both arches — both return `OK 0.500000`.
- **Reset speed to normal.** Run `-Arch x64 -Cmd "SETSPEED 1.0"` and `-Arch x86 -Cmd "SETSPEED 1.0"` and confirm both bridges report `OK 1.000000`.
- **GUI gear & reset path (elevated `-Mode gui` only).** Click `G2` (`2.0×`) via `node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs click --port 9222 --text "G2"`, wait for `2.00` via `wait-text --text "2.00"`, confirm `pipe -Arch x64 -Cmd "GETSPEED"` returns `OK 2.000000`, then click `原速` and confirm `1.00` + `OK 1.000000`.
- **Proof.** Run `pwsh -NoProfile -File .cursor/skills/verify-dzsspeedy/scripts/control-dzsspeedy.ps1 evidence -RunId <run-id> -Name speed-control` (plus CDP `snapshot` and `screenshot` in `gui` mode).

## Gotchas

- `bridge64` and `bridge32` each update their own DLL's `.shared` section (`speedpatch64.dll` vs `speedpatch32.dll`) and close the `DzsSpeedy.SpeedFactor` handle right after writing; sending `SETSPEED` to `x64` alone does **not** update `bridge32`'s `GETSPEED` (which is why the Tauri backend sends `SETSPEED` to both arches).
- Because `do_set_speed` unloads its temporary `LoadLibraryW` handle after calling `SP_SetSpeed`, an arch's `GETSPEED` only retains the written factor while at least one injected process keeps `speedpatch{64,32}.dll` mapped in memory.
- Always reset speed to `1.0` after testing so subsequent runs or fixtures do not inherit a non-1.0 factor.
- The UI slider maps `[-999, 0]` linearly to `[0.001, 1.0]` and `[0, 999]` linearly to `[1.0, 1000.0]`, and only commits to the bridge on `onChangeCommitted` (pointer release), whereas gear buttons and ±0.5 nudge commit immediately.
