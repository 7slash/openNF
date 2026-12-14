# <img src="assets/icon.svg" width="44" height="44" alt=""> openNF

**Find a file even when the drive is unplugged.** openNF catalogs folders, removable drives and mounted network shares. Scan each source once, then search across all of them to see which drive to reconnect. Previews, metadata and your notes stay in a local SQLite library.

![openNF showing a grid of landscape illustrations, a catalog sidebar and details for the selected image](docs/workspace.png)

## Run from source

openNF is a Rust desktop app built with [GPUI](https://gpui.rs/docs/installation/). Install [stable Rust](https://rustup.rs/) and the native tools for your platform. SQLite is bundled.

| Platform | Setup | Status |
| --- | --- | --- |
| [macOS](https://gpui.rs/docs/platforms/macos/) | Select full Xcode with the macOS SDK. The app compiles Metal shaders at runtime. | Tested on Apple silicon |
| [Windows](https://gpui.rs/docs/platforms/windows/) | Use Developer PowerShell with the MSVC Rust target, C++ workload and Windows SDK. Set `GPUI_FXC_PATH` if the SDK shader compiler isn't detected. | Native build and runtime unverified |
| [Linux](https://gpui.rs/docs/platforms/linux/) | Install the GPUI development packages for Wayland and X11, a graphics driver, `xdg-utils`, `xdg-desktop-portal` and a file chooser backend. | Native build and runtime unverified |

From the repository root, build and launch the app in a graphical session.

```sh
cargo run --locked --release
```

Use `cargo build --locked --release` to build without launching. For a local macOS app bundle, see [packaging instructions](docs/development.md#local-macos-bundle).

## Try your first catalog

1. Choose **Add Catalog** or drop a small folder onto the window. Click **Start Scan**. By default, openNF saves previews and metadata and indexes ZIP contents.
2. Select **All Items** to search across catalogs. Browse the results in Grid, List, Details, Columns or Gallery. Add a rating or tag in the inspector.
3. Once the scan finishes, you can eject the drive and keep searching. Reconnect it to open an original or choose **Refresh Catalog** to pick up changes.

| Try this search | What it finds |
| --- | --- |
| `"lake view" -draft` | The phrase “lake view” without “draft” |
| `kind:image rating:>=4` | Images rated four stars or higher |
| `is:offline ext:pdf` | PDFs on unavailable sources |
| `is:archived name:invoice` | Invoice entries inside indexed archives |

Save a search to rerun it as catalogs change, or put selected items in a collection. See the [user guide](docs/guide.md) for [search syntax](docs/guide.md#browse-and-search), [supported formats](docs/guide.md#format-coverage) and [keyboard shortcuts](docs/guide.md#keyboard-shortcuts).

## Protect your data

- **Keep the library private.** It can contain file paths, thumbnails, text excerpts and notes. Keep it outside your checkout. To back it up, quit openNF and copy the [whole library directory](docs/guide.md#library-location). Back up your original files separately.
- **Know which edits affect originals.** Ratings, tags and notes stay in openNF. On macOS, the separate **Finder tags and color** command writes to the original file.
- **Verify before refreshing.** Optional SHA-256 checksums let you [compare duplicates and check file integrity](docs/guide.md#duplicates-and-integrity). Every successful refresh replaces the previous baseline. Leave **Refresh on mount** off if you want to verify a drive first.

## Development and feedback

The [development guide](docs/development.md) covers tests, local packaging and scrolling benchmarks. When reporting a bug, include the app version, operating system, scan settings and steps to reproduce it with sample files. Remove private details from screenshots and logs. Keep real catalogs, thumbnails and CSV exports out of public issues.

## License and credits

No license has been selected for openNF’s original code, documentation or artwork. Third-party components retain their own terms. See [third-party notices](THIRD_PARTY.md) and the [vendored GPUI license](vendor/gpui_platform_macos/LICENSE-APACHE).

The five browsing modes draw on the [NeoFinder view guide](https://www.cdfinder.de/guide/1/1.1/view_content.html). [LightCraft](https://github.com/storytold/lightcraft) informed the panel layout. The controls are original GPUI components.
