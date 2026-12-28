use super::*;
use std::{io::Write, sync::atomic::Ordering};
use zip::{ZipWriter, write::SimpleFileOptions};

pub(super) struct Fixture {
    pub(super) home: PathBuf,
    pub(super) root: PathBuf,
    pub(super) library: Library,
}

impl Fixture {
    pub(super) fn new() -> Result<Self> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let seq = NEXT.fetch_add(1, Ordering::Relaxed);
        let home = std::env::temp_dir().join(format!(
            "opennf-engine-{}-{stamp}-{seq}",
            std::process::id()
        ));
        fs::create_dir(&home)?;
        let root = home.join("source");
        fs::create_dir(&root)?;
        let library = Library::open(&home.join("data"))?;
        Ok(Self {
            home,
            root,
            library,
        })
    }

    pub(super) fn scan(&self) -> Result<Catalog> {
        self.library.scan(
            &self.root,
            ScanOptions::default(),
            &AtomicBool::new(false),
            |_, _| {},
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

#[test]
fn offline_annotations_and_removal_are_local() -> Result<()> {
    let f = Fixture::new()?;
    fs::write(f.root.join("café.txt"), "file contents")?;
    let catalog = f.scan()?;
    assert_eq!((catalog.count, catalog.bytes), (1, 13));
    let offline = f.home.join("disconnected");
    fs::rename(&f.root, &offline)?;
    let reopened = Library::open(&f.home.join("data"))?;
    assert_eq!(reopened.catalogs()?[0].name, "source");
    let id = reopened.items()?[0].id;
    reopened.annotate(id, 4, true, "work, travel", "Résumé")?;
    assert!(reopened.annotate(id, 6, false, "", "").is_err());
    assert!(f.scan().is_err());
    let items = f.library.items()?;
    let item = &items[0];
    assert_eq!(item.path, Path::new("café.txt"));
    assert_eq!(
        (
            item.rating,
            item.favorite,
            item.tags.as_str(),
            item.note.as_str()
        ),
        (4, true, "work, travel", "Résumé")
    );
    assert!(item.modified > 0);
    reopened.remove(catalog.id)?;
    assert!(reopened.items()?.is_empty());
    assert!(reopened.catalogs()?.is_empty());
    assert_eq!(
        fs::read_to_string(offline.join("café.txt"))?,
        "file contents"
    );
    Ok(())
}

#[test]
fn padded_exif_in_existing_catalogs_is_clean_offline_and_on_refresh() -> Result<()> {
    let f = Fixture::new()?;
    image::RgbImage::new(12, 7).save(f.root.join("shot.jpg"))?;
    f.scan()?;
    let photo = f.library.items()?.pop().unwrap();
    f.library.annotate(photo.id, 4, true, "trip", "keep")?;
    let db = f.library.connect()?;
    let legacy = "Dimensions: 12 × 7\nLens: NIKKOR\", \"\", \"\",\nISO: 100\nArtist: , \"\", \"\",";
    db.execute("UPDATE items SET details=?", [legacy])?;
    let expected = "Dimensions: 12 × 7\nLens: NIKKOR\nISO: 100";

    let detached = f.home.join("disconnected");
    fs::rename(&f.root, &detached)?;
    let reopened = Library::open(&f.home.join("data"))?;
    assert_eq!(reopened.items()?[0].details, expected);

    fs::rename(detached, &f.root)?;
    f.scan()?;
    let refreshed = f.library.items()?.pop().unwrap();
    assert_eq!(refreshed.thumbnail, photo.thumbnail);
    assert_eq!(refreshed.note, "keep");
    assert_eq!(
        db.query_row("SELECT details FROM items", [], |r| r.get::<_, String>(0))?,
        expected
    );
    Ok(())
}

#[test]
fn rescan_merges_concurrent_edits_and_rejects_stale_ids() -> Result<()> {
    let f = Fixture::new()?;
    fs::write(f.root.join("kept"), b"first")?;
    fs::write(f.root.join("gone"), b"gone")?;
    let first = f.scan()?;
    let before = f.library.items()?;
    let id = before
        .iter()
        .find(|item| item.path == Path::new("kept"))
        .unwrap()
        .id;
    let gone = before
        .iter()
        .find(|item| item.path == Path::new("gone"))
        .unwrap()
        .id;
    fs::remove_file(f.root.join("gone"))?;
    fs::write(f.root.join("kept"), b"second")?;
    fs::write(f.root.join("new"), b"new")?;
    let updated = f
        .library
        .scan(&f.root, first.options, &AtomicBool::new(false), |n, _| {
            if n == 1 {
                assert_eq!(f.library.catalogs().unwrap()[0].bytes, 9);
                f.library
                    .annotate(id, 5, true, "edited", "during rescan")
                    .unwrap();
            }
        })?;
    assert_eq!(updated.id, first.id);
    assert_eq!(updated.count, 2);
    let items = f.library.items()?;
    let kept = items.iter().find(|item| item.id == id).unwrap();
    assert_eq!(
        (kept.size, kept.rating, kept.note.as_str()),
        (6, 5, "during rescan")
    );
    assert!(f.library.annotate(gone, 1, false, "", "").is_err());
    Ok(())
}

#[test]
fn canceled_and_empty_refresh_leave_previous_snapshot_and_cache_untouched() -> Result<()> {
    let f = Fixture::new()?;
    let source = f.root.join("preview.png");
    image::RgbImage::new(12, 7).save(&source)?;
    let catalog = f.scan()?;
    let original = f.library.items()?.pop().unwrap();
    let thumbnail = original.thumbnail.unwrap();
    assert!(thumbnail.is_file());
    f.scan()?;
    assert_eq!(f.library.items()?[0].thumbnail.as_ref(), Some(&thumbnail));
    image::RgbImage::new(320, 180).save(&source)?;
    let cancel = AtomicBool::new(false);
    let result = f.library.scan(&f.root, catalog.options, &cancel, |_, _| {
        cancel.store(true, Ordering::Relaxed)
    });
    assert!(result.is_err());
    assert_eq!(f.library.items()?[0].size, original.size);
    assert!(thumbnail.is_file());
    let cache = f.library.dir.join("thumbnails");
    assert_eq!(fs::read_dir(&cache)?.count(), 1);
    fs::remove_file(&source)?;
    assert!(f.scan().is_err());
    assert_eq!(f.library.items()?[0].thumbnail.as_ref(), Some(&thumbnail));
    image::RgbImage::new(160, 180).save(&source)?;
    f.scan()?;
    assert!(!thumbnail.exists());
    let replacement = f.library.items()?.pop().unwrap().thumbnail.unwrap();
    assert!(replacement.exists());
    f.library.remove(catalog.id)?;
    assert!(!replacement.exists());
    assert_eq!(fs::read_dir(&cache)?.count(), 0);
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn text_previews_keep_unicode_excerpts_and_offline_pngs() -> Result<()> {
    let f = Fixture::new()?;
    let text = "Résumé — 東京";
    for (name, encode) in [
        ("le.txt", u16::to_le_bytes as fn(u16) -> [u8; 2]),
        ("be.csv", u16::to_be_bytes),
    ] {
        let bytes = std::iter::once(0xfeff)
            .chain(text.encode_utf16())
            .flat_map(encode)
            .collect::<Vec<_>>();
        fs::write(f.root.join(name), bytes)?;
    }
    fs::write(f.root.join("main.rs"), text)?;
    fs::write(f.root.join("binary.txt"), b"hello\0world")?;
    let catalog = f.scan()?;
    let before = f.library.items()?;
    f.library
        .refresh(&catalog, &AtomicBool::new(false), |_, _| {})?;
    fs::remove_dir_all(&f.root)?;
    let saved = Library::open(&f.home.join("data"))?.items()?;
    assert_eq!(saved.len(), 4);
    for item in saved {
        assert_eq!(
            item.thumbnail,
            before
                .iter()
                .find(|old| old.id == item.id)
                .unwrap()
                .thumbnail
        );
        if item.path == Path::new("binary.txt") {
            assert!(item.details.is_empty() && item.thumbnail.is_none());
            continue;
        }
        assert_eq!(item.details, format!("Excerpt: {text}"));
        let path = item.thumbnail.unwrap();
        assert_eq!(path.extension().unwrap(), "png");
        let image = image::open(path)?.into_luma8();
        assert_eq!(image.dimensions(), (512, 640));
        assert!(image.as_raw().iter().any(|&v| v < 128));
    }
    Ok(())
}

#[test]
fn upgraded_readers_retry_missing_previews_once_and_keep_existing_images() -> Result<()> {
    let f = Fixture::new()?;
    image::RgbImage::new(12, 7).save(f.root.join("kept.png"))?;
    image::RgbImage::new(8, 5).save(f.root.join("missing.png"))?;
    fs::write(f.root.join("damaged.png"), b"invalid")?;
    let catalog = f.scan()?;
    let before = f.library.items()?;
    let find = |name: &str| before.iter().find(|i| i.path == Path::new(name)).unwrap();
    let kept = find("kept.png");
    let missing = find("missing.png");
    let damaged = find("damaged.png");
    assert!(kept.thumbnail.is_some());

    // Simulate a catalog from before this file had a reader.
    let db = f.library.connect()?;
    db.execute_batch(
        "ALTER TABLE catalogs DROP COLUMN preview_version;
         ALTER TABLE catalogs DROP COLUMN preview_mode;",
    )?;
    db.execute(
        "UPDATE items SET thumbnail=NULL, details='' WHERE id=?",
        [missing.id],
    )?;
    fs::remove_file(missing.thumbnail.as_ref().unwrap())?;
    let library = Library::open(&f.library.dir)?;
    assert_eq!(
        library.catalogs()?[0].options.preview_mode,
        PreviewMode::Medium
    );
    let cancel = AtomicBool::new(false);
    let refreshed = library.refresh(&catalog, &cancel, |_, _| {})?;
    let after = library.items()?;
    let item = |id| after.iter().find(|i| i.id == id).unwrap();
    assert_eq!(item(kept.id).thumbnail, kept.thumbnail);
    assert_eq!(
        image::image_dimensions(item(missing.id).thumbnail.as_ref().unwrap())?,
        (8, 5)
    );
    assert!(item(damaged.id).thumbnail.is_none());

    // A second refresh should reuse the failed result, including its metadata.
    db.execute(
        "UPDATE items SET details='cached miss' WHERE id=?",
        [damaged.id],
    )?;
    let mut warm = library.refresh(&refreshed, &cancel, |_, _| {})?;
    let current = library.items()?;
    assert_eq!(
        current.iter().find(|i| i.id == damaged.id).unwrap().details,
        "cached miss"
    );
    warm.options.preview_mode = PreviewMode::Small;
    library.refresh(&warm, &cancel, |_, _| {})?;
    assert!(library.items()?.iter().all(|i| i.details != "cached miss"));
    Ok(())
}

#[test]
fn changing_preview_mode_rebuilds_unchanged_files_and_persists_across_reopens() -> Result<()> {
    let f = Fixture::new()?;
    image::RgbImage::new(1280, 640).save(f.root.join("frame.jpg"))?;
    let mut catalog = f.scan()?;
    let item = f.library.items()?.pop().unwrap();
    let mut previous = item.thumbnail.unwrap();
    assert_eq!(image::image_dimensions(&previous)?, (640, 320));
    f.library.annotate(item.id, 4, true, "album", "keep")?;
    let cancel = AtomicBool::new(false);
    // Embedded and Medium share a fallback size but use different sources.
    for (mode, edge) in [
        (PreviewMode::Embedded, 640),
        (PreviewMode::Small, 256),
        (PreviewMode::Large, 1280),
        (PreviewMode::Medium, 640),
    ] {
        catalog.options.preview_mode = mode;
        f.library.refresh(&catalog, &cancel, |_, _| {})?;
        let library = Library::open(&f.library.dir)?;
        let saved = library.catalogs()?.remove(0);
        assert_eq!(saved.options.preview_mode, mode);
        let current = library.items()?.pop().unwrap();
        assert_eq!(current.id, item.id);
        assert_eq!(current.note, "keep");
        assert_eq!(current.rating, 4);
        let path = current.thumbnail.unwrap();
        assert_eq!(image::image_dimensions(&path)?, (edge, edge / 2));
        assert!(!previous.exists());
        catalog = library.refresh(&saved, &cancel, |_, _| {})?;
        assert_eq!(library.items()?[0].thumbnail.as_ref(), Some(&path));
        previous = path;
    }
    Ok(())
}

#[test]
fn duplicate_images_share_rendering_but_keep_independent_catalog_entries() -> Result<()> {
    let f = Fixture::new()?;
    let first = f.root.join("first.png");
    let copy = f.root.join("copy.png");
    image::RgbImage::from_pixel(60, 40, image::Rgb([10, 20, 220])).save(&first)?;
    fs::copy(&first, &copy)?;
    // Even identical bytes must go through the reader for their declared format.
    fs::copy(&first, f.root.join("wrong.jpg"))?;
    let catalog = f.scan()?;
    let items = f.library.items()?;
    let find = |name: &str| items.iter().find(|i| i.path == Path::new(name)).unwrap();
    let original = find("first.png");
    let duplicate = find("copy.png");
    assert_eq!(original.details, duplicate.details);
    assert!(original.checksum.is_none() && duplicate.checksum.is_none());
    assert!(find("wrong.jpg").thumbnail.is_none());
    let a = original.thumbnail.as_ref().unwrap();
    let b = duplicate.thumbnail.as_ref().unwrap();
    assert_eq!(fs::read(a)?, fs::read(b)?);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        assert_ne!(a, b);
        assert_eq!(a.metadata()?.ino(), b.metadata()?.ino());
    }
    f.library.annotate(duplicate.id, 5, true, "", "copy")?;
    image::RgbImage::from_pixel(60, 40, image::Rgb([210, 0, 5])).save(&first)?;
    f.library
        .refresh(&catalog, &AtomicBool::new(false), |_, _| {})?;
    let items = f.library.items()?;
    let changed = items.iter().find(|i| i.id == original.id).unwrap();
    let kept = items.iter().find(|i| i.id == duplicate.id).unwrap();
    assert!(changed.note.is_empty());
    assert_eq!(kept.note, "copy");
    assert_eq!(kept.thumbnail.as_ref(), Some(b));
    assert!(image::open(b)?.to_rgb8().get_pixel(0, 0)[2] > 180);
    assert!(
        image::open(changed.thumbnail.as_ref().unwrap())?
            .to_rgb8()
            .get_pixel(0, 0)[0]
            > 180
    );
    Ok(())
}

#[test]
fn canceling_queued_previews_discards_the_whole_draft_and_allows_retry() -> Result<()> {
    use std::cell::Cell;

    let f = Fixture::new()?;
    let old = f.root.join("old.png");
    image::RgbImage::new(5, 5).save(&old)?;
    let catalog = f.scan()?;
    let original = f.library.items()?.pop().unwrap().thumbnail.unwrap();
    fs::remove_file(old)?;
    // More misses than fit in the queue. No cache hits or folders can
    // trigger the first callback before a new preview has been written.
    for width in 10..58 {
        image::RgbImage::new(width, 9).save(f.root.join(format!("{width}.png")))?;
    }
    let cancel = AtomicBool::new(false);
    let canceled = f.library.refresh(&catalog, &cancel, |n, _| {
        assert_eq!(n, 1);
        cancel.store(true, Ordering::Relaxed);
    });
    assert_eq!(canceled.unwrap_err().to_string(), "Scan cancelled");
    assert_eq!(f.library.items()?[0].thumbnail.as_ref(), Some(&original));
    assert!(original.is_file());
    assert_eq!(fs::read_dir(f.library.dir.join("thumbnails"))?.count(), 1);

    cancel.store(false, Ordering::Relaxed);
    let completed = Cell::new(0);
    let caller = std::thread::current().id();
    let refreshed = f.library.refresh(&catalog, &cancel, |n, _| {
        assert_eq!(std::thread::current().id(), caller);
        assert_eq!(n, completed.replace(n) + 1);
    })?;
    assert_eq!((refreshed.count, completed.get()), (48, 48));
    assert!(!original.exists());
    for item in f.library.items()? {
        let width = item
            .path
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap()
            .parse::<u32>()?;
        assert_eq!(item.details, format!("Dimensions: {width} × 9"));
        assert_eq!(
            image::image_dimensions(item.thumbnail.unwrap())?,
            (width, 9)
        );
    }
    Ok(())
}

#[test]
fn previews_follow_files_through_swaps_and_parent_renames() -> Result<()> {
    let f = Fixture::new()?;
    let album = f.root.join("album");
    fs::create_dir(&album)?;
    image::RgbImage::new(12, 7).save(album.join("left.png"))?;
    image::RgbImage::new(9, 15).save(album.join("right.png"))?;
    let catalog = f.scan()?;
    let before = f.library.items()?;
    fs::rename(album.join("left.png"), album.join("temp"))?;
    fs::rename(album.join("right.png"), album.join("left.png"))?;
    fs::rename(album.join("temp"), album.join("right.png"))?;
    fs::rename(album, f.root.join("moved"))?;
    f.library
        .refresh(&catalog, &AtomicBool::new(false), |_, _| {})?;
    let after = f.library.items()?;
    for (from, to) in [
        ("album/left.png", "moved/right.png"),
        ("album/right.png", "moved/left.png"),
    ] {
        let old = before.iter().find(|i| i.path == Path::new(from)).unwrap();
        let new = after.iter().find(|i| i.path == Path::new(to)).unwrap();
        assert_eq!(new.id, old.id);
        assert_eq!(new.details, old.details);
        assert_eq!(new.thumbnail, old.thumbnail);
        assert!(new.thumbnail.as_ref().unwrap().is_file());
    }
    Ok(())
}

#[test]
fn shared_preview_survives_until_its_last_path_changes_format() -> Result<()> {
    let f = Fixture::new()?;
    let first = f.root.join("first.png");
    let second = f.root.join("second.png");
    image::RgbImage::new(16, 9).save(&first)?;
    f.scan()?;
    let shared = f.library.items()?.pop().unwrap().thumbnail.unwrap();
    fs::hard_link(&first, &second)?;
    assert_eq!(f.scan()?.count, 2);
    assert!(
        f.library
            .items()?
            .iter()
            .all(|i| i.thumbnail.as_ref() == Some(&shared))
    );
    fs::remove_file(first)?;
    f.scan()?;
    assert_eq!(f.library.items()?[0].thumbnail.as_ref(), Some(&shared));
    assert!(shared.is_file());

    fs::remove_file(&shared)?;
    f.scan()?;
    let repaired = f.library.items()?.pop().unwrap().thumbnail.unwrap();
    assert!(repaired.is_file());
    fs::rename(second, f.root.join("second.txt"))?;
    f.scan()?;
    let changed = f.library.items()?.pop().unwrap();
    assert!(changed.thumbnail.is_none() && changed.details.is_empty());
    assert!(!repaired.exists());
    Ok(())
}

#[test]
fn checksum_change_invalidates_a_renamed_preview_even_with_matching_timestamps() -> Result<()> {
    let f = Fixture::new()?;
    let path = f.root.join("before.txt");
    fs::write(&path, "first")?;
    let modified = fs::metadata(&path)?.modified()?;
    let options = ScanOptions {
        checksums: true,
        ..Default::default()
    };
    let cancel = AtomicBool::new(false);
    let catalog = f.library.scan(&f.root, options, &cancel, |_, _| {})?;
    let original = f.library.items()?.pop().unwrap();
    fs::write(&path, "later")?;
    fs::File::options()
        .write(true)
        .open(&path)?
        .set_modified(modified)?;
    fs::rename(path, f.root.join("after.txt"))?;
    f.library.refresh(&catalog, &cancel, |_, _| {})?;
    let current = f.library.items()?.pop().unwrap();
    assert_eq!(current.id, original.id);
    assert_ne!(current.checksum, original.checksum);
    assert_eq!(current.details, "Excerpt: later");
    Ok(())
}

#[test]
fn depth_hidden_and_library_exclusions() -> Result<()> {
    let f = Fixture::new()?;
    let local = Library::open(&f.root.join("library"))?;
    fs::create_dir(f.root.join("folder"))?;
    fs::write(f.root.join("folder/record"), b"data")?;
    fs::write(f.root.join(".hidden"), b"hidden")?;
    let limited = ScanOptions {
        previews: false,
        max_depth: Some(1),
        ..ScanOptions::default()
    };
    let first = local.scan(&f.root, limited, &AtomicBool::new(false), |_, _| {})?;
    assert_eq!((first.count, first.bytes), (1, 0));
    assert_eq!(local.items()?[0].kind, Kind::Folder);
    assert_eq!(local.catalogs()?[0].options, limited);
    let full = ScanOptions {
        hidden: true,
        ..ScanOptions::default()
    };
    let second = local.scan(&f.root, full, &AtomicBool::new(false), |_, _| {})?;
    assert_eq!((second.count, second.bytes), (3, 10));
    assert_eq!(local.catalogs()?[0].options, full);
    Ok(())
}

#[test]
fn zip_members_are_virtual_and_safe() -> Result<()> {
    let f = Fixture::new()?;
    let path = f.root.join("photos.ZIP");
    let mut zip = ZipWriter::new(fs::File::create(&path)?);
    for name in [
        "a/b/photo.jpg",
        "a/b/photo2.jpg",
        "a/.hidden",
        "../escape",
        "/absolute",
    ] {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(b"file")?;
    }
    zip.finish()?;
    let full = f.scan()?;
    assert_eq!(full.bytes, fs::metadata(&path)?.len());
    assert_eq!(full.count, 5);
    assert_eq!(full.skipped, 2);
    let all = f.library.items()?;
    let virtuals = all.iter().filter(|item| item.archived);
    assert_eq!(
        virtuals
            .clone()
            .filter(|item| item.kind == Kind::Folder)
            .count(),
        2
    );
    assert!(
        virtuals
            .clone()
            .any(|item| item.path == Path::new("photos.ZIP/a/b/photo.jpg") && item.size == 4)
    );
    assert!(!f.home.join("escape").exists());
    let limited = ScanOptions {
        max_depth: Some(2),
        ..full.options
    };
    assert_eq!(
        f.library
            .scan(&f.root, limited, &AtomicBool::new(false), |_, _| {})?
            .count,
        2
    );
    let plain = ScanOptions {
        archives: false,
        ..full.options
    };
    assert_eq!(
        f.library
            .scan(&f.root, plain, &AtomicBool::new(false), |_, _| {})?
            .count,
        1
    );
    Ok(())
}

#[test]
fn comic_previews_preserve_zip_members_on_scan_and_refresh() -> Result<()> {
    let f = Fixture::new()?;
    let mut zip = ZipWriter::new(fs::File::create(f.root.join("book.CBZ"))?);
    zip.start_file("pages/cover.jpg", SimpleFileOptions::default())?;
    image::codecs::jpeg::JpegEncoder::new(&mut zip).encode_image(&image::RgbImage::new(8, 5))?;
    zip.finish()?;
    let check = || -> Result<PathBuf> {
        let items = f.library.items()?;
        assert_eq!(items.len(), 3);
        assert!(
            items
                .iter()
                .any(|i| i.archived && i.path == Path::new("book.CBZ/pages/cover.jpg"))
        );
        let book = items.iter().find(|i| !i.archived).unwrap();
        let preview = book.thumbnail.as_ref().unwrap();
        assert_eq!(image::image_dimensions(preview)?, (8, 5));
        Ok(preview.clone())
    };
    let catalog = f.scan()?;
    let preview = check()?;
    f.library
        .refresh(&catalog, &AtomicBool::new(false), |_, _| {})?;
    assert_eq!(check()?, preview);
    Ok(())
}

#[test]
fn zip_members_keep_utf8_and_cp437_names() -> Result<()> {
    let f = Fixture::new()?;
    let mut zip = ZipWriter::new(fs::File::create(f.root.join("files.zip"))?);
    zip.start_file("旅行/photo.jpg", SimpleFileOptions::default())?;
    zip.write_all(b"photo")?;
    // In CP437, 0x82 represents é. This entry also uses Windows separators.
    zip.start_file_with_options(SimpleFileOptions::default().name(b"caf\x82\\notes.txt"))?;
    zip.write_all(b"notes")?;
    zip.finish()?;

    assert_eq!(f.scan()?.skipped, 0);
    let items = f.library.items()?;
    for path in ["files.zip/旅行/photo.jpg", "files.zip/café/notes.txt"] {
        assert!(
            items
                .iter()
                .any(|item| item.archived && item.path == Path::new(path)),
            "Missing {path}"
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn native_names_remain_distinct_and_symlinks_are_not_followed() -> Result<()> {
    use std::{
        ffi::OsStr,
        os::unix::{ffi::OsStrExt, fs::symlink},
    };
    let f = Fixture::new()?;
    // Some Unix filesystems (including APFS) reject invalid UTF-8 on creation.
    for name in [b"x\xff", b"x\xfe"] {
        let path = Path::new(OsStr::from_bytes(name));
        assert_eq!(decode(encode(path).to_vec()), path);
    }
    fs::write(f.root.join("file"), b"data")?;
    symlink(&f.root, f.root.join("cycle"))?;
    let catalog = f.scan()?;
    assert_eq!((catalog.count, catalog.skipped), (1, 1));
    Ok(())
}

#[test]
fn removal_during_scan_cannot_resurrect_a_catalog() -> Result<()> {
    let f = Fixture::new()?;
    fs::write(f.root.join("one.txt"), "sample")?;
    let catalog = f.scan()?;
    let result = f
        .library
        .scan(&f.root, catalog.options, &AtomicBool::new(false), |_, _| {
            f.library.remove(catalog.id).unwrap();
        });
    assert!(result.is_err());
    assert!(f.library.catalogs()?.is_empty());
    assert!(f.library.items()?.is_empty());
    Ok(())
}

#[test]
fn previews_can_be_enabled_later_and_catalogs_stay_isolated() -> Result<()> {
    let f = Fixture::new()?;
    let second_root = f.home.join("second");
    fs::create_dir(&second_root)?;
    for dir in [&f.root, &second_root] {
        image::RgbImage::new(16, 10).save(dir.join("same.png"))?;
    }
    let quick = ScanOptions {
        previews: false,
        ..ScanOptions::default()
    };
    let first = f
        .library
        .scan(&f.root, quick, &AtomicBool::new(false), |_, _| {})?;
    assert!(f.library.items()?[0].thumbnail.is_none());
    let second = f
        .library
        .scan(&second_root, quick, &AtomicBool::new(false), |_, _| {})?;
    assert_ne!(first.id, second.id);
    f.scan()?;
    let both = f.library.items()?;
    assert_eq!(both.len(), 2);
    assert!(
        both.iter()
            .all(|item| item.thumbnail.is_some() == (item.catalog_id == first.id))
    );
    f.library.remove(first.id)?;
    let remaining = f.library.items()?;
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].catalog_id, second.id);
    Ok(())
}

#[test]
fn collection_members_survive_rescan_and_prune_removed_items() -> Result<()> {
    let f = Fixture::new()?;
    fs::write(f.root.join("one.txt"), "1")?;
    fs::write(f.root.join("two.txt"), "2")?;
    let catalog = f.scan()?;
    let ids = f.library.items()?.into_iter().map(|i| i.id);
    let (list, id) = f
        .library
        .edit_collection(&CollectionEdit::Create("  Reading  ".into()), ids)?;
    assert_eq!(list[0].name, "Reading");
    assert_eq!(list[0].members.len(), 2);
    assert!(
        f.library
            .edit_collection(&CollectionEdit::Create("reading".into()), [])
            .is_err()
    );
    f.library
        .edit_collection(&CollectionEdit::Rename(id, "To read".into()), [])?;
    fs::remove_file(f.root.join("two.txt"))?;
    f.scan()?;
    let reopened = Library::open(&f.home.join("data"))?;
    let (_, items, list) = reopened.snapshot()?;
    assert_eq!(list[0].name, "To read");
    assert_eq!(list[0].members.len(), 1);
    let item = items[0].id;
    assert!(list[0].members.contains(&item));
    let (list, _) = reopened.edit_collection(&CollectionEdit::Remove(id), [item])?;
    assert!(list[0].members.is_empty());
    reopened.edit_collection(&CollectionEdit::Add(id), [item, item])?;
    reopened.remove(catalog.id)?;
    assert!(reopened.snapshot()?.2[0].members.is_empty());
    reopened.edit_collection(&CollectionEdit::Delete(id), [])?;
    assert!(reopened.snapshot()?.2.is_empty());
    assert!(f.root.join("one.txt").is_file());
    Ok(())
}

#[test]
fn batch_annotation_failure_rolls_back_every_item() -> Result<()> {
    let f = Fixture::new()?;
    fs::write(f.root.join("one.txt"), "1")?;
    fs::write(f.root.join("two.txt"), "2")?;
    f.scan()?;
    let records = f.library.items()?;
    let mut changes = records.iter().map(Annotation::from).collect::<Vec<_>>();
    changes[0].rating = 4;
    changes[1].id = -1;
    assert!(f.library.annotate_many(&changes).is_err());
    assert!(f.library.items()?.iter().all(|i| i.rating == 0));
    changes[1].id = records[1].id;
    changes[1].favorite = true;
    f.library.annotate_many(&changes)?;
    assert_eq!(
        f.library
            .items()?
            .iter()
            .map(Annotation::from)
            .collect::<Vec<_>>(),
        changes
    );
    Ok(())
}

#[test]
fn moved_and_swapped_items_keep_ids_while_new_occupants_do_not_inherit_them() -> Result<()> {
    let f = Fixture::new()?;
    fs::create_dir(f.root.join("album"))?;
    for (path, data) in [
        ("left", "a"),
        ("right", "b"),
        ("album/moved", "c"),
        ("replace", "d"),
    ] {
        fs::write(f.root.join(path), data)?;
    }
    let first = f.scan()?;
    let old = f.library.items()?;
    for item in &old {
        f.library
            .annotate(item.id, 4, true, "", &item.path.to_string_lossy())?;
    }
    f.library.edit_collection(
        &CollectionEdit::Create("Retained".into()),
        old.iter().map(|i| i.id),
    )?;
    let replaced = old.iter().find(|i| i.path == Path::new("replace")).unwrap();
    fs::rename(f.root.join("left"), f.root.join("temporary"))?;
    fs::rename(f.root.join("right"), f.root.join("left"))?;
    fs::rename(f.root.join("temporary"), f.root.join("right"))?;
    fs::rename(f.root.join("album"), f.root.join("renamed"))?;
    fs::rename(f.root.join("replace"), f.home.join("previous"))?;
    fs::write(f.root.join("replace"), "e")?;
    assert!(f.library.checked_path(replaced.id).is_err());
    assert!(
        f.library
            .set_finder_tags(replaced.id, "unsafe", 0, &Default::default())
            .is_err()
    );
    f.library
        .refresh(&first, &AtomicBool::new(false), |_, _| {})?;
    let (_, items, collections) = f.library.snapshot()?;
    assert_eq!(collections[0].members.len(), 4);
    for (before, after) in [
        ("left", "right"),
        ("right", "left"),
        ("album", "renamed"),
        ("album/moved", "renamed/moved"),
    ] {
        let original = old.iter().find(|i| i.path == Path::new(before)).unwrap();
        let current = items.iter().find(|i| i.path == Path::new(after)).unwrap();
        assert_eq!(current.id, original.id);
        assert_eq!(current.note, original.path.to_string_lossy());
        assert!(collections[0].members.contains(&current.id));
        assert_eq!(
            f.library.checked_path(current.id)?,
            f.root.join(after).canonicalize()?
        );
    }
    let replacement = items
        .iter()
        .find(|i| i.path == Path::new("replace"))
        .unwrap();
    assert_ne!(replacement.id, replaced.id);
    assert!(replacement.note.is_empty() && !replacement.favorite);
    assert!(!collections[0].members.contains(&replacement.id));
    Ok(())
}

#[test]
fn an_unrelated_root_at_the_same_path_cannot_refresh_or_change_originals() -> Result<()> {
    let f = Fixture::new()?;
    fs::write(f.root.join("file"), "x")?;
    let original = f.scan()?;
    let item = f.library.items()?[0].id;
    fs::rename(&f.root, f.home.join("offline"))?;
    fs::create_dir(&f.root)?;
    fs::write(f.root.join("file"), "y")?;
    assert!(!original.is_online());
    assert!(f.library.checked_path(item).is_err());
    assert!(f.scan().is_err());
    assert_eq!(f.library.catalogs()?[0].identity, original.identity);
    let plan = f.library.check_relink(original.id, &f.root)?;
    f.library.relink(&plan)?;
    assert!(f.library.catalogs()?[0].is_online());
    assert!(
        f.library
            .refresh(&original, &AtomicBool::new(false), |_, _| {})
            .is_err()
    );
    f.library.remove(original.id)?;
    let replacement = f.scan()?;
    assert_ne!(replacement.id, original.id);
    assert!(
        f.library
            .refresh(&original, &AtomicBool::new(false), |_, _| {})
            .is_err()
    );
    Ok(())
}

#[test]
fn legacy_schema_preserves_annotations_and_requires_matching_source() -> Result<()> {
    let f = Fixture::new()?;
    fs::write(f.root.join("first.txt"), "original")?;
    let catalog = f.scan()?;
    let item = f.library.items()?[0].id;
    f.library.annotate(item, 5, true, "work", "keep")?;
    f.library
        .edit_collection(&CollectionEdit::Create("Keep".into()), [item])?;
    let db = f.library.connect()?;
    for column in [
        "checksums",
        "auto_refresh",
        "relinked",
        "exclusions",
        "identity",
        "capacity",
        "available",
    ] {
        db.execute_batch(&format!("ALTER TABLE catalogs DROP COLUMN {column}"))?;
    }
    db.execute_batch("DROP INDEX items_file_key")?;
    for column in ["file_key", "checksum", "finder_tags", "finder_color"] {
        db.execute_batch(&format!("ALTER TABLE items DROP COLUMN {column}"))?;
    }
    db.execute("UPDATE items SET details='obsolete cache'", [])?;
    drop(db);
    let library = Library::open(&f.library.dir)?;
    let legacy = library.catalogs()?.remove(0);
    assert_eq!(legacy.id, catalog.id);
    assert!(
        legacy.identity.is_none() && !legacy.can_auto_refresh() && !legacy.options.auto_refresh
    );
    assert!(library.checked_path(item).is_err());
    fs::rename(&f.root, f.home.join("safe"))?;
    fs::create_dir(&f.root)?;
    let wrong = f.root.join("first.txt");
    fs::write(&wrong, "replaced")?;
    fs::File::open(&wrong)?.set_modified(std::time::UNIX_EPOCH)?;
    assert!(
        library
            .refresh(&legacy, &AtomicBool::new(false), |_, _| {})
            .is_err()
    );
    assert_eq!(library.items()?[0].note, "keep");
    fs::rename(&f.root, f.home.join("bad"))?;
    fs::rename(f.home.join("safe"), &f.root)?;
    let upgraded = library.refresh(&legacy, &AtomicBool::new(false), |_, _| {})?;
    assert!(upgraded.identity.is_some());
    let (_, items, collections) = library.snapshot()?;
    assert_eq!(items[0].id, item);
    assert_eq!(items[0].note, "keep");
    assert_ne!(items[0].details, "obsolete cache");
    assert!(collections[0].members.contains(&item));
    assert!(library.checked_path(item)?.ends_with("first.txt"));
    Ok(())
}

#[test]
fn exclusions_apply_to_nested_and_virtual_entries_and_persist() -> Result<()> {
    let f = Fixture::new()?;
    for path in [
        "cache/private.txt",
        "work/CACHE/never.txt",
        "work/sub/keep",
        "work/sub/clip1.tmp",
        "work/keep",
        "upper.JpG",
        "keep",
    ] {
        let target = f.root.join(path);
        fs::create_dir_all(target.parent().unwrap())?;
        fs::write(target, b"data")?;
    }
    let mut zip = ZipWriter::new(fs::File::create(f.root.join("archive.zip"))?);
    for name in [
        "cache/test",
        "folder/clip2.tmp",
        "folder/example.jpg",
        "folder/ok",
    ] {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(b"data")?;
    }
    zip.finish()?;
    let options = ScanOptions {
        auto_refresh: true,
        ..Default::default()
    };
    let rules = "cache, *.jpg, clip?.tmp, work/sub/keep";
    let catalog = f.library.scan_with_exclusions(
        &f.root,
        options,
        rules,
        &AtomicBool::new(false),
        |_, _| {},
    )?;
    assert_eq!(catalog.count, 7);
    let reload = Library::open(&f.library.dir)?.catalogs()?.remove(0);
    assert_eq!(reload.exclusions, rules);
    assert!(reload.options.auto_refresh);
    let refreshed = f
        .library
        .scan(&f.root, options, &AtomicBool::new(false), |_, _| {})?;
    assert_eq!(refreshed.count, catalog.count);
    let items = f.library.items()?;
    for path in [
        "keep",
        "work",
        "work/keep",
        "work/sub",
        "archive.zip",
        "archive.zip/folder",
        "archive.zip/folder/ok",
    ] {
        assert!(
            items.iter().any(|i| i.path == Path::new(path)),
            "missing {path}"
        );
    }
    Ok(())
}

#[test]
fn checksum_verification_detects_changes_without_replacing_baseline() -> Result<()> {
    let f = Fixture::new()?;
    fs::create_dir(f.root.join("folder"))?;
    for path in ["one", "folder/two", "missing", "same"] {
        fs::write(f.root.join(path), "abc")?;
    }
    let options = ScanOptions {
        checksums: true,
        previews: false,
        ..Default::default()
    };
    let cancel = AtomicBool::new(false);
    let catalog = f.library.scan(&f.root, options, &cancel, |_, _| {})?;
    assert_eq!(f.library.verify(catalog.id, &cancel, |_, _| {})?.matched, 4);
    let baseline = f.library.items()?;
    assert!(
        baseline
            .iter()
            .filter(|i| i.kind != Kind::Folder)
            .all(|i| i.checksum.as_deref()
                == Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"))
    );
    fs::write(f.root.join("one"), "xyz")?;
    fs::remove_file(f.root.join("missing"))?;
    let result = f.library.verify(catalog.id, &cancel, |_, _| {})?;
    assert_eq!(
        (
            result.matched,
            result.changed,
            result.missing,
            result.unchecked,
            result.unreadable
        ),
        (2, 1, 1, 0, 0)
    );
    assert_eq!(result.issues.len(), 2);
    assert!(
        f.library
            .verify(catalog.id, &cancel, |_, _| cancel
                .store(true, Ordering::Relaxed))
            .is_err()
    );
    cancel.store(false, Ordering::Relaxed);
    assert_eq!(f.library.verify(catalog.id, &cancel, |_, _| {})?.changed, 1);
    let refreshed = f.library.refresh(&catalog, &cancel, |_, _| {})?;
    assert_eq!(
        f.library.verify(refreshed.id, &cancel, |_, _| {})?.matched,
        3
    );
    f.scan()?;
    assert_eq!(
        f.library.verify(catalog.id, &cancel, |_, _| {})?.unchecked,
        3
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn verification_and_access_reject_replaced_parent_symlinks() -> Result<()> {
    use std::os::unix::fs::symlink;
    let f = Fixture::new()?;
    let folder = f.root.join("folder");
    fs::create_dir(&folder)?;
    fs::write(folder.join("sample"), "abc")?;
    let options = ScanOptions {
        checksums: true,
        ..Default::default()
    };
    let cancel = AtomicBool::new(false);
    let catalog = f.library.scan(&f.root, options, &cancel, |_, _| {})?;
    let id = f
        .library
        .items()?
        .iter()
        .find(|i| i.checksum.is_some())
        .unwrap()
        .id;
    assert!(f.library.checked_path(id).is_ok());
    let elsewhere = f.home.join("outside");
    fs::rename(&folder, &elsewhere)?;
    symlink(&elsewhere, &folder)?;
    assert!(f.library.checked_path(id).is_err());
    assert!(
        f.library
            .set_finder_tags(id, "danger", 0, &Default::default())
            .is_err()
    );
    let result = f.library.verify(catalog.id, &cancel, |_, _| {})?;
    assert_eq!(result.unreadable, 1);
    assert_eq!(result.matched, 0);
    Ok(())
}

#[test]
fn absent_annotations_and_memberships_return_only_with_matching_files() -> Result<()> {
    let f = Fixture::new()?;
    fs::write(f.root.join("keep"), "always here")?;
    fs::write(f.root.join("temporarily-excluded"), "review me")?;
    fs::write(f.root.join("missing"), "only in collection")?;
    f.scan()?;
    let before = f.library.items()?;
    let find = |path: &str| {
        before
            .iter()
            .find(|i| i.path == Path::new(path))
            .unwrap()
            .id
    };
    let (annotated, member) = (find("temporarily-excluded"), find("missing"));
    f.library.annotate(annotated, 5, true, "work", "remember")?;
    f.library
        .edit_collection(&CollectionEdit::Create("Saved".into()), [annotated, member])?;
    let offline = f.home.join("away");
    fs::rename(f.root.join("missing"), &offline)?;
    let cancel = AtomicBool::new(false);
    let limited = f.library.scan_with_exclusions(
        &f.root,
        Default::default(),
        "temporarily-*",
        &cancel,
        |_, _| {},
    )?;
    assert_eq!(limited.count, 1);
    let library = Library::open(&f.library.dir)?;
    assert!(library.snapshot()?.2[0].members.is_empty());
    assert!(library.annotate(annotated, 0, false, "", "").is_err());
    fs::write(f.root.join("missing"), "other file")?;
    library.refresh(&limited, &cancel, |_, _| {})?;
    assert!(library.snapshot()?.2[0].members.is_empty());
    fs::rename(&offline, f.root.join("reappeared"))?;
    let restored =
        library.scan_with_exclusions(&f.root, Default::default(), "", &cancel, |_, _| {})?;
    let (_, items, collections) = library.snapshot()?;
    let kept = items.iter().find(|i| i.id == annotated).unwrap();
    assert_eq!(kept.note, "remember");
    assert!(kept.favorite);
    assert_eq!(collections[0].members.len(), 2);
    assert!(collections[0].members.contains(&member));
    assert_eq!(
        items.iter().find(|i| i.id == member).unwrap().path,
        Path::new("reappeared")
    );
    library.scan_with_exclusions(
        &f.root,
        Default::default(),
        "temporarily-*, reappeared",
        &cancel,
        |_, _| {},
    )?;
    let db = library.connect()?;
    let count = || -> Result<usize> {
        Ok(db.query_row("SELECT count(*) FROM retained", [], |r| r.get(0))?)
    };
    assert_eq!(count()?, 2);
    library.remove(restored.id)?;
    assert_eq!(count()?, 0);
    Ok(())
}

#[test]
fn explicit_reconnect_to_copied_files_requires_unique_equal_digest_to_reuse_identity() -> Result<()>
{
    let f = Fixture::new()?;
    let other = f.home.join("other");
    fs::create_dir(&other)?;
    for (path, old, new) in [
        ("unique", "abc", "abc"),
        ("replacement", "xyz", "ABC"),
        ("dup1", "same", "same"),
        ("dup2", "same", "same"),
    ] {
        fs::write(f.root.join(path), old)?;
        fs::write(other.join(path), new)?;
    }
    let cancel = AtomicBool::new(false);
    let options = ScanOptions {
        checksums: true,
        ..Default::default()
    };
    let original = f.library.scan(&f.root, options, &cancel, |_, _| {})?;
    let before = f.library.items()?;
    for item in &before {
        f.library.annotate(item.id, 5, true, "important", "old")?;
    }
    f.library
        .relink(&f.library.check_relink(original.id, &other)?)?;
    f.library.scan(&other, options, &cancel, |_, _| {})?;
    for item in f.library.items()? {
        let old = before.iter().find(|i| i.path == item.path).unwrap();
        if item.path == Path::new("unique") {
            assert_eq!(item.id, old.id);
            assert_eq!(item.note, "old");
        } else {
            assert_ne!(item.id, old.id);
            assert!(item.note.is_empty());
        }
    }
    Ok(())
}

#[test]
fn unreadable_archive_does_not_discard_original_contents() -> Result<()> {
    let f = Fixture::new()?;
    let path = f.root.join("work.zip");
    let mut zip = ZipWriter::new(fs::File::create(&path)?);
    zip.start_file("draft", SimpleFileOptions::default())?;
    zip.write_all(b"file")?;
    zip.finish()?;
    f.scan()?;
    let id = f.library.items()?.iter().find(|i| i.archived).unwrap().id;
    f.library.annotate(id, 4, true, "", "Keep")?;
    fs::write(path, b"truncated")?;
    assert!(f.scan().is_err());
    let previous = f.library.items()?;
    assert_eq!(previous.iter().find(|i| i.id == id).unwrap().note, "Keep");
    Ok(())
}

#[test]
fn weak_and_duplicated_drive_identities_are_never_automatic() -> Result<()> {
    let f = Fixture::new()?;
    fs::write(f.root.join("sample"), "test")?;
    let original = f.scan()?;
    let second = f.home.join("second");
    fs::create_dir(&second)?;
    f.library.scan(
        &second,
        Default::default(),
        &AtomicBool::new(false),
        |_, _| {},
    )?;
    let db = f.library.connect()?;
    db.execute(
        "UPDATE catalogs SET auto_refresh=1, identity='uuid:copied-volume'",
        [],
    )?;
    assert!(
        f.library
            .catalogs()?
            .iter()
            .all(|catalog| !catalog.can_auto_refresh())
    );
    db.execute(
        "UPDATE catalogs SET identity='weak:fallback' WHERE id=?",
        [original.id],
    )?;
    let indexed = f.library.catalogs()?;
    assert!(!indexed[0].can_auto_refresh());
    assert!(indexed[1].can_auto_refresh());
    Ok(())
}

#[test]
fn same_path_digest_restores_only_an_unoccupied_unique_retained_file_without_keys() -> Result<()> {
    let f = Fixture::new()?;
    for name in [
        "returning",
        "changed",
        "occupied",
        "duplicate-a",
        "duplicate-b",
    ] {
        let content = if name.starts_with("duplicate") {
            "duplicate"
        } else {
            name
        };
        fs::write(f.root.join(name), content)?;
    }
    let options = ScanOptions {
        checksums: true,
        previews: false,
        ..Default::default()
    };
    let cancel = AtomicBool::new(false);
    let catalog = f.library.scan(&f.root, options, &cancel, |_, _| {})?;
    let original = f.library.items()?;
    let ids = original.iter().map(|i| i.id);
    f.library
        .edit_collection(&CollectionEdit::Create("Review".into()), ids)?;
    for item in &original {
        f.library.annotate(item.id, 4, true, "work", "remember")?;
    }
    // Simulate a filesystem without stable file IDs on any test host.
    // Save the rows that the next full scan would stage before exclusions.
    let mut db = f.library.connect()?;
    db.execute_batch(
        "UPDATE items SET file_key=NULL;
         CREATE TEMP TABLE staged AS SELECT * FROM items;",
    )?;
    fs::write(f.root.join("occupied"), "different occupant")?;
    f.library.scan_with_exclusions(
        &f.root,
        options,
        "returning,changed,duplicate-*",
        &cancel,
        |_, _| {},
    )?;
    assert!(f.library.snapshot()?.2[0].members.is_empty());
    db.execute(
        "UPDATE staged SET checksum=lower(hex(zeroblob(32))) WHERE path=?",
        [encode(Path::new("changed"))],
    )?;
    let tx = db.transaction()?;
    reconcile::apply(&tx, catalog.id, false)?;
    tx.commit()?;
    let (_, items, collections) = f.library.snapshot()?;
    let returned = original
        .iter()
        .find(|i| i.path == Path::new("returning"))
        .unwrap();
    assert_eq!(collections[0].members.len(), 1);
    assert!(collections[0].members.contains(&returned.id));
    let item = items.iter().find(|i| i.id == returned.id).unwrap();
    assert_eq!(item.note, "remember");
    assert_eq!(items.iter().filter(|item| item.favorite).count(), 1);
    Ok(())
}

#[test]
fn miniatures_follow_previews_and_upgrade_offline() -> Result<()> {
    use image::{Rgb, RgbImage};
    let f = Fixture::new()?;
    let file = f.root.join("photo.png");
    let picture = RgbImage::from_fn(180, 90, |_, y| {
        if y < 45 {
            Rgb([255, 0, 0])
        } else {
            Rgb([0, 0, 255])
        }
    });
    picture.save(&file)?;
    fs::copy(&file, f.root.join("copy.png"))?;
    f.scan()?;
    let items = f.library.items()?;
    let first = items[0].miniature.as_ref().unwrap();
    assert_eq!(first.dimensions(), (180, 90));
    let pixels = first.bgra_pixels();
    assert_eq!(pixels.dimensions(), (12, 6));
    assert!(pixels[(6, 0)][2] > 240 && pixels[(6, 5)][0] > 240);
    assert_eq!(items[1].miniature.as_ref().unwrap().bytes(), first.bytes());
    // Simulate both an old schema and an interrupted or malformed cache.
    fs::rename(&f.root, f.home.join("detached"))?;
    f.library
        .connect()?
        .execute_batch("ALTER TABLE items DROP COLUMN miniature")?;
    let library = Library::open(&f.home.join("data"))?;
    library.connect()?.execute(
        "UPDATE items SET miniature=x'FFFFFFFF' WHERE id=?",
        [items[0].id],
    )?;
    let (_, offline, _) = library.snapshot()?;
    for item in offline.iter().chain(library.items()?.iter()) {
        assert_eq!(item.miniature.as_ref().unwrap().bytes(), first.bytes());
    }
    fs::rename(f.home.join("detached"), &f.root)?;
    fs::rename(&file, f.root.join("moved.png"))?;
    RgbImage::from_pixel(100, 180, Rgb([0, 255, 0])).save(f.root.join("copy.png"))?;
    f.scan()?;
    for item in library.items()? {
        let mini = item.miniature.unwrap();
        if item.path == Path::new("moved.png") {
            assert_eq!(mini.bytes(), first.bytes());
        } else {
            assert_eq!(mini.dimensions(), (100, 180));
            assert!(mini.bgra_pixels()[(0, 0)][1] > 240);
        }
    }
    f.library.scan(
        &f.root,
        ScanOptions {
            previews: false,
            ..Default::default()
        },
        &AtomicBool::new(false),
        |_, _| {},
    )?;
    assert!(
        library
            .items()?
            .iter()
            .all(|item| item.thumbnail.is_none() && item.miniature.is_none())
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn skipped_examples_follow_the_committed_snapshot_and_are_bounded() -> Result<()> {
    use std::os::unix::fs::symlink;
    let f = Fixture::new()?;
    fs::write(f.root.join("keep.txt"), "indexed")?;
    for n in 0..105 {
        symlink(&f.root, f.root.join(format!("link{n}")))?;
    }
    let before = f.scan()?;
    assert_eq!((before.skipped, before.skipped_entries.len()), (105, 100));
    assert!(
        before
            .skipped_entries
            .iter()
            .all(|(p, reason)| p.is_relative() && reason == "Link not followed")
    );
    let reopened = Library::open(&f.home.join("data"))?;
    assert_eq!(
        reopened.catalogs()?[0].skipped_entries,
        before.skipped_entries
    );
    for n in 0..105 {
        fs::remove_file(f.root.join(format!("link{n}")))?;
    }
    assert!(
        reopened
            .refresh(&before, &AtomicBool::new(true), |_, _| {})
            .is_err()
    );
    assert_eq!(
        reopened.catalogs()?[0].skipped_entries,
        before.skipped_entries
    );
    let after = f.scan()?;
    assert_eq!(after.skipped, 0);
    assert!(reopened.catalogs()?[0].skipped_entries.is_empty());
    symlink(&f.root, f.root.join("one"))?;
    let id = f.scan()?.id;
    reopened.remove(id)?;
    assert_eq!(
        reopened
            .connect()?
            .query_row("SELECT count(*) FROM scan_issues", [], |r| r
                .get::<_, usize>(0))?,
        0
    );
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn finder_comments_are_opt_in_read_only_and_separate_from_local_notes() -> Result<()> {
    use std::process::Command;
    let fixture = Fixture::new()?;
    let path = fixture.root.join("notes.txt");
    fs::write(&path, "Unchanged contents")?;
    let plist = fixture.home.join("test.plist");
    let xml = r#"<plist version="1.0"><string>Front cover 📷
Proof 3</string></plist>"#;
    fs::write(&plist, xml)?;
    let binary = Command::new("/usr/bin/plutil")
        .args(["-convert", "binary1", "-o", "-"])
        .arg(&plist)
        .output()?;
    assert!(binary.status.success());
    const KEY: &str = "com.apple.metadata:kMDItemFinderComment";
    let hex = binary
        .stdout
        .iter()
        .map(|n| format!("{n:02x}"))
        .collect::<String>();
    assert!(
        Command::new("/usr/bin/xattr")
            .args(["-wx", KEY, &hex])
            .arg(&path)
            .status()?
            .success()
    );
    let off = fixture.scan()?;
    assert!(!off.options.finder_comments);
    let item = fixture.library.items()?.remove(0);
    assert!(item.finder_comment.is_empty());
    fixture
        .library
        .annotate(item.id, 4, false, "Proof", "Local note")?;
    let cancel = AtomicBool::new(false);
    let opts = ScanOptions {
        finder_comments: true,
        ..Default::default()
    };
    fixture
        .library
        .scan(&fixture.root, opts, &cancel, |_, _| {})?;
    let reopened = Library::open(&fixture.home.join("data"))?;
    let catalog = reopened.catalogs()?.remove(0);
    assert!(catalog.options.finder_comments);
    let stored = "Front cover 📷\nProof 3";
    let moved = fixture.root.join("renamed.txt");
    fs::rename(&path, &moved)?;
    reopened.refresh(&catalog, &cancel, |_, _| {})?;
    let offline = fixture.home.join("offline");
    fs::rename(&fixture.root, &offline)?;
    let item = reopened.items()?.remove(0);
    assert_eq!(item.finder_comment.as_ref(), stored);
    assert_eq!(item.note, "Local note");
    fs::rename(&offline, &fixture.root)?;
    fixture.scan()?;
    let item = fixture.library.items()?.remove(0);
    assert_eq!(item.note, "Local note");
    assert!(item.finder_comment.is_empty());
    assert_eq!(
        crate::platform::finder_comment(&moved).as_deref(),
        Some(stored)
    );
    assert_eq!(fs::read_to_string(&moved)?, "Unchanged contents");
    // Unexpected types and invalid property lists never become note text.
    for value in [
        "<plist version=\"1.0\"><integer>42</integer></plist>",
        "<broken>",
    ] {
        assert!(
            Command::new("/usr/bin/xattr")
                .args(["-w", KEY, value])
                .arg(&moved)
                .status()?
                .success()
        );
        assert_eq!(crate::platform::finder_comment(&moved), None);
    }
    Ok(())
}
