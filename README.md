# <img src="assets/icon.svg" width="44" height="44" alt=""> openNF

> [!WARNING]
> **openNF is a work in progress and is not stable.** Expect bugs and changes between versions. Keep separate backups of your library and your original files.

**Find files on drives you’ve unplugged.** Scan a folder, removable drive or mounted network share while it’s connected. openNF saves a searchable catalog on your computer. You can browse previews, read metadata and organize files offline. When you need the original, the inspector shows which drive to reconnect and where to look.

**Version 0.2.4** · [Run from source](#run-from-source) · [User guide](docs/guide.md) · [Search examples](#search-across-drives) · [Keyboard shortcuts](docs/guide.md#keyboard-shortcuts) · [Contributing](#contributing)

![openNF on macOS showing a grid of Nikon NEF photos in the 2026 catalog. The inspector shows a camp stove photo, its camera settings and its location on disk.](docs/workspace.png)

*The `kind:image` filter finds 979 images in the 2026 catalog. Select a photo to see the camera, lens, exposure settings and capture date.*

## Run from source

Install [stable Rust](https://rustup.rs/) and the [GPUI prerequisites](https://gpui.rs/docs/installation/) for your platform. openNF bundles SQLite.

| Platform | Setup | Status |
| --- | --- | --- |
| [macOS](https://gpui.rs/docs/platforms/macos/) | Select full Xcode with the macOS SDK. openNF compiles Metal shaders at runtime. | Tested on Apple silicon |
| [Windows](https://gpui.rs/docs/platforms/windows/) | Use Developer PowerShell, the MSVC Rust target, the C++ workload and the Windows SDK. Set `GPUI_FXC_PATH` to `fxc.exe` if needed for release builds. | Native build and runtime unverified |
| [Linux](https://gpui.rs/docs/platforms/linux/) | Install the Wayland and X11 development packages, a compatible graphics driver, `xdg-utils`, `xdg-desktop-portal` and a file chooser backend. | Native build and runtime unverified |

From the repository root, run the app in a graphical session.

```sh
cargo run --locked --release
```

Use `cargo build --locked --release` to build without launching. On macOS, the [local packaging script](docs/development.md#local-macos-bundle) builds an ad hoc signed `dist/openNF.app` that you can drag into Applications.

## Create your first catalog

1. Choose **Add Catalog** or drop folders onto the window. Each folder or mounted volume gets its own catalog. A batch shares the same scan options.
2. Click **Start Scan**. By default, openNF scans all levels, skips hidden files and links, saves metadata and previews up to 640 px, and indexes ZIP contents. Checksums and automatic refresh are off.
3. Once the scan finishes, select a file and mark it as a favorite in the inspector. If you scanned a removable drive, you can now eject it. Choose **All Items** and search for `is:favorite`.
4. Reconnect the drive to **Open** or **Reveal** the original. Use **Refresh Catalog** to pick up changes or **Refresh All Online** to update all connected sources. If a source moved, [reconnect it at its new location](docs/guide.md#refresh-and-reconnect) before refreshing.

Scans run in the background. You can browse the previous snapshot during a refresh. openNF generates previews in parallel and can reuse them for unchanged files, including files it recognizes after a move.

## Browse and organize offline

- Switch between **Grid**, **List**, **Details**, **Columns** and **Gallery**. In List, expand folders and indexed ZIPs to see what’s inside. Extract archive entries separately to open them.
- Group catalogs by project and record where you store each drive. Drag the sidebar’s right edge to resize it. openNF remembers the width.
- Rate, favorite or tag a selection, add notes to individual files and group items from different drives in a collection. Export the results or just the selection as CSV.

**Gallery**, **Columns** and the inspector show the saved preview first. When the source is connected, openNF checks the selected image and loads the original in the background. You can still browse saved previews offline.

For **Full Screen Gallery**, double-click the large image in Gallery or press **Cmd + Return** on macOS or **Ctrl + Enter** on Windows and Linux. Use the arrow keys to browse images and **Escape** to return to your previous view.

On macOS, press **Space** for Quick Look. If the original is unavailable, Quick Look can show the saved preview. On Windows and Linux, Space toggles Gallery.

### Saved previews

Depending on the format, openNF can save photo thumbnails and EXIF data, audio tags and cover art, document and design previews, and short searchable excerpts from text and code. macOS also supports HEIC and compatible camera RAW files, movie frames, PDF first pages and thumbnails from installed Quick Look providers. See [format coverage and limits](docs/guide.md#format-coverage).

In **Settings → Scanning**, [choose a preview size](docs/guide.md#choose-saved-previews) for new catalogs. Choose **Embedded** to prefer a built-in preview, or limit the longest edge to 256, 640 or 1280 px. To change an existing catalog’s settings or retry missing previews after upgrading, connect its source and choose **Refresh Catalog**.

## Search across drives

Choose **All Items** to search the whole library, or click the magnifier to select specific catalogs. Terms combine with AND. Use uppercase `OR` for alternatives, quotes for phrases and a leading minus to exclude a term.

| Search | What it finds |
| --- | --- |
| `ext:nef make:Nikon captured:2026-10-23` | Nikon RAW photos taken on the date shown above |
| `kind:image rating:>=4` | Images rated four or five stars |
| `(ext:mov OR ext:mp4) duration:>=1:30` | MOV or MP4 files at least 90 seconds long |
| `"lake view" -draft` | The phrase “lake view” without “draft” |
| `is:offline is:favorite` | Favorites on disconnected drives |
| `is:archived name:invoice` | Entries with “invoice” in their names inside indexed archives |

Use **Filter → Metadata** to build a query. Click the bookmark to save the query and its scope. A saved search shows current matches each time you open it. A collection keeps the items you picked. See the [search reference](docs/guide.md#browse-and-search).

## Duplicates and integrity

**Possible Duplicates** matches names and nonzero sizes. Enable **SHA-256 checksums** when scanning to find differently named copies. **Verified Duplicates** compares saved checksums and sizes, even offline. Neither view deletes files.

To check the originals against the previous scan, run **Verify Checksums** on the connected drive **before refreshing**. A successful refresh replaces the baseline, or removes it if checksums are off. Leave **Refresh on mount** off if you want to [verify a drive first](docs/guide.md#duplicates-and-integrity).

## Protect your data

- **Keep the library on a local drive.** You can catalog network shares, but the library uses [SQLite’s write-ahead log](https://www.sqlite.org/wal.html), which requires local storage. Choose a drive that stays connected when your sources are offline.
- **To change the library location**, go to **Settings → Storage → Choose Folder**. Select an empty folder outside your sources and current library. On restart, openNF copies your catalogs, previews and settings there and leaves the old copy in place.
- **Back up the library and originals separately.** Quit openNF and copy the [whole library directory](docs/guide.md#library-location). The SQLite databases, previews and CSV exports can contain private paths, notes and text excerpts. Keep them out of the repository.
- **Know which edits affect originals.** Ratings, favorites, tags and notes stay in openNF. On macOS, the separate **Finder Tags and Color** command writes to the original file.

## Contributing

Pull requests for bug fixes, documentation and focused improvements are welcome. The maintainer decides which changes to merge based on the project’s goals and long-term maintenance needs.

**Before starting a major feature, redesign or large refactor, please open an issue and wait for feedback on the scope.** Early discussion can save you time, but it doesn’t guarantee a merge.

See [how to contribute](CONTRIBUTING.md) for bug reports and pull requests. The [development guide](docs/development.md) covers tests, packaging and benchmarks.

## License and credits

openNF’s original code, documentation and artwork are licensed under the [Apache License 2.0](LICENSE). Section 6 covers use of names and trademarks. Third-party components retain their own licenses. See [third-party notices](THIRD_PARTY.md) and the [vendored GPUI license](vendor/gpui_platform_macos/LICENSE-APACHE).

The five browsing modes draw on the [NeoFinder view guide](https://www.cdfinder.de/guide/1/1.1/view_content.html). [LightCraft](https://github.com/storytold/lightcraft) informed the panel layout. The controls are original GPUI components.
