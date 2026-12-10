# Minimal keymap with two modifiers and size cycling

Tile drops 71 unbound grid/step actions and keeps 9 actions (`Left`, `Right`, `Maximize`, `Restore`, `Center Column`, and four directional display moves) plus single-hold corner and vertical-center composition. Shortcuts pair two configurable group modifiers (**Base modifier** for placement, **Display modifier** for displays) with arrow keys: 8 arrow chords ship bound by default, while `Center Column` defaults to unbound and is reached by holding `Base` and pressing `Maximize` again (`Maximize → ⅔ → ½ → ⅓ → Maximize`) or from the tray menu. Fractional widths are reached by repeating a placement shortcut through the configurable **Size cycle**.

## Considered Options

- **Keep an 80-action catalogue with freeform per-action chords**: Clutters Settings with collapsible sections and search, duplicates tray submenus, and breaks corner composition when keys are rebound.
- **Drop explicit fractional-grid actions while keeping Move/Resize/Halve-Double**: Cuts 37 actions, but retains most UI and Advanced-settings complexity.

## Consequences

- Corner composition tracks the configured **Base modifier** and placement keys (`Left`, `Right`, `Maximize`, `Restore`); on Windows, the low-level keyboard hook stays active whenever composition is enabled.
- Grid cells unreachable by cycling a side, corner, or center column (ninths, middle fourths, middle vertical third, center sixths) are unsupported.
- The tray/menu-bar menu drops explicit fraction submenus and cycles widths on repeated clicks of `Left`, `Right`, and `Center Column`.
- `Settings ▸ Advanced` and `animation.fps` are removed; animation paces to the target display's refresh rate automatically (capped at 45 fps on macOS).
- `config.json` uses `schemaVersion: 2` and migrates v1 files automatically on load.
