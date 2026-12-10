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
  <img alt="Animated demo of Tile's default keyboard loop: hold the base modifier (Control+Option on macOS, Win on Windows) and press Left three times to cycle two thirds, half, and third, press Up while still holding to compose a top-left third corner, press Up again to push past into Maximize, then press Down to restore the floating window." src="docs/assets/hero-light.webp" width="840">
</picture>

</div>

---

- **Four arrows, two modifiers** — Snap to halves and thirds, compose corners, center windows, and throw across displays without memorizing a dense keymap.
- **Native on macOS and Windows** — Pure Rust core with dedicated OS backends, smooth refresh-paced motion, and native coordinate units (`pt` on macOS, physical `px` on Windows).
- **Quiet by design** — Lives in your menu bar or system tray with a single compact Settings sheet and an interactive first-run welcome guide.

## Install

Download the latest build from **[Releases](https://github.com/filipmares/tile/releases)**:

| Platform | Package | Notes |
| --- | --- | --- |
| **macOS** | Universal `.dmg` (Apple Silicon & Intel) | Open and drag **Tile** into **Applications**. Release builds are signed and notarized. |
| **Windows** | `Tile_<version>_x64-setup.exe` | Per-user installer (no admin prompt); installs WebView2 if needed. The v0.11.2 release is Authenticode-signed; SmartScreen may still warn while the certificate builds reputation. |

Tile has no Dock or taskbar icon — look for it in your **menu bar** (macOS) or **system tray** (Windows). First launch opens an interactive welcome guide that walks through each shortcut live (reopen it anytime from the bottom of **Settings…**). **Launch Tile at login** / **Start with Windows** is enabled by default so shortcuts stay ready after a reboot.

> Want to compile yourself? Jump to [Build from source](#build-from-source).

## Shortcuts

The entire default keymap is **the four arrow keys across two configurable modifiers**:

| Platform | Move & size (`Base`) | Switch display (`Display`) |
| --- | --- | --- |
| **macOS** | <kbd>⌃</kbd> <kbd>⌥</kbd> (`Control`+`Option`) | <kbd>⌃</kbd> <kbd>⌥</kbd> <kbd>⌘</kbd> (`Control`+`Option`+`Command`) |
| **Windows** | <kbd>Win</kbd> | <kbd>Win</kbd> <kbd>Alt</kbd> |

Hold **`Base`** and press:

| Keys | Action |
| --- | --- |
| <kbd>←</kbd> <kbd>→</kbd> | **Left / Right** — press repeatedly to cycle `⅔ → ½ → ⅓` |
| <kbd>↑</kbd> | **Maximize** — keep holding and press <kbd>↑</kbd> again for **Center Column** (`⅔ → ½ → ⅓ → Maximize`) |
| <kbd>↓</kbd> | **Restore** window to its pre-Tile size and position |
| <kbd>←</kbd> / <kbd>→</kbd> then <kbd>↑</kbd> / <kbd>↓</kbd> | **Corner** — snap to top or bottom corner at the current width while keeping **`Base`** held |

Hold **`Display`** and press <kbd>←</kbd> <kbd>→</kbd> <kbd>↑</kbd> <kbd>↓</kbd> to move the window to an adjacent display while keeping its slot.

Every action is also clickable from the **menu bar / system tray** menu (`Left`, `Right`, `Center Column`, `Maximize`, `Restore`, and `Displays ▸ Left / Right / Above / Below`), applying to the window that was frontmost before the menu opened.

<sub>Defaults live in [`crates/tile-core/src/config.rs`](crates/tile-core/src/config.rs) (`BASE_MODIFIERS`, `DISPLAY_MODIFIERS`, `default_keys`). Per-app rules and drag-snapping are not built yet.</sub>

## How it works

### Repeat to cycle sizes

Pressing <kbd>←</kbd>, <kbd>→</kbd>, or a composed corner again steps through your enabled widths (`⅔ → ½ → ⅓` by default, with `¾` and `¼` optional in Settings). The cycle resets as soon as you switch windows, run a different action, or move the window yourself — and pressing **`Base`** + <kbd>↓</kbd> on a fresh hold always restores to where the window lived **before** Tile touched it (while keeping **`Base`** held after <kbd>←</kbd>/<kbd>→</kbd> steps vertically through corners instead).

<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/size-cycle-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/size-cycle-light.svg">
  <img alt="Size cycling diagram: repeating Left or Right arrow cycles a side pane through two thirds, half, and third before repeating; continuing to press Up while holding the base modifier steps from Maximize through a centered column at two thirds, half, and third before looping back to Maximize." src="docs/assets/size-cycle-light.svg" width="840">
</picture>
</div>

### Single-hold corners & center column

Corners are composed in one hold instead of requiring extra bindings. Hold **`Base`**, press <kbd>←</kbd> or <kbd>→</kbd> to pick a side and width, then press <kbd>↑</kbd> or <kbd>↓</kbd> to step along `Top ↔ Full ↔ Bottom`. While still holding **`Base`**:

- Pressing the **same side** cycles corner width; pressing the **opposite side** snaps full-height to the other side.
- Pushing <kbd>↑</kbd> past a top corner maximizes and enters the **Center Column** loop (`Maximize → ⅔ → ½ → ⅓`).
- Pushing <kbd>↓</kbd> past a bottom corner restores the window and ends composition.

<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/corner-composition-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/corner-composition-light.svg">
  <img alt="Corner composition state diagram: keep the base modifier held after pressing Left or Right arrow; Up and Down step vertically along Top corner, Full height, and Bottom corner while preserving width; pushing past top maximizes and enters Center Column, and pushing past bottom restores." src="docs/assets/corner-composition-light.svg" width="840">
</picture>
</div>

### Slot-preserving display moves

Display shortcuts follow your OS monitor layout (<kbd>←</kbd>/<kbd>→</kbd> side-by-side, <kbd>↑</kbd>/<kbd>↓</kbd> stacked, never wrapping). Tiled windows keep their exact slot on the target display, while floating windows map proportionally by work-area fractions so they stay cleanly inside bounds across mixed-DPI monitors (`pt` on macOS, physical `px` on Windows).

<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/assets/display-throws-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="docs/assets/display-throws-light.svg">
  <img alt="Moving between displays diagram: a tiled window moved from a 4K display to a 1080p display preserves its exact slot, while an unslotted floating window maps proportionally by work-area fractions across mixed DPI." src="docs/assets/display-throws-light.svg" width="840">
</picture>
</div>

## Settings

Everything lives in one compact sheet — no nested tabs:

| Section | What you can configure |
| --- | --- |
| **Shortcuts** | Toggle modifier keys for **Move & size** and **Switch display** (paired with `← ↑ ↓ →`). Live status dot reports shortcut readiness. |
| **Repeat press** | Toggle **Cycle window widths** and enable any subset of `¾`, `⅔`, `½`, `⅓`, `¼`. |
| **Spacing** | **Between** window gap and independent `T / B / L / R` screen-edge gaps (`pt` on macOS, `px` on Windows), plus **Skip top edge** and **Main display only**. |
| **System** | **Animate snaps** (refresh-paced ease-out, `40–1000 ms`, default `250 ms` macOS / `220 ms` Windows; redirects mid-flight) and **Launch Tile at login** / **Start with Windows**. |

The footer includes **Show welcome guide** and **Restore defaults** (with inline **Undo**).

<details>
<summary>Configuration file &amp; automatic recovery (<code>config.json</code>)</summary>

<br>

- Settings are stored in `config.json` with `"schemaVersion": 2` (v1 configs migrate automatically).
- Fields are validated individually, so a single mistyped hand-edit resets only that field.
- Unreadable files fall back to defaults, while files from a newer Tile version keep all recognized settings; in both cases, the original file is backed up beside it as `config.corrupt-<timestamp>.json` (up to five backups kept) and Settings notifies you once.
- Animation timing can also be edited directly:
  ```jsonc
  "animation": {
    "enabled": true,
    "durationMs": 220 // 250 on macOS; range 40–1000
  }
  ```

</details>

## Platform notes

### macOS

Tile needs **Accessibility** permission to move other apps' windows:

1. Open **System Settings ▸ Privacy & Security ▸ Accessibility** *(macOS 12 and earlier: System Preferences ▸ Security & Privacy ▸ Privacy ▸ Accessibility)* — not the top-level *Accessibility* display/pointer menu.
2. Enable **Tile**. Tile detects the grant automatically within a couple of seconds; no restart needed.

<details>
<summary>macOS permission &amp; unsigned build troubleshooting</summary>

<br>

- **Tile isn't listed:** Click **+** and choose Tile, or click **Show Tile in Finder** in Tile's settings and drag it into the list. (`cargo run` isn't an app bundle, so macOS may list Terminal instead.)
- **Listed and enabled, but shortcuts do nothing (after an update/rebuild):** Select Tile, remove it with **−**, and add it again.
- **Managed Macs:** Your organization may lock Accessibility permissions; contact your administrator.
- **Self-built unsigned apps:** Clear quarantine with `xattr -dr com.apple.quarantine /Applications/Tile.app`, or right-click **Tile.app** in Finder and choose **Open**. Official release builds are signed and notarized.

</details>

### Windows

- **Selective interception:** Tile uses `RegisterHotKey` wherever Windows allows it and installs a low-level keyboard hook (`WH_KEYBOARD_LL`) only when needed — overriding Aero Snap (`Win`+Arrow and `Win`+`Alt`+Arrow), distinguishing main vs. numpad Enter, or tracking single-hold releases. `Win`+`Shift`+Arrow and `Win`+`Ctrl`+`←`/`→` stay untouched, and `Ctrl`+`Alt` is avoided by default to preserve `AltGr` on international keyboards.
- **Automatic recovery:** If Windows drops the hook after sleep, lock, or display wake, Tile re-arms the hook and revalidates registered shortcuts automatically.
- **Window compatibility:** Resizable apps with custom title bars (such as the Copilot app) are supported; child, tool, and hidden/cloaked windows are skipped. Elevated (administrator) windows require running Tile elevated to move them.

### Logs and troubleshooting

Tile writes rotating UTF-8 logs (`tile.log`, `tile.1.log` … `tile.4.log`, ~1 MB each) with UTC timestamps, PID/thread IDs, startup mode (`--autostart`), hotkey route summaries, update events, orderly exits, and panic backtraces.

| Platform | Config & data directory | Logs directory |
| --- | --- | --- |
| **Windows** | `%APPDATA%\Tile\Tile\config` | `%APPDATA%\Tile\Tile\data\logs` |
| **macOS** | `~/Library/Application Support/dev.Tile.Tile` | `~/Library/Application Support/dev.Tile.Tile/logs` |

<sub>Development builds use `Tile-Development` instead of `Tile` so they never touch an installed copy's settings or login item. Set `RUST_LOG=tile_app=debug,tile_platform=debug` before launching for verbose logs.</sub>

<details>
<summary>Tile didn't start at sign-in</summary>

<br>

Check `tile.log` for a `starting … via the OS login item` entry. If it's absent on Windows, confirm **Start with Windows** is enabled in Tile and **Task Manager ▸ Startup apps**. Waking from sleep or hibernation does not trigger login items — Tile must already be running beforehand.

</details>

<details>
<summary>Reporting Windows Alt+Tab or window-switching issues</summary>

<br>

Note the incident time/timezone, the active app, whether both `Alt+Tab` and clicking another window fail, and whether quitting Tile restores switching. Preserve `tile.log` (and rotated logs from installed/development folders) promptly and review them for private info before attaching.

For a future repro, set `RUST_LOG=tile_app=debug,tile_platform=debug` **before launching** Tile. Debug logs emit non-blocking 15-second hook summaries (event/swallow counts, `alt_tab_swallowed`, max Tile handling vs. downstream `CallNextHookEx` microsecond timings, `sample_age_ms`, `tile_tagged`, and capture/recovery transitions — no typed text, key histories, or window titles). Summaries are queued best-effort (depth 8; drops are reported on the next emitted summary; shutdown does not block on writes).

</details>

<details>
<summary>Uninstall</summary>

<br>

- **Windows:** Quit Tile from the tray, then uninstall via **Settings ▸ Apps ▸ Installed apps** (removes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Tile`).
- **macOS:** Turn off **Launch Tile at login** in Settings, quit Tile, and move it from **Applications** to the Trash. If already removed, delete `~/Library/LaunchAgents/Tile.plist`.

Settings and logs are preserved across reinstalls. Delete the directories in the table above to remove all local state.

</details>

## Build from source

**Prerequisites:** stable [Rust](https://rustup.rs/), Node.js 18+, plus **VS C++ Build Tools + Windows SDK + WebView2** (Windows) or **Xcode Command Line Tools** (macOS).

```sh
# 1. Install frontend dependencies
cd apps/tile/ui && npm ci && cd ../../..

# 2. Build and run unit tests
cargo build --workspace --release
cargo test --workspace

# 3. Run in development (hot-reloading UI) or bundle installers
cd apps/tile
./ui/node_modules/.bin/tauri dev
./ui/node_modules/.bin/tauri build # add `--bundles nsis` on Windows for setup .exe only
```

<details>
<summary>Development builds, cross-checking &amp; live desktop smoke tests</summary>

<br>

- **Isolated development builds:** Local builds default to development mode (separate `Tile-Development` config directory, never mutating the OS login item, labeled *(Development)* in tray/Settings). Only CI releases set `TILE_BUILD_KIND=installed` (see [`apps/tile/src/build_kind.rs`](apps/tile/src/build_kind.rs)).
- **Cross-check macOS from Windows/Linux:**
  ```sh
  rustup target add aarch64-apple-darwin
  cargo clippy -p tile-platform --target aarch64-apple-darwin --all-targets -- -D warnings
  ```
- **Live desktop examples** *(deliberately manipulate real windows/input)*:
  ```sh
  cargo run --example live_smoke -p tile-platform
  cargo run --example live_hotkey -p tile-platform
  ```
- **Verbose local Windows logs (PowerShell):**
  ```powershell
  $env:RUST_LOG = "tile_app=debug,tile_platform=debug"
  Set-Location apps\tile
  .\ui\node_modules\.bin\tauri dev
  ```

</details>

## Architecture

Tile separates pure logic from OS integration across three crates with a strict dependency direction:

```mermaid
flowchart TD
    app["apps/tile<br/>(Tauri v2 shell + Vite UI)"]
    platform["crates/tile-platform<br/>(Windows / macOS backends + fallback)"]
    core["crates/tile-core<br/>(pure geometry, actions, config)"]

    app --> platform
    app --> core
    platform --> core
```

- **`crates/tile-core`** — Pure, platform-independent geometry, actions, hotkey definitions, config schema, and `Engine` (unit-tested on Linux, macOS, and Windows).
- **`crates/tile-platform`** — Trait-isolated macOS and Windows window/hotkey backends plus an `unsupported` fallback.
- **`apps/tile`** — Thin [Tauri v2](https://v2.tauri.app/) shell + vanilla TypeScript/Vite UI. See [`DESIGN.md`](DESIGN.md) for the dual-platform design system and brand tokens.

## Contributing & License

Contributions are welcome — see **[CONTRIBUTING.md](CONTRIBUTING.md)** for repo conventions and CI checks ([`.github/workflows/ci.yml`](.github/workflows/ci.yml)).

Released under the **[MIT License](LICENSE)**, © 2026 Filip Mares.
