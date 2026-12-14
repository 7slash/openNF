# <img src="assets/icon.svg" width="44" height="44" alt=""> openNF

**Find files on drives you’ve unplugged.** openNF is a desktop catalog for folders, removable drives and network shares. Scan a source while it’s connected, then search its contents and browse saved previews offline. The inspector shows which drive to reconnect and where to find the original.

[Run from source](#run-from-source) · [User guide](docs/guide.md) · [Search examples](#search-across-drives) · [Keyboard shortcuts](docs/guide.md#keyboard-shortcuts)

![openNF showing 16 illustrations across three catalogs. The inspector shows the preview, rating, tags and path for Alpine Lake.jpg on the offline Print Archive drive.](docs/workspace.png)

*Only one of these three sample catalogs is online. You can still pick a cover image, rate it and add it to a collection.*

## What you can do

- **Browse an archive.** Switch between Grid, List, Details, Columns and Gallery. Open indexed ZIPs to see the files inside.
- **Keep track of drives.** Group catalogs by project, record where each drive is stored and save searches that span several catalogs.
- **Find duplicate files.** Compare names and sizes for possible matches, or enable SHA-256 checksums to [find identical copies and verify originals](docs/guide.md#duplicates-and-integrity).

## Run from source

Install [stable Rust](https://rustup.rs/) and the native tools for [GPUI](https://gpui.rs/docs/installation/) on your platform. openNF bundles SQLite.

| Platform | Setup | Status |
| --- | --- | --- |
| [macOS](https://gpui.rs/docs/platforms/macos/) | Select full Xcode with the macOS SDK. The app compiles Metal shaders at runtime. | Tested on Apple silicon |
| [Windows](https://gpui.rs/docs/platforms/windows/) | Use Developer PowerShell with the MSVC Rust target, C++ workload and Windows SDK. Set `GPUI_FXC_PATH` if the SDK shader compiler isn't detected. | Native build and runtime unverified |
| [Linux](https://gpui.rs/docs/platforms/linux/) | Install the GPUI development packages for Wayland and X11, a graphics driver, `xdg-utils`, `xdg-desktop-portal` and a file chooser backend. | Native build and runtime unverified |

From the repository root, build and launch openNF in a graphical session.

```sh
cargo run --locked --release
```

Use `cargo build --locked --release` to build without launching.

On macOS, follow the [packaging instructions](docs/development.md#local-macos-bundle) to build `dist/openNF.app`. Drag the app into your Applications folder to install it.

## Create your first catalog

1. Choose **Add Catalog** or drop a folder onto the window. Click **Start Scan**. By default, openNF saves previews and metadata and indexes ZIP contents.
2. Once the scan finishes, select a file and mark it as a favorite in the inspector. If you scanned a removable drive, you can now eject it.
3. Select **All Items** and search for `is:favorite`. Reconnect the drive to open the original. Choose **Refresh Catalog** to pick up changes made since the scan.

Set the [saved preview size](docs/guide.md#choose-saved-previews) in **Settings → Scanning** or choose it per catalog. Use embedded previews when available, or generate previews up to 256, 640 or 1280 px. On macOS, refresh older catalogs once to pick up missing HEIC and other newly supported previews.

## Search across drives

Combine names, tags and metadata in the search box. For example, `tag:Alpine is:offline` finds the tagged cover image in the sample library above.

| Try this search | What it finds |
| --- | --- |
| `"lake view" -draft` | The phrase “lake view” without “draft” |
| `kind:image rating:>=4` | Images rated four stars or higher |
| `is:offline is:favorite` | Favorites on disconnected drives |
| `is:archived name:invoice` | Invoice entries inside indexed archives |

Click the bookmark to save a query and its scope. A saved search reflects later scans. A collection keeps the items you choose. See the [search reference](docs/guide.md#browse-and-search) and [supported formats](docs/guide.md#format-coverage).

## Protect your data

- **Keep the library private.** The local SQLite library can contain file paths, thumbnails, text excerpts and notes. Keep it outside your checkout. To back it up, quit openNF and copy the [whole library directory](docs/guide.md#library-location). Back up your original files separately.
- **Know which edits affect originals.** Ratings, tags and notes stay in openNF. On macOS, the separate **Finder tags and color** command writes to the original file.
- **Verify before refreshing.** If you use checksums, run **Verify Checksums** before refreshing a drive. A successful refresh replaces the previous baseline. Leave **Refresh on mount** off if you want to verify a drive first.

## Development and feedback

The [development guide](docs/development.md) covers tests, local packaging, [scan benchmarks](docs/development.md#measuring-scans) and scrolling benchmarks. When reporting a bug, include the app version, operating system, scan settings and steps to reproduce it with sample files. Remove private details from screenshots and logs. Keep real catalogs, thumbnails and CSV exports out of public issues.

## License and credits

openNF’s original code, documentation and artwork are licensed under the [Apache License 2.0](LICENSE). Section 6 covers use of names and trademarks. Third-party components retain their own licenses. See [third-party notices](THIRD_PARTY.md) and the [vendored GPUI license](vendor/gpui_platform_macos/LICENSE-APACHE).

The five browsing modes draw on the [NeoFinder view guide](https://www.cdfinder.de/guide/1/1.1/view_content.html). [LightCraft](https://github.com/storytold/lightcraft) informed the panel layout. The controls are original GPUI components.
