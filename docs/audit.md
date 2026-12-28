# openNF workflow audit

Reviewed against revision `3a001bd` on 27 December 2026. The main test was whether someone could find a file, identify the correct drive, decide which copy to use and organize it while the drive was disconnected.

## What people value

These are individual reports, including comments in discussions started by competing app developers. They help identify tasks worth testing. They do not measure how common a problem is or establish which features a competitor currently supports.

- **Knowing what is on the shelf.** In [a discussion among people with large drive collections](https://www.reddit.com/r/DataHoarder/comments/1es9w4c/how_do_you_catalogue_external_hard_drives_on_macos/), a filmmaker with about 40 drives wanted a clearer overview and easier search. A long-time NeoFinder user reported successfully searching more than 280 disconnected drives. This led to Catalog Overview, filtering by physical location and the ability to export a drive inventory.
- **Recognizing a file without remembering its name.** [Video editors](https://www.reddit.com/r/editors/comments/1nwalsv/finally_built_the_mac_app_i_always_needed_for/) valued offline previews and wanted to browse whole libraries. They also raised concerns about dated controls, automatic scanning and visibility into long imports. We kept automatic refresh optional, made the source visible alongside previews and added a scan report with individual reasons for skips.
- **Distinguishing versions and copies.** [Mac users discussing NeoFinder](https://www.reddit.com/r/macapps/comments/1rkru1x/neofinder_solved_a_problem_ive_had_for_years/) described the value of offline lookup and the friction of seeing the same clip on multiple drives. [NeoFinder documents several ways to identify duplicates](https://www.cdfinder.de/guide/5/5.3/find_duplicates.html). In openNF, Compare Copies groups the candidates and shows what evidence supports each match.
- **Going from a match to the original.** [DiskCatalogMaker reviewers](https://apps.apple.com/us/app/diskcatalogmaker/id414859893?mt=12&platform=mac&see-all=reviews) praised quick Boolean searches and help locating the right volume. Reviewers also wanted space to browse, more visible metadata options and ways to share inventories. That informed the search rule builder, collapsible inspector, compact views and CSV exports. A reviewer’s difficulty finding Finder comments and the developer’s warning about network speed led to an opt-in, read-only scan setting. It reads the [comment attached to the file](https://eclecticlight.co/2023/05/27/would-you-like-to-comment-or-finder-comment/), which can differ from Finder’s display.
- **Knowing what a batch edit will change.** A [digiKam user editing location information](https://discuss.pixls.us/t/adding-city-state-and-sublocation-to-multiple-photos-at-once-in-digikam/55082) found the target of an edit ambiguous. [Another discussion about reusing metadata](https://discuss.pixls.us/t/writing-the-same-metadata-to-multiple-images-digikam/7939) described applying only certain fields. The editor now shows counts, defaults to keeping individual notes and offers one undo for the complete edit.

## Findings and changes

The first three findings had the greatest potential cost. They could leave someone making a decision with incomplete evidence or applying a change to the wrong files.

| Priority | Where the workflow fell short | What changed |
| --- | --- | --- |
| High | A verified-duplicates view could look empty even when checksums had never been collected. | The empty state explains coverage. Compare Copies distinguishes matching checksums, recorded differences and name-and-size candidates. A refresh warns about replacing or removing the verification baseline. |
| High | Sorting could lose a selection. The editor lacked target details and batch notes. | Selections follow item identities. The inspector summarizes mixed selections, including archived entries, without double-counting nested sizes. Tags and multiline notes can be edited together, validated and undone. Finder writes remain separate. |
| High | A skipped count gave little help locating a failure. Recovering a library required manual copying. | The latest batch report separates completed, failed, canceled and offline sources. Each successful snapshot retains up to 100 skipped paths and reasons. Storage can back up an open library, verify a separate restored copy and switch at restart. |
| Medium | Right-clicking a sidebar item could replace the current search. Several surfaces lacked actions. | Menus act on their target without navigating first. Items, backgrounds, folders, tags, saved searches, collections, inspector fields, previews and text inputs have contextual actions. Keyboard access includes Shift + F10, arrows, Enter and Escape. |
| Medium | File location was buried under metadata. Same-name results were hard to distinguish on small screens. | The inspector keeps drive, path, availability and relevant actions visible. Catalog names appear in cross-drive views. Folder breadcrumbs, Show in Catalog and Show Archive provide routes back to the source. |
| Medium | Scopes became difficult to choose across many drives. The rules picker omitted common fields. | Filter catalogs by name, path, shelf, folder or notes. Add file and media rules, find unfiled items or missing previews, search by collection and duplicate saved searches. A missing saved scope never becomes a library-wide query. |
| Medium | Long lists in dialogs could look complete after the last visible row. Dragging a scrollbar thumb could stop updating when another element covered the browser. | Long lists show their own scrollbars. A drag continues to control the same pane until release. Catalog Overview supports ascending and descending sorts while retaining the selected drive. |
| Medium | Organizing a large selection required guessing which tags and collections were shared. | Suggestions use the existing spelling and display counts. Rename, merge and remove tags across indexed items. Collection controls distinguish full, partial and absent membership. Drag entries onto tags or collections, and catalogs into sidebar folders. |
| Medium | Fast grid scrolling often showed very small previews even with larger previews on disk. | Dense rapid scrolling requests a moderate resolution first, within the existing decode budget. A regression check requires full grid detail to return when scrolling stops. |

Interaction references included Apple’s guidance on [context menus](https://developer.apple.com/design/human-interface-guidelines/context-menus), [text fields](https://developer.apple.com/design/human-interface-guidelines/text-fields) and [text views](https://developer.apple.com/design/human-interface-guidelines/text-views), and NeoFinder’s [inspector](https://www.cdfinder.de/guide/13/inspector.html) and [keyword management](https://www.cdfinder.de/guide/13/13.2/neofinder_keywords.html). The sidebar follows [familiar drag and drop workflows](https://cdfinder.de/guide/8/8.1/neofinder_drag_drop.html) and keeps catalog organization separate from file transfer. The backup workflow draws on [catalog backup guidance](https://cdfinder.de/guide/4/4.5/neofinder_backup.html), [SQLite’s online backup API](https://www.sqlite.org/backup.html) and [database consistency checks](https://sqlite.org/pragma.html#pragma_quick_check).

## How to check the work

1. Follow the [offscreen setup](development.md#offscreen-rendering-on-macos) with a disposable library. Compare the five views at 1280 × 800 and 870 × 560. Check long names, empty results, offline drives and hidden inspector sections.
2. Scan two folders with identical files, a renamed copy, an equal-size file with different contents and a ZIP. Enable checksums on both, then disconnect one. Compare copies, jump to the enclosing folder and inspect archive members.
3. Select nonadjacent results, sort, add tags and append notes. Undo and redo. Merge two tags, undo, then drag entries onto a tag and collection. Check membership, search results and CSV ordering.
4. Scan a damaged ZIP and a symbolic link. Review the report, reopen the library and inspect the retained reasons. Cancel a refresh and confirm the previous snapshot remains usable.
5. [Back up and restore](guide.md#back-up-and-restore) with disconnected sources. Cancel the pending switch, then repeat and restart. Verify notes, saved previews, settings and the untouched original library.

## Verification

The [test and benchmark instructions](development.md#tests) describe how to repeat these checks. All fixtures used disposable libraries and sources.

- On Apple silicon, 210 tests passed with the `visual-test` feature enabled. A separate test mounted two disposable disk images to check that openNF recognizes a remounted drive and rejects a different drive at the same path.
- Reviewed 70 offscreen app captures, including 30 views also captured before the changes. Checked selections across drives, wrapping notes and catalog lists longer than the viewport. A window test verified that the longest image menu fits at the bottom-right corner of an 870 × 560 window.
- The [scan fixtures](development.md#measuring-scans) indexed 1,093 entries across twelve projects and 5,466 entries across five daily backups with zero skips. Separate tests covered expected skips, failures, cancellation and retries.
- The [offscreen scrolling benchmark](development.md#offscreen-benchmark) used 1,800 saved images. The rapid Grid pass drew 53 tiny fallback previews after the change, down from 4,241 in the original pass. Intermediate previews covered the fast movement, with full detail restored three simulated ticks after stopping. Each time a tile is drawn counts as one paint.
- The last 900 ordinary draws stayed under 16.67 ms. Earlier runs with the same thumbnail change had up to five slower Grid draws during a concurrent scan. Offscreen draw times exclude display presentation and background work drained between samples.

Live network shares, VoiceOver and native Windows and Linux behavior still need platform testing.

## Boundaries

A match describes a recorded scan. Overlapping catalogs can point to the same file. The app never deletes a duplicate for you. Annotations stay local unless you explicitly use the separate macOS Finder action. Backups contain private catalog data and previews. Keep separate backups of originals and restore only trusted copies made on the same operating system. Automatic sync, shared database editing and import of proprietary catalog formats are outside this audit.
