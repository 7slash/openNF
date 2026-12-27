//! Exercise the same public catalog and browser APIs used by the desktop app.
//! Each test owns a real on-disk library and only scans sources it generated.
use anyhow::Result;
use chrono::{Local, TimeZone};
use opennf::{
    browser::{Index, Location, Scope, Sort},
    engine::{Library, ScanOptions},
    media::Kind,
};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::SystemTime,
};

struct Workspace {
    root: PathBuf,
    library: Library,
}

impl Workspace {
    fn new() -> Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "opennf-workflow-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)?
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root)?;
        let library = Library::open(&root.join("library"))?;
        Ok(Self { root, library })
    }

    fn write(&self, relative: &str, data: impl AsRef<[u8]>) -> Result<PathBuf> {
        let path = self.root.join(relative);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, data)?;
        Ok(path)
    }

    fn scan(&self, name: &str) -> Result<i64> {
        let catalog = self.library.scan(
            &self.root.join(name),
            ScanOptions::default(),
            &AtomicBool::new(false),
            |_, _| {},
        )?;
        Ok(catalog.id)
    }

    fn reopen(&self) -> Result<Index> {
        Index::load(&Library::open(&self.root.join("library"))?)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn location(scope: Scope, query: &str) -> Location {
    Location {
        scope,
        search: query.into(),
        recursive: false,
    }
}

// Keep the catalog name in expectations to distinguish identical paths on separate disks.
fn paths(index: &Index, at: &Location, sort: Sort, descending: bool) -> Vec<String> {
    index
        .results(at, sort, descending)
        .iter()
        .map(|&i| {
            let item = &index.items[i];
            let source = index.source(item.catalog_id).unwrap();
            format!("{}/{}", source.name, item.path.display()).replace('\\', "/")
        })
        .collect()
}

#[test]
fn nested_browsing_respects_catalog_and_folder_boundaries() -> Result<()> {
    let ws = Workspace::new()?;
    ws.write("A/Day 2/frame10.txt", "y")?;
    ws.write("A/Day 2/frame2.txt", "xx")?;
    ws.write("A/Day 2/Notes/frame1.md", "zzz")?;
    ws.write("A/Day 20/frame3.txt", "other folder")?;
    ws.write("B/Day 2/frame2.txt", "other disk")?;
    let a = ws.scan("A")?;
    let b = ws.scan("B")?;
    let index = ws.reopen()?;
    let folder = location(Scope::Folder(a, "Day 2".into()), "");
    assert_eq!(index.children(b, Path::new("Day 2")).len(), 1);
    assert_eq!(
        paths(&index, &folder, Sort::Name, false),
        ["A/Day 2/Notes", "A/Day 2/frame2.txt", "A/Day 2/frame10.txt"]
    );
    assert_eq!(
        paths(&index, &folder, Sort::Name, true),
        ["A/Day 2/Notes", "A/Day 2/frame10.txt", "A/Day 2/frame2.txt"]
    );

    let mut nested = Location {
        recursive: true,
        ..folder
    };
    assert_eq!(
        paths(&index, &nested, Sort::Kind, false),
        [
            "A/Day 2/Notes/frame1.md",
            "A/Day 2/frame2.txt",
            "A/Day 2/frame10.txt",
            "A/Day 2/Notes"
        ]
    );
    nested.search = "kind:documents".into();
    assert_eq!(
        paths(&index, &nested, Sort::Size, false),
        [
            "A/Day 2/frame10.txt",
            "A/Day 2/frame2.txt",
            "A/Day 2/Notes/frame1.md"
        ]
    );
    assert_eq!(
        paths(&index, &nested, Sort::Extension, false),
        [
            "A/Day 2/Notes/frame1.md",
            "A/Day 2/frame2.txt",
            "A/Day 2/frame10.txt"
        ]
    );
    assert_eq!(index.counts[&Kind::Document], 5);
    Ok(())
}

#[test]
fn possible_copies_and_annotations_span_disconnected_catalogs() -> Result<()> {
    let ws = Workspace::new()?;
    let original = ws.write("Studio/take7.wav", b"abc")?;
    let modified = original.metadata()?.modified()?;
    ws.write("Studio/rough/take7.wav", b"longer")?;
    ws.write("Studio/empty.wav", b"")?;
    ws.write("Cold Backup/mix/TAKE7.WAV", b"xyz")?;
    ws.write("Cold Backup/empty.wav", b"")?;
    let studio = ws.scan("Studio")?;
    let backup = ws.scan("Cold Backup")?;
    fs::rename(ws.root.join("Cold Backup"), ws.root.join("unmounted"))?;
    let index = ws.reopen()?;
    assert!(index.online.contains(&studio));
    assert!(!index.online.contains(&backup));
    // Matching names and nonzero sizes intentionally include differing contents.
    assert_eq!(index.copies.len(), 2);
    for &i in &index.copies {
        let item = &index.items[i];
        if item.catalog_id == backup {
            ws.library
                .annotate(item.id, 5, true, "Live, Field work", "First pass")?;
        } else {
            ws.library
                .annotate(item.id, 3, false, "Live", "Room tone")?;
        }
    }
    assert_eq!(ws.scan("Studio")?, studio);
    let index = ws.reopen()?;
    assert_eq!(index.tags["Live"], 2);
    assert_eq!(index.favorites, 1);
    assert_eq!(
        paths(&index, &location(Scope::Copies, ""), Sort::Rating, true),
        ["Cold Backup/mix/TAKE7.WAV", "Studio/take7.wav"]
    );
    for filter in [
        location(Scope::Tag("Live".into()), "is:duplicate rating:>=4"),
        location(
            Scope::Favorites,
            r#"tag:"FIELD WORK" is:offline -note:"room tone""#,
        ),
        location(
            Scope::All,
            r#"catalog:"cold backup" is:favorite note:"First pass""#,
        ),
    ] {
        assert_eq!(
            paths(&index, &filter, Sort::Name, false),
            ["Cold Backup/mix/TAKE7.WAV"]
        );
    }
    assert_eq!(
        paths(
            &index,
            &location(Scope::Copies, "is:online -is:favorite"),
            Sort::Name,
            false
        ),
        ["Studio/take7.wav"]
    );

    ws.library.remove(backup)?;
    assert!(ws.reopen()?.copies.is_empty());
    assert_eq!(fs::read(&original)?, b"abc");
    assert_eq!(original.metadata()?.modified()?, modified);
    assert_eq!(fs::read(ws.root.join("unmounted/mix/TAKE7.WAV"))?, b"xyz");
    Ok(())
}

#[test]
fn cached_metadata_and_previews_are_searchable_without_the_source() -> Result<()> {
    let ws = Workspace::new()?;
    ws.write("Field Notes/a.md", "A red kite near the lake.")?;
    ws.write("Field Notes/b.md", "A kite near the red barn.")?;
    let picture = ws.root.join("Field Notes/blue sky.png");
    image::RgbImage::new(48, 24).save(&picture)?;
    let bytes = fs::read(&picture)?;
    let id = ws.scan("Field Notes")?;
    fs::rename(ws.root.join("Field Notes"), ws.root.join("detached"))?;
    let index = ws.reopen()?;
    assert!(index.online.is_empty());
    let docs = |q| {
        paths(
            &index,
            &location(Scope::Kind(Kind::Document), q),
            Sort::Name,
            false,
        )
    };
    assert_eq!(docs("kite red"), ["Field Notes/a.md", "Field Notes/b.md"]);
    assert_eq!(
        docs(r#""RED KITE" ext:.md is:offline"#),
        ["Field Notes/a.md"]
    );
    assert_eq!(docs(r#"kite -"red kite""#), ["Field Notes/b.md"]);
    let photo = location(
        Scope::Folder(id, PathBuf::new()),
        r#"name:"blue sky" "48 × 24""#,
    );
    let items = index.results(&photo, Sort::Name, false);
    assert_eq!(items.len(), 1);
    let item = &index.items[items[0]];
    let preview = item.thumbnail.as_ref().expect("missing offline thumbnail");
    assert_eq!(image::image_dimensions(preview)?, (48, 24));
    assert_eq!(fs::read(ws.root.join("detached/blue sky.png"))?, bytes);
    Ok(())
}

#[test]
fn date_and_size_comparisons_use_local_midnight_and_decimal_units() -> Result<()> {
    let ws = Workspace::new()?;
    let midnight = Local
        .with_ymd_and_hms(2020, 2, 29, 0, 0, 0)
        .earliest()
        .unwrap();
    for (path, seconds, size) in [
        ("Disk/previous.bin", -60, 1499),
        ("Disk/boundary.bin", 0, 1500),
        ("Disk/next.bin", 86400, 1501),
    ] {
        let file = ws.write(path, vec![1; size])?;
        let timestamp = midnight + chrono::Duration::seconds(seconds);
        File::options()
            .write(true)
            .open(file)?
            .set_modified(timestamp.into())?;
    }
    ws.write("Disk/current.bin", b"new")?;
    ws.scan("Disk")?;
    let index = ws.reopen()?;
    let search = |q| paths(&index, &location(Scope::All, q), Sort::Modified, false);
    assert_eq!(
        search("after:2020-02-29 before:2020-03-01"),
        ["Disk/boundary.bin"]
    );
    assert_eq!(search("size:>=1.5KB size:<1501B"), ["Disk/boundary.bin"]);
    assert_eq!(
        search("before:2021-01-01"),
        ["Disk/previous.bin", "Disk/boundary.bin", "Disk/next.bin"]
    );
    assert!(search("after:2020-02-30").is_empty());
    assert_eq!(
        paths(&index, &location(Scope::Recent, ""), Sort::Modified, true),
        ["Disk/current.bin"]
    );
    Ok(())
}

#[test]
fn browsing_archives_uses_virtual_folders_and_leaves_the_source_intact() -> Result<()> {
    let ws = Workspace::new()?;
    ws.write("Disk/note.txt", b"abc")?;
    let path = ws.root.join("Disk/files.zip");
    let mut archive = zip::ZipWriter::new(File::create(&path)?);
    archive.start_file("Drafts/note.txt", zip::write::SimpleFileOptions::default())?;
    archive.write_all(b"abc")?;
    archive.finish()?;
    let original = fs::read(&path)?;
    let id = ws.scan("Disk")?;
    let index = ws.reopen()?;
    let archive = index
        .items
        .iter()
        .find(|item| item.kind == Kind::Archive)
        .unwrap();
    assert!(index.container(archive));
    assert!(index.copies.is_empty());
    let folder = location(Scope::Folder(id, archive.path.clone()), "");
    assert_eq!(
        paths(&index, &folder, Sort::Name, false),
        ["Disk/files.zip/Drafts"]
    );
    let members = location(Scope::All, "is:archived path:drafts ext:txt");
    assert_eq!(
        paths(&index, &members, Sort::Path, false),
        ["Disk/files.zip/Drafts/note.txt"]
    );
    assert_eq!(fs::read(path)?, original);
    assert_eq!(fs::read_dir(ws.root.join("Disk"))?.count(), 2);
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn heic_photos_keep_orientation_color_and_reusable_previews_offline() -> Result<()> {
    use exif::{Field, In, Tag, Value, experimental::Writer};
    use image::ImageEncoder;
    // Encode our own test pattern with the OS HEIC writer. No camera file or
    // extra codec is needed, and the original has no EXIF thumbnail.
    let ws = Workspace::new()?;
    let orientation = Field {
        tag: Tag::Orientation,
        ifd_num: In::PRIMARY,
        value: Value::Short(vec![6]),
    };
    let mut exif = std::io::Cursor::new(Vec::new());
    let mut writer = Writer::new();
    writer.push_field(&orientation);
    writer.write(&mut exif, true)?;
    let mut jpeg = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new(&mut jpeg);
    encoder.set_exif_metadata(exif.into_inner())?;
    encoder.encode_image(&image::RgbImage::from_fn(1024, 512, |x, _| {
        if x < 512 {
            image::Rgb([230, 0, 0])
        } else {
            image::Rgb([0, 0, 230])
        }
    }))?;
    let pattern = ws.write("pattern.jpg", jpeg)?;
    let folder = ws.root.join("Camera");
    fs::create_dir(&folder)?;
    let path = folder.join("frame.HEIC");
    let output = std::process::Command::new("/usr/bin/sips")
        .args(["--setProperty", "format", "heic"])
        .arg(&pattern)
        .arg("--out")
        .arg(&path)
        .output()?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let original = fs::read(&path)?;
    assert_eq!(&original[4..8], b"ftyp");
    let full = opennf::media::decode_original(&path)?;
    assert_eq!(full.dimensions(), (512, 1024));
    assert!(full.get_pixel(256, 160)[2] > 180);
    assert!(full.get_pixel(256, 864)[0] > 180);
    fs::copy(&path, folder.join("copy.heif"))?;
    ws.scan("Camera")?;
    let first = ws.library.items()?;
    assert_eq!(first.len(), 2);
    let thumbnail =
        |item: &opennf::engine::Item| item.thumbnail.clone().expect("missing HEIC thumbnail");
    use std::os::unix::fs::MetadataExt;
    assert_eq!(
        thumbnail(&first[0]).metadata()?.ino(),
        thumbnail(&first[1]).metadata()?.ino()
    );
    ws.scan("Camera")?;
    assert_eq!(original, fs::read(&path)?);
    fs::rename(folder, ws.root.join("Offline"))?;
    let index = ws.reopen()?;
    assert!(index.online.is_empty());
    for item in index.items.iter() {
        assert_eq!(item.kind, Kind::Image);
        assert!(
            item.details.contains("Dimensions: 512 × 1024"),
            "{}",
            item.details
        );
        assert_eq!(
            thumbnail(item),
            thumbnail(first.iter().find(|i| i.id == item.id).unwrap())
        );
        let rgb = image::open(thumbnail(item))?.into_rgb8();
        assert_eq!(rgb.dimensions(), (320, 640));
        assert!(rgb.get_pixel(160, 100)[0] > 180);
        assert!(rgb.get_pixel(160, 540)[2] > 180);
    }
    Ok(())
}
