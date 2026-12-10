# Contributing to Tile

Focused pull requests for bugs, documentation, and features are welcome. Contributions are licensed under the [MIT License](LICENSE).

## Architecture

| Crate / path | Responsibility |
| --- | --- |
| `crates/tile-core` | Pure, platform-independent geometry, actions, config, and `Engine`. |
| `crates/tile-platform` | Trait-isolated macOS and Windows backends, plus an `unsupported` fallback. |
| `apps/tile` | Thin [Tauri v2](https://v2.tauri.app/) shell + vanilla TypeScript/Vite UI (see [`DESIGN.md`](DESIGN.md)). |

```mermaid
flowchart TD
    app["apps/tile<br/>(Tauri v2 shell + Vite UI)"]
    platform["crates/tile-platform<br/>(Windows / macOS backends + fallback)"]
    core["crates/tile-core<br/>(pure geometry, actions, config)"]

    app --> platform
    app --> core
    platform --> core
```

Keep `tile-core` free of platform or I/O code so window placement stays pure and unit-testable on any host (including Linux CI).

## Prerequisites & checks

- **Rust** (stable via [rustup](https://rustup.rs/); no nightly-only tooling) and **Node.js 20.19+ (or 22.12+)**.
- **Windows:** VS C++ Build Tools + Windows SDK + WebView2 runtime.
- **macOS:** Xcode Command Line Tools (`xcode-select --install`).

Run the same checks as [CI](.github/workflows/ci.yml) before opening a PR:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd apps/tile/ui && npm ci && node scripts/check-tauri-versions.mjs && npm run build && cd ../../..
cargo build --workspace
```

Optional cross-checks and Windows live desktop smoke helpers *(these move real windows)*:

```sh
rustup target add aarch64-apple-darwin
cargo check -p tile-platform --target aarch64-apple-darwin --tests

cargo run --example live_smoke -p tile-platform   # Windows only
cargo run --example live_hotkey -p tile-platform  # Windows only
```

Push early so CI compiles the other OS's `#[cfg]` and `#[cfg(test)]` paths.

## Development builds

By default (`TILE_BUILD_KIND` unset or != `installed`, resolved in [`apps/tile/src/build_kind.rs`](apps/tile/src/build_kind.rs); CI release and signing workflows set `TILE_BUILD_KIND=installed`), Tile runs as a **development build**:

- Reads and writes settings in a separate `Tile-Development` directory.
- Persists `launchOnLogin` without modifying the OS login item (`apps/tile/src/autostart.rs`).
- Labels itself *(Development)* in the tray and Settings UI.

Put any new build-kind behavior on `BuildKind` with a unit test rather than branching at call sites. To test installed behavior locally (uses the real config directory and login item):

```sh
cd apps/tile && TILE_BUILD_KIND=installed ./ui/node_modules/.bin/tauri build --no-sign
```

## Manual UI checks

For UI or styling changes, verify at each window's minimum size (`apps/tile/src/window.rs`):

- **150% and 200% display scaling / zoom** across Settings, Welcome, Software Update, and About (no clipping, overlap, or horizontal scroll).
- **Light and dark appearance**, and with **reduced motion** enabled.
- **Keyboard-only navigation**: every control is reachable and shows a focus ring.

## Releasing & bug reports

- Releases are cut by pushing a `v*` tag — see [`docs/RELEASING.md`](docs/RELEASING.md).
- Report bugs via [`.github/ISSUE_TEMPLATE`](.github/ISSUE_TEMPLATE) with OS/version details and relevant logs ([Logs and troubleshooting](README.md#logs-and-troubleshooting)).
