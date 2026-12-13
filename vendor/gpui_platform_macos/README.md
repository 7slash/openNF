# GPUI macOS frame pacing

This is the Rust source, Cargo manifest and Apache 2.0 license from
[gpui_platform_macos 0.3.0](https://crates.io/crates/gpui_platform_macos/0.3.0)
at upstream revision `531fd5df2f7fb9c6f8406f885c5254dfa5755ba9`.

openNF changes the frame source in `src/window.rs` and adds
`src/window/pacing.rs`. On macOS 14 and newer a view's CADisplayLink can
deliver 60 callbacks per second on a 120 Hz screen, including when its
target timestamps indicate 120 Hz. Use GPUI's existing per-display
Core Video registry with demand-driven suspension, keeping the view link
as a fallback. No changes to the Metal renderer or input dispatch.

When upgrading GPUI, compare actual Metal presentation intervals in a
window on a mixed-refresh desktop before dropping this patch.
