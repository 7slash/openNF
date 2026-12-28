# Using openNF

[Build and run openNF](../README.md#run-from-source) · [Search examples](#browse-and-search) · [Shortcuts](#keyboard-shortcuts) · [Backups](#back-up-and-restore)

## Start a library

1. Choose **Add Catalog** or drop folders onto the window. Each selected folder or volume becomes a separate catalog. A batch shares the scan options shown in the dialog.
2. Choose the scan options and click **Start Scan**. By default openNF scans all levels, skips hidden files, saves [previews up to 640 px](#choose-saved-previews) and metadata, and indexes ZIP contents. Checksums, Finder comments and refresh on mount start off. For a faster inventory, turn off **Save previews and metadata** and **Browse ZIP contents**. This skips text excerpts and media previews. On macOS, Finder tags and colors are still recorded.
3. Use **All Items** to search across sources. Select a catalog to browse its top level. Double-click a folder or indexed ZIP to go inside. The filter menu can include subfolders even when the search field is empty.
4. Use the inspector to rate items, mark favorites, add comma-separated tags or write a note. These changes stay in the library. **Open** and **Reveal** use the original file when available.
5. Right-click a catalog to see its information, rename it, reconnect a moved source or refresh it. **Remove Catalog** asks for confirmation and deletes the snapshot, cached previews and annotations. The original files stay in place.

## Organize and maintain catalogs

Choose **Catalog → New Catalog Folder** or use the folder button beside **Catalogs**. Enter a path such as `Clients/2026/Studio` to create several levels at once. Right-click a catalog and choose **Organize Catalog** to assign a folder, physical location (such as a shelf or box) and notes. You can also drag a catalog onto a folder in the sidebar. To return it to the top level, drop it on the **Catalogs** heading or clear the folder in its details. **Catalog Information** shows the last scan's capacity and free space when the drive provides them.

Click a folder name to browse its catalogs and those in subfolders together. Use the disclosure arrow to collapse it, or its menu to rename, move or remove it. Removing a folder moves its children up one level. These changes affect the sidebar only.

### Find a drive

Click the online count in the lower left or press **Cmd/Ctrl + Shift + O** to open **Catalog Overview**. Search across names, paths, catalog folders, physical locations and notes. Words can match different fields, so `film cabinet` can find a catalog in a Film folder stored in a cabinet. Use **Online**, **Offline** or **Skipped files** to narrow the list. Click a column heading to sort by name, indexed size, last scan or free space. Click again to reverse the order and keep the selected drive in view. Drives without a free-space reading stay at the end when sorting by free space. Use the arrow keys and Enter to browse a catalog. Its information button opens the drive card. Right-click for catalog actions without leaving your current search.

**Export CSV** in this window exports the filtered inventory in the displayed order. Capacity and free space reflect the last scan. Two catalogs on the same volume can report the same free space. Adding those numbers together would overstate the storage available.

### Refresh and reconnect

- **Refresh Catalog** updates one snapshot. **Refresh All Online** checks which sources are connected and uses each catalog's saved options. Scans run in the background. Canceling keeps the previous snapshot of the current catalog. Earlier completions in the batch stay available.
- **Refresh on mount** is off by default. With openNF running, it queues a refresh when a source comes back online at its recorded location. It requires a unique, persistent drive and folder identity. On macOS, openNF listens for volume notifications and also checks availability periodically. Drives already online at startup do not trigger a refresh.
- **Exclusions** are comma-separated and case-insensitive. For example, `*.tmp, Cache, exports/*.log` skips temporary files, folders named Cache and matching logs under exports. Use `?` for one character and `*` for any number. A slash makes the pattern relative to the catalog root. The scanner also skips links, special files and its own library directory.
- The scanner checks the root identity when it starts and before publishing. A disconnected or mismatched drive, a read failure affecting a previously indexed entry, or an unexpectedly empty refresh of a populated source leaves the prior snapshot intact. New catalogs can report skipped entries.
- **Reconnect Catalog** lets you review a moved source. Check the old and new paths and the number of matching entries before confirming. The comparison samples up to 32 relative paths. It cannot prove two drives are identical. Reconnecting keeps the snapshot. Refresh separately to index changes.

After a scan, click the report icon beside the online count or choose **Catalog → Last Scan Report**. The report covers the latest batch in this session, including failed, disconnected and canceled sources. Click a row to copy the details or copy the full report. A successful scan also stores the skipped total and up to 100 example paths and reasons per catalog. Click the skipped count in **Catalog Information** or the status bar to see them later. Older snapshots may have only a count. Hidden and excluded files follow your scan settings.

### Upgrade an older library

Back up the library, connect the original drives and refresh each catalog once before reorganizing files. This records drive and file identities and enables new metadata and previews. For older snapshots without an identity, openNF checks sampled entries including file timestamps and asks you to reconnect if they disagree.

Within a catalog, ratings, favorites, tags, notes and collection membership follow a unique file identity through moves and renames. When checksums are enabled, a unique SHA-256 match can also identify a file that was copied and then removed from the old location. openNF keeps recoverable annotations for missing or temporarily excluded files until they return or you remove the catalog. Recovery is limited when a file system lacks stable IDs, the move crosses catalogs or more than one file matches.

### Duplicates and integrity

**Possible Duplicates** finds files with matching names and nonzero sizes. For content matching, enable **SHA-256 checksums** on each catalog you want to compare. The scan reads every regular file, which can take time on large or network drives. An archive is hashed as one file. **Verified Duplicates** finds files with identical stored digests and sizes, including differently named copies on disconnected drives. Sort by **SHA-256** to group them or find matching files from the inspector. Neither view deletes files.

To check one file, right-click a candidate and choose **Compare Copies**. The first row identifies your selection. Other rows distinguish a matching SHA-256, a recorded difference in content, and a name-and-size match with incomplete checksum coverage. The comparison uses the entire library. Click a row to show it in its folder, or use the arrow keys and Enter. **Copy All Paths** includes the selected file. Records in overlapping catalogs can refer to a single physical file. A match describes the last scans and cannot establish that you still have an independent backup.

**Verify Checksums** reads the current originals and compares them with the last scan. The report counts matches, changes, missing files, read errors and files without a baseline. Use **Copy report** for the full list of issues, including each affected path. Verification leaves the saved checksums unchanged.

**Verify before refreshing** if you want to detect unexpected changes. Every successful refresh, including one triggered on mount, replaces the baseline. Refreshing with checksums off removes the current baseline. Leave automatic refresh off for archives you want to verify first.

## Set up the workspace

Open **Settings** at the bottom of the sidebar or press **Cmd/Ctrl + comma**. Changes save automatically.

- **General** sets the view, sidebar, inspector and smooth scrolling. The app respects the system's reduced motion preference.
- **Browsing** adjusts thumbnail size, grid details, row density and sort order.
- **Scanning** sets depth, hidden files, previews, ZIP indexing, checksums and automatic refresh for new catalogs. Refresh opens with the options saved for that catalog.
- **Storage** shows your current data folder. From here you can [back up or restore your library](#back-up-and-restore) and [change its location](#library-location).

Drag the sidebar’s right edge to resize it. openNF remembers the width when you hide the sidebar or restart the app. Collapse individual sections to keep frequently used groups visible. **Reset defaults** restores preferences and keeps catalogs, annotations, collections and saved searches.

Open **All Actions** with **Cmd/Ctrl + Shift + P** or the button beside Settings. Type a few words, navigate with the arrow keys, then press Enter. This also gives access to menu commands on platforms without a global menu bar.

## Browse and search

Grid, List, Details, Columns and Gallery share the selection. Scroll over Gallery to browse the filmstrip without changing the large preview. Use the bottom controls to size grid thumbnails, click list headers to sort, or use the sort menu in any view. Name sorting puts folders first and handles numbered names naturally.

Click a folder title to see its enclosing folders, jump up several levels or copy the path. Moving up selects the folder or archive you just left. Inside a ZIP, **Show Containing Archive** selects the physical archive in its catalog. **Show in Catalog** selects an item in its immediate parent.

Across multiple drives, the default List columns prioritize the catalog. Columns and the secondary text on wider grid tiles also identify the source. Hover for a full path. In the inspector, collapse sections or hide the preview to make more room for metadata. Click a field to copy its value. Right-click a searchable field to find matching items. The drive, storage location and path remain visible at the bottom.

In **List**, use the button beside Name or right-click a heading to choose columns, including Catalog, Tags, Label and SHA-256. Drag a column's left divider to resize it. Choices and widths are saved. Narrow windows temporarily hide columns that do not fit. Inside a catalog, expand folders and indexed ZIPs with their disclosure arrows or the right and left arrow keys. Folder sizes add up indexed descendants, so depth and exclusions matter. A physical folder counts the ZIP once. Virtual folders inside the archive use member sizes.

Open **Filter** to combine a file type with ratings, modification date, size, source availability or flags. Each preset appears in the search field. Click an active filter to remove it. **Clear filters** removes presets while preserving other search text.

The search field looks through paths, filenames, extracted information, tags, notes and indexed Finder comments. A search inside a catalog or folder always includes descendants. Terms combine with AND. Use uppercase OR for alternatives, parentheses for groups, quotation marks for phrases and a leading minus to exclude a term. **Filter → Search rule** adds a condition for a file property, photo, audio, video or document field. Choose whether to require it or allow it as an alternative.

Click the magnifier to choose catalogs, including offline drives. With five or more catalogs, filter by name, location, folder, note or path. **Select shown** and **Deselect shown** affect only the matches. Clear the selection to include all catalogs. Click the bookmark to name a search and save its terms and scope, including a folder, collection or selected catalogs. Click a saved search in the sidebar to run it. Right-click to duplicate, edit or delete it.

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
| `is:tagged is:note` | Items with both a local tag and a note |
| `collection:"Final selects" is:offline` | Offline members of a collection with this exact name, ignoring case |
| `is:unfiled is:favorite` | Favorites outside every collection |
| `kind:image is:unpreviewed` | Images without a saved preview, including unsupported formats |
| `is:offline is:preview` | Offline items with a recorded preview |
| `(make:Fuji OR make:Sony) iso:>=800` | High-ISO photos from either camera family |
| `captured:>=2025-01-01 width:>4000` | Large images by capture date |
| `duration:>=1:30 (codec:H.264 OR codec:HEVC)` | Matching videos at least 90 seconds long |
| `artist:"The Band" OR author:Lee` | Either a matching music artist or a document author |
| `finder:"Client review" label:blue` | Finder tag and color, separate from local tags |
| `comment:"paper samples"` | Text from a Finder comment saved at scan time |
| `is:unmatched` | Files with a recorded checksum and no matching checksum and size in the library |

Sizes use decimal units. Numeric filters also include `height`, `pages`, `year` and `bitrate` (kbps). Other fields include `make`, `lens`, `aperture`, `shutter`, `focal`, `album`, `genre`, `title`, `subject`, `keyword`, `excerpt`, `created`, `modified` and `hash` (a SHA-256 prefix). Results depend on the metadata available in the scan.

Other predicates include `is:online`, `is:duplicate`, `is:hashed` and `is:verified`. **Recent Files** uses the last 30 days of modification times. Results may include folders and virtual archive entries. Result and selection totals count a folder or ZIP once when its contents also appear. A selection limited to ZIP members uses their expanded sizes. Totals count entries from separate catalogs independently.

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

The **Finder comments** scan setting is optional and read-only on macOS. Turn it on in the scan dialog or set it as a default in **Settings → Scanning**. It saves the file’s attached comment for the inspector, offline search and CSV export. These extra reads can slow network scans. Only string comments in attached property lists up to 64 KiB are read. A comment stored only in Finder’s folder database can be absent. Refreshing with this option off clears the catalog’s copy and keeps both the original comment and your openNF notes.

The **Finder Tags and Color** command edits the original on a verified macOS volume. It reads live values when you open the editor and checks for changes before saving. Scanning imports Finder metadata for offline search. Ordinary tags and ratings in openNF stay local, and Undo for local annotations does not undo Finder edits.

## Organize files across catalogs

Shift-click to select a range or Cmd/Ctrl-click to toggle individual items. The same items stay selected when you sort. The inspector summarizes counts, size, offline items, ratings, favorites, tags and available duration. Right-click a selected item or press **Shift + F10**. Use the arrow keys to move through the menu, Enter to choose or Escape to dismiss it.

Drag files or folders onto a sidebar tag or collection to add them. Dragging a selected item includes the whole selection. Dragging any other row includes just that row. This works offline and inside indexed ZIPs. It leaves originals in place.

**Edit Tags and Notes** suggests names from your local tag list. File and catalog notes wrap as you type. Press **Shift + Return** or **Shift + Enter** to start another line and **Return** or **Enter** to save. You can also paste several paragraphs at once.

With multiple items selected, choose **Add tags** or **Remove tags**. Removal suggestions show how many selected items have the tag. Notes default to **Keep**. **Append** adds text after each existing note, **Replace** gives the whole selection the same note, and **Clear** removes the selected notes. Check the selection count before applying changes.

Click a tag to see matching items. Right-click a tag in the sidebar or inspector to add it to a selection, remove it, rename it across indexed items or merge it into an existing tag. A vocabulary change affects the local catalog only. Saved search text keeps its original wording. Undo and redo cover ratings, favorites, tag changes and notes. A combined batch edit takes one undo. The app keeps up to 50 recent edits in memory, fewer for large batches. Reloading the catalog clears this history.

Choose **New Collection** to group the selected items without duplicating files. Use **Manage Collections** to add or remove items later. A collection has fixed membership while a saved search finds current matches each time you open it. **Show in Catalog** takes you from a search or collection to the item's parent folder, even offline.

### Copy and export

Copy names, paths or details from an item menu. **Copy Details** includes availability, scan date, physical location and collection names when available. **File → Copy Relative Paths** omits the catalog root. CSV export follows the current result order. The first 15 columns retain their original order. Eight more include name, collections, catalog availability, scan time, preview status, possible and verified copies, and Finder comment. A blank checksum-match cell means there is no recorded checksum. Collection names in a cell use line breaks. Text cells that could be interpreted as formulas receive a leading apostrophe. Choose a new filename for each export. These files can include private paths, notes and metadata.

## Keyboard shortcuts

Use Cmd on macOS and Ctrl on Windows and Linux. Click the results first to use single-key shortcuts.

| Shortcut | Action |
| --- | --- |
| Cmd/Ctrl + O | Add catalogs |
| Cmd/Ctrl + F | Focus search |
| Cmd/Ctrl + Shift + O | Search, sort or export the catalog overview |
| / | Focus search from the results |
| Cmd/Ctrl + comma | Settings |
| Cmd/Ctrl + Shift + P | All Actions |
| Cmd/Ctrl + Shift + F | Filters |
| Cmd/Ctrl + D | Name or edit the current search |
| Cmd/Ctrl + Alt + F | Choose search catalogs |
| Cmd/Ctrl + 1 through 5 | Switch between the five views |
| Cmd + Return / Ctrl + Enter | Toggle Full Screen Gallery |
| Arrow keys, Space, Escape in Full Screen Gallery | Browse images, advance or exit |
| Cmd/Ctrl + plus or minus | Enlarge or shrink grid thumbnails |
| Cmd/Ctrl + Shift + L | Show All Items |
| Arrow keys, Enter | Select and open or browse |
| Shift + F10 | Open a context menu for the selection or the focused text field |
| Shift + arrow keys, Cmd/Ctrl + A | Extend the selection or select all results |
| Cmd/Ctrl + Shift + A | Reduce a multiple selection to the current item |
| Cmd/Ctrl + ↑ | Go to the enclosing folder. Alt + ↑ also works on Windows and Linux |
| Cmd/Ctrl + [ or ] | Back or forward. Alt + ← or → also works on Windows and Linux |
| Cmd + / on macOS, F1 elsewhere | Help |
| Space | Quick Look on macOS, Gallery on Windows and Linux |
| I or Cmd/Ctrl + I | Toggle inspector |
| Cmd/Ctrl + B | Toggle sidebar |
| F or Cmd/Ctrl + Shift + D | Toggle favorite |
| 0 through 5 | Set a rating. Use 0 to clear it |
| Cmd/Ctrl + T | Edit tags and notes |
| Cmd/Ctrl + G | Manage collections |
| Cmd/Ctrl + Shift + N | New collection with the selection |
| Cmd/Ctrl + Z | Undo a text edit in a focused field or undo a catalog edit in the browser |
| Cmd/Ctrl + Shift + Z | Redo an edit |
| Cmd/Ctrl + L | Show in Catalog |
| Cmd/Ctrl + Shift + R | Reveal the original in the file manager |
| Cmd/Ctrl + Shift + I | Catalog information |
| Cmd/Ctrl + R | Refresh the current catalog |
| Cmd/Ctrl + Shift + C | Copy selected paths |
| Cmd/Ctrl + Alt + R | Refresh all online catalogs |
| Cmd/Ctrl + E | Export all current results as CSV |
| Cmd/Ctrl + Shift + E | Export just the selection as CSV |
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

## Back up and restore

1. Wait for edits and scans to finish. Open **Settings → Storage → Back Up Library** and choose an empty private folder outside the library and catalog sources. Store your backup on a separate local drive when possible.
2. Wait for **Backup complete**. openNF uses the [SQLite online backup API](https://www.sqlite.org/backup.html) to include committed changes, checks both copied databases and copies referenced previews. Review any missing-preview count. Keep the entire folder together, including `openNF Backup.txt`. You can disconnect the drives that hold the originals.
3. To recover, choose **Restore Backup** on the same operating system, select a trusted backup and review the date and counts. Choose **Restore to Folder** and select a different empty folder on local storage. openNF checks and prepares a new working copy there.
4. Restart to use the restored copy, or click **Cancel Change** before restarting. The current library and backup stay in their original folders. Edits you make between preparing the restore and restarting remain in the current library. Canceling the switch also leaves the prepared copy on disk.

The backup includes catalogs, annotations, collections, saved searches, settings and saved previews. Back up original files separately. The completion file identifies finished copies. It does not authenticate them or verify individual preview pixels. An interrupted operation can leave partial files in the destination. Use a new empty folder to retry. If the prepared copy is unavailable on restart, openNF keeps the existing library active and displays the error in Storage.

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

Set `OPENNF_DATA_DIR` to override the saved location. You can still back up this library. Unset the variable and restart before moving or restoring a library through Settings. Choose a location outside the folders you plan to scan and outside your Git checkout. Keep backups and CSV exports private too.

The browser keeps the working index in memory, virtualizes rows, bounds the decoded preview cache and evaluates larger result sets on a background executor. Memory usage grows with the number of entries and the amount of extracted metadata.
