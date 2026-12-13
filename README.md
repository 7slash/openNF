<img src="assets/icon.svg" width="64" height="64" alt="">

# openNF

openNF is a local file catalog for folders, removable drives and mounted network shares. Scan a drive once, unplug it and keep browsing its contents. The Rust desktop app uses GPUI 0.3 and stores snapshots in SQLite.

![The openNF grid, sidebar and inspector displaying a test catalog of original landscape illustrations](docs/workspace.png)

## Start a library

1. Choose **Add Catalog** or drop folders onto the window. Each selected folder or volume becomes a separate catalog. A batch shares the scan options shown in the dialog.
2. Choose the folder depth, hidden file policy, ZIP indexing and preview settings. Turn off previews and ZIP indexing for a faster inventory of just the file system.
3. Use **All Items** to search across sources. Select a catalog to browse its top level. Double-click a folder or indexed ZIP to go inside. The filter menu can include subfolders even when the search field is empty.
4. Use the inspector to rate items, mark favorites, add comma-separated tags or write a note. These changes stay in the library. **Open** and **Reveal** use the original file when available.
5. Select a catalog and use the circular arrow to refresh it. The **…** menu also offers CSV export for the current results and a confirmed **Remove catalog** action. Removal deletes that snapshot, cached previews and annotations, leaving the originals alone.

Scans run in the background. Canceling a scan leaves the last committed snapshot intact. In a batch, earlier completed catalogs stay available. The scanner skips links, special files, its own data directory and inaccessible entries. The status bar reports skipped entries. A disconnected root or unexpectedly empty refresh of a nonempty catalog leaves the previous snapshot in place.

**Refresh behavior matters.** The canonical source path identifies a catalog. Reconnect drives at their original mount paths and check the drive identity before refreshing. Annotations follow matching relative paths. Renamed, removed, inaccessible or newly excluded entries can lose annotations after a refresh. A different file at a reused path can inherit old annotations. Keep a backup of the library before a large reorganization.

## Browse and search

Grid, List, Details, Columns and Gallery share the selection. Use the bottom controls to size grid thumbnails, click list headers to sort, or use the sort menu in any view. Sort by name, kind, extension, size, creation time, modification time, rating or relative path. Name sorting puts folders first and handles numbered names naturally.

The search field looks through paths, filenames, extracted information, tags and notes. A search inside a catalog or folder always includes descendants. Terms combine with AND. Quotation marks group words and a leading minus excludes a term. The bookmark in the search field saves the query text as a search across all catalogs.

| Example | Result |
| --- | --- |
| `"lake view" -draft` | The phrase “lake view” excluding matches for “draft” |
| `kind:image ext:jpg rating:>=4` | JPEGs rated at least four stars |
| `catalog:Archive path:Projects size:>500MB` | Large files in matching catalogs and paths |
| `after:2025-01-01 before:2026-01-01` | Items modified during 2025, using local dates |
| `tag:"client work" is:offline` | Tagged items on unavailable sources |
| `is:archived name:invoice` | Matching entries inside indexed archives |
| `is:favorite note:print` | Favorites with matching notes |

Sizes use decimal units. Other predicates include `is:online` and `is:duplicate`. **Possible Duplicates** finds matching names and nonzero sizes among regular files. It does not compare file contents or delete files. **Recent Files** uses the last 30 days of modification times. Results may include folders and virtual archive entries. The displayed byte total sums the listed files, so it can include a ZIP and its members.

| Shortcut | Action |
| --- | --- |
| Cmd/Ctrl + O or F | Add catalogs or focus search |
| Cmd/Ctrl + 1 through 5 | Switch between the five views |
| Arrow keys, Enter | Select and open or browse |
| Cmd/Ctrl + ↑ | Go to the enclosing folder |
| Cmd/Ctrl + [ or ] | Back or forward |
| Space, I | Toggle gallery or inspector |
| F, 0 through 5 | Toggle favorite or set rating, with 0 clearing the rating |
| Cmd/Ctrl + R or C | Refresh the current catalog or copy a path |
| Escape | Dismiss a dialog, clear search or leave gallery |

## Format coverage

Every regular file can be cataloged, including unrecognized formats. The [extension table](src/media.rs) groups items for browsing. Enrichment depends on the format, available metadata and scan settings.

| Family | Offline content |
| --- | --- |
| Images | Up to 640 px JPEG previews of supported JPEG, PNG, GIF, TIFF, BMP, ICO, WebP, EXR, HDR, PNM, TGA and QOI files. Selected EXIF fields and orientation when available. |
| Camera and design | Compatible RAW and HEIC containers can supply EXIF and embedded JPEGs. PSD and PSB can supply dimensions and an embedded preview. No RAW development or native HEIC decoding. |
| Audio and video | Supported audio tags, cover art and stream properties. Selected MP4 and QuickTime tracks provide duration, dimensions and codec information. No video frame extraction. |
| Documents | Basic uncompressed PDF information, selected Office and OpenDocument properties, available packaged previews and up to 256 characters from selected plain text, Markdown and subtitle formats. |
| Archives | ZIP, ZIPX, JAR, WAR, CBZ, APK and IPA directory entries when readable. Virtual members are browsable without extraction. Other archive formats are cataloged as files. |

Preview extraction is best effort. The raster reader caps input at 96 MiB and decoded buffers at 160 MiB. ZIP indexing limits directory size to 32 MiB and entry count to 100,000. Encrypted or unusual formats may only have file information. Native NeoFinder databases and parallel changes from other catalog applications are outside this version's scope.

## Library location

The local data directory contains `catalog.sqlite3`, `preferences.sqlite3` and `thumbnails/`. Treat it as private data. It can contain filenames, media metadata, thumbnails and text excerpts. Quit the app and copy the whole directory for a backup. The library stores native OS paths. It does not back up the files themselves.

| Platform | Default directory |
| --- | --- |
| macOS | `~/Library/Application Support/openNF` |
| Windows | `%LOCALAPPDATA%\openNF` |
| Linux | `$XDG_DATA_HOME/openNF` or `~/.local/share/openNF` |

Set `OPENNF_DATA_DIR` to use a separate directory. The browser keeps the working index in memory, virtualizes rows, bounds the decoded preview cache and evaluates larger result sets on a background executor. Memory usage grows with the number of entries and the amount of extracted metadata.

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

On macOS, the optional visual test harness renders a real Metal frame offscreen. The example scans a disposable copy of the app's assets.

```sh
work=$(mktemp -d)
cp -R assets "$work/Example"
OPENNF_DATA_DIR="$work/library" OPENNF_TEST_FOLDER="$work/Example" \
OPENNF_RENDER="$work/result.png" cargo run --locked --features visual-test
```

The current build has been exercised on Apple silicon. Windows and Linux still need native build and runtime checks. See [third-party notices](THIRD_PARTY.md) before distributing builds.

The five browsing modes draw on the [NeoFinder view guide](https://www.cdfinder.de/guide/1/1.1/view_content.html). [LightCraft](https://github.com/storytold/lightcraft) informed the panel layout. The controls are original GPUI components. No ArtCraft code or assets are included.
