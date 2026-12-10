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
    fontFamily: "-apple-system, BlinkMacSystemFont, \"SF Pro Text\", \"Segoe UI\", \"Helvetica Neue\", Arial, sans-serif"
    fontSize: "14px"
    fontWeight: 400
    lineHeight: 1.45
  sans-win:
    fontFamily: "\"Segoe UI Variable Text\", \"Segoe UI Variable\", \"Segoe UI\", system-ui, sans-serif"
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

Tile's job is to place windows with zero friction, and its interface's job is to feel like a tactile hardware instrument native to the operating system it runs on. The chrome is intentionally monochrome and quiet — warm paper and specular white panes on macOS Light, deep obsidian on macOS Dark, Mica-tinted surfaces and crisp beveled Fluent 2 controls on Windows 11 — so that every window opens cleanly, reads in a glance, and gets out of the way.

All brand colour is concentrated into a single chromatic focal point: the **Morning Peach Prism** app icon. Everywhere else, colour is strictly functional — native platform accents for active controls and focus rings, plus 6px semantic LED dots for live state.

The UI switches its surface grammar automatically via `html[data-os="mac"]` (default) and `html[data-os="win"]` (set at boot in `apps/tile/ui/src/main.ts`), and follows the host theme automatically via `@media (prefers-color-scheme: dark)` with no manual theme toggle.

**Key Characteristics:**

- **Dual-platform native craft:** macOS uses warm paper / obsidian shells, 12px specular inset panes, recessed tracks, frosted glass arrow chips, pill buttons, and calm switches; Windows 11 uses Fluent 2 Mica-tinted gradient shells, 6px Settings cards, 4px sculpted keycaps with a 2px bottom accent bar, 4px beveled buttons, and authentic WinUI 3 hollow-OFF ToggleSwitches.
- **Single-jewel brand discipline:** The Morning Peach Prism superellipse mark carries all brand chromaticity, framed without CSS corner clipping so its native continuous squircle silhouette floats cleanly over both light and dark panes.
- **Tactile precision:** Grouped chord rows, recessed modifier tracks, inline lock dots on the last active modifier, joined `T/B/L/R` edge wells in tabular monospace, and hairline sliders.
- **Semantic LED language:** 6px dots with soft halos (`emerald`, `amber`, `coral`, `accent`, `muted`) report live shortcut readiness, updates, and warnings without shouting.
- **Platform-accurate geometry units:** Spacing values use native backend coordinate units — **points (`pt`) on macOS** and **physical pixels (`px`) on Windows** — set dynamically at runtime so labels never misrepresent native geometry.
- **Honest motion:** Every transition and animation is guarded by `@media (prefers-reduced-motion: no-preference)`.

## Brand Identity: Morning Peach Prism

Tile's mark is the **Morning Peach Prism** (`Porcelain + Ghost · Classic ½ + ¼ + ¼`): a luminous continuous superellipse squircle showing Tile's signature three-tile layout.

- **Spectrum Bed:** Diagonal gradient from warm peach (`#ff8a65`) through orchid (`#e879f9`) to electric indigo (`#6366f1`), enriched by a top-left warm radial glow (`#fde047` / `#fb923c`), a bottom-right cool caustic (`#67e8f9` / `#60a5fa`), a subtle white top highlight, and a translucent specular inner squircle rim (`#ffffff` 65% → 14% → 30%).
- **Tile Layout:**
  - Elevated **porcelain left `½`** (`#ffffff → #faf5ff → #e9dbfc`, soft white rim).
  - Active **warm-white top-right `¼`** (`#ffffff → #fffbf2 → #ffe7cc`, crisp white rim).
  - Frosted translucent **bottom-right `¼` ghost slot** (`#ffffff` 54% → `#f3e8ff` 26%, crisp white outline) representing the next placement slot.
- **Monochrome Menu Bar / Tray Template:** Solid left `½` + solid top-right `¼` + outlined bottom-right `¼`, preserving silhouette recognition at small tray sizes without colour.
- **UI Jewel Framing:** Rendered directly on `<img>` at `56×56` on About (`.about__mark`), `48×48` on Software Update (`.updates__mark`), and `28×28` on Welcome (`.welcome__mark`). Never apply CSS `border-radius`, outer bezel boxes, or `box-shadow` to the jewel `<img>` — the PNG asset already defines its continuous superellipse alpha corners. Ambient depth comes solely from alpha-conforming `filter: var(--jewel-shadow)` / `var(--jewel-shadow-sm)`.

## Colors

Every CSS custom property is defined in `apps/tile/ui/src/styles.css`. Surfaces and inks adapt by both OS (`data-os="mac"` vs `data-os="win"`) and colour scheme (`light` vs `dark`).

### macOS (`data-os="mac"`, default)

| Token | Light | Dark | Role |
| --- | --- | --- | --- |
| `--shell-bg` / `--shell-solid` | `#e8e7e3` | `#0e1014` | Warm paper / Obsidian window shell |
| `--pane-bg` | `#ffffff` | `#15181e` | Specular floating inset panes and cards |
| `--recessed` | `rgba(24, 29, 22, 0.055)` | `rgba(255, 255, 255, 0.055)` | Secondary buttons, tracks, number wells, notes |
| `--recessed-strong` | `rgba(24, 29, 22, 0.09)` | `rgba(255, 255, 255, 0.095)` | Inactive slider/progress tracks and progress dots |
| `--recessed-hover` | `rgba(24, 29, 22, 0.11)` | `rgba(255, 255, 255, 0.115)` | Hover fill for recessed buttons |
| `--pill-active-bg` | `#ffffff` | `rgba(255, 255, 255, 0.155)` | Active modifier keycaps, size pills, welcome keys |
| `--ink` | `#181d16` | `#f2f4f7` | Primary text |
| `--ink-2` | `#525750` | `#a0a7b4` | Secondary labels, descriptions, readouts |
| `--ink-3` | `#6c706a` | `#878f9c` | Inactive keycaps, units, version metadata |
| `--hairline` | `rgba(24, 29, 22, 0.085)` | `rgba(255, 255, 255, 0.075)` | Internal row and edge-well dividers |
| `--cta-bg` / `--cta-fg` | `#181d16` / `#f5f5f4` | `#f5f5f4` / `#101215` | High-contrast monochrome primary CTA (`--cta-hover`: `#2c3329` / `#ffffff`) |
| `--accent` / `--accent-fg` | `#007aff` / `#ffffff` | `#0a84ff` / `#ffffff` | Active switches, slider/progress fill, link underlines |
| `--focus` | `#007aff` | `#3898ff` | `:focus-visible` 2px focus ring |
| `--switch-off` / `--switch-thumb` | `rgba(24, 29, 22, 0.48)` / `#ffffff` | `rgba(255, 255, 255, 0.3)` / `#ffffff` | macOS switch track (OFF) and thumb |

### Windows 11 Fluent 2 (`html[data-os="win"]`)

| Token | Light | Dark | Role |
| --- | --- | --- | --- |
| `--shell-bg` | `linear-gradient(160deg, #eff2f7 0%, #f3f3f3 48%, #f1f0f5 100%)` | `linear-gradient(160deg, #1d2026 0%, #202022 50%, #1e1e23 100%)` | Mica-tinted backdrop gradient |
| `--shell-solid` | `#f3f3f3` | `#202022` | Solid backdrop fallback & slider thumb ring |
| `--pane-bg` | `rgba(255, 255, 255, 0.88)` | `rgba(255, 255, 255, 0.052)` | Translucent Fluent Settings cards |
| `--dialog-bg` | `#ffffff` | `#2c2c2e` | Solid opaque background for `<dialog>` overlays |
| `--win-track` | `rgba(0, 0, 0, 0.048)` | `rgba(0, 0, 0, 0.24)` | Recessed modifier/size tracks, wells, status pills |
| `--win-card-border` | `rgba(0, 0, 0, 0.06)` | `rgba(255, 255, 255, 0.06)` | Subtle border on tracks, wells, and notes |
| `--win-ctrl` / `--win-ctrl-hover` | `rgba(255, 255, 255, 0.92)` / `rgba(255, 255, 255, 1)` | `rgba(255, 255, 255, 0.068)` / `rgba(255, 255, 255, 0.105)` | Sculpted control fill and hover fill |
| `--win-ctrl-border` / `--win-ctrl-bottom` | `rgba(0, 0, 0, 0.075)` / `rgba(0, 0, 0, 0.18)` | `rgba(255, 255, 255, 0.085)` / `rgba(255, 255, 255, 0.12)` | Fluent top/side border and stronger bottom bevel |
| `--win-sw-stroke` | `rgba(0, 0, 0, 0.48)` | `rgba(255, 255, 255, 0.54)` | WinUI 3 hollow-OFF ToggleSwitch stroke |
| `--ink` / `--ink-2` / `--ink-3` | `#1a1a1a` / `#5a5a5a` / `#6c6c6c` | `#ffffff` / `#b4b7be` / `#92969f` | Three-tier text hierarchy |
| `--hairline` | `rgba(0, 0, 0, 0.072)` | `rgba(255, 255, 255, 0.07)` | Internal dividers |
| `--accent` / `--accent-fg` | `#005fb8` / `#ffffff` | `#60cdff` / `#001a2e` | Fluent accent (switches, keycap indicator bar, slider) |
| `--cta-bg` / `--cta-fg` / `--cta-hover` | `#005fb8` / `#ffffff` / `#0055a5` | `#60cdff` / `#001a2e` / `#7ad5ff` | Fluent primary CTA |
| `--focus` | `#005fb8` | `#60cdff` | `:focus-visible` 2px focus ring |

### Shared Semantic & Stage Tokens

| Token | Light | Dark | Role |
| --- | --- | --- | --- |
| `--emerald` | `#0f9f6e` | `#34d399` | Active shortcuts LED, completed walkthrough steps, stage tray pip |
| `--amber` / `--amber-tint` | `#d97706` / `rgba(217, 119, 6, 0.11)` | `#fbbf24` / `rgba(251, 191, 36, 0.12)` | Caution/update-available LED, warning strip, refused stage pane border |
| `--coral` | `#c42b1c` | `#f87171` | Error LED and error strip pip |
| `--danger` / `--danger-tint` | `#b42318` / `rgba(180, 35, 24, 0.09)` | `#f87171` / `rgba(248, 113, 113, 0.14)` | Destructive text, danger button hover tint, error strip fill |
| `--stage-wall` | `radial-gradient(circle at 22% 18%, rgba(99, 102, 241, 0.24), transparent 56%), radial-gradient(circle at 80% 82%, rgba(56, 189, 248, 0.20), transparent 56%), linear-gradient(135deg, #dfe4ef 0%, #e7e5e0 100%)` | `radial-gradient(circle at 22% 18%, rgba(99, 102, 241, 0.30), transparent 56%), radial-gradient(circle at 80% 82%, rgba(56, 189, 248, 0.22), transparent 56%), linear-gradient(135deg, #10131a 0%, #171b24 100%)` | Miniature desktop wallpaper inside `#welcome`'s live monitor preview |
| `--stage-glass` / `--stage-glass-border` | `rgba(255, 255, 255, 0.78)` / `rgba(24, 29, 22, 0.14)` | `rgba(255, 255, 255, 0.11)` / `rgba(255, 255, 255, 0.18)` | Frosted miniature window pane on the Welcome stage |
| `--stage-ghost-border` / `--stage-ghost-bg` | `rgba(24, 29, 22, 0.36)` / `rgba(24, 29, 22, 0.04)` | `rgba(255, 255, 255, 0.52)` / `rgba(255, 255, 255, 0.06)` | Dashed snap-target preview inside the Welcome stage |

### Named Color Rules

**The Single-Jewel Rule.** The Morning Peach Prism app mark is the only multi-colour object in UI chrome. Chrome stays monochrome; accents stay native; semantic tints appear only on quiet status strips and 6px LEDs. The sole intentional exception is `--stage-wall` inside `#welcome`'s miniature monitor preview, which depicts a soft indigo/cyan desktop wallpaper behind the frosted moving window pane rather than UI chrome.

**The Platform CTA Rule.** On macOS, primary buttons use high-contrast monochrome ink (`--cta-bg` `#181d16` Light / `#f5f5f4` Dark) so the shell remains calm and paper-like while `--accent` is reserved for live controls (switches, sliders, progress). On Windows 11, primary buttons use Fluent accent (`#005fb8` Light / `#60cdff` Dark) to match native WinUI 3 dialogs and Settings pages.

**The Semantic LED Rule.** Status indicators use 6px circular dots (`.led`) with subtle `color-mix` halos rather than noisy badges: emerald = active/healthy, amber = update available or attention needed, coral = error/blocked, accent = in-progress (with optional `.led--pulse`), muted = idle.

## Typography

No webfonts are bundled. Both platforms use native OS UI stacks paired with monospace tabular figures for numeric readouts, version tags, and keycaps.

- **macOS Sans (`--font-sans`):** `-apple-system, BlinkMacSystemFont, "SF Pro Text", "Segoe UI", "Helvetica Neue", Arial, sans-serif`
- **macOS Mono (`--font-mono`):** `"JetBrains Mono", "Cascadia Mono", ui-monospace, "SF Mono", Menlo, Consolas, monospace`
- **Windows Sans (`--font-sans`):** `"Segoe UI Variable Text", "Segoe UI Variable", "Segoe UI", system-ui, sans-serif`
- **Windows Mono (`--font-mono`):** `"Cascadia Mono", "JetBrains Mono", Consolas, monospace`

### Hierarchy

- **About Title** (`20px`, 600, 1.15, `-0.025em`): App name on `#about`.
- **Updates Title** (`18px`, 600, 1.2, `-0.02em`): Heading on `#updates`.
- **Welcome Instruction** (`15.5px`, 600, `-0.015em`): Primary prompt on each Welcome slide.
- **Welcome Wordmark** (`15px`, 600, `-0.015em`): Quiet lockup next to the 28px mark.
- **Dialog Title** (`14px`, 600): Confirmation dialog headings.
- **Row / Control Label** (`13px`, 500): Primary chord group names and toggle labels.
- **Secondary / Note / Button** (`12px`–`12.5px`, 450–560): Descriptions, sub-toggles, status lines, buttons.
- **Group Label & Status Chip** (`11px` macOS / `11.5px` 600 Windows): Section headings above each inset pane.
- **Monospace Values & Units** (`10px`–`12px`, `font-variant-numeric: tabular-nums`): Gap values, `T/B/L/R` edge letters, `pt`/`px` units, animation milliseconds, fraction pills (`¾ ⅔ ½ ⅓ ¼`), and version tags.

### Named Typography Rules

**The System Face Rule.** Never ship a custom webfont. Tile speaks with the operating system's own sans and monospace faces.

**The Tabular Figures Rule.** Every number or keycap that updates in place — shortcut status count, gap wells, animation ms readout, version tags, size fractions — uses `font-variant-numeric: tabular-nums` so layout geometry never jitters.

**The Platform Coordinate Unit Rule.** Tile geometry uses **points (`pt`) on macOS** and **physical pixels (`px`) on Windows**. UI labels (`#gap-unit` in `settings.ts`) and documentation must reflect the platform-native unit and never claim backend-native distances are universally `"px"`.

## Layout & Window Sizing

Window dimensions are defined in `apps/tile/src/window.rs` and paired with focused single-column compositions in `apps/tile/ui/src/styles.css`:

- **Settings (`520 × 560`, min `440 × 460`, resizable):** Single-column chord sheet capped at `max-width: 520px` with `14px 14px 12px` outer padding. Four grouped inset panes stacked with `9px` gaps:
  1. **Shortcuts** — live status chip (`N chords active` + semantic LED) in header, two chord rows (`Move & size` and `Switch display`) with inline modifier keycap strips + `+` + fixed arrow chip (`← ↑ ↓ →`), and a live composed-gesture footnote explaining corners (`side → ↑/↓`) and center column (`↑` twice).
  2. **Repeat press** — `Cycle window widths` toggle + inline fraction pills (`¾ ⅔ ½ ⅓ ¼`).
  3. **Spacing** — `Between` numeric well with platform unit (`pt` / `px`), joined `T / B / L / R` edge-gap well, and sub-toggles (`Skip top edge`, `Main display only`).
  4. **System** — `Animate snaps` toggle with hairline `40–1000 ms` slider, `Launch Tile at login` / `Start with Windows` toggle, and right-aligned mono version tag.
  - Footer pinned via `margin-top: auto` with `Show welcome guide` on the left and `Restore defaults` (danger ghost) on the right.
  - **Narrow breakpoint (`460px`):** Below `460px`, `.chord-row` and `.sheet-row` wrap cleanly and `.slider-wrap` expands to `100%` width.
- **Welcome (`520 × 560`, min `460 × 500`, resizable):** Centered inset card (`width: min(100%, 484px)`, `padding: 20px 22px 18px`, `gap: 16px`) over the OS shell, housing the compact 28px lockup, live miniature multi-display stage (`138px` tall), sliding shortcut deck, fixed-height note slot (`34px` so messages never shift layout), progress pill dots, and `Skip guide` action.
- **About (`420 × 420`, fixed):** Centered single-jewel card (`width: min(100%, 356px)`, `padding: 28px 26px 24px`) with the `56×56` Morning Peach Prism icon, title, mono version, full-width primary/secondary action buttons, inline update status, and license footnote.
- **Software Update (`420 × 460`, min `380 × 380`, fixed):** Centered single-jewel card (`width: min(100%, 356px)`) with the `48×48` icon, title, mono version, recessed status pill with semantic LED, scrollable release notes box (`max-height: 136px`), progress bar & detail readout, and full-width action stack.

## Elevation, Lighting & Shadows

Elevation is disciplined and tactile — never decorative drop shadows on arbitrary controls.

- **Inset Panes (`--pane-shadow`):**
  - *macOS Light:* top specular highlight (`inset 0 1px 0 rgba(255, 255, 255, 0.96)`), ultra-fine `0.5px` perimeter ring (`rgba(40, 20, 60, 0.09)`), and soft 2px contact shadow (`0 2px 6px -2px rgba(40, 20, 60, 0.07)`).
  - *macOS Dark:* subtle top edge catch-light (`inset 0 1px 0 rgba(255, 255, 255, 0.09)`), `0.5px` rim (`rgba(255, 255, 255, 0.065)`), and grounded dark shadow (`0 2px 10px -3px rgba(0, 0, 0, 0.52)`).
  - *Windows 11 Light:* subtle bottom bevel (`inset 0 -1px 0 rgba(0, 0, 0, 0.08)`) + `1px` crisp perimeter stroke (`rgba(0, 0, 0, 0.058)`).
  - *Windows 11 Dark:* top specular edge (`inset 0 1px 0 rgba(255, 255, 255, 0.075)`) + `1px` subtle perimeter stroke (`rgba(255, 255, 255, 0.055)`).
- **Recessed Wells & Keycaps (macOS):** `--recessed-inset` pushes modifier tracks and numeric wells gently into the pane; active pills lift back up with `--pill-shadow`; fixed arrows sit in frosted glass (`--glass-cap-bg` / `--glass-cap-shadow`).
- **Morning Peach Prism Ambient Depth (`--jewel-shadow` / `--jewel-shadow-sm`):**
  - *Light:* `drop-shadow(0 8px 18px rgba(154, 62, 178, 0.28)) drop-shadow(0 3px 6px rgba(58, 16, 102, 0.16))` (and smaller `0 3px 8px` / `0 1px 2.5px` variant for 28px mark).
  - *Dark:* `drop-shadow(0 10px 22px rgba(210, 92, 212, 0.30)) drop-shadow(0 4px 10px rgba(0, 0, 0, 0.52))` (and smaller `0 3px 9px` / `0 1px 3px` variant for 28px mark).
  - Applied via CSS `filter` directly to the transparent-cornered PNG `<img>` so the warm-violet glow conforms cleanly to the superellipse alpha mask without corner clipping.
- **Stage Window State Shadows:** Inside `#welcome`, `.stage__pane` uses `0 8px 18px -6px rgba(0, 0, 0, 0.42)` when floating and tightens to `0 3px 8px -3px rgba(0, 0, 0, 0.30)` when snapped (`.stage__pane--snapped`), encoding before/after placement state.
- **Modal Dialogs:** `var(--pane-shadow), 0 20px 44px -14px rgba(0, 0, 0, 0.35)` above a `rgba(0, 0, 0, 0.42)` backdrop with `blur(4px)`.

## Shapes & Radii

Each OS follows its native geometry family:

- **macOS (`data-os="mac"`):** `12px` inset panes (`--pane-radius`), `10px` status pills & welcome stage screens, `9px` modifier/size tracks, `8px` glass arrow chips / numeric wells / notes / slide keys, `6.5px` keycaps & size pills, `999px` pill buttons & switches.
- **Windows 11 (`data-os="win"`):** `6px` Fluent Settings cards (`--pane-radius`) & stage screens, `5px` modifier/size tracks, `4px` beveled buttons, sculpted keycaps, size pills, arrow chips, numeric wells, notes, status pills, and hint banners. Switches remain pill-shaped (`999px`) per WinUI 3 ToggleSwitch spec.
- **High-Contrast Fallback:** `@media (forced-colors: active)` restores native system checkbox rendering (`appearance: auto`, `16×16`) for `.toggle-switch` so state remains unmistakable in Windows High Contrast themes.

## Components

### Buttons (`.button`, `.button--primary`, `.button--ghost`, `.button--danger`)

- **macOS:** Full pill (`999px`), borderless recessed fill (`--recessed`, hover `--recessed-hover`); primary uses monochrome ink (`--cta-bg` / `--cta-fg`); danger uses `--danger` text and `--danger-tint` hover background (never a solid red fill).
- **Windows 11:** `4px` radius, beveled `1px` border (`--win-ctrl-border`, bottom `--win-ctrl-bottom`) over `--win-ctrl`; primary uses Fluent accent (`--cta-bg` / `--cta-fg`, 600 weight); danger uses `--danger` text with tinted hover fill and subtle danger border.

### Tactile Modifier Tracks & Size Pills (`.mod-strip`, `.keycap-toggle`, `.size-pill`)

- Inline toggleable modifier keycaps (`^ ⌥ ⇧ ⌘` on macOS, `Ctrl Alt Shift Win` on Windows) and repeat-press fraction pills (`¾ ⅔ ½ ⅓ ¼`) sit inside a recessed track.
- **Modifier Lock Dot (`.keycap-toggle__lock`):** When only one modifier remains active in a chord group, its keycap stays disabled at full opacity (`cursor: default`) and displays a `3.5px` top-right dot (`--ink-3`) indicating it cannot be toggled off.
- **Windows Fluent Indicator:** Active Windows keycaps and size pills draw a `2px` bottom accent bar (`::after`, `background: var(--accent)`) inside their beveled control frame.

### Switches (`.toggle-switch`, `.toggle-switch--sm`)

- Native `<input type="checkbox">` styled as a calm macOS switch (`32×18` default, `28×16` small) or an authentic WinUI 3 ToggleSwitch (`38×19` default, `34×17` small) with a hollow outline when OFF and filled Fluent accent with inverted thumb when ON.

### Spacing Wells (`.num-well`, `.edges-pill`)

- `Between` numeric input with inline monospace unit (`pt` on macOS, `px` on Windows) paired beside a joined `T / B / L / R` 4-cell pill separated by internal `1px` hairlines. Native browser spin buttons are suppressed; `:focus-visible` draws an inset `2px` focus ring (`outline-offset: -2px`).

### Hairline Slider (`.slider-input`)

- `4px` track filled up to `--slider-pct` in `--accent`. macOS renders a white `14px` thumb with soft shadow; Windows renders an accent core with a `3px` `--shell-solid` halo and subtle outer ring. Disabled state fades the parent `.slider-wrap--disabled` uniformly (`opacity: 0.45`) without double-fading the `<input>`.

### Welcome Walkthrough (`.welcome`, `.stage`, `.deck`)

- **Guided Stage (`.stage`):** Renders one `16:10` mini display per real monitor (up to three) with a menu bar (top on macOS, flipped to bottom taskbar on Windows via `.stage--tray-bottom`) and a glowing emerald Tile status pip. A frosted glass `.stage__pane` mirrors real window placement in `420ms` while a dashed `.stage__ghost` previews the next shortcut's target.
- **Keyboard-Driven Proof:** Each slide presents instruction → keycap(s) → concise detail. Proving a shortcut turns `.slide__key` emerald (`#0b7a55` Light / `#34d399` Dark) and advances `.deck__track` in `360ms`. A wrong press shakes the pane horizontally (`pane-refuse`, `340ms`) with an amber border; three wrong presses reveal `Esc` exit.
- **Focus Honesty:** The welcome window remains unfocused and floating above the user's target window during global shortcut steps so presses move the real window behind it, then promotes and takes focus once at the closing slide (or on `Esc` rescue) so `Return` / `Esc` work cleanly.

## Motion & Accessibility

All transitions and keyframe animations live inside `@media (prefers-reduced-motion: no-preference)`:

- **Card entrance (`fade-in`):** `220ms ease-out both` (`opacity: 0`, `translateY(5px)` → rest) on `.about`, `.updates`, and `.welcome`.
- **Stage travel & deck slide:** `cubic-bezier(0.22, 1, 0.36, 1)` — `420ms` for `.stage__pane` / `.stage__ghost` geometry, `360ms` for `.deck__track`, `200ms` for progress pill expansion, `160ms` for switch thumb travel. (Disabled during measurement via `.stage--measuring`.)
- **Control state transitions:** `140ms ease` on buttons, keycaps, size pills, and switches; `220ms ease-out` on welcome slide keycaps.
- **Refusal shake (`pane-refuse`):** `340ms ease-in-out` horizontal shake (`-5px / 5px / -3px / 2px / 0`).
- **In-progress pulse (`led-pulse`):** `1.5s ease-in-out infinite` opacity oscillation on `.led--pulse`.
- **Keyboard Focus:** Every interactive element uses `:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }` (inset `-2px` inside numeric wells). Programmatic container focus on `#updates` suppresses its own box ring (`.updates:focus { outline: none; }`) so focus rings appear only on interactive controls.

## Do's and Don'ts

### Do

- **Do** author every surface, text, border, and accent from the existing CSS custom properties in `apps/tile/ui/src/styles.css`, keeping `data-os="mac"`, `data-os="win"`, Light, and Dark in sync within the same edit.
- **Do** frame the Morning Peach Prism icon without CSS `border-radius` clipping or outer bezels, using `filter: var(--jewel-shadow)` / `var(--jewel-shadow-sm)` so shadows follow its native superellipse silhouette.
- **Do** express backend-native spacing distances using platform-accurate units (`pt` on macOS, `px` on Windows).
- **Do** keep every transition and keyframe animation inside `@media (prefers-reduced-motion: no-preference)`.
- **Do** use `font-variant-numeric: tabular-nums` on every live numeric readout, version tag, and keycap.
- **Do** preserve `:focus-visible` focus rings and `@media (forced-colors: active)` legibility across all controls.

### Don't

- **Don't** add brand gradients or decorative colours to UI chrome outside the Morning Peach Prism app mark (the `#welcome` miniature desktop wallpaper `--stage-wall` is the sole explicit exception).
- **Don't** clip `.about__mark`, `.updates__mark`, or `.welcome__mark` with CSS `border-radius` or wrap them in opaque rounded boxes.
- **Don't** introduce webfonts or external icon packages; rely on native system typography and inline assets.
- **Don't** fill destructive buttons with solid red; danger uses `--danger` text and subtle `--danger-tint` hover fills.
- **Don't** claim backend-native geometry distances are universally `"px"` in cross-platform UI copy or documentation.
- **Don't** allow state changes (warning notes, focus, recording, lock dots) to cause layout jumps.

