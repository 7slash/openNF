# Developing openNF

See the [build instructions](../README.md#run-from-source) for native dependencies. Run commands from the root of the checkout. Keep `Cargo.lock` under version control and use `--locked` for reproducible dependency resolution. The macOS build also needs the [local GPUI patch](../vendor/gpui_platform_macos/README.md).

## Project layout

- [Catalog engine](../src/engine.rs) handles SQLite storage, scan options, refreshes and annotations.
- [Media readers](../src/media.rs) extract previews and metadata. [Search](../src/browser/search.rs) evaluates queries against the in-memory index.
- [Workspace](../src/app.rs) connects GPUI to the library. [Platform integrations](../src/platform.rs) include the macOS bridge compiled by [build.rs](../build.rs).

## Tests

The [workflow audit](audit.md) connects user feedback to the changes and includes a manual verification checklist.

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

For an image-only frame, point `OPENNF_TEST_FOLDER` at a disposable folder containing one photo and set `OPENNF_DIALOG=fullscreen-gallery` alongside `OPENNF_RENDER`. This exercises the presentation layout without putting the native window into fullscreen.

Use `OPENNF_WIDTH=870 OPENNF_HEIGHT=560` for a minimum-size check. `OPENNF_KEYS` runs simulated keystrokes before `OPENNF_QUERY` and `OPENNF_DIALOG`. Try `OPENNF_KEYS="cmd-a cmd-t"` for batch editing, `OPENNF_DIALOG=overview` with several catalogs, or `OPENNF_QUERY=is:duplicate OPENNF_DIALOG=copies` with same-name, same-size files. When scanning test fixtures, `OPENNF_TEST_CHECKSUMS=1` and `OPENNF_TEST_FINDER_COMMENTS=1` opt in to those two scan settings. Other panels include `rule`, `append`, `context`, `breadcrumbs`, `metadata`, `scope`, `scope-save`, `storage` and `scan-report`. The last option displays the batch just scanned or the first catalog’s retained diagnostics. Always provide a disposable data directory. Commands and scan options can persist to that directory.

## Local macOS bundle

With Python 3.8 or newer and an Xcode version that supports [Icon Composer](https://developer.apple.com/documentation/xcode/creating-your-app-icon-using-icon-composer), run the following command.

```sh
./scripts/package-macos.sh release
```

The script compiles the layered icon, includes the [Apache 2.0 license](../LICENSE), generates [third-party notices](../THIRD_PARTY.md#release-notices) and verifies the ad hoc signature. It replaces a previous local build at `dist/openNF.app` without installing or launching it. This bundle is for local use. Public distribution needs a separate review of [signing and notarization](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution/) and the [licenses of bundled components](../THIRD_PARTY.md#binary-distribution).

Even a stripped executable can contain absolute build paths, including the builder’s home directory. For public releases, use a clean build environment or [remap source paths](https://doc.rust-lang.org/rustc/remap-source-paths.html), then inspect the final binary for private paths.

## Measuring scans

Run the [scan benchmark](../examples/scan_bench/main.rs) from the checkout root. Each command builds a release example, generates its own source and disposable libraries in the system temporary directory, and removes them on exit. It never starts the desktop app. The optional number sets the repetition count, which defaults to three.

```sh
cargo run --locked --release --example scan_bench -- 3
cargo run --locked --release --example scan_bench -- 3 --backups
```

The [fixtures](../examples/scan_bench/fixtures.rs) are deterministic. The ordinary run needs about 1 GB of free space. Its 12 projects include 120 distinct 12, 24 and 36 megapixel JPEGs, 48 PNG, TIFF, BMP and PPM drawings, WAV audio, Office metadata packages, notes, code, SVG, CSV, binary files and ZIPs with nested members. Each project also has a hidden file. The run measures three operations separately.

- **Fresh** scans into an empty library using the default options. Metadata, previews and ZIP indexing are on. Hidden files and verification checksums are off.
- **Unchanged** refreshes that same snapshot without modifying the source.
- **Renamed** refreshes after the parent folder of all 12 projects moves within the source.

The **backups** run measures only a fresh scan. It needs about 5 GB and models five daily copies, with a different project edited each day. It uses separate files for all 840 images, including the unchanged copies. There are 224 distinct images. This measures how much work the scanner saves when a drive contains repeated content.

Each timer covers a full `Library::scan` or `Library::refresh` call through database commit and cleanup. Creating the fixtures, opening the empty library and checking results are outside the timer. Each repetition gets a new database and preview directory. The filesystem cache can be warm. The benchmark checks counts, skipped entries, extracted metadata and ZIP coverage. It decodes the image previews, checks their dimensions and counts distinct pixel buffers. On macOS it also verifies 480 text, code and SVG previews per set of 12 projects at the default size.

Compare medians for the same operation on the same machine and storage. Run one build or benchmark at a time. Divide the old median by the new median to get the speedup.

Use the benchmark that ships with each revision so its validation matches the supported formats. For the historical measurements below, the older scanner predates the benchmark. Run the following in Bash from the checkout root to use the corresponding example.

```bash
(
    set -euo pipefail
    work=$(mktemp -d)
    trap 'rm -rf -- "$work"' EXIT
    git archive 3ce8484 | tar -x -C "$work"
    git archive 6f556da examples/scan_bench | tar -x -C "$work"
    cd "$work"
    export CARGO_TARGET_DIR="$work/target"
    cargo run --locked --release --example scan_bench -- 3
    cargo run --locked --release --example scan_bench -- 3 --backups
)
```

### Example measurements

These historical release medians predate text, code and SVG previews. They used a 10-core Apple M1 Pro with 16 GB of memory and local storage. The original scanner at `3ce8484` ran three times and the updated scanner ran five times, both under `nice -n 10`. All runs passed validation with zero skipped entries.

| Operation | Entries | Original | Updated | Speedup |
| --- | ---: | ---: | ---: | ---: |
| Fresh, 168 distinct images | 1,093 | 20.681 s | 991.146 ms | 20.9× |
| Fresh, five daily backups | 5,466 | 100.692 s | 1.855 s | 54.3× |
| Refresh after moving the parent folder | 1,093 | 20.970 s | 19.222 ms | 1,091× |
| Refresh without changes | 1,093 | 14.770 ms | 10.999 ms | 1.34× |

The backup scan ranged from 1.814 to 2.110 seconds with the updated scanner. Repeated content and moves benefit most because the scanner can reuse previews. The distinct-image set still needs every decode. Expect different times with other media, cold storage, network volumes or checksums enabled.

### How scanning works

The scanner keeps SQLite and progress callbacks on the calling thread. Up to ten [scoped workers](https://doc.rust-lang.org/std/thread/fn.scope.html) inspect files with missing metadata or previews. The queue holds at most three jobs per worker, including completed results. All workers finish before the scan can publish or cancel its draft.

The [catalog preview setting](guide.md#choose-saved-previews) controls the maximum edge throughout the pipeline, including PDFs, movies and embedded covers. On macOS, [ImageIO](https://developer.apple.com/documentation/imageio/cgimagesource) reads the primary image with orientation applied and uses the embedded thumbnail when requested. The portable reader also handles EXIF thumbnails. Large input buffers and full-resolution decodes over 32 MiB each have a separate two-worker limit. Native camera decodes share the latter limit.

macOS workers render a 1 KiB text prefix locally with Core Text and store the result as a grayscale PNG. Other previews use JPEG. Local SVG rendering accepts up to 4 MiB. For eligible files, [Quick Look](https://developer.apple.com/documentation/quicklookthumbnailing/creating-quick-look-thumbnails-to-preview-files-in-your-app) requests only a thumbnail representation with a four-second timeout. The scanner caches registered content types by extension. Unknown binary files and audio with no cover skip the provider request.

During a scan, the engine can reuse rendering for matching formats and SHA-256 digests of identical renderer inputs. It compares supported raster images up to 16 MiB, plus SVG and text prefixes on macOS. Off macOS it compares only JPEG and PNG. It keeps up to 4,096 results in memory and can [hard-link](https://doc.rust-lang.org/std/fs/fn.hard_link.html) the saved previews within the new draft. The original files are never linked or changed. Only the optional checksum scan records verification baselines.

For refreshes, a [partial index](https://sqlite.org/partialindex.html) on file identity lets the scanner locate unchanged previews even if a folder moved. Bump `PREVIEW_VERSION` in [the scanner](../src/engine/scan.rs) when adding readers. A refresh with an older version retries missing previews once and keeps valid images. A change of preview mode rebuilds all eligible previews. Both values are published with the new snapshot so a canceled refresh can safely be retried.

## Scrolling and performance

With **Smooth scrolling** enabled, openNF tracks initial contact and direction changes immediately. It samples a continuous gesture on display ticks, carrying the same velocity through finger lift into [system momentum](https://developer.apple.com/documentation/appkit/nsevent/momentumphase). About 30–35 ms of delivered movement is held in reserve to bridge gaps between input packets. The view stops at the distance the system supplied. Touching the trackpad again interrupts the glide.

On macOS, openNF uses [GPUI's per-display Core Video clock](../vendor/gpui_platform_macos/README.md) to follow the window across screens with different refresh rates. On macOS 14 and later the clock suspends when the window has no work, with a view display link as a fallback. The OS can still vary presentation timing.

The same smoothing applies to continuous input from drivers that omit gesture phases. Discrete wheel steps settle on the target pixel. Turn smoothing off in **Settings → General** for immediate updates throughout.

The app leaves thermal throttling enabled and disables GPUI's additional frame interval limits for inactive windows and low power mode. This can increase energy use during scrolling.

Four thumbnail workers prioritize visible images. Up to three workers can decode nearby previews in the scroll direction. At ordinary speeds the browser looks ahead 12 items or two grid rows, whichever is larger, capped at 32 items and 8 MiB of estimated pixel data. On macOS, [ImageIO](https://developer.apple.com/documentation/imageio/cgimagesourcecreatethumbnailatindex(_:_:_:)) downsamples saved JPEGs for the requested display size. The portable decoder handles PNGs and JPEGs that ImageIO declines.

When a grid gesture brings in more than a dozen cells per tick, the cache can request 96 px previews for incoming tiles. It retains visible full-size textures and limits the temporary queue to 64 requests. A single scheduled redraw coalesces completions until the next display tick. Smaller textures can use up to 56 uploads within the same 2 MiB limit. A slower step, a whole-viewport jump or the first stationary tick requests display resolution again. The stress benchmark counts intermediate paints separately from tiny fallbacks and checks that detail returns without further input.

Full thumbnail uploads are limited to 12 images and 2 MiB per frame, with room for a single larger image. A grid can spend unused capacity on its next row. While a decode or upload is pending, all views can reuse a recently painted size or draw a tiny version of the saved preview directly from the index. Its SQLite blob contains the preview width and height as two little-endian 16-bit integers, followed by up to 12 × 12 BGRA pixels. Only visible fallback images need textures. Files without usable previews retain their file type icons.

Scan workers create these small images alongside the saved previews. The first snapshot of an older catalog builds missing ones from the local thumbnail directory on background threads and saves them in batches of 512. The original drive can stay offline. Catalog scans run at low priority, and the previous snapshot stays browsable while the new one loads.

The [selected photo](../src/app/photo.rs) is separate from the thumbnail cache. Gallery, Full Screen Gallery, Columns and the inspector share one image. Once a saved preview has decoded or failed, a background worker checks the original with `Library::checked_path`. A selection without a saved preview can start immediately. A new selection, disconnect or snapshot invalidates pending work and releases the old texture. Two concurrent reads allow a new selection to load while a previous source is slow.

On macOS, ImageIO [decodes the primary image](https://developer.apple.com/documentation/imageio/kcgimagesourcecreatethumbnailfromimagealways) and [applies its orientation](https://developer.apple.com/documentation/imageio/kcgimagesourcecreatethumbnailwithtransform). The portable reader [applies orientation](https://docs.rs/image/0.25.10/image/enum.DynamicImage.html#method.apply_orientation) before conversion to BGRA. The display buffer is capped at 16,384 pixels per side and 256 MiB. The catalog preview preset applies only to saved previews.

### Offscreen benchmark

On macOS run [the scrolling benchmark](../scripts/scroll-bench.sh) with `./scripts/scroll-bench.sh` to measure all five views in a release build. The script generates 1,800 image entries and 1,200 tags in a temporary library, starts a 2,880-file scan in a separate process, and scrolls each view for 180 frames. It uses Python 3 and the SQLite command line tools and removes its fixtures on exit.

The benchmark reports input through offscreen GPUI drawing, including layout, paint and texture admission. It counts frames over 6.94 ms (144 Hz) and 16.67 ms (60 Hz). The test executor drains background tasks between samples and reports the total separately. A stress pass scrolls 360 pixels per frame for 32 frames in each view. Both runs count blurry previews separately and fail if a saved preview needs a placeholder.

The final pass replays a 600-pixel glide with a 60 Hz input stream that occasionally delivers two samples together. It tests fixed 60, 120 and 144 Hz callbacks, switches between 120, 80 and 60 Hz within a gesture, revisits the first stretch and scrolls backward. It checks distance and direction throughout the glide and measures sudden changes of speed after the first 100 ms. It counts repeated positions only when the intended movement reaches a device pixel per tick. The report also includes placeholder paints, decoding jobs and the slowest draw. Measuring physical refresh cadence and compositing requires a separate on-screen test.

### On-screen benchmark

For a real macOS window, run `./scripts/scroll-bench.sh --window frames.csv`. This opens a visible 1,280 × 800 window on the fastest available screen, sends a timed 120 Hz gesture directly to GPUI, then closes it. No mouse or keyboard events are posted to the system. The script uses a disposable library and instruments a temporary copy of the release build. The CSV pairs Metal's [presented time](https://developer.apple.com/documentation/metal/mtldrawable/presentedtime) with the median displacement of matching thumbnail tiles in consecutive scenes. It checks for missing or nonmonotonic presentations, intervals over 1.5 refresh periods, inconsistencies between tiles and scroll offset, and stationary thumbnails when the scroll offset moved at least one device pixel. The test exits with a nonzero status if it observes any of those. Review `thumbnail_step_px` alongside `gap_ms` to check speed changes. Set `OPENNF_SCROLL_SOURCE=60` to try a slower input stream. A clean run describes that window during that gesture.

### Example measurements

In a 0.2.3 release run on Apple silicon, the viewport measured 2,560 × 1,377 logical pixels at 2× scale. With the background catalog scan running, all 900 draws took less than 6.94 ms. The 95th percentile was 3.14 ms in Grid, 2.05 ms in List, 1.29 ms in Details and Columns, and 0.90 ms in Gallery. These times measure offscreen drawing. In a separate run with a concurrent release build, four draws took more than 16.67 ms.
