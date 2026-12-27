# Using openNF

[Build and run openNF](../README.md#run-from-source) · [Search examples](#browse-and-search) · [Shortcuts](#keyboard-shortcuts) · [Backups](#library-location)

## Start a library

1. Choose **Add Catalog** or drop folders onto the window. Each selected folder or volume becomes a separate catalog. A batch shares the scan options shown in the dialog.
2. Choose the scan options and click **Start Scan**. By default openNF scans all levels, skips hidden files, saves [previews up to 640 px](#choose-saved-previews) and metadata, and indexes ZIP contents. Checksums and refresh on mount are off. For a faster inventory, turn off **Save previews and metadata** and **Browse ZIP contents**. This skips text excerpts and media previews. On macOS, Finder tags and colors are still recorded.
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

### Upgrade an older library

Back up the library, connect the original drives and refresh each catalog once before reorganizing files. This records drive and file identities and enables new metadata and previews. For older snapshots without an identity, openNF checks sampled entries including file timestamps and asks you to reconnect if they disagree.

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
- **Storage** shows the current data folder and lets you [switch library locations](#library-location) on the next launch.

Drag the sidebar’s right edge to resize it. openNF remembers the width when you hide the sidebar or restart the app. Collapse individual sections to keep frequently used groups visible. **Reset defaults** restores preferences and keeps catalogs, annotations, collections and saved searches.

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

## Choose saved previews

In **Settings → Scanning**, turn on **Save previews and metadata** to choose a default for new catalogs. You can also choose when starting a scan. For an existing catalog, connect its source, right-click the catalog and choose **Refresh catalog…**. Each catalog remembers its own choice.

- **Embedded** uses the file’s built-in preview when available. It can save decoding time, though some cameras store very small thumbnails. If needed, openNF generates a preview. Both are capped at 640 px.
- **256 px**, **640 px** (default) and **1280 px** set the maximum length of the longest edge. Choose 256 px to save space or 1280 px for more detail offline. Smaller originals, embedded covers and previews supplied by other apps may be smaller than the selected size.

Changing the choice rebuilds previews on the next successful refresh. Adjusting the grid thumbnail size only changes the display. After upgrading an older catalog, refresh once with previews enabled to fill in missing previews, including HEIC photos. Existing saved images are reused when the choice stays the same.

During fast scrolling, a blurry version of each saved preview can appear briefly while the sharper image loads. The first time you open an older library, openNF builds these small images from saved previews. Large libraries may take longer to open that first time. You can leave the original drive disconnected. The grid and filmstrip show file type icons for items without saved previews.

## Preview and use originals

**Gallery**, **Full Screen Gallery**, **Columns** and the inspector show the selected image from its saved preview first. When the source is connected, openNF checks the drive and file identity and loads the original in the background, even if you scanned without saving previews. The original stays in memory only while needed. The saved preview size has no effect on its resolution.

If the source is offline, the file was replaced or the format is unsupported, openNF keeps the saved preview when available. Reconnecting the source lets the current image upgrade automatically. Very large images may be reduced to fit memory and graphics limits.

Choose **View → Full Screen Gallery** or press **Cmd + Return** on macOS or **Ctrl + Enter** on Windows and Linux. In Gallery, you can also double-click the large image or click the full-screen button beside the caption. Only the image appears on a black background. Use the arrow keys to browse images in the current results, **Space** to advance or **Home** and **End** to jump to the first or last image. Press **Escape** or double-click to return to the previous view with the last image selected.

Outside Full Screen Gallery, press **Space** on macOS for [Quick Look](https://developer.apple.com/documentation/quicklookui/qlpreviewpanel). A connected PDF can be paged through in Quick Look. If the source is offline, openNF can show the cached preview instead. On Windows and Linux, **Space** toggles Gallery.

On macOS, right-click a file and choose **Open With** to select an application or browse for another one. Drag a file or selection of available originals into Finder or another application. The destination controls the operation. openNF checks the entire selection in the background as the drag begins. If a slow drive or large selection is still being checked when the pointer leaves the window, retry with a pause before crossing the edge, or select fewer files. Virtual archive entries must be extracted first.

**Finder tags and color** edits the original on a verified macOS volume. It reads live values when you open the editor and checks for changes before saving. Scanning imports Finder metadata for offline search. Ordinary tags and ratings in openNF stay local, and Undo for local annotations does not undo Finder edits.

## Organize files across catalogs

Shift-click to select a range or Cmd/Ctrl-click to toggle individual items. Use the selection inspector or right-click to rate, favorite, add or remove tags, copy paths or export the selection as CSV. Batch tag changes preserve notes. Undo and redo cover ratings, favorites, tags and notes. The app keeps up to 50 recent edits in memory, fewer for large batches. Reloading the catalog clears this history.

Choose **New Collection** to group the selected items without duplicating files. Use **Manage Collections** to add or remove items later. A collection has fixed membership while a saved search finds current matches each time you open it. **Show in Catalog** takes you from a search or collection to the item's parent folder, even offline.

## Keyboard shortcuts

Use Cmd on macOS and Ctrl on Windows and Linux. Click the results first to use single-key shortcuts.

| Shortcut | Action |
| --- | --- |
| Cmd/Ctrl + O or F | Add catalogs or focus search |
| / | Focus search from the results |
| Cmd/Ctrl + comma | Settings |
| Cmd/Ctrl + Shift + P or Shift + F | All Actions or Filters |
| Cmd/Ctrl + D | Name or edit the current search |
| Cmd/Ctrl + Alt + F | Choose search catalogs |
| Cmd/Ctrl + 1 through 5 | Switch between the five views |
| Cmd + Return / Ctrl + Enter | Toggle Full Screen Gallery |
| Arrow keys, Space, Escape in Full Screen Gallery | Browse images, advance or exit |
| Cmd/Ctrl + plus or minus | Enlarge or shrink grid thumbnails |
| Cmd/Ctrl + Shift + L | Show All Items |
| Arrow keys, Enter | Select and open or browse |
| Shift + arrow keys, Cmd/Ctrl + A | Extend the selection or select all results |
| Cmd/Ctrl + Shift + A | Reduce a multiple selection to the current item |
| Cmd/Ctrl + ↑ | Go to the enclosing folder |
| Cmd/Ctrl + [ or ] | Back or forward |
| Cmd + / on macOS, F1 elsewhere | Help |
| Space, I | Quick Look (Gallery fallback) or toggle inspector |
| Cmd/Ctrl + B or I | Toggle sidebar or inspector |
| F, 0 through 5 | Toggle favorite or set rating, with 0 clearing the rating |
| Cmd/Ctrl + T or G | Edit tags or manage collections |
| Cmd/Ctrl + Shift + N | New collection with the selection |
| Cmd/Ctrl + Z or Shift + Z | Undo or redo an annotation |
| Cmd/Ctrl + L or Shift + R | Show in Catalog or reveal the original in the file manager |
| Cmd/Ctrl + Shift + I | Catalog information |
| Cmd/Ctrl + R | Refresh the current catalog |
| Cmd/Ctrl + Shift + C | Copy selected paths |
| Cmd/Ctrl + Alt + R | Refresh all online catalogs |
| Cmd/Ctrl + E or Shift + E | Export results or just the selection as CSV |
| Escape | Dismiss a dialog, reduce a selection to one item, clear search or leave Gallery |

## Format coverage

Every regular file can be cataloged, including unrecognized formats. The [extension table](../src/media.rs) groups items for browsing. Enrichment depends on the format, available metadata and scan settings.

| Family | Offline content |
| --- | --- |
| Images | JPEG, PNG, GIF, TIFF, BMP, ICO, WebP, EXR, HDR, PNM, TGA and QOI. On macOS, [ImageIO](https://developer.apple.com/documentation/imageio/cgimagesource) can also decode HEIC and HEIF photos without an embedded JPEG, AVIF, JPEG 2000, ICNS and other system-supported formats. |
| Camera and design | Selected EXIF fields, orientation, compatible RAW previews and Photoshop images. macOS can render supported camera formats, SVG and PDF-compatible Illustrator files. Packaged artwork includes Sketch, Figma, Adobe XD, Procreate, Krita, OpenRaster, FreeCAD and 3MF when a usable image is present. |
| Audio and video | Supported audio tags, cover art and stream properties. Selected MP4 and QuickTime tracks provide duration, dimensions and codec information. On macOS, [AVFoundation](https://developer.apple.com/documentation/avfoundation/avassetimagegenerator) generates a thumbnail for supported local movies. |
| Documents and books | First-page PDF previews and page counts on macOS using [Core Graphics](https://developer.apple.com/documentation/coregraphics/cgpdfdocument), basic PDF information, selected Office and OpenDocument properties, Office, OpenDocument and iWork previews, EPUB covers and CBZ covers or first pages. |
| Text and code | Up to 256 characters of searchable text for supported plain text, Markdown, subtitles, CSV and source code. On macOS a page preview is rendered from the first 1 KiB. |
| Archives | ZIP, ZIPX, JAR, WAR, CBZ, APK and IPA directory entries when readable. Virtual members are browsable without extraction. Other archive formats are cataloged as files. |

On macOS, openNF also asks [Quick Look](https://developer.apple.com/documentation/quicklookthumbnailing/creating-quick-look-thumbnails-to-preview-files-in-your-app) for thumbnails of eligible files, including rich text, fonts, 3D models and other registered document types. Coverage depends on the macOS version, installed codecs and thumbnail providers. Some files that open with Space have no static thumbnail. Ordinary folders and individual archive members do not get these previews.

Preview extraction is best effort. The portable raster reader caps input at 96 MiB and decoded buffers at 160 MiB. ZIP indexing limits directory size to 32 MiB and entry count to 100,000. Individual packaged preview images are limited to 4 MiB. Encrypted or unusual formats may only have file information. Native NeoFinder databases and parallel changes from other catalog applications are outside this version's scope.

## Library location

The local data directory contains `catalog.sqlite3`, `preferences.sqlite3` and `thumbnails/`. Treat it as private data. It can contain filenames, media metadata, thumbnails, text excerpts, physical storage notes, checksums and retained annotations for missing files. Quit the app and copy the whole directory for a backup. The library stores native OS paths. It does not back up the files themselves.

| Platform | Default directory |
| --- | --- |
| macOS | `~/Library/Application Support/openNF` |
| Windows | `%LOCALAPPDATA%\openNF` |
| Linux | `$XDG_DATA_HOME/openNF` or `~/.local/share/openNF` |

You can catalog files on a mounted network share. Keep the active library on a local filesystem because [SQLite’s write-ahead log](https://www.sqlite.org/wal.html) does not support network filesystems.

To change where openNF stores your library, go to **Settings → Storage → Choose Folder**. Select an empty, writable folder outside the current library and your catalog sources. Make sure it has room for the whole library. **Cancel Change** undoes the selection before you restart.

Quit all copies of openNF and reopen the app. The first launch can take longer while openNF copies the databases and previews. Check **Current data folder** to confirm the switch. The old copy stays in place and no longer receives updates. Keep `location.sqlite3` in the default directory, even if you remove the old library files. It tells openNF where to find your data. Resetting preferences preserves this location.

If copying fails, openNF keeps the original library active. A partial copy may remain in the destination. Pick a fresh empty folder to try again. If the active library is on an external drive, connect it before starting openNF.

Set `OPENNF_DATA_DIR` to override the saved location. This disables the folder picker and leaves the saved location unchanged. Choose a location outside the folders you plan to scan and outside your Git checkout. Keep backups and CSV exports private too.

The browser keeps the working index in memory, virtualizes rows, bounds the decoded preview cache and evaluates larger result sets on a background executor. Memory usage grows with the number of entries and the amount of extracted metadata.
