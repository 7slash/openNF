# Third-party software

The following direct dependencies and license declarations come from the locked Cargo manifests. GPUI provides the desktop interface. No ArtCraft widgets, icons or fonts are bundled.

| Crate | Version | Purpose | Declared license |
| --- | --- | --- | --- |
| `gpui` | 0.3.0 | Rendering and interaction | Apache-2.0 |
| `gpui_platform` | 0.3.0 | Native windows and platform backends | Apache-2.0 |
| `rusqlite` | 0.44.0 | Catalog storage | MIT |
| `image` | 0.25.10 | Image decoding and thumbnails | MIT OR Apache-2.0 |
| `kamadak-exif` | 0.6.2 | Photo metadata | BSD-2-Clause |
| `lofty` | 0.26.0 | Audio metadata | MIT OR Apache-2.0 |
| `zip` | 8.6.0 | ZIP archives | MIT |
| `chrono` | 0.4.46 | Dates and times | MIT OR Apache-2.0 |
| `unicode-segmentation` | 1.14.0 | Text navigation and selection | MIT OR Apache-2.0 |
| `anyhow` | 1.0.105 | Error reporting | MIT OR Apache-2.0 |

The macOS build includes a [modified copy of the GPUI 0.3.0 macOS backend](vendor/gpui_platform_macos/README.md). Its [Apache 2.0 license](vendor/gpui_platform_macos/LICENSE-APACHE) and [notice covering the display-link code](vendor/gpui_platform_macos/NOTICE) are included by the collector.

The bundled SQLite library has a separate [public domain dedication](https://www.sqlite.org/copyright.html).

## Release notices

Run the Python 3 collector for each release target. Omit `--target` for the host.

```sh
python3 scripts/notices.py --target x86_64-unknown-linux-gnu > THIRD-PARTY.txt
```

The collector uses [Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) and the default feature set. It includes transitive and build dependencies, links to versioned source archives and deduplicates license texts. Cargo may fetch uncached packages. Set `CARGO_NET_OFFLINE=true` to use only cached packages.

For incomplete crate archives, the collector matches `.cargo_vcs_info.json` revisions to upstream notices in `packaging/notices`. It prints the source link for each match. Recent objc2 revisions link to MIT terms, so the collector also retains the earlier project's MIT notice. For packages offering Apache-2.0 that lack a license text, the collector uses the standard terms in [anyhow 1.0.105](https://docs.rs/crate/anyhow/1.0.105/source/LICENSE-APACHE).

Entries marked `REVIEW` need upstream verification. Pass `--extra DIRECTORY` to include reviewed `<crate>-<version>.txt` files. Add `--strict` to return an error for unresolved entries. Review attribution, source availability and native components against the actual binary before distributing the notices with it.

## Items for review

- GPUI depends on [SeaHash 4.1.0](https://crates.io/crates/seahash/4.1.0), which declares MIT. Its archive omits a standalone license, and the corresponding upstream notice could not be verified. The collector lists the package authors and reference MIT terms from `anyhow`. Strict mode flags this entry until a verified notice is supplied.
- The macOS and Linux font stack pulls in `option-ext` 0.2.0. Its [MPL-2.0 terms](https://www.mozilla.org/en-US/MPL/2.0/#distribution-of-executable-form) cover access to the corresponding source when distributing covered code. The collector includes a [source archive link](https://static.crates.io/crates/option-ext/option-ext-0.2.0.crate). The macOS build also uses `cbindgen` under MPL-2.0 as a build tool.
- On Linux, `wayland-protocols-plasma` declares MIT, while its KDE blur protocol XML declares LGPL-2.1-or-later. Check the generated bindings when packaging Wayland support. Confirm whether `freetype-sys` linked system FreeType or compiled its bundled copy, which has [separate license and credit terms](https://freetype.org/license.html).
