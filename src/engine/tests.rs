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
