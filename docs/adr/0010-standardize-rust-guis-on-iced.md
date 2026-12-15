# ADR-0010: Standardize Rust GUIs on Iced

- **Status**: Accepted
- **Date**: 2026-12-15
- **Supersedes**: ADR-0008 (which originally named `eframe`/`egui` and `walkers` for the desktop map client)
- **Tracking Issue**: `#162`

## Context

ADR-0008 historically selected `eframe`/`egui` and `walkers` during early exploration. In practice, the working desktop map application in `apps/otak-map` was built on **Iced** (`iced 0.13`, using `tiny-skia` software rendering with workspace patches in `crates/iced_graphics` and `crates/iced_renderer` for `#174`) and already implements:

- Slippy-map rendering with offline tile caching (`apps/otak-map/src/map.rs`)
- Tactical pins, lines, and polygons (`apps/otak-map/src/editor.rs`, `crates/otak-pins`)
- Live CoT stream ingestion (`apps/otak-map/src/live.rs`, `apps/otak-map/src/network.rs`)
- GeoChat panels (`apps/otak-map/src/chat.rs`)
- Keyboard navigation and interactive map controls (`apps/otak-map/src/main.rs`)

Maintaining a second Rust GUI toolkit alongside `apps/otak-map` would duplicate widget infrastructure, accessibility work, packaging, and CI build time.

## Decision

1. **Standardize all Rust GUIs on Iced**: Every Rust GUI surface in `otakrs`—including desktop (`apps/otak-map`), future Rust-rendered admin panels, plugin UIs, and Rust-rendered browser UIs—uses **Iced**. Do not introduce a second Rust desktop GUI toolkit (`egui`/`eframe`, `slint`, `gtk-rs`, etc.).
2. **Preserve GUI-independent core libraries**: Protocol parsing (`otak-cot`, `otak-proto`), transport (`otak-net`), PKI (`otak-pki`), Marti (`otak-marti`), data packages (`otak-datapkg`), persistent pins (`otak-pins`), server core (`otak-server-core`), and the client state engine (`otak-client`) remain completely independent of Iced.
3. **Preserve non-GUI frontends and Wasm SDK**: CLI (`apps/otak-cli`), TUI (`apps/otak-tui` on `ratatui`), headless server (`apps/otak-server`), and the standalone Wasm SDK (`crates/otak-wasm`) do not depend on Iced.
4. **Reuse `apps/otak-map` for desktop (M5)**: Desktop M5 work (`#106`, `#107`) builds directly on `apps/otak-map` rather than rewriting it in another toolkit.

## Consequences

- **Positive**: Single Rust GUI stack to maintain, test, and package (Flatpak, AppImage, deb/rpm); zero rewrite cost for existing pin/line/polygon/offline-tile features in `apps/otak-map`.
- **Negative / Trade-offs**: Iced 0.13 requires two small workspace patches (`crates/iced_graphics`, `crates/iced_renderer`) until upgraded to a newer Iced release that fixes `#174` upstream.
- **Verification**: `cargo test --locked -p otak-map` and `just ci` verify `apps/otak-map` builds and passes tests on every PR.
