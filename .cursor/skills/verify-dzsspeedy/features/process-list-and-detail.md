# Process list and detail

Process list and detail enumerates live Windows processes with PID, name, window title, icon, and architecture (`x64`/`x86`), filters them interactively by query or the `Asura` chip, and displays full metadata, injection status, and sortable loaded modules for the selected process.

## Sub-features

- `process-list-load` populates the virtualized `系统进程` table with live processes and count (`filtered / total`).
- `process-search-filter` filters by process name, PID, or window title and shows `无匹配进程` when nothing matches.
- `process-asura-chip` toggles the `Asura` quick-filter chip on and off.
- `process-detail-inspect` displays PID, architecture badge (`x64`/`x86`), memory, exe path, admin badge, speed/injection status, and loaded modules when a row is clicked.
- `module-sort` sorts the `已加载模块` list ascending, descending, and back to default on header click.

## How to get to it (user POV)

- Open the default `变速` tab (`tab === 0`) to view `系统进程` on the left and `进程详情` on the right.
- Type into the `搜索进程名、PID 或窗口标题…` input or click the `Asura` chip.
- Click any process row in `系统进程` to load its `ProcessDetail` panel and module table.
- Click the `模块名称` column header in `进程详情` to toggle sort direction (`▲` / `▼`).

## Driving it with control-dzsspeedy

Preconditions:

- Elevated Administrator shell (`isAdmin: true`).
- Run is launched in `-Mode gui -CdpPort 9222` and `doctor -RunId <run-id>` returns `"healthy": true`.
- A real fixture is running via `control-dzsspeedy.ps1 fixture-start -RunId <run-id> -Arch x64` (PID `<pid64>`).

- **Verify initial process table loaded.** Run `node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs wait-text --port 9222 --text "系统进程" --timeout 10000` and `node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs snapshot --port 9222 --out debug/verify-dzsspeedy/<run-id>/evidence/process-list-and-detail/initial.json`. Verify `B64` and `B32` chips appear and the process list is populated.
- **Filter by fixture process.** Run `node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs fill --port 9222 --placeholder "搜索进程名、PID 或窗口标题…" --value "fixture64"` and `node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs wait-text --port 9222 --text "fixture64.exe" --timeout 10000`. The row shows `<pid64>` and `hooktest-fixture`.
- **Select the row and inspect detail.** Click the row (`node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs click --port 9222 --text "fixture64.exe"`). Wait for `进程详情` and `已加载模块` (`wait-text --text "未注入"`). Confirm `x64`, `PID <pid64>`, and a non-zero module count appear.
- **Test empty search and Asura chip.** Fill the search input with `__no_such_process_999__` and wait for `无匹配进程`; click the `Asura` chip (`click --text "Asura"`) and verify the search input becomes `Asura`, then click `Asura` again to clear.
- **Proof.** Capture `node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs snapshot --port 9222 --out debug/verify-dzsspeedy/<run-id>/evidence/process-list-and-detail/ui.json` and `node .cursor/skills/verify-dzsspeedy/scripts/cdp-drive.mjs screenshot --port 9222 --out debug/verify-dzsspeedy/<run-id>/evidence/process-list-and-detail/ui.png`.

## Gotchas

- Requires an elevated shell to launch `DzsSpeedy.exe`; in a non-elevated shell report this feature as `BLOCKED (requires Administrator shell, os error 740)` — do not substitute a Vite-only browser session.
- Both the process table and the modules table are virtualized (`@tanstack/react-virtual`); always filter by process name or PID before attempting to click a specific row.
- `get_process_list_fast` runs every 3 seconds; typing a search triggers a full refresh (`get_process_list`) which fetches window titles and memory.
