# Third-party software

These terms apply to their respective components. The [project license](README.md#license-and-credits) for openNF’s own files is undecided.

## Files in this repository

- [GPUI’s macOS backend](vendor/gpui_platform_macos/README.md) is a modified copy of `gpui_platform_macos` 0.3.0. Keep the [Apache 2.0 license](vendor/gpui_platform_macos/LICENSE-APACHE), [NOTICE](vendor/gpui_platform_macos/NOTICE) and change notices in the source together. The notice includes the display-link and Ghostty credits.
- [Supplemental notices](packaging/notices) preserve terms and credits for existing dependencies. The [collector](scripts/notices.py) records source links and the revisions used to verify them.

## Direct dependencies

The versions and license expressions below come from the manifests resolved by [Cargo.lock](Cargo.lock). The bundled SQLite library has a separate [public domain dedication](https://www.sqlite.org/copyright.html).

| Crate | Version | Purpose | Declared license |
| --- | --- | --- | --- |
| `gpui` | 0.3.0 | Rendering and interaction | Apache-2.0 |
| `gpui_platform` | 0.3.0 | Native windows and platform backends | Apache-2.0 |
| `rusqlite` | 0.44.0 | Catalog storage | MIT |
| `image` | 0.25.10 | Image decoding and thumbnails | MIT OR Apache-2.0 |
| `kamadak-exif` | 0.6.2 | Photo metadata | BSD-2-Clause |
| `lofty` | 0.26.0 | Audio metadata | MIT OR Apache-2.0 |
| `zip` | 9.9.0 | ZIP archives | MIT |
| `chrono` | 0.4.46 | Dates and times | MIT OR Apache-2.0 |
| `unicode-segmentation` | 1.14.0 | Text navigation and selection | MIT OR Apache-2.0 |
| `anyhow` | 1.0.105 | Error reporting | MIT OR Apache-2.0 |

## Release notices

Generate a notice file for each target with Python 3.8 or newer. Omit `--target` to use the host.

```sh
python3 scripts/notices.py --strict --target x86_64-unknown-linux-gnu > THIRD-PARTY.txt
```

The collector reads [Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) for the locked default build, including transitive and build dependencies. It links to versioned source archives and deduplicates identical texts. Cargo may fetch missing packages. Set `CARGO_NET_OFFLINE=true` to restrict it to the local cache.

- For incomplete archives, the collector checks the upstream revision in `.cargo_vcs_info.json`. Recent objc2 releases link to the MIT terms, so it also retains the earlier MIT notice. For crates offering Apache-2.0 as an alternative, it can use the [standard Apache terms in anyhow 1.0.105](https://docs.rs/crate/anyhow/1.0.105/source/LICENSE-APACHE).
- [SeaHash 4.1.0](https://docs.rs/crate/seahash/4.1.0/source/Cargo.toml) declares MIT. The [next upstream commit](https://gitlab.redox-os.org/redox-os/seahash/-/commit/3088c5c912b70b586d27bf553fbe964e025a2c89) added only the missing license. The collector checks the release revision and the SHA-256 of the local text against that fix.
- GPUI’s platform code, HTTP client and renderers credit [Microsoft Terminal](packaging/notices/terminal-MIT.txt), [Isahc](packaging/notices/isahc-MIT.txt), [Slug](packaging/notices/slug-MIT.txt) and [X11 sources](packaging/notices/gpui-x11.txt). Recheck the source headers when upgrading GPUI. Wayland protocol XML files carry separate notices for generated bindings.

Investigate entries marked `REVIEW`. For missing package licenses, `--extra DIRECTORY` accepts reviewed `<crate>-<version>.txt` files. Strict mode returns a nonzero exit status for unresolved entries. The macOS packaging script uses strict mode and includes the output in `Contents/Resources/THIRD-PARTY.txt`.

## Binary distribution

Strict mode checks for missing texts. Before publishing binaries, compare the notices with the code and native libraries that actually ship.

- On macOS and Linux, the font stack uses `option-ext` 0.2.0. Make the corresponding source available under [MPL-2.0 section 3.2](https://www.mozilla.org/en-US/MPL/2.0/#distribution-of-executable-form) and tell recipients where to obtain it. The collector links to the [unmodified source archive](https://static.crates.io/crates/option-ext/option-ext-0.2.0.crate). The macOS build also uses `cbindgen` under MPL-2.0 as a build tool.
- On Linux, `wayland-protocols-plasma` declares MIT, while the [KDE blur protocol](https://docs.rs/crate/wayland-protocols-plasma/0.3.12/source/plasma-wayland-protocols/src/protocols/blur.xml) declares LGPL-2.1-or-later. Check which generated bindings ship and review the applicable terms. Confirm whether `freetype-sys` linked system FreeType or compiled its bundled copy, which has [separate license and credit terms](https://freetype.org/license.html).
