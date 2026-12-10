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
- Unreadable files, partially invalid files, or files from a newer Tile version back up the original as `config.corrupt-<timestamp>.json` (up to five kept) and notify you once in Settings; if backup fails, Tile skips saving for that session to preserve your file.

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

### Logs and troubleshooting

Tile writes rotating logs (`tile.log`, `tile.1.log` … `tile.4.log`, ~1 MB each). Set `RUST_LOG=tile_app=debug,tile_platform=debug` before launching for verbose diagnostics.

| Platform | Config & data directory | Logs directory |
| --- | --- | --- |
| **Windows** | `%APPDATA%\Tile\Tile\config` | `%APPDATA%\Tile\Tile\data\logs` |
| **macOS** | `~/Library/Application Support/dev.Tile.Tile` | `~/Library/Application Support/dev.Tile.Tile/logs` |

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

Local checkouts build in isolated `Tile-Development` mode so they never touch an installed copy's settings or login item. See **[CONTRIBUTING.md](CONTRIBUTING.md)** for architecture, development builds, and CI checks, and **[DESIGN.md](DESIGN.md)** for the UI design system.

Released under the **[MIT License](LICENSE)**, © 2026 Filip Mares.
