# Privacy

Tile is a local desktop window manager. Tile's own code collects **no telemetry**, **no usage analytics**, and **no remote crash reports**, and Tile has **no accounts, licensing servers, or cloud sync**.

Tile's Settings, Welcome, About, and Software Update windows are created only when opened and destroyed when closed. They enforce a strict Content Security Policy (`default-src 'self'; style-src 'self' 'unsafe-inline'` in [`apps/tile/tauri.conf.json`](apps/tile/tauri.conf.json)), so Tile's UI loads no remote scripts, stylesheets, fonts, or images.

## Outbound network connections

The table below lists the outbound network connections Tile, its Windows installer, or its embedded OS webview runtime can initiate:

| Connection | When it happens | Destination | What is sent |
| --- | --- | --- | --- |
| **Automatic update check** *(installed builds only)* | ~5 seconds after launch and every 24 hours while running, plus when you click **Check for Updates** / **Retry**. Disabled in development builds. | `https://github.com/filipmares/tile/releases/latest/download/latest.json` (GitHub Releases) | Standard HTTPS `GET` request headers and your IP address only. No Tile identifiers, machine IDs, or settings are sent. |
| **Update archive download** *(installed builds only)* | Only after an update is found and you click **Update now** and confirm. | Release asset URL listed in `latest.json` (GitHub Releases) | Standard HTTPS download request. Before installation, `tauri-plugin-updater` verifies the archive against Tile's embedded minisign public key. |
| **WebView2 bootstrapper** *(Windows NSIS installer only)* | During installation only, and only if the Microsoft Edge WebView2 Runtime is missing (`webviewInstallMode: downloadBootstrapper`). Never triggered by Tile at runtime. | Microsoft's WebView2 bootstrapper download endpoint (via Tauri's NSIS installer template) | Standard HTTPS request from the installer/bootstrapper to download WebView2. |
| **WebView2 runtime diagnostics** *(Windows UI windows only)* | While a Tile UI window (Settings, Welcome, About, or Software Update) is open on Windows. | Microsoft Edge WebView2 services | Tile creates Windows UI windows with Tauri/Wry's default WebView2 options. Microsoft Edge WebView2 may send required diagnostic data and — depending on your Windows privacy settings — optional usage or crash diagnostics to Microsoft (CSP does not control native WebView2 services). |
| **External links you click** | Only when you click **View source on GitHub** in About or a URL inside release notes in Software Update. | `https://github.com/filipmares/tile` or the clicked release-note URL | Handed to your OS default browser via `tauri-plugin-opener`; Tile does not fetch the page itself. |

Installed builds do not currently include a setting to disable automatic update checks. If you are offline or block GitHub, update checks fail silently in the updater status without interrupting window management. Local development builds (compiled without `TILE_BUILD_KIND=installed`) disable the updater permanently.

## Keyboard hook on Windows

Tile uses Windows' native `RegisterHotKey` API wherever Windows allows it. It installs a low-level keyboard hook (`WH_KEYBOARD_LL`) only while needed to:

- override chords already claimed by Windows or another app (such as the default `Win`+Arrow and `Win`+`Alt`+Arrow shortcuts),
- preserve `Enter` vs. `NumpadEnter` extended-key identity,
- track modifier-key releases for single-hold corner and **Center Column** composition, or
- capture a modified chord while shortcut capture is active (and then only while one of Tile's own windows is in the foreground).

When none of those apply, Tile removes the hook (`UnhookWindowsHookEx`).

Inside the hook callback:

- Active chords are matched strictly in memory against a thread-local table on Tile's hotkey owner thread; every non-matching keystroke is passed straight through untouched via `CallNextHookEx`.
- Tile never logs, buffers, stores, or transmits typed text, non-matching keys, or window titles.
- Even with verbose diagnostics enabled (`RUST_LOG=tile_app=debug,tile_platform=debug`), Tile records only periodic 15-second watchdog (and recovery, apply, or shutdown) timing and event-count summaries (`events`, `swallowed`, `tile_tagged`, `alt_tab_down`, `alt_tab_swallowed`, `max_handling_us`, `max_downstream_us`, and tracked-key counts) alongside configured shortcut status — never keystroke text or window titles.

To place windows on Windows, the Tile app queries window handles, styles, visibility/cloaking flags, class names (`Progman`/`WorkerW`), owning PIDs, and frame rectangles in physical pixels (`px`). It does not read window titles, document contents, or the clipboard.

## Accessibility permission on macOS

macOS requires **Accessibility** permission for an app to move or resize another app's windows.

- Through the Accessibility (`AXUIElement`) API, Tile reads only the focused application/window identity, subrole (`AXSubrole`), geometry (`AXPosition`, `AXSize` in logical points, `pt`), and window state (`AXFullScreen`, `AXMinimized`, plus temporary `AXEnhancedUserInterface` suppression during moves/animations). When Tile itself or no standard window is focused (such as after a menu-bar click, or while a Tile window, dialog, or empty desktop is in front), Tile also reads on-screen window numbers, owning PIDs, and window layers from `CGWindowListCopyWindowInfo` to find the frontmost standard window behind it.
- Tile never reads window titles (`AXTitle`), window text, document contents, or the clipboard (`NSPasteboard`).
- Global shortcuts on macOS use Carbon `RegisterEventHotKey` (and `CGEventSourceSecondsSinceLastEventType` to detect modifier releases between presses). Tile does not request Input Monitoring permission and receives only registered shortcut presses, not general keystrokes.

## Local files, logs, and configuration

All files Tile creates stay on your machine unless you explicitly copy or attach them somewhere:

| Platform | Configuration directory | Logs directory |
| --- | --- | --- |
| **Windows** | `%APPDATA%\Tile\Tile\config` | `%APPDATA%\Tile\Tile\data\logs` |
| **macOS** | `~/Library/Application Support/dev.Tile.Tile` | `~/Library/Application Support/dev.Tile.Tile/logs` |

*(Development builds write to a separate `Tile-Development` folder so they never touch an installed copy's settings or logs.)*

- **Configuration (`config.json`):** Stores your shortcut modifiers and key overrides, size-cycling options, spacing (`pt` on macOS, physical `px` on Windows), animation preference/duration, launch-on-login toggle, and first-run welcome state. If a saved file cannot be read cleanly or comes from a newer version, Tile keeps up to five local backup copies in the same config directory.
- **Logs (`tile.log` … `tile.4.log`):** Size-capped rotating local files (~1 MB each, up to five files total), plus a small `session.running` PID/version marker removed on orderly exit. Panics write a backtrace to `tile.log` locally and are never uploaded. Logs contain startup executable and config/log paths (which include your OS user directory name), Tile version, OS/architecture, configured shortcut status, numeric window IDs/handles, updater status/errors, and OS error messages — never typed text or window titles. Review log files before sharing them in a public issue.
- **OS login item *(installed builds only)*:** When **Launch Tile at login** / **Start with Windows** is enabled, Tile registers only its own executable with `--autostart` (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Tile` on Windows — or `HKLM\...\Run\Tile` if Tile is run as administrator — along with the matching `Explorer\StartupApproved\Run` entry; `~/Library/LaunchAgents/Tile.plist` on macOS).
- **Webview profile *(Windows)*:** Opening a Tile UI window creates a local WebView2 user-data directory under `%LOCALAPPDATA%\dev.tile.tile` (managed by Tauri/WebView2 using Tile's bundle identifier).

To remove saved settings and Tile logs, quit and uninstall Tile, then delete the configuration and log directories listed above (see [Uninstall](README.md#logs-and-troubleshooting)); on Windows, also delete `%LOCALAPPDATA%\dev.tile.tile` (or choose the uninstaller's delete-app-data option) to clear WebView2 profile data.

## Verify in source

Every claim on this page can be checked directly in the repository:

- Updater endpoint, minisign public key, CSP, and Windows WebView2 mode: [`apps/tile/tauri.conf.json`](apps/tile/tauri.conf.json)
- Update check schedule, dev-build guard, and user-initiated install: [`apps/tile/src/update.rs`](apps/tile/src/update.rs)
- On-demand UI webview window creation: [`apps/tile/src/window.rs`](apps/tile/src/window.rs)
- Rotating local log writer and panic hook: [`apps/tile/src/logging.rs`](apps/tile/src/logging.rs)
- Local config storage and recovery backups: [`apps/tile/src/config_store.rs`](apps/tile/src/config_store.rs)
- Windows `WH_KEYBOARD_LL` hook, pass-through dispatch, and debug summaries: [`crates/tile-platform/src/windows/hotkey.rs`](crates/tile-platform/src/windows/hotkey.rs)
- Windows window queries and filters: [`crates/tile-platform/src/windows/window.rs`](crates/tile-platform/src/windows/window.rs)
- macOS Accessibility (`AXUIElement`), CoreGraphics window list, and Carbon hotkeys: [`crates/tile-platform/src/macos.rs`](crates/tile-platform/src/macos.rs)
