<div align="center">

<img src="apps/tile/icons/128x128@2x.png" alt="Tile" width="68" height="68">

<h1>Tile</h1>

<p>
  <strong>Windows that fall into place.</strong><br>
  Keyboard-driven window management for macOS and Windows, built from scratch in Rust.
</p>

<p>
  <a href="#install">Install</a> ·
  <a href="#shortcuts">Shortcuts</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#settings">Settings</a> ·
  <a href="#platform-notes">Platform notes</a> ·
  <a href="PRIVACY.md">Privacy</a> ·
  <a href="#build-from-source">Build from source</a>
</p>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-dark.webp">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/hero-light.webp">
  <img alt="Animated demo of Tile cycling Left widths (⅔ → ½ → ⅓), composing a top-left corner with Up, pushing Up into Maximize, and restoring with Down." src="docs/assets/hero-light.webp" width="840">
</picture>

</div>

---

- **Four arrows, two modifiers** — Snap to halves and thirds, compose corners, center windows, and move across displays without memorizing a grid of bindings.
- **Native on macOS and Windows** — Pure Rust core with dedicated OS backends, refresh-paced motion, and native coordinate units (`pt` on macOS, physical `px` on Windows).
- **Quiet by design** — Lives in your menu bar or system tray with one compact Settings sheet and an interactive first-run welcome guide.

## Install

Download the latest build from **[Releases](https://github.com/filipmares/tile/releases)**:

| Platform | Package | Notes |
| --- | --- | --- |
| **macOS** | Universal `.dmg` (Apple Silicon & Intel) | Open and drag **Tile** into **Applications**. Signed and notarized. |
| **Windows** | `Tile_<version>_x64-setup.exe` | Per-user installer (no admin prompt); installs WebView2 if needed. Authenticode-signed when Windows signing is configured (noted on each release); SmartScreen may warn while reputation builds. |

Tile has no persistent main window or Dock/taskbar icon — look for it in your **menu bar** (macOS) or **system tray** (Windows). First launch guides you through permissions and shortcuts, and **Launch Tile at login** / **Start with Windows** is on by default.

## Shortcuts

The default keymap uses **the four arrow keys across two configurable modifiers**:

| Platform | Move & size (`Base`) | Switch display (`Display`) |
| --- | --- | --- |
| **macOS** | <kbd>⌃</kbd> <kbd>⌥</kbd> (`Control`+`Option`) | <kbd>⌃</kbd> <kbd>⌥</kbd> <kbd>⌘</kbd> (`Control`+`Option`+`Command`) |
| **Windows** | <kbd>Win</kbd> | <kbd>Win</kbd> <kbd>Alt</kbd> |

Hold **`Base`** and press:

| Keys | Action |
| --- | --- |
| <kbd>←</kbd> <kbd>→</kbd> | **Left / Right** — press again to cycle `⅔ → ½ → ⅓` |
| <kbd>↑</kbd> | **Maximize** — keep holding and press <kbd>↑</kbd> again for **Center Column** (`⅔ → ½ → ⅓ → Maximize`) |
| <kbd>↓</kbd> | **Restore** window to its pre-Tile size and position |
| <kbd>←</kbd> / <kbd>→</kbd> then <kbd>↑</kbd> / <kbd>↓</kbd> | **Corner** — snap to top or bottom corner at the current width while keeping **`Base`** held |

Hold **`Display`** and press <kbd>←</kbd> <kbd>→</kbd> <kbd>↑</kbd> <kbd>↓</kbd> to move the window to an adjacent display while keeping its slot.

Every action is also available from the **menu bar / system tray** menu (`Left`, `Right`, `Center Column`, `Maximize`, `Restore`, and `Displays ▸ Left / Right / Above / Below`), targeting the window that was active before the menu opened.

## How it works

### Repeat to cycle sizes

Repeating a side, corner, or center column steps through your enabled widths (`⅔ → ½ → ⅓` by default; `¾` and `¼` optional in Settings). Switching windows, running another action, or moving the window manually clears cycle state, and **`Base`** + <kbd>↓</kbd> on a fresh hold always restores the pre-Tile frame.

<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/size-cycle-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/size-cycle-light.svg">
  <img alt="Size cycling diagram: repeating Left or Right cycles ⅔ → ½ → ⅓; repeating Up while held steps Maximize → centered ⅔ → ½ → ⅓ → Maximize." src="docs/assets/size-cycle-light.svg" width="840">
</picture>
</div>

### Single-hold corners & center column

Keep **`Base`** held after pressing <kbd>←</kbd> or <kbd>→</kbd>, then press <kbd>↑</kbd> or <kbd>↓</kbd> to step vertically along `Top ↔ Full ↔ Bottom` at the current width. While in a corner, repeating the same side key cycles corner width and the opposite side key resets to full height; pushing <kbd>↑</kbd> past top maximizes into **Center Column**, and pushing <kbd>↓</kbd> past bottom restores.

<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/corner-composition-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/corner-composition-light.svg">
  <img alt="Corner composition diagram: holding Base after Left or Right lets Up and Down step between Top corner, Full height, and Bottom corner, with Up past top entering Maximize/Center Column and Down past bottom restoring." src="docs/assets/corner-composition-light.svg" width="840">
</picture>
</div>

### Slot-preserving display moves

Display shortcuts follow your OS monitor layout without wrapping. Tiled windows keep their exact slot on the target display; floating windows scale proportionally across mixed-DPI work areas.

<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/display-throws-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/display-throws-light.svg">
  <img alt="Display throw diagram: tiled windows preserve their slot on the target monitor, while floating windows map proportionally across work areas." src="docs/assets/display-throws-light.svg" width="840">
</picture>
</div>

## Settings

| Section | Controls |
| --- | --- |
| **Shortcuts** | Toggle modifier keys for **Move & size** and **Switch display** (paired with `← ↑ ↓ →`). |
| **Repeat press** | Toggle **Cycle window widths** and enable any subset of `¾`, `⅔`, `½`, `⅓`, `¼`. |
| **Spacing** | **Between** window gap and `T / B / L / R` screen-edge gaps (`pt` on macOS, `px` on Windows). |
| **System** | **Animate snaps** (`40–1000 ms`, refresh-paced) and **Launch Tile at login** / **Start with Windows**. |

The footer includes **Show welcome guide** and **Restore defaults** (with **Undo**).

<details>
<summary>Configuration file (<code>config.json</code>)</summary>

<br>

- Stored as `"schemaVersion": 2` (v1 files migrate automatically).
- Top-level settings validate independently, so a mistyped hand-edit resets only that setting.
- Unreadable or partially invalid files back up the original as `config.corrupt-<timestamp>.json` and notify you once in Settings (naming any reset fields), skipping saves for that session if backup fails. Files from a newer Tile schema (`v<N>`) stay untouched on disk until you change a setting here, when Tile backs up the original as `config.v<N>-backup-<timestamp>.json` before saving (refusing the save if backup fails); up to five backups are kept in total.

The four default arrow keys are layout-independent across keyboard layouts. Hand-edited letter or punctuation overrides in `config.json` follow physical ANSI positions on macOS (`kVK_ANSI_*`) and OS virtual keys on Windows.

</details>

## Platform notes

### macOS

Tile requires **Accessibility** permission to move other apps' windows:

1. Open **System Settings ▸ Privacy & Security ▸ Accessibility** *(macOS 12 and earlier: System Preferences ▸ Security & Privacy ▸ Privacy ▸ Accessibility)*.
2. Enable **Tile**. Tile detects the grant automatically; no restart needed.

<details>
<summary>macOS troubleshooting</summary>

<br>

- **Tile isn't listed:** Click **+** and choose Tile, or click **Show Tile in Finder** in Settings and drag it in. (`cargo run` isn't bundled, so macOS may list Terminal instead.)
- **Enabled, but shortcuts do nothing after an update/rebuild:** Remove Tile with **−** and add it again.
- **Managed Macs:** Accessibility permissions may be locked by your organization.
- **Self-built unsigned apps:** Run `xattr -dr com.apple.quarantine /Applications/Tile.app`, or right-click **Tile.app** in Finder and choose **Open**.

</details>

### Windows

- **Selective keyboard hook:** Uses `RegisterHotKey` where Windows allows it and installs `WH_KEYBOARD_LL` only when needed (overriding `Win`+Arrow / `Win`+`Alt`+Arrow or tracking single-hold releases). By default, `Win`+`Shift`+Arrow, `Win`+`Ctrl`+`←`/`→`, and `AltGr` (`Ctrl`+`Alt`) stay untouched.
- **Automatic recovery:** Re-arms the hook and revalidates shortcuts automatically after sleep, unlock, or display wake.
- **Window compatibility:** Supports resizable custom-titlebar apps; skips child, tool, and hidden/cloaked windows. Moving elevated (administrator) windows requires running Tile elevated.

### Privacy

Tile's own code collects no telemetry, usage analytics, or remote crash reports; settings and logs stay local. See **[PRIVACY.md](PRIVACY.md)** for the full list of outbound connections (GitHub update checks and Windows WebView2 installer/runtime behavior), how the Windows keyboard hook and macOS Accessibility access work, and what is stored on disk.

### Logs and troubleshooting

Tile writes rotating logs (`tile.log`, `tile.1.log` … `tile.4.log`, ~1 MB each). Set `RUST_LOG=tile_app=debug,tile_platform=debug` before launching for verbose diagnostics.

| Platform | Config & data directory | Logs directory |
| --- | --- | --- |
| **Windows** | `%APPDATA%\Tile\Tile\config` | `%APPDATA%\Tile\Tile\data\logs` |
| **macOS** | `~/Library/Application Support/dev.Tile.Tile` | `~/Library/Application Support/dev.Tile.Tile/logs` |

<details>
<summary>When a window doesn't move</summary>

<br>

| Cause | What's happening & what to do |
| --- | --- |
| **Administrator window (Windows)** | Windows UIPI blocks normal-privilege apps from moving elevated windows (such as an admin PowerShell, Task Manager, or installers), returning `ERROR_ACCESS_DENIED`, and may block hotkeys while an elevated window has focus. Run Tile as administrator to manage elevated windows *(Windows' sign-in login item cannot launch elevated)*. |
| **macOS Accessibility grant missing or stale** | macOS requires **Accessibility** access to move other apps' windows, and an update or rebuild can leave a stale permission entry. Open **System Settings ▸ Privacy & Security ▸ Accessibility** and enable **Tile**; if it is already enabled, remove it with **−** and add it again. |
| **Unsupported or Tile's own window** | Tile skips child windows, tool windows (`WS_EX_TOOLWINDOW`), hidden or cloaked windows (`DWMWA_CLOAKED`), desktop shell windows (`Progman`/`WorkerW`), borderless Windows helpers lacking both `WS_CAPTION` and `WS_THICKFRAME`, non-standard macOS panels/sheets/dialogs, and Tile's own windows — falling back to the top movable window behind them, or doing nothing if none is open. Focus a standard, resizable app window. |
| **Non-resizable window, minimum size, or size increments** | Fixed-size windows (such as captioned non-resizable dialogs) or apps with minimum sizes or cell increments (such as terminals) can refuse resize changes or clamp the resulting frame. Tile leaves the window at the app's allowed size, keeps size-cycle progression intact for your next press, and horizontally recenters **Center Column** when width is clamped. |
| **macOS native Full Screen Space** | Windows in a native macOS Full Screen Space ignore desktop frame placement until they leave Full Screen, and some apps refuse or lag behind Tile's exit request. Exit Full Screen first (`⌃⌘F` or the green button), then trigger Tile. |
| **Window already in target slot** | When size cycling is disabled — or for non-cycling actions (**Maximize**, **Restore**), or when no other distinct cycle width remains — a window already within `1 pt` (macOS) or `1` physical `px` (Windows) of the target slot is a no-op (as is **Restore** with no saved pre-Tile frame, or a display move with no monitor in that direction). With default cycling enabled, pressing the same side/center shortcut again steps to the next width instead. |
| **Unavailable shortcut or blocked Windows hook** | A shortcut reserved by the OS (such as `Win+L`, `Ctrl+Alt+Delete`, or `F12` on Windows) or claimed by another app on macOS cannot be bound, and on Windows a blocked `WH_KEYBOARD_LL` hook disables intercepted chords until it recovers. Check **Settings ▸ Shortcuts** or the tray menu for warnings (*"Some shortcuts aren't working right now"*), test the action from the tray menu, or pick a different modifier. |

</details>

<details>
<summary>Tile didn't start at sign-in</summary>

<br>

Check `tile.log` for a `starting … via the OS login item` entry. On Windows, confirm **Start with Windows** is enabled in Tile and **Task Manager ▸ Startup apps**. Sleep/wake does not trigger login items.

</details>

<details>
<summary>Reporting Windows window-switching issues</summary>

<br>

Record the time, active app, whether both `Alt+Tab` and clicking another window fail, and whether quitting Tile restores switching. Save `tile.log` (and rotated logs) before they roll over and review them for private info before attaching. For a reproduction, launch Tile with `RUST_LOG=tile_app=debug,tile_platform=debug` to log 15-second keyboard-hook timing summaries (no typed text or window titles are recorded).

</details>

<details>
<summary>Uninstall</summary>

<br>

- **Windows:** Quit Tile from the tray, then uninstall via **Settings ▸ Apps ▸ Installed apps**.
- **macOS:** Turn off **Launch Tile at login** in Settings, quit Tile, and move it from **Applications** to Trash (or delete `~/Library/LaunchAgents/Tile.plist` if already removed).

Delete the directories above to remove saved settings and logs.

</details>

## Build from source

**Prerequisites:** stable [Rust](https://rustup.rs/), Node.js 20.19+ (or 22.12+), and either **VS C++ Build Tools + Windows SDK + WebView2** (Windows) or **Xcode Command Line Tools** (macOS).

```sh
cd apps/tile/ui && npm ci && cd ../../..
cargo test --workspace

cd apps/tile
./ui/node_modules/.bin/tauri dev
./ui/node_modules/.bin/tauri build --no-sign # add `--bundles nsis` on Windows for setup .exe only
```

Local checkouts build in isolated `Tile-Development` mode so they never touch an installed copy's settings or login item. See **[PRIVACY.md](PRIVACY.md)** for network connections, permissions, and local data, **[CONTRIBUTING.md](CONTRIBUTING.md)** for architecture, development builds, and CI checks, and **[DESIGN.md](DESIGN.md)** for the UI design system.

Released under the **[MIT License](LICENSE)**, © 2026 Filip Mares. UI typeface: [Allo](https://allo.joshpuckett.me) by Josh Puckett ([SIL OFL 1.1](apps/tile/ui/src/fonts/OFL.txt)).
