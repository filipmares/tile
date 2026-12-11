# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

Recorded as `web` because every Tile surface is a webview (vanilla TypeScript + Vite inside a Tauri v2 shell). Tile is a native desktop utility for macOS 10.15+ and Windows — real OS windows, keyboard focus, and menu-bar/tray behavior, not a website.

## Users

Keyboard-first power users on macOS and Windows who want the same muscle memory on both desks. Tile teaches *its* keymap once on first run and then stays out of the way.

## Product Purpose

Move, size, and throw the focused window with a single keyboard chord across macOS and Windows. Success is invisibility: users expect windows to land where they pressed without thinking about the tool.

## Positioning

**The press-again size cycle.** Instead of dozens of grid bindings, Tile uses the four arrows across two configurable modifiers (**Base modifier** for placement, **Display modifier** for monitor throws) and folds fractional widths (`¾`, `⅔`, `½`, `⅓`, `¼`) into repeat presses plus single-hold corner and center-column composition. Future work must not spread fractional sizes back across separate bindings.

## Operating Context

- **Tray-only, no persistent main window.** Lives in the menu bar (macOS) or system tray (Windows), exposing all nine actions and Settings.
- **Four windows:** Settings, Welcome, About, and Software Update (`apps/tile/src/window.rs`). Tile ignores its own windows when placing, so shortcuts move the window behind them.
- **Mixed-DPI multi-monitor.** Placement uses fractions of each display's native work area (`pt` on macOS, physical `px` on Windows).
- **OS constraints.** macOS requires Accessibility permission; Windows uses `RegisterHotKey` plus a selective low-level hook (`WH_KEYBOARD_LL`, re-armed automatically on wake/unlock) and cannot move elevated windows unless Tile runs elevated.
- **Immediate, resilient settings.** Controls save immediately with inline error feedback, **Restore defaults** offers **Undo**, unreadable or partially invalid `config.json` files are backed up as `config.corrupt-<timestamp>.json` with exact reset fields reported in Settings (skipping saves for that session if backup fails), and newer-schema files (`v<N>`) stay untouched on disk until settings are changed, backing up to `config.v<N>-backup-<timestamp>.json` first (refusing the save if backup fails).

## Capabilities and Constraints

- See [`README.md`](README.md) and [`crates/tile-core/src/config.rs`](crates/tile-core/src/config.rs) (`BASE_MODIFIERS`, `DISPLAY_MODIFIERS`, `default_keys`) for exact bindings and cycle rules.
- Settings exposes modifier toggles for **Move & size** and **Switch display** (paired with the four arrows); `Center Column` is unbound by default and reached via `Base + ↑, ↑` or the tray menu (per-action key overrides exist only in `config.json`).
- Refresh-paced snap animation (`40–1000 ms`, capped at 45 fps on macOS) is toggled in `Settings ▸ System` (`Animate snaps`).
- Layered workspace: pure `tile-core`, trait-isolated `tile-platform`, thin Tauri shell `apps/tile`.
- Development builds isolate settings (`Tile-Development`), never touch the OS login item, and label themselves *(Development)*.
- **Not built:** per-app rules and drag-snapping.

## Brand Commitments

- Name: **Tile** (icons in `apps/tile/icons`, design tokens in [`DESIGN.md`](DESIGN.md)).
- Voice: plain, specific, and unembellished — state what works, name what does not, never invent marketing claims, user counts, or benchmarks.
- License: MIT.

## Evidence on Hand

- [`README.md`](README.md), [`GLOSSARY.md`](GLOSSARY.md), and [`docs/adr/0001-minimal-keymap-and-size-cycling.md`](docs/adr/0001-minimal-keymap-and-size-cycling.md).
- [`CONTRIBUTING.md`](CONTRIBUTING.md), [`docs/RELEASING.md`](docs/RELEASING.md), and `.github/workflows/ci.yml`.
- GitHub Releases ship a signed/notarized macOS `.dmg` and a Windows NSIS installer (Authenticode-signed when Windows signing is configured).

## Product Principles

1. **Only what actually works ships.** Never expose broken or unimplemented actions.
2. **The keymap stays small.** New capability arrives via repeat, cycle, or composition — not extra bindings.
3. **Tile stays out of the way.** Tray-only, no persistent Dock/taskbar icon or main window.
4. **Same product on both desks.** Platform differences exist only where the OS requires them.
5. **Prove, don't explain.** Let the user press the real keys and see the real result.

## Accessibility & Inclusion

- Motion is optional (`Animate snaps` toggle in Settings, and all UI transitions sit inside `@media (prefers-reduced-motion: no-preference)`).
- Every surface is operable via keyboard with visible `:focus-visible` focus rings and `@media (forced-colors: active)` support.
