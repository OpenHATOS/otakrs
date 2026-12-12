# iced_graphics (patched copy)

Copy of `iced_graphics` 0.13.0 with one change in `src/damage.rs`: damage rectangles are compared with `f32::total_cmp` and non-finite rectangles are dropped. The upstream comparator used `partial_cmp` with `Equal` fallback, which is not a total order when a rectangle holds NaN and aborts under Rust's total-order validation. The bundled fonts are unchanged and used by `text.rs`. Remove this crate and the `[patch.crates-io]` entry when upgrading iced. See issue #174.
