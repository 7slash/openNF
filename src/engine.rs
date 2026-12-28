//! Catalog queries and local annotations use a snapshot. Original-file actions
//! validate the source separately before accessing it or writing Finder tags.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params};

use crate::media::{Kind, Miniature, PreviewMode, clean_cached_exif};

mod checksums;
mod identity;
mod integrity;
mod scan;
mod sources;
pub use integrity::Verification;
pub use sources::Relink;
mod organize;
mod reconcile;
pub use organize::{Annotation, Collection, CollectionEdit};
#[cfg(test)]
mod tests;

// Store paths as native bytes. Two non-UTF-8 filenames can have identical display strings.
#[cfg(unix)]
pub fn encode(path: &Path) -> &[u8] {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes()
}

#[cfg(unix)]
pub fn decode(bytes: Vec<u8>) -> PathBuf {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};
    OsString::from_vec(bytes).into()
}

#[cfg(windows)]
pub fn encode(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(windows)]
pub fn decode(bytes: Vec<u8>) -> PathBuf {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    let units = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect::<Vec<_>>();
    OsString::from_wide(&units).into()
}

#[derive(Clone, Debug)]
pub struct Library {
    dir: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanOptions {
    pub hidden: bool,
    pub previews: bool,
    pub preview_mode: PreviewMode,
    pub archives: bool,
    pub checksums: bool,
    /// Read file-attached Finder comments on macOS. Off by default.
    pub finder_comments: bool,
    pub auto_refresh: bool,
    /// One includes only the direct children of the source. None scans every level.
    pub max_depth: Option<usize>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            hidden: false,
            previews: true,
            preview_mode: PreviewMode::default(),
            archives: true,
            checksums: false,
            finder_comments: false,
            auto_refresh: false,
            max_depth: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Catalog {
    pub id: i64,
    pub name: String,
    pub root: PathBuf,
    pub scanned: i64,
    /// Includes folders and virtual entries in ZIP files.
    pub count: usize,
    /// Logical size of files on disk. ZIP members aren't counted a second time.
    pub bytes: u64,
    pub skipped: usize,
    /// Up to 100 representative relative paths and reasons from the last
    /// successful scan. Older snapshots may only have the total count.
    pub skipped_entries: Arc<Vec<(PathBuf, String)>>,
    pub options: ScanOptions,
    pub exclusions: String,
    pub identity: Option<String>,
    pub(crate) identity_conflict: bool,
    pub(crate) revision: i64,
    /// Volume capacity and available space in bytes at the last scan.
    pub capacity: Option<u64>,
    pub available: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Item {
    pub id: i64,
    pub catalog_id: i64,
    /// Relative to the catalog root. Entries inside ZIP files include the ZIP in this path.
    pub path: PathBuf,
    pub kind: Kind,
    pub size: u64,
    pub modified: i64,
    pub created: i64,
    pub thumbnail: Option<PathBuf>,
    /// Image pixels for the first paint, independent of the decoded thumbnail cache.
    pub miniature: Option<Miniature>,
    pub details: String,
    pub rating: u8,
    pub favorite: bool,
    pub tags: String,
    pub note: String,
    pub archived: bool,
    /// SHA-256 of this regular file at the last checksum scan.
    pub checksum: Option<String>,
    pub finder_tags: String,
    pub finder_color: u8,
    pub finder_comment: Box<str>,
}

impl Library {
    pub fn open(data_dir: &Path) -> Result<Self> {
        fs::create_dir_all(data_dir.join("thumbnails"))
            .with_context(|| format!("Cannot create library in {}", data_dir.display()))?;
        let library = Self {
            dir: data_dir.canonicalize()?,
        };
        let mut db = library.connect()?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS catalogs (
                id INTEGER PRIMARY KEY AUTOINCREMENT, root BLOB UNIQUE NOT NULL,
                revision INTEGER NOT NULL DEFAULT 1,
                scanned INTEGER NOT NULL, item_count INTEGER NOT NULL,
                bytes INTEGER NOT NULL, skipped INTEGER NOT NULL,
                hidden INTEGER NOT NULL, previews INTEGER NOT NULL,
                archives INTEGER NOT NULL, max_depth INTEGER
             );
             CREATE TABLE IF NOT EXISTS catalog_names (
                catalog_id INTEGER PRIMARY KEY REFERENCES catalogs(id) ON DELETE CASCADE,
                name TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS scan_issues (
                catalog_id INTEGER NOT NULL REFERENCES catalogs(id) ON DELETE CASCADE,
                ordinal INTEGER NOT NULL, path BLOB NOT NULL, reason TEXT NOT NULL,
                PRIMARY KEY(catalog_id, ordinal)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS items (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                catalog_id INTEGER NOT NULL REFERENCES catalogs(id) ON DELETE CASCADE,
                path BLOB NOT NULL, folder INTEGER NOT NULL, archived INTEGER NOT NULL,
                size INTEGER NOT NULL, modified INTEGER NOT NULL, nanos INTEGER NOT NULL,
                created INTEGER NOT NULL, thumbnail TEXT, details TEXT NOT NULL,
                rating INTEGER NOT NULL DEFAULT 0 CHECK(rating BETWEEN 0 AND 5),
                favorite INTEGER NOT NULL DEFAULT 0,
                tags TEXT NOT NULL DEFAULT '', note TEXT NOT NULL DEFAULT '',
                UNIQUE(catalog_id, path)
             );",
        )?;
        db.execute_batch(organize::SCHEMA)?;
        db.execute_batch(reconcile::SCHEMA)?;
        // Additive and atomic so opening an older library keeps item IDs,
        // annotations and collections intact. NULL identities need enrollment.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for (table, columns) in [
            (
                "catalogs",
                &[
                    ("preview_version", "INTEGER NOT NULL DEFAULT 0"),
                    ("preview_mode", "INTEGER NOT NULL DEFAULT 640"),
                    ("checksums", "INTEGER NOT NULL DEFAULT 0"),
                    ("finder_comments", "INTEGER NOT NULL DEFAULT 0"),
                    ("auto_refresh", "INTEGER NOT NULL DEFAULT 0"),
                    ("relinked", "INTEGER NOT NULL DEFAULT 0"),
                    ("exclusions", "TEXT NOT NULL DEFAULT ''"),
                    ("identity", "TEXT"),
                    ("capacity", "INTEGER"),
                    ("available", "INTEGER"),
                ][..],
            ),
            (
                "items",
                &[
                    ("file_key", "TEXT"),
                    ("miniature", "BLOB"),
                    ("checksum", "TEXT"),
                    ("finder_tags", "TEXT NOT NULL DEFAULT ''"),
                    ("finder_comment", "TEXT NOT NULL DEFAULT ''"),
                    ("finder_color", "INTEGER NOT NULL DEFAULT 0"),
                ][..],
            ),
        ] {
            let existing = tx
                .prepare(&format!("PRAGMA table_info({table})"))?
                .query_map([], |row| row.get::<_, String>(1))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for &(column, kind) in columns {
                if !existing.iter().any(|name| name == column) {
                    tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
                }
            }
        }
        // Create after migrating legacy libraries without file_key.
        tx.execute_batch(
            "CREATE INDEX IF NOT EXISTS items_file_key ON items(catalog_id, file_key)
             WHERE file_key IS NOT NULL AND folder=0 AND archived=0;",
        )?;
        tx.commit()?;
        Ok(library)
    }

    fn connect(&self) -> Result<Connection> {
        let db = Connection::open(self.dir.join("catalog.sqlite3"))?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.pragma_update(None, "foreign_keys", true)?;
        Ok(db)
    }

    pub fn catalogs(&self) -> Result<Vec<Catalog>> {
        // Keep each catalog and its skipped-entry report on the same scan.
        let mut db = self.connect()?;
        let tx = db.transaction()?;
        let catalogs = Self::read_catalogs(&tx)?;
        tx.commit()?;
        Ok(catalogs)
    }

    /// Hold one read transaction so another process cannot publish a scan
    /// between reading the sources and reading the items that refer to them.
    pub(crate) fn snapshot(&self) -> Result<(Vec<Catalog>, Vec<Item>, Vec<Collection>)> {
        let mut db = self.connect()?;
        let tx = db.transaction()?;
        let (sources, mut items, collections) = (
            Self::read_catalogs(&tx)?,
            self.read_items(&tx)?,
            Self::read_collections(&tx)?,
        );
        tx.commit()?;
        // Older catalogs already have local previews, even for offline disks.
        // Finish this one-time upgrade on the snapshot worker, outside the read
        // transaction. Never hold the writer lock during image I/O.
        self.fill_miniatures(&mut db, &mut items);
        Ok((sources, items, collections))
    }

    fn fill_miniatures(&self, db: &mut Connection, items: &mut [Item]) {
        let mut missing = items
            .iter_mut()
            .filter(|item| item.thumbnail.is_some() && item.miniature.is_none());
        let workers = std::thread::available_parallelism()
            .map_or(2, usize::from)
            .min(4);
        loop {
            let mut batch: Vec<_> = missing.by_ref().take(512).collect();
            if batch.is_empty() {
                break;
            }
            std::thread::scope(|scope| {
                let chunk = batch.len().div_ceil(workers);
                for group in batch.chunks_mut(chunk) {
                    scope.spawn(move || {
                        for item in group {
                            item.miniature = item
                                .thumbnail
                                .as_deref()
                                .filter(|path| path.is_file())
                                .and_then(Miniature::create);
                        }
                    });
                }
            });
            // Persistence is best effort. A later load can resume after
            // interruption and the current snapshot already has its pixels.
            let _ = self.save_miniatures(db, batch);
        }
    }

    fn save_miniatures(&self, db: &mut Connection, batch: Vec<&mut Item>) -> rusqlite::Result<()> {
        let root = self.dir.join("thumbnails");
        let tx = db.transaction()?;
        // A refresh may have replaced the preview under the same item ID.
        let mut update = tx.prepare("UPDATE items SET miniature=? WHERE id=? AND thumbnail=?")?;
        for item in batch {
            if let (Some(mini), Some(path)) = (&item.miniature, &item.thumbnail)
                && let Ok(name) = path.strip_prefix(&root)
            {
                let name = name.to_string_lossy().replace('\\', "/");
                update.execute(params![mini.bytes(), item.id, name])?;
            }
        }
        drop(update);
        tx.commit()
    }

    fn read_catalogs(db: &Connection) -> Result<Vec<Catalog>> {
        let mut statement = db.prepare(
            "SELECT id,root,scanned,item_count,bytes,skipped,hidden,previews,archives,max_depth,n.name,
                    checksums,auto_refresh,exclusions,identity,capacity,available,
                    COUNT(*) OVER (PARTITION BY identity)>1,revision,preview_mode,finder_comments
             FROM catalogs LEFT JOIN catalog_names n ON catalogs.id=n.catalog_id ORDER BY id",
        )?;
        let rows = statement.query_map([], |row| {
            let root = decode(row.get(1)?);
            Ok(Catalog {
                id: row.get(0)?,
                name: row
                    .get::<_, Option<String>>(10)?
                    .unwrap_or_else(|| source_name(&root)),
                root,
                scanned: row.get(2)?,
                count: row.get(3)?,
                bytes: row.get(4)?,
                skipped: row.get(5)?,
                skipped_entries: Arc::default(),
                options: ScanOptions {
                    hidden: row.get(6)?,
                    previews: row.get(7)?,
                    preview_mode: PreviewMode::from_value(row.get(19)?),
                    archives: row.get(8)?,
                    max_depth: row.get(9)?,
                    checksums: row.get(11)?,
                    auto_refresh: row.get(12)?,
                    finder_comments: row.get(20)?,
                },
                exclusions: row.get(13)?,
                identity: row.get(14)?,
                capacity: row.get(15)?,
                available: row.get(16)?,
                identity_conflict: row.get(17)?,
                revision: row.get(18)?,
            })
        })?;
        let mut catalogs = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        if catalogs.iter().any(|c| c.skipped > 0) {
            let mut query = db.prepare(
                "SELECT catalog_id,path,reason FROM scan_issues ORDER BY catalog_id, ordinal",
            )?;
            let mut examples = query.query([])?;
            while let Some(row) = examples.next()? {
                let id: i64 = row.get(0)?;
                if let Ok(n) = catalogs.binary_search_by_key(&id, |c| c.id) {
                    Arc::make_mut(&mut catalogs[n].skipped_entries)
                        .push((decode(row.get(1)?), row.get(2)?));
                }
            }
        }
        Ok(catalogs)
    }

    pub fn items(&self) -> Result<Vec<Item>> {
        self.read_items(&self.connect()?)
    }

    fn read_items(&self, db: &Connection) -> Result<Vec<Item>> {
        let mut statement = db.prepare(
            "SELECT id,catalog_id,path,folder,size,modified,created,thumbnail,details,
                    rating,favorite,tags,note,archived,checksum,finder_tags,finder_color,miniature,finder_comment FROM items",
        )?;
        let rows = statement.query_map([], |row| {
            let path = decode(row.get(2)?);
            let kind = if row.get::<_, bool>(3)? {
                Kind::Folder
            } else {
                Kind::for_path(&path)
            };
            let details = clean_cached_exif(&path, row.get(8)?);
            Ok(Item {
                id: row.get(0)?,
                catalog_id: row.get(1)?,
                path,
                kind,
                size: row.get(4)?,
                modified: row.get(5)?,
                created: row.get(6)?,
                thumbnail: row
                    .get::<_, Option<String>>(7)?
                    .and_then(|name| self.thumbnail(&name)),
                details,
                rating: row.get(9)?,
                favorite: row.get(10)?,
                tags: row.get(11)?,
                note: row.get(12)?,
                archived: row.get(13)?,
                checksum: row.get(14)?,
                finder_tags: row.get(15)?,
                finder_color: row.get(16)?,
                finder_comment: row.get::<_, String>(18)?.into_boxed_str(),
                miniature: row
                    .get_ref(17)?
                    .as_blob()
                    .ok()
                    .and_then(Miniature::from_bytes),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn scan(
        &self,
        root: &Path,
        options: ScanOptions,
        cancel: &AtomicBool,
        progress: impl Fn(usize, &Path),
    ) -> Result<Catalog> {
        scan::run(self, root, options, None, None, cancel, &progress)
    }

    pub fn scan_with_exclusions(
        &self,
        root: &Path,
        options: ScanOptions,
        exclusions: &str,
        cancel: &AtomicBool,
        progress: impl Fn(usize, &Path),
    ) -> Result<Catalog> {
        scan::run(
            self,
            root,
            options,
            Some(exclusions),
            None,
            cancel,
            &progress,
        )
    }

    /// Refresh exactly this catalog, never create another if the path changes.
    pub fn refresh(
        &self,
        catalog: &Catalog,
        cancel: &AtomicBool,
        progress: impl Fn(usize, &Path),
    ) -> Result<Catalog> {
        scan::run(
            self,
            &catalog.root,
            catalog.options,
            Some(&catalog.exclusions),
            Some(catalog),
            cancel,
            &progress,
        )
    }

    pub fn annotate(
        &self,
        id: i64,
        rating: u8,
        favorite: bool,
        tags: &str,
        note: &str,
    ) -> Result<()> {
        self.annotate_many([&Annotation {
            id,
            rating,
            favorite,
            tags: tags.into(),
            note: note.into(),
        }])
    }

    pub fn remove(&self, catalog_id: i64) -> Result<()> {
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let outdated = thumbnail_names(&tx, catalog_id)?;
        let removed = tx.execute("DELETE FROM catalogs WHERE id=?", [catalog_id])?;
        ensure!(removed == 1, "This catalog no longer exists");
        tx.commit()?;
        self.discard_thumbnails(outdated);
        Ok(())
    }

    /// Only use scanner-generated relative names when reading, copying or
    /// dropping a cached preview referenced by a catalog.
    pub fn preview_name(name: &str) -> Option<&Path> {
        let (token, index) = name
            .strip_suffix(".jpg")
            .or_else(|| name.strip_suffix(".png"))?
            .split_once('/')?;
        if token.len() != 32
            || !token.bytes().all(|c| c.is_ascii_hexdigit())
            || index.is_empty()
            || !index.bytes().all(|c| c.is_ascii_digit())
        {
            return None;
        }
        Some(Path::new(name))
    }

    fn thumbnail(&self, name: &str) -> Option<PathBuf> {
        Some(self.dir.join("thumbnails").join(Self::preview_name(name)?))
    }

    fn discard_thumbnails(&self, names: Vec<String>) {
        for name in names {
            if let Some(path) = self.thumbnail(&name) {
                let _ = fs::remove_file(&path);
                if let Some(parent) = path.parent() {
                    let _ = fs::remove_dir(parent);
                }
            }
        }
    }
}

fn thumbnail_names(db: &Connection, catalog_id: i64) -> Result<Vec<String>> {
    let mut statement =
        db.prepare("SELECT thumbnail FROM items WHERE catalog_id=? AND thumbnail IS NOT NULL")?;
    let names = statement.query_map([catalog_id], |row| row.get(0))?;
    Ok(names.collect::<rusqlite::Result<_>>()?)
}

fn source_name(root: &Path) -> String {
    root.file_name()
        .unwrap_or(root.as_os_str())
        .to_string_lossy()
        .into_owned()
}
