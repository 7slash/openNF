# Developing openNF

See the [build instructions](../README.md#run-from-source) for native dependencies. Run commands from the root of the checkout. Keep `Cargo.lock` under version control and use `--locked` for reproducible dependency resolution. The macOS build also needs the [local GPUI patch](../vendor/gpui_platform_macos/README.md).

## Project layout

- [Catalog engine](../src/engine.rs) handles SQLite storage, scan options, refreshes and annotations.
- [Media readers](../src/media.rs) extract previews and metadata. [Search](../src/browser/search.rs) evaluates queries against the in-memory index.
- [Workspace](../src/app.rs) connects GPUI to the library. [Platform integrations](../src/platform.rs) include the macOS bridge compiled by [build.rs](../build.rs).

## Tests

The tests create temporary sources and use GPUI's simulated windows and clipboard. Run the following checks from the repository root. The `visual-test` feature includes UI interactions. The disk image test is opt-in.

```sh
cargo fmt --check
cargo test --locked --features visual-test
cargo clippy --locked --all-targets --all-features -- -D warnings
```

### Removable volumes on macOS

On macOS, `cargo test --locked --test macos_volumes -- --ignored` exercises drive substitution and remounts using two disposable disk images. It uses `hdiutil` with Finder browsing and auto-open disabled.

### Offscreen rendering on macOS

The optional visual test harness renders a real Metal frame offscreen. The example scans a disposable copy of the app's assets.

```sh
work=$(mktemp -d)
cp -R assets "$work/Example"
OPENNF_DATA_DIR="$work/library" OPENNF_TEST_FOLDER="$work/Example" \
OPENNF_RENDER="$work/result.png" cargo run --locked --features visual-test
```

## Local macOS bundle

With Python 3.8 or newer and an Xcode version that supports [Icon Composer](https://developer.apple.com/documentation/xcode/creating-your-app-icon-using-icon-composer), run the following command.

```sh
./scripts/package-macos.sh release
```

The script compiles the layered icon, includes the [Apache 2.0 license](../LICENSE), generates [third-party notices](../THIRD_PARTY.md#release-notices) and verifies the ad hoc signature. It replaces a previous local build at `dist/openNF.app` without installing or launching it. This bundle is for local use. Public distribution needs a separate review of [signing and notarization](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution/) and the [licenses of bundled components](../THIRD_PARTY.md#binary-distribution).

Even a stripped executable can contain absolute build paths, including the builder’s home directory. For public releases, use a clean build environment or [remap source paths](https://doc.rust-lang.org/rustc/remap-source-paths.html), then inspect the final binary for private paths.

## Scrolling and performance

With **Smooth scrolling** enabled, openNF tracks initial contact and direction changes immediately. It samples a continuous gesture on display ticks, carrying the same velocity through finger lift into [system momentum](https://developer.apple.com/documentation/appkit/nsevent/momentumphase). About 30–35 ms of delivered movement is held in reserve to bridge gaps between input packets. The view stops at the distance the system supplied. Touching the trackpad again interrupts the glide.

On macOS, openNF uses [GPUI's per-display Core Video clock](../vendor/gpui_platform_macos/README.md) to follow the window across screens with different refresh rates. On macOS 14 and later the clock suspends when the window has no work, with a view display link as a fallback. The OS can still vary presentation timing.

The same smoothing applies to continuous input from drivers that omit gesture phases. Discrete wheel steps settle on the target pixel. Turn smoothing off in **Settings → General** for immediate updates throughout.

The app leaves thermal throttling enabled and disables GPUI's additional frame interval limits for inactive windows and low power mode. This can increase energy use during scrolling.

The two thumbnail workers give visible results priority. One worker can use spare time to decode nearby previews in the scroll direction. This look-ahead covers up to 12 items or one grid row, whichever is larger, with an 8 MiB limit on estimated pixel data. Grids that can exceed the upload count or byte budget use any upload capacity left after drawing visible items to prepare the next row. This work never requests a redraw on its own. A fast jump can still show placeholders. Catalog scans run at low priority, and the previous snapshot stays browsable while the new one loads.

### Offscreen benchmark

On macOS run [the scrolling benchmark](../scripts/scroll-bench.sh) with `./scripts/scroll-bench.sh` to measure all five views in a release build. The script generates 1,800 image entries and 1,200 tags in a temporary library, starts a 2,880-file scan in a separate process, and scrolls each view for 180 frames. It uses Python 3 and the SQLite command line tools and removes its fixtures on exit.

The benchmark reports input through offscreen GPUI drawing, including layout, paint and texture admission. It counts frames over 6.94 ms (144 Hz) and 16.67 ms (60 Hz). The test executor drains background tasks between samples.

The second pass replays a 600-pixel glide with a 60 Hz input stream that occasionally delivers two samples together. It tests fixed 60, 120 and 144 Hz callbacks, switches between 120, 80 and 60 Hz within a gesture, revisits the first stretch and scrolls backward. It checks distance and direction throughout the glide and measures sudden changes of speed after the first 100 ms. It counts repeated positions only when the intended movement reaches a device pixel per tick. The report also includes placeholder paints, decoding jobs and the slowest draw. Measuring physical refresh cadence and compositing requires a separate on-screen test.

### On-screen benchmark

For a real macOS window, run `./scripts/scroll-bench.sh --window frames.csv`. This opens a visible 1,280 × 800 window on the fastest available screen, sends a timed 120 Hz gesture directly to GPUI, then closes it. No mouse or keyboard events are posted to the system. The script uses a disposable library and instruments a temporary copy of the release build. The CSV pairs Metal's [presented time](https://developer.apple.com/documentation/metal/mtldrawable/presentedtime) with the median displacement of matching thumbnail tiles in consecutive scenes. It checks for missing or nonmonotonic presentations, intervals over 1.5 refresh periods, inconsistencies between tiles and scroll offset, and stationary thumbnails when the scroll offset moved at least one device pixel. The test exits with a nonzero status if it observes any of those. Review `thumbnail_step_px` alongside `gap_ms` to check speed changes. Set `OPENNF_SCROLL_SOURCE=60` to try a slower input stream. A clean run describes that window during that gesture.

### Example measurements

In a 0.2.3 release run on Apple silicon, the viewport measured 2,560 × 1,377 logical pixels at 2× scale. With the background catalog scan running, all 900 draws took less than 6.94 ms. The 95th percentile was 3.14 ms in Grid, 2.05 ms in List, 1.29 ms in Details and Columns, and 0.90 ms in Gallery. These times measure offscreen drawing. In a separate run with a concurrent release build, four draws took more than 16.67 ms.
