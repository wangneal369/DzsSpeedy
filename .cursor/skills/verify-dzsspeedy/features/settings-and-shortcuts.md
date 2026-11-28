# Settings and shortcuts

Settings and shortcuts lets users configure global hotkeys and step sizes for speed adjustments, customize the five gear multipliers (G1–G5), toggle auto-start and always-on-top, and switch the interface language, persisting changes to Tauri's `settings.json` store.

## Sub-features

- `settings-open` navigates to the `设置` tab and renders `速度快捷键`, `档位设置`, and `通用设置`.
- `settings-gears-sync` edits a gear multiplier (e.g. `档位 2`) and reflects the updated label back in `SpeedPanel`.
- `settings-language-switch` switches UI language (e.g. `zh-CN` -> `en-US` -> `zh-CN`) and updates tab/heading labels immediately.
- `settings-always-on-top` toggles `窗口置顶` and invokes `set_always_on_top`.
- `settings-shortcut-clear-record` clears or records a shortcut in `ShortcutField` and shows a registration status snackbar.

## How to get to it (user POV)

- Click the `设置` tab in the left vertical navigation rail (`App.tsx`).
- Edit numeric inputs under `步长` or `倍率`, click a `ShortcutField` box to record/clear a hotkey, toggle `开机自启动` or `窗口置顶`, or select a language from the `语言` dropdown.

## Driving it with control-dzsspeedy

Preconditions:

- Elevated Administrator shell (`isAdmin: true`).
- Run is launched in `-Mode gui -CdpPort 9222` and `doctor -RunId <run-id>` returns `"healthy": true`.

- **Open Settings tab.** Run `node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs click --port 9222 --role tab --name "设置"` and `node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs wait-text --port 9222 --text "速度快捷键" --timeout 10000`. All three sections (`速度快捷键`, `档位设置`, `通用设置`) render.
- **Verify language switch and restore.** Capture a snapshot (`settings-zh.json`), switch language to `en-US` via the `Select` control, verify `Speed Shortcuts` / `General` appear (`wait-text --text "Speed Shortcuts"`), then switch back to `zh-CN` and verify `速度快捷键` returns.
- **Verify gear multiplier propagates to SpeedPanel.** Edit `档位 2` multiplier from `2` to `3`, switch back to the `变速` tab (`click --role tab --name "变速"`), and confirm `G2` displays `3.0×`; then restore `档位 2` back to `2` in `设置`.
- **Proof.** Capture `snapshot` (`ui.json`) and `screenshot` (`ui.png`) under `debug/verify-dzsspeedy/<run-id>/evidence/settings-and-shortcuts/`.

## Gotchas

- Requires an elevated shell (`DzsSpeedy.exe`); in a non-elevated shell report as `BLOCKED (requires Administrator shell, os error 740)`.
- `tauri-plugin-store` writes `settings.json` inside the app's Tauri config directory (`%APPDATA%\com.wangneal.dzsspeedy\settings.json`), which is shared with the user's installation — always restore modified settings (language, gears, always-on-top) after testing, and do NOT toggle `开机自启动` (`autoStart`) during automated verification because it mutates Windows startup registry entries.
- Global shortcuts (`Ctrl+Alt+ArrowUp`, `Shift+1`, etc.) register OS-wide via `tauri-plugin-global-shortcut` and can conflict with other apps on the desktop; avoid leaving custom shortcuts registered.
