---
name: Tile
description: Keyboard-driven window management for macOS and Windows — calm monochrome chrome, native platform craft, and a single Morning Peach Prism jewel.
colors:
  mac-shell-bg: "#e8e7e3"
  mac-shell-bg-dark: "#0e1014"
  mac-pane-bg: "#ffffff"
  mac-pane-bg-dark: "#15181e"
  mac-ink: "#181d16"
  mac-ink-dark: "#f2f4f7"
  mac-ink-2: "#525750"
  mac-ink-2-dark: "#a0a7b4"
  mac-ink-3: "#6c706a"
  mac-ink-3-dark: "#878f9c"
  mac-cta-bg: "#181d16"
  mac-cta-fg: "#f5f5f4"
  mac-cta-bg-dark: "#f5f5f4"
  mac-cta-fg-dark: "#101215"
  mac-accent: "#007aff"
  mac-accent-dark: "#0a84ff"
  mac-focus: "#007aff"
  mac-focus-dark: "#3898ff"
  win-shell-solid: "#f3f3f3"
  win-shell-solid-dark: "#202022"
  win-pane-bg: "rgba(255, 255, 255, 0.88)"
  win-pane-bg-dark: "rgba(255, 255, 255, 0.052)"
  win-dialog-bg: "#ffffff"
  win-dialog-bg-dark: "#2c2c2e"
  win-ink: "#1a1a1a"
  win-ink-dark: "#ffffff"
  win-ink-2: "#5a5a5a"
  win-ink-2-dark: "#b4b7be"
  win-ink-3: "#6c6c6c"
  win-ink-3-dark: "#92969f"
  win-accent: "#005fb8"
  win-accent-fg: "#ffffff"
  win-accent-dark: "#60cdff"
  win-accent-fg-dark: "#001a2e"
  emerald: "#0f9f6e"
  emerald-dark: "#34d399"
  amber: "#d97706"
  amber-dark: "#fbbf24"
  coral: "#c42b1c"
  coral-dark: "#f87171"
  danger: "#b42318"
  danger-dark: "#f87171"
  prism-peach: "#ff8a65"
  prism-orchid: "#e879f9"
  prism-indigo: "#6366f1"
  prism-warm-glow: "#fde047"
  prism-cool-caustic: "#67e8f9"
typography:
  sans-mac:
    fontFamily: "\"Allo\", -apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", \"Helvetica Neue\", Arial, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.45
  sans-win:
    fontFamily: "\"Allo\", \"Segoe UI Variable Text\", \"Segoe UI Variable\", \"Segoe UI\", system-ui, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.45
  mono-mac:
    fontFamily: "\"JetBrains Mono\", \"Cascadia Mono\", ui-monospace, \"SF Mono\", Menlo, Consolas, monospace"
    fontSize: "12px"
    fontWeight: 520
    fontFeature: "tabular-nums"
  mono-win:
    fontFamily: "\"Cascadia Mono\", \"JetBrains Mono\", Consolas, monospace"
    fontSize: "12px"
    fontWeight: 520
    fontFeature: "tabular-nums"
  about-name:
    fontSize: "20px"
    fontWeight: 600
    lineHeight: 1.15
    letterSpacing: "-0.025em"
  updates-title:
    fontSize: "18px"
    fontWeight: 600
    lineHeight: 1.2
    letterSpacing: "-0.02em"
  slide-line:
    fontSize: "15.5px"
    fontWeight: 600
    letterSpacing: "-0.015em"
  row-label:
    fontSize: "13px"
    fontWeight: 500
  group-label:
    fontSize: "11px"
    fontWeight: 500
    letterSpacing: "0.005em"
rounded:
  mac-pane: "12px"
  mac-track: "9px"
  mac-well: "8px"
  mac-keycap: "6.5px"
  mac-button: "999px"
  win-pane: "6px"
  win-track: "5px"
  win-control: "4px"
spacing:
  shell-padding: "14px 14px 12px"
  pane-padding: "9px 12px"
  group-gap: "9px"
  row-gap: "8px"
  card-padding: "28px 26px 24px"
  welcome-padding: "20px 22px 18px"
components:
  inset-pane-mac:
    backgroundColor: "{colors.mac-pane-bg}"
    rounded: "{rounded.mac-pane}"
    padding: "{spacing.pane-padding}"
  inset-pane-win:
    backgroundColor: "{colors.win-pane-bg}"
    rounded: "{rounded.win-pane}"
    padding: "{spacing.pane-padding}"
  button-primary-mac:
    backgroundColor: "{colors.mac-cta-bg}"
    textColor: "{colors.mac-cta-fg}"
    rounded: "{rounded.mac-button}"
  button-primary-win:
    backgroundColor: "{colors.win-accent}"
    textColor: "{colors.win-accent-fg}"
    rounded: "{rounded.win-control}"
  keycap-toggle-mac:
    rounded: "{rounded.mac-keycap}"
    height: "25px"
  keycap-toggle-win:
    rounded: "{rounded.win-control}"
    height: "24px"
  toggle-switch-mac:
    width: "32px"
    height: "18px"
    rounded: "{rounded.mac-button}"
  toggle-switch-win:
    width: "38px"
    height: "19px"
    rounded: "{rounded.mac-button}"
  jewel-mark-about:
    width: "56px"
    height: "56px"
  jewel-mark-updates:
    width: "48px"
    height: "48px"
  jewel-mark-welcome:
    width: "28px"
    height: "28px"
---

# Design System: Tile

## Overview

**Creative North Star: "Calm Monochrome Chrome, One Prism Jewel"**

Tile's UI is monochrome, tactile, and native to its host OS (`html[data-os="mac"]` by default; `html[data-os="win"]` set at boot in `apps/tile/ui/src/main.ts`), following `@media (prefers-color-scheme: dark)` automatically with no manual theme toggle. All brand color lives in the **Morning Peach Prism** app icon; everywhere else, color is strictly functional.

### Key Characteristics

- Dual-platform native craft via `data-os="mac"` (specular inset panes, frosted caps, pill buttons) and `data-os="win"` (Fluent 2 Mica gradients, `6px` cards, `4px` sculpted controls, WinUI 3 hollow-OFF `ToggleSwitch`es).
- Single-jewel brand discipline: Morning Peach Prism carries all brand color, rendered directly on `<img>` without CSS corner clipping and grounded by alpha-conforming warm-violet drop shadows.
- Bundled [Allo](https://allo.joshpuckett.me) variable sans (`AlloVariableFriendly.woff2`, SIL OFL 1.1) with native system fallbacks and tabular monospace.
- Platform-accurate geometry units: points (`pt`) on macOS and physical pixels (`px`) on Windows.
- `6px` semantic LED dots (`emerald`, `amber`, `coral`, `accent`, `muted`) with subtle halos for live state.
- All transitions and animations live inside `@media (prefers-reduced-motion: no-preference)`.

## Brand Identity: Morning Peach Prism

The superellipse squircle mark shows Tile's signature three-slot layout over a peach → orchid → indigo prism bed: an elevated porcelain left `½`, warm-white top-right `¼`, and frosted ghost bottom-right `¼` (rendered as a monochrome template glyph in the macOS menu bar and the full-color `128×128` mark in the Windows system tray).

- **Jewel framing:** Render the PNG directly on `<img>` at `56×56` (`.about__mark`), `48×48` (`.updates__mark`), and `28×28` (`.welcome__mark`). Never clip with CSS `border-radius`, outer bezels, or `box-shadow`; apply depth solely via alpha-conforming `filter: var(--jewel-shadow)` / `var(--jewel-shadow-sm)`.

## Colors

Canonical CSS custom properties live in `apps/tile/ui/src/styles.css` (mirrored in the YAML frontmatter above): macOS (`data-os="mac"`) pairs warm paper (`#e8e7e3`) / obsidian (`#0e1014`) shells with specular inset panes (`--pane-bg`), while Windows 11 (`html[data-os="win"]`) uses Fluent 2 Mica-tinted gradient shells, translucent cards, and beveled controls (`--win-ctrl`, `--win-ctrl-bottom`). Destructive buttons use `--danger` text and `--danger-tint` hover fills — never solid red.

**The Single-Jewel Rule.** The Morning Peach Prism app mark is the only multi-colour object in UI chrome. Chrome stays calm and monochrome; accents stay native; semantic tints appear only on quiet status strips and 6px LEDs. The sole intentional exception is `--stage-wall` inside `#welcome`'s miniature desktop wallpaper preview.

**The Platform CTA Rule.** On macOS, primary buttons use high-contrast monochrome ink (`--cta-bg`) while `--accent` is reserved for live controls. On Windows 11, primary buttons use Fluent accent (`#005fb8` Light / `#60cdff` Dark) to match native WinUI 3 controls.

**The Semantic LED Rule.** Live state uses 6px circular LED dots with subtle `color-mix` halos (`emerald` = active, `amber` = attention/update, `coral` = error, `accent` = busy with `.led--pulse`, `muted` = idle) instead of noisy badges.

## Typography

**The Typeface Rule.** Tile bundles [Allo](https://allo.joshpuckett.me) by Josh Puckett (`apps/tile/ui/src/fonts/AlloVariableFriendly.woff2`, SIL OFL 1.1) as its primary UI sans face (`--font-sans`), with variable weight (`100–900`) and automatic optical sizing (`9–32`) at Friendly roundness (`50`), falling back to OS-native sans faces. Monospace controls and technical readouts stay on platform-native monospace (`--font-mono`).

**The Tabular Figures Rule.** Every live numeric readout, gap well, millisecond value, version tag, fraction pill, and keycap uses `font-variant-numeric: tabular-nums` so layout geometry never twitches.

**The Platform Coordinate Unit Rule.** Tile geometry uses points (`pt`) on macOS and physical pixels (`px`) on Windows (`#gap-unit` in `settings.ts`). UI labels and documentation must reflect platform-native units and never claim backend distances are universally `"px"`.

## Layout & Window Sizing

Window bounds live in `apps/tile/src/window.rs` with single-column layouts in `apps/tile/ui/src/styles.css`:

- **Settings (`520 × 560`, min `440 × 460`, resizable):** Four inset panes (`9px` gap):
  1. **Shortcuts** — `Move & size` and `Switch display` modifier keycap strips + `+` + fixed arrow chip (`← ↑ ↓ →`), plus the composed-gesture footnote.
  2. **Repeat press** — `Cycle window widths` toggle + inline fraction pills (`3/4`, `2/3`, `1/2`, `1/3`, `1/4`).
  3. **Spacing** — `Between` numeric well (`pt` / `px`) and joined `T / B / L / R` edge-gap pill.
  4. **System** — `Animate snaps` toggle with `40–1000 ms` hairline slider, login-item toggle, and mono version tag.
  - Bottom-aligned footer with `Show welcome guide` and `Restore defaults` (plus `Undo`). Wraps cleanly below `460px`.
- **Welcome (`520 × 560`, min `460 × 500`, resizable):** Centered card (`width: min(100%, 484px)`) with `28px` lockup, live `138px` multi-display `.stage` preview, shortcut slide deck, reserved `34px` note slot (preventing layout jumps), progress dots, and `Skip guide`. Stays unfocused while proving global shortcuts on the real window behind it, taking focus only on the closing slide or `Esc` rescue.
- **About (`420 × 420`, fixed)** & **Software Update (`420 × 460`, min `380 × 380`, fixed):** Centered single-jewel cards (`width: min(100%, 356px)`) with version readout, status/release notes, and full-width actions.

## Elevation & Depth

- macOS uses specular top highlights and grounded contact shadows (`--pane-shadow`, `--recessed-inset`, `--pill-shadow`); Windows 11 uses crisp `1px` perimeter card bevels and bottom-weighted control borders; modal dialogs float over a `4px` blurred backdrop using `var(--pane-shadow)` plus `0 20px 44px -14px rgba(0, 0, 0, 0.35)`.

## Shapes

- macOS uses `12px` panes, `9px` tracks, `6.5px` keycaps, and `999px` pill buttons/switches. Windows uses `6px` cards, `5px` tracks, `4px` beveled buttons/keycaps/wells, and `999px` hollow-OFF WinUI 3 switches.

## Components

- **Keycaps & pills:** Active Windows keycaps and size pills draw a `2px` bottom accent bar (`::after`). When only one modifier remains active in a group, it stays disabled at full opacity with a `3.5px` lock dot (`.keycap-toggle__lock`).
- **Sliders & wells:** `.slider-wrap--disabled` fades uniformly (`opacity: 0.45`). Numeric spin buttons are suppressed; `:focus-visible` uses a `2px solid var(--focus)` ring (`outline-offset: -2px` inside wells, `2px` elsewhere).
- **Motion & high contrast:** Gate transitions and `animation` usage inside `@media (prefers-reduced-motion: no-preference)`. Preserve `@media (forced-colors: active)` native checkbox rendering on `.toggle-switch`.

## Do's and Don'ts

- **Do** author surfaces, inks, borders, and accents from `apps/tile/ui/src/styles.css` tokens, keeping `data-os="mac"`, `data-os="win"`, Light, and Dark in sync.
- **Do** render the Morning Peach Prism icon directly on `<img>` (`.about__mark`, `.updates__mark`, `.welcome__mark`) with `filter: var(--jewel-shadow)` / `var(--jewel-shadow-sm)`.
- **Do** express backend-native spacing distances in platform-accurate units (`pt` on macOS, `px` on Windows) with `tabular-nums`.
- **Do** keep transitions and animations inside `@media (prefers-reduced-motion: no-preference)` and preserve `:focus-visible` and `@media (forced-colors: active)` support.
- **Don't** add brand gradients or decorative colors to UI chrome outside the app mark (`--stage-wall` in `#welcome` is the sole exception), or clip the app mark with CSS `border-radius`.
- **Don't** add extra webfonts beyond bundled Allo or external icon packs, use solid-red destructive fills, call backend distances universally `"px"`, or let state changes shift layout.

