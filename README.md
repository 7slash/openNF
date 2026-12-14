<img src="assets/icon.svg" width="64" height="64" alt="">

# openNF

openNF is a local file catalog for folders, removable drives and mounted network shares. Scan a drive once, unplug it and keep browsing its contents. The Rust desktop app uses GPUI 0.3 and stores snapshots in SQLite.

![The openNF grid, sidebar and inspector displaying a test catalog of original landscape illustrations](docs/workspace.png)

## Start a library

1. Choose **Add Catalog** or drop folders onto the window. Each selected folder or volume becomes a separate catalog. A batch shares the scan options shown in the dialog.
2. Choose folder depth, hidden files, ZIP indexing, previews and exclusions. Checksums and automatic refresh are optional. Turn off previews and ZIP indexing for a faster inventory of just the file system.
3. Use **All Items** to search across sources. Select a catalog to browse its top level. Double-click a folder or indexed ZIP to go inside. The filter menu can include subfolders even when the search field is empty.
4. Use the inspector to rate items, mark favorites, add comma-separated tags or write a note. These changes stay in the library. **Open** and **Reveal** use the original file when available.
5. Right-click a catalog to see its information, rename it, reconnect a moved source or refresh it. **Remove Catalog** asks for confirmation and deletes the snapshot, cached previews and annotations. The original files stay in place.

## Organize and maintain catalogs

Choose **Catalog → New Catalog Folder** or use the folder button beside **Catalogs**. Enter a path such as `Clients/2026/Studio` to create several levels at once. Right-click a catalog and choose **Organize Catalog** to assign a folder, physical location (such as a shelf or box) and notes. A blank folder puts it at the top level. **Catalog Information** shows the last scan's capacity and free space when the drive provides them.

Click a folder name to browse its catalogs and those in subfolders together. Use the disclosure arrow to collapse it, or its menu to rename, move or remove it. Removing a folder moves its children up one level. These changes affect the sidebar only.

### Refresh and reconnect

- **Refresh Catalog** updates one snapshot. **Refresh All Online** checks which sources are connected and uses each catalog's saved options. Scans run in the background. Canceling keeps the previous snapshot of the current catalog. Earlier completions in the batch stay available.
- **Refresh on mount** is off by default. With openNF running, it queues a refresh when a source comes back online at its recorded location. It requires a unique, persistent drive and folder identity. On macOS, openNF listens for volume notifications and also checks availability periodically. Drives already online at startup do not trigger a refresh.
- **Exclusions** are comma-separated and case-insensitive. For example, `*.tmp, Cache, exports/*.log` skips temporary files, folders named Cache and matching logs under exports. Use `?` for one character and `*` for any number. A slash makes the pattern relative to the catalog root. The scanner also skips links, special files and its own library directory.
- The scanner checks the root identity when it starts and before publishing. A disconnected or mismatched drive, a read failure affecting a previously indexed entry, or an unexpectedly empty refresh of a populated source leaves the prior snapshot intact. New catalogs can report skipped entries.
- **Reconnect Catalog** lets you review a moved source. Check the old and new paths and the number of matching entries before confirming. The comparison samples up to 32 relative paths. It cannot prove two drives are identical. Reconnecting keeps the snapshot. Refresh separately to index changes.

**Upgrading an older library** — Back up the library, connect the original drives and refresh each catalog once before reorganizing files. This records drive and file identities and enables new metadata and previews. For older snapshots without an identity, openNF checks sampled entries including file timestamps and asks you to reconnect if they disagree.

Within a catalog, ratings, favorites, tags, notes and collection membership follow a unique file identity through moves and renames. When checksums are enabled, a unique SHA-256 match can also identify a file that was copied and then removed from the old location. openNF keeps recoverable annotations for missing or temporarily excluded files until they return or you remove the catalog. Recovery is limited when a file system lacks stable IDs, the move crosses catalogs or more than one file matches.

### Duplicates and integrity

**Possible Duplicates** finds files with matching names and nonzero sizes. For content matching, enable **SHA-256 checksums** on each catalog you want to compare. The scan reads every regular file, which can take time on large or network drives. An archive is hashed as one file. **Verified Duplicates** finds files with identical stored digests and sizes, including differently named copies on disconnected drives. Sort by **SHA-256** to group them or find matching files from the inspector. Neither view deletes files.

**Verify Checksums** reads the current originals and compares them with the last scan. The report counts matches, changes, missing files, read errors and files without a baseline. Use **Copy report** for the full list of issues, including each affected path. Verification leaves the saved checksums unchanged.

**Verify before refreshing** if you want to detect unexpected changes. Every successful refresh, including one triggered on mount, replaces the baseline. Refreshing with checksums off removes the current baseline. Leave automatic refresh off for archives you want to verify first.

## Set up the workspace

Open **Settings** at the bottom of the sidebar or press **Cmd/Ctrl + comma**. Changes save automatically.

- **General** sets the view, sidebar, inspector and smooth scrolling. The app respects the system's reduced motion preference.
- **Browsing** adjusts thumbnail size, grid details, row density and sort order.
- **Scanning** sets depth, hidden files, previews, ZIP indexing, checksums and automatic refresh for new catalogs. Refresh opens with the options saved for that catalog.

Collapse individual sidebar sections to keep frequently used groups visible. **Reset defaults** restores preferences and keeps catalogs, annotations, collections and saved searches.

Open **All Actions** with **Cmd/Ctrl + Shift + P** or the button beside Settings. Type a few words, navigate with the arrow keys, then press Enter. This also gives access to menu commands on platforms without a global menu bar.

## Browse and search

Grid, List, Details, Columns and Gallery share the selection. Scroll over Gallery to browse the filmstrip without changing the large preview. Use the bottom controls to size grid thumbnails, click list headers to sort, or use the sort menu in any view. Name sorting puts folders first and handles numbered names naturally.

In **List**, use the button beside Name or right-click a heading to choose columns, including Catalog, Tags, Label and SHA-256. Drag a column's left divider to resize it. Choices and widths are saved. Narrow windows temporarily hide columns that do not fit. Inside a catalog, expand folders and indexed ZIPs with their disclosure arrows or the right and left arrow keys. Folder sizes add up indexed descendants, so depth and exclusions matter. A physical folder counts the ZIP once. Virtual folders inside the archive use member sizes.

Open **Filter** to combine a file type with ratings, modification date, size, source availability or flags. Each preset appears in the search field. Click an active filter to remove it. **Clear filters** removes presets while preserving other search text.

The search field looks through paths, filenames, extracted information, tags and notes. A search inside a catalog or folder always includes descendants. Terms combine with AND. Use uppercase OR for alternatives, parentheses for groups, quotation marks for phrases and a leading minus to exclude a term. **Filter → Metadata** builds a condition and lets you combine it with the current search.

Click the magnifier to choose one or more catalogs. Clear the selection to include all catalogs. Click the bookmark to name a search and save its terms and scope, including a folder, collection or selected catalogs. Click a saved search in the sidebar to run it again. Right-click to edit its name, terms or scope, or delete it.

| Example | Result |
| --- | --- |
| `"lake view" -draft` | The phrase “lake view” excluding matches for “draft” |
| `kind:image ext:jpg rating:>=4` | JPEGs rated at least four stars |
| `catalog:Archive path:Projects size:>500MB` | Large files in matching catalogs and paths |
| `after:2025-01-01 before:2026-01-01` | Items modified during 2025, using local dates |
| `after:7d is:untagged` | Untagged items modified today or in the previous six calendar days |
| `tag:"client work" is:offline` | Tagged items on unavailable sources |
| `is:archived name:invoice` | Matching entries inside indexed archives |
| `is:favorite note:print` | Favorites with matching notes |
| `(make:Fuji OR make:Sony) iso:>=800` | High-ISO photos from either camera family |
| `captured:>=2025-01-01 width:>4000` | Large images by capture date |
| `duration:>=1:30 (codec:H.264 OR codec:HEVC)` | Matching videos at least 90 seconds long |
| `artist:"The Band" OR author:Lee` | Either a matching music artist or a document author |
| `finder:"Client review" label:blue` | Finder tag and color, separate from local tags |
| `is:hashed -is:verified` | Files with a checksum and no verified copy in the library |

Sizes use decimal units. Numeric filters also include `height`, `pages`, `year` and `bitrate` (kbps). Other fields include `make`, `lens`, `aperture`, `shutter`, `focal`, `album`, `genre`, `title`, `subject`, `keyword`, `excerpt`, `created`, `modified` and `hash` (a SHA-256 prefix). Results depend on the metadata available in the scan.

Other predicates include `is:online` and `is:duplicate`. **Recent Files** uses the last 30 days of modification times. Results may include folders and virtual archive entries. The displayed byte total sums the listed files, so it can include a ZIP and its members.

## Preview and use originals

On macOS press **Space** for [Quick Look](https://developer.apple.com/documentation/quicklookui/qlpreviewpanel). A connected PDF can be paged through in Quick Look. If the source is offline, openNF can show the cached preview instead. **Gallery** works from catalog previews and is the Space shortcut on platforms without native previews.

On macOS, right-click a file and choose **Open With** to select an application or browse for another one. Drag a file or selection of available originals into Finder or another application. The destination controls the operation. openNF checks the entire selection in the background as the drag begins. If a slow drive or large selection is still being checked when the pointer leaves the window, retry with a pause before crossing the edge, or select fewer files. Virtual archive entries must be extracted first.

**Finder tags and color** edits the original on a verified macOS volume. It reads live values when you open the editor and checks for changes before saving. Scanning imports Finder metadata for offline search. Ordinary tags and ratings in openNF stay local, and Undo for local annotations does not undo Finder edits.

## Organize files across catalogs

Shift-click to select a range or Cmd/Ctrl-click to toggle individual items. Use the selection inspector or right-click to rate, favorite, add or remove tags, copy paths or export the selection as CSV. Batch tag changes preserve notes. Undo and redo cover ratings, favorites, tags and notes. The app keeps up to 50 recent edits in memory, fewer for large batches. Reloading the catalog clears this history.

Choose **New Collection** to group the selected items without duplicating files. Use **Manage Collections** to add or remove items later. A collection has fixed membership while a saved search finds current matches each time you open it. **Show in Catalog** takes you from a search or collection to the item's parent folder, even offline.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| Cmd/Ctrl + O or F | Add catalogs or focus search |
| Cmd/Ctrl + comma | Settings |
| Cmd/Ctrl + Shift + P or Shift + F | All Actions or Filters |
| Cmd/Ctrl + D | Name or edit the current search |
| Cmd/Ctrl + Alt + F | Choose search catalogs |
| Cmd/Ctrl + 1 through 5 | Switch between the five views |
| Arrow keys, Enter | Select and open or browse |
| Shift + arrow keys, Cmd/Ctrl + A | Extend the selection or select all results |
| Cmd/Ctrl + ↑ | Go to the enclosing folder |
| Cmd/Ctrl + [ or ] | Back or forward |
| Space, I | Quick Look (Gallery fallback) or toggle inspector |
| Cmd/Ctrl + B or I | Toggle sidebar or inspector |
| F, 0 through 5 | Toggle favorite or set rating, with 0 clearing the rating |
| Cmd/Ctrl + T or G | Edit tags or manage collections |
| Cmd/Ctrl + Shift + N | New collection with the selection |
| Cmd/Ctrl + Z or Shift + Z | Undo or redo an annotation |
| Cmd/Ctrl + L or Shift + R | Show in Catalog or reveal the original in the file manager |
| Cmd/Ctrl + Shift + I | Catalog information |
| Cmd/Ctrl + R or C | Refresh the current catalog or copy a path |
| Cmd/Ctrl + Alt + R | Refresh all online catalogs |
| Cmd/Ctrl + E or Shift + E | Export results or just the selection as CSV |
| Escape | Dismiss a dialog, reduce a selection to one item, clear search or leave Gallery |

## Format coverage

Every regular file can be cataloged, including unrecognized formats. The [extension table](src/media.rs) groups items for browsing. Enrichment depends on the format, available metadata and scan settings.

| Family | Offline content |
| --- | --- |
| Images | Up to 640 px JPEG previews of supported JPEG, PNG, GIF, TIFF, BMP, ICO, WebP, EXR, HDR, PNM, TGA and QOI files. Selected EXIF fields and orientation when available. |
| Camera and design | Compatible RAW and HEIC containers can supply EXIF and embedded JPEGs. PSD and PSB can supply dimensions and an embedded preview. No RAW development or native HEIC decoding. |
| Audio and video | Supported audio tags, cover art and stream properties. Selected MP4 and QuickTime tracks provide duration, dimensions and codec information. On macOS, [AVFoundation](https://developer.apple.com/documentation/avfoundation/avassetimagegenerator) generates a thumbnail for supported local movies. |
| Documents | First-page PDF previews and page counts on macOS using [Core Graphics](https://developer.apple.com/documentation/coregraphics/cgpdfdocument), basic uncompressed PDF information, selected Office and OpenDocument properties, available packaged previews and up to 256 characters from selected plain text, Markdown and subtitle formats. |
| Archives | ZIP, ZIPX, JAR, WAR, CBZ, APK and IPA directory entries when readable. Virtual members are browsable without extraction. Other archive formats are cataloged as files. |

Preview extraction is best effort. The raster reader caps input at 96 MiB and decoded buffers at 160 MiB. ZIP indexing limits directory size to 32 MiB and entry count to 100,000. Encrypted or unusual formats may only have file information. Native NeoFinder databases and parallel changes from other catalog applications are outside this version's scope.

## Library location

The local data directory contains `catalog.sqlite3`, `preferences.sqlite3` and `thumbnails/`. Treat it as private data. It can contain filenames, media metadata, thumbnails, text excerpts, physical storage notes, checksums and retained annotations for missing files. Quit the app and copy the whole directory for a backup. The library stores native OS paths. It does not back up the files themselves.

| Platform | Default directory |
| --- | --- |
| macOS | `~/Library/Application Support/openNF` |
| Windows | `%LOCALAPPDATA%\openNF` |
| Linux | `$XDG_DATA_HOME/openNF` or `~/.local/share/openNF` |

Set `OPENNF_DATA_DIR` to use a separate directory. The browser keeps the working index in memory, virtualizes rows, bounds the decoded preview cache and evaluates larger result sets on a background executor. Memory usage grows with the number of entries and the amount of extracted metadata.

## Scrolling and performance

With **Smooth scrolling** enabled, openNF tracks initial contact and direction changes immediately. It samples a continuous gesture on display ticks, carrying the same velocity through finger lift into [system momentum](https://developer.apple.com/documentation/appkit/nsevent/momentumphase). About 30–35 ms of delivered movement is held in reserve to bridge gaps between input packets. The view stops at the distance the system supplied. Touching the trackpad again interrupts the glide.

On macOS, openNF uses [GPUI's per-display Core Video clock](vendor/gpui_platform_macos/README.md) to follow the window across screens with different refresh rates. On macOS 14 and later the clock suspends when the window has no work, with a view display link as a fallback. The OS can still vary presentation timing.

The same smoothing applies to continuous input from drivers that omit gesture phases. Discrete wheel steps settle on the target pixel. Turn smoothing off in **Settings → General** for immediate updates throughout.

The app leaves thermal throttling enabled and disables GPUI's additional frame interval limits for inactive windows and low power mode. This can increase energy use during scrolling.

The two thumbnail workers give visible results priority. One worker can use spare time to decode nearby previews in the scroll direction. This look-ahead covers up to 12 items or one grid row, whichever is larger, with an 8 MiB limit on estimated pixel data. Grids that can exceed the upload count or byte budget use any upload capacity left after drawing visible items to prepare the next row. This work never requests a redraw on its own. A fast jump can still show placeholders. Catalog scans run at low priority, and the previous snapshot stays browsable while the new one loads.

On macOS run [the scrolling benchmark](scripts/scroll-bench.sh) with `./scripts/scroll-bench.sh` to measure all five views in a release build. The script generates 1,800 image entries and 1,200 tags in a temporary library, starts a 2,880-file scan in a separate process, and scrolls each view for 180 frames. It uses Python 3 and the SQLite command line tools and removes its fixtures on exit.

The benchmark reports input through offscreen GPUI drawing, including layout, paint and texture admission. It counts frames over 6.94 ms (144 Hz) and 16.67 ms (60 Hz). The test executor drains background tasks between samples.

The second pass replays a 600-pixel glide with a 60 Hz input stream that occasionally delivers two samples together. It tests fixed 60, 120 and 144 Hz callbacks, switches between 120, 80 and 60 Hz within a gesture, revisits the first stretch and scrolls backward. It checks distance and direction throughout the glide and measures sudden changes of speed after the first 100 ms. It counts repeated positions only when the intended movement reaches a device pixel per tick. The report also includes placeholder paints, decoding jobs and the slowest draw. Measuring physical refresh cadence and compositing requires a separate on-screen test.

For a real macOS window, run `./scripts/scroll-bench.sh --window frames.csv`. This opens a visible 1,280 × 800 window on the fastest available screen, sends a timed 120 Hz gesture directly to GPUI, then closes it. No mouse or keyboard events are posted to the system. The script uses a disposable library and instruments a temporary copy of the release build. The CSV pairs Metal's [presented time](https://developer.apple.com/documentation/metal/mtldrawable/presentedtime) with the median displacement of matching thumbnail tiles in consecutive scenes. It checks for missing or nonmonotonic presentations, intervals over 1.5 refresh periods, inconsistencies between tiles and scroll offset, and stationary thumbnails when the scroll offset moved at least one device pixel. The test exits with a nonzero status if it observes any of those. Review `thumbnail_step_px` alongside `gap_ms` to check speed changes. Set `OPENNF_SCROLL_SOURCE=60` to try a slower input stream. A clean run describes that window during that gesture.

In a 0.2.3 release run on Apple silicon, the viewport measured 2,560 × 1,377 logical pixels at 2× scale. With the background catalog scan running, all 900 draws took less than 6.94 ms. The 95th percentile was 3.14 ms in Grid, 2.05 ms in List, 1.29 ms in Details and Columns, and 0.90 ms in Gallery. These times measure offscreen drawing. In a separate run with a concurrent release build, four draws took more than 16.67 ms.

## Build and test

Use a current stable Rust toolchain. The [GPUI installation guide](https://gpui.rs/docs/installation/) covers the native toolchains. SQLite is bundled. The app embeds its original SVG artwork and uses system fonts.

- **[macOS](https://gpui.rs/docs/platforms/macos/)** — Select full Xcode with the macOS SDK. The build uses runtime Metal shaders. `./scripts/package-macos.sh release` creates an ad hoc signed local bundle under `dist/openNF.app`. Packaging uses Python 3 for notices and Apple's tools for the icon and signature.
- **[Windows](https://gpui.rs/docs/platforms/windows/)** — Use the MSVC Rust target in Developer PowerShell with the C++ workload and Windows SDK. Release builds use the SDK shader compiler. Set `GPUI_FXC_PATH` if automatic discovery fails. The executable is `target\release\opennf.exe`.
- **[Linux](https://gpui.rs/docs/platforms/linux/)** — Both Wayland and X11 backends are enabled. Install the development packages listed in the GPUI guide, a compatible graphics driver, `xdg-utils`, `xdg-desktop-portal` and a desktop file chooser backend. Launch `target/release/opennf` from a graphical session.

```sh
cargo build --locked --release
cargo run --locked --release
```

The tests create temporary sources and use GPUI's simulated windows and clipboard. To run all tests, including UI interactions, use the following commands.

```sh
cargo fmt --check
cargo test --locked --features visual-test
cargo clippy --locked --all-targets --all-features -- -D warnings
```

On macOS, `cargo test --locked --test macos_volumes -- --ignored` exercises drive substitution and remounts using two disposable disk images. It uses `hdiutil` with Finder browsing and auto-open disabled.

On macOS, the optional visual test harness renders a real Metal frame offscreen. The example scans a disposable copy of the app's assets.

```sh
work=$(mktemp -d)
cp -R assets "$work/Example"
OPENNF_DATA_DIR="$work/library" OPENNF_TEST_FOLDER="$work/Example" \
OPENNF_RENDER="$work/result.png" cargo run --locked --features visual-test
```

The current build has been exercised on Apple silicon. Windows and Linux still need native build and runtime checks. See [third-party notices](THIRD_PARTY.md) before distributing builds.

The five browsing modes draw on the [NeoFinder view guide](https://www.cdfinder.de/guide/1/1.1/view_content.html). [LightCraft](https://github.com/storytold/lightcraft) informed the panel layout. The controls are original GPUI components. No ArtCraft code or assets are included.
