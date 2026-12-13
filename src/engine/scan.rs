use std::{
    fs::{self, Metadata},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Local, TimeZone, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::{Catalog, Library, ScanOptions, encode, source_name};
use crate::media::{clean_cached_exif, inspect, open_zip};

#[derive(Debug, PartialEq)]
struct Snapshot {
    id: i64,
    revision: i64,
    count: usize,
    previews: bool,
}

fn snapshot(db: &Connection, root: &Path) -> rusqlite::Result<Option<Snapshot>> {
    db.query_row(
        "SELECT id, revision, item_count, previews FROM catalogs WHERE root=?",
        [encode(root)],
        |row| {
            Ok(Snapshot {
                id: row.get(0)?,
                revision: row.get(1)?,
                count: row.get(2)?,
                previews: row.get(3)?,
            })
        },
    )
    .optional()
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "Scan cancelled");
    Ok(())
}

/// A draft owns all new previews until the database transaction succeeds.
/// Reused previews always belong to an older draft and cannot be removed on cancellation.
struct Draft {
    token: String,
    dir: PathBuf,
    committed: bool,
}

impl Drop for Draft {
    fn drop(&mut self) {
        if self.committed {
            // Only succeeds when there were no new thumbnails.
            let _ = fs::remove_dir(&self.dir);
        } else {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

pub(super) fn run(
    library: &Library,
    root: &Path,
    options: ScanOptions,
    cancel: &AtomicBool,
    progress: &dyn Fn(usize, &Path),
) -> Result<Catalog> {
    check_cancel(cancel)?;
    ensure!(
        options.max_depth != Some(0),
        "Scan depth must be at least one"
    );
    let source = root
        .symlink_metadata()
        .with_context(|| format!("Cannot access {}", root.display()))?;
    ensure!(
        source.is_dir() && !is_link(&source),
        "Select a folder or mounted volume"
    );
    let root = root.canonicalize()?;
    ensure!(
        !root.starts_with(&library.dir),
        "Choose a source outside the catalog database"
    );

    let mut db = library.connect()?;
    let token: String = db.query_row("SELECT hex(randomblob(16))", [], |r| r.get(0))?;
    let dir = library.dir.join("thumbnails").join(&token);
    fs::create_dir(&dir)?;
    let mut draft = Draft {
        dir,
        token,
        committed: false,
    };

    // Keep the catalog readable and annotations writable during long scans. Only the
    // connection-local staging table is modified until the short publish transaction.
    let staging = db.transaction()?;
    staging.execute_batch(
        "CREATE TEMP TABLE staged (
            path BLOB PRIMARY KEY, folder INTEGER, archived INTEGER,
            size INTEGER, modified INTEGER, nanos INTEGER, created INTEGER,
            thumbnail TEXT, details TEXT
         ) WITHOUT ROWID;",
    )?;
    let previous = snapshot(&staging, &root)?;
    let mut catalog = Catalog {
        id: 0,
        name: source_name(&root),
        root,
        options,
        scanned: 0,
        count: 0,
        bytes: 0,
        skipped: 0,
    };
    Scanner {
        library,
        db: &staging,
        draft: &draft,
        catalog: &mut catalog,
        cancel,
        progress,
        cache: previous.as_ref().filter(|s| s.previews).map(|s| s.id),
    }
    .walk()?;
    check_cancel(cancel)?;
    ensure!(
        catalog.count != 0 || previous.as_ref().is_none_or(|s| s.count == 0),
        "No items found. The previous catalog was kept. Check the source and scan options."
    );
    let current = catalog
        .root
        .symlink_metadata()
        .context("Source disconnected during scan")?;
    ensure!(
        current.is_dir() && !is_link(&current),
        "Source changed during scan"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            source.dev() == current.dev() && source.ino() == current.ino(),
            "Source changed during scan"
        );
    }
    staging.commit()?;

    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    ensure!(
        snapshot(&tx, &catalog.root)? == previous,
        "The catalog changed during this scan. Try again."
    );
    catalog.scanned = Utc::now().timestamp();
    catalog.id = tx.query_row(
        "INSERT INTO catalogs(root,scanned,item_count,bytes,skipped,hidden,previews,archives,max_depth)
         VALUES(?,?,?,?,?,?,?,?,?)
         ON CONFLICT(root) DO UPDATE SET
            revision=revision+1, scanned=excluded.scanned, item_count=excluded.item_count,
            bytes=excluded.bytes, skipped=excluded.skipped, hidden=excluded.hidden,
            previews=excluded.previews, archives=excluded.archives, max_depth=excluded.max_depth
         RETURNING id",
        params![encode(&catalog.root),catalog.scanned,catalog.count,catalog.bytes,catalog.skipped,
                options.hidden,options.previews,options.archives,options.max_depth],
        |row| row.get(0),
    )?;
    if let Some(alias) = tx
        .query_row(
            "SELECT name FROM catalog_names WHERE catalog_id=?",
            [catalog.id],
            |r| r.get::<_, String>(0),
        )
        .optional()?
    {
        catalog.name = alias;
    }
    let obsolete = tx
        .prepare(
            "SELECT i.thumbnail FROM items i LEFT JOIN staged s ON i.path=s.path
         WHERE i.catalog_id=? AND i.thumbnail IS NOT NULL AND i.thumbnail IS NOT s.thumbnail",
        )?
        .query_map([catalog.id], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    tx.execute(
        "DELETE FROM items WHERE catalog_id=? AND NOT EXISTS (SELECT 1 FROM staged WHERE path=items.path)",
        [catalog.id],
    )?;
    // Keep item IDs and all user annotations for paths that still exist.
    tx.execute(
        "INSERT INTO items(catalog_id,path,folder,archived,size,modified,nanos,created,thumbnail,details)
         SELECT ?,path,folder,archived,size,modified,nanos,created,thumbnail,details FROM staged WHERE true
         ON CONFLICT(catalog_id,path) DO UPDATE SET
            folder=excluded.folder, archived=excluded.archived, size=excluded.size,
            modified=excluded.modified, nanos=excluded.nanos, created=excluded.created,
            thumbnail=excluded.thumbnail, details=excluded.details
         WHERE (folder,archived,size,modified,nanos,created,thumbnail,details) IS NOT
               (excluded.folder,excluded.archived,excluded.size,excluded.modified,excluded.nanos,
                excluded.created,excluded.thumbnail,excluded.details)",
        [catalog.id],
    )?;
    check_cancel(cancel)?;
    tx.commit()?;
    draft.committed = true;
    library.discard_thumbnails(obsolete);
    Ok(catalog)
}

#[derive(Default)]
struct Entry {
    folder: bool,
    archived: bool,
    size: u64,
    modified: i64,
    nanos: u32,
    created: i64,
    thumbnail: Option<String>,
    details: String,
}

struct Scanner<'a> {
    library: &'a Library,
    db: &'a Connection,
    draft: &'a Draft,
    catalog: &'a mut Catalog,
    cancel: &'a AtomicBool,
    progress: &'a dyn Fn(usize, &Path),
    cache: Option<i64>,
}

impl Scanner<'_> {
    fn walk(&mut self) -> Result<()> {
        let options = self.catalog.options;
        let mut stack = vec![(self.catalog.root.clone(), 1)];
        while let Some((dir, depth)) = stack.pop() {
            check_cancel(self.cancel)?;
            let children = match fs::read_dir(&dir) {
                Ok(children) => children,
                Err(error) if depth == 1 => return Err(error).context("Cannot read source folder"),
                Err(_) => {
                    self.catalog.skipped += 1;
                    continue;
                }
            };
            for child in children {
                check_cancel(self.cancel)?;
                let Ok(child) = child else {
                    self.catalog.skipped += 1;
                    continue;
                };
                if !options.hidden && child.file_name().as_encoded_bytes().starts_with(b".") {
                    continue;
                }
                let path = child.path();
                if path == self.library.dir {
                    continue;
                }
                // DirEntry::metadata does not follow symbolic links.
                let Ok(meta) = child.metadata() else {
                    self.catalog.skipped += 1;
                    continue;
                };
                if is_link(&meta) || (!meta.is_dir() && !meta.is_file()) {
                    self.catalog.skipped += 1;
                    continue;
                }
                #[cfg(target_os = "macos")]
                {
                    use std::os::macos::fs::MetadataExt;
                    const UF_HIDDEN: u32 = 0x8000;
                    if !options.hidden && meta.st_flags() & UF_HIDDEN != 0 {
                        continue;
                    }
                }
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
                    if !options.hidden && meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0 {
                        continue;
                    }
                }

                let relative = path.strip_prefix(&self.catalog.root)?;
                let modified = meta.modified().ok().map(DateTime::<Utc>::from);
                let mut entry = Entry {
                    folder: meta.is_dir(),
                    size: if meta.is_dir() { 0 } else { meta.len() },
                    modified: modified.map_or(0, |t| t.timestamp()),
                    nanos: modified.map_or(0, |t| t.timestamp_subsec_nanos()),
                    created: meta
                        .created()
                        .map_or(0, |t| DateTime::<Utc>::from(t).timestamp()),
                    ..Entry::default()
                };
                if options.previews && meta.is_file() {
                    (entry.thumbnail, entry.details) = self.preview(&path, relative, &entry)?;
                }
                self.add(relative, entry)?;
                if options.max_depth.is_none_or(|max| depth < max) {
                    if meta.is_dir() {
                        stack.push((path, depth + 1));
                    } else if options.archives && is_zip(&path) {
                        self.archive(&path, relative, depth)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn preview(
        &self,
        path: &Path,
        relative: &Path,
        entry: &Entry,
    ) -> Result<(Option<String>, String)> {
        if let Some(id) = self.cache
            && entry.modified != 0
        {
            let cached = self
                .db
                .prepare_cached(
                    "SELECT thumbnail,details FROM items WHERE catalog_id=? AND path=? AND size=?
                 AND modified=? AND nanos=? AND created=? AND folder=0 AND archived=0",
                )?
                .query_row(
                    params![
                        id,
                        encode(relative),
                        entry.size,
                        entry.modified,
                        entry.nanos,
                        entry.created
                    ],
                    |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, String>(1)?)),
                )
                .optional()?;
            if let Some((thumbnail, details)) = cached
                && thumbnail
                    .as_ref()
                    .is_none_or(|name| self.library.thumbnail(name).is_some_and(|p| p.is_file()))
            {
                return Ok((thumbnail, clean_cached_exif(relative, details)));
            }
        }
        let file = format!("{}.jpg", self.catalog.count);
        let target = self.draft.dir.join(&file);
        let details = inspect(path, &target);
        let thumbnail = target
            .is_file()
            .then(|| format!("{}/{file}", self.draft.token));
        Ok((thumbnail, details))
    }

    fn add(&mut self, relative: &Path, entry: Entry) -> Result<()> {
        // ZIPs may contain directory records in addition to children with implied parents.
        let added = self.db.prepare_cached(
            "INSERT INTO staged(path,folder,archived,size,modified,nanos,created,thumbnail,details)
             VALUES(?,?,?,?,?,?,?,?,?) ON CONFLICT(path) DO NOTHING"
        )?.execute(params![encode(relative),entry.folder,entry.archived,entry.size,entry.modified,
                            entry.nanos,entry.created,entry.thumbnail,entry.details])?;
        if added != 0 {
            self.catalog.count += 1;
            if !entry.archived {
                self.catalog.bytes += entry.size;
            }
            (self.progress)(self.catalog.count, relative);
        }
        Ok(())
    }

    /// Read ZIP directory metadata, never decompress files or write member paths to disk.
    fn archive(&mut self, path: &Path, relative: &Path, depth: usize) -> Result<()> {
        let Ok(mut zip) = open_zip(path) else {
            self.catalog.skipped += 1;
            return Ok(());
        };
        let options = self.catalog.options;
        for index in 0..zip.len() {
            check_cancel(self.cancel)?;
            let Ok(file) = zip.by_index_raw(index) else {
                self.catalog.skipped += 1;
                continue;
            };
            let name = file.name().replace('\\', "/");
            let member = Path::new(name.trim_start_matches("./"));
            if file.is_symlink()
                || name.contains('\0')
                || (cfg!(windows) && name.contains(':'))
                || file.size() > i64::MAX as u64
                || member.as_os_str().is_empty()
                || name.len() > 4096
                || member.components().count() > 128
                || member
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_)))
            {
                self.catalog.skipped += 1;
                continue;
            }
            let mut subpath = relative.to_owned();
            let mut parts = member.iter().enumerate().peekable();
            while let Some((level, part)) = parts.next() {
                if options.max_depth.is_some_and(|max| level + depth >= max)
                    || (!options.hidden && part.as_encoded_bytes().starts_with(b"."))
                {
                    break;
                }
                subpath.push(part);
                let folder = parts.peek().is_some() || file.is_dir();
                let modified = if parts.peek().is_none() {
                    file.last_modified().and_then(zip_time).unwrap_or(0)
                } else {
                    0
                };
                self.add(
                    &subpath,
                    Entry {
                        folder,
                        archived: true,
                        size: if folder { 0 } else { file.size() },
                        modified,
                        ..Entry::default()
                    },
                )?;
            }
        }
        Ok(())
    }
}

pub(super) fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Junctions can point elsewhere or loop just like symbolic links.
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

fn is_zip(path: &Path) -> bool {
    let ext = path.extension().unwrap_or_default().to_ascii_lowercase();
    matches!(
        ext.to_str(),
        Some("zip" | "zipx" | "jar" | "war" | "cbz" | "apk" | "ipa")
    )
}

fn zip_time(time: zip::DateTime) -> Option<i64> {
    // DOS dates in ZIP central directory entries are local wall-clock time.
    Local
        .with_ymd_and_hms(
            time.year().into(),
            time.month().into(),
            time.day().into(),
            time.hour().into(),
            time.minute().into(),
            time.second().into(),
        )
        .earliest()
        .map(|t| t.timestamp())
}
