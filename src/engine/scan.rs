use std::{
    fs::{self, Metadata},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Local, TimeZone, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::{Catalog, Library, ScanOptions, checksums, encode, identity, source_name, sources};
use crate::media::{Miniature, PreviewMode, clean_cached_exif, open_zip};

mod previews;

// Bump when adding readers. A refresh retries missing previews from older
// catalogs once, without rendering successful thumbnails again.
const PREVIEW_VERSION: i64 = 1;

#[derive(Debug, PartialEq)]
struct Snapshot {
    id: i64,
    revision: i64,
    count: usize,
    previews: bool,
    identity: Option<String>,
    exclusions: String,
    relinked: bool,
    preview_version: i64,
    preview_mode: PreviewMode,
}

fn snapshot(db: &Connection, root: &Path) -> rusqlite::Result<Option<Snapshot>> {
    db.query_row(
        "SELECT id, revision, item_count, previews, identity, exclusions, relinked, preview_version, preview_mode
         FROM catalogs WHERE root=?",
        [encode(root)],
        |row| {
            Ok(Snapshot {
                id: row.get(0)?,
                revision: row.get(1)?,
                count: row.get(2)?,
                previews: row.get(3)?,
                identity: row.get(4)?,
                exclusions: row.get(5)?,
                relinked: row.get(6)?,
                preview_version: row.get(7)?,
                preview_mode: PreviewMode::from_value(row.get(8)?),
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
    exclusions: Option<&str>,
    expected: Option<&Catalog>,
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
    let volume = identity::scan_volume(&root)?;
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
            thumbnail TEXT, miniature BLOB, details TEXT, file_key TEXT, checksum TEXT,
            finder_tags TEXT, finder_color INTEGER, finder_comment TEXT
         ) WITHOUT ROWID;",
    )?;
    let previous = snapshot(&staging, &root)?;
    if let Some(expected) = expected {
        ensure!(
            previous.as_ref().is_some_and(|old| old.id == expected.id
                && old.revision == expected.revision
                && old.identity == expected.identity)
                && expected.root == root,
            "This catalog changed. Reload it before refreshing."
        );
    }
    if let Some(old) = &previous {
        if let Some(id) = &old.identity {
            ensure!(
                *id == volume.identity,
                "This is a different drive or folder. Use Reconnect Catalog to review it first."
            );
        } else {
            sources::check_legacy(&staging, old.id, &root, &library.dir)?;
        }
    }
    let exclusions = exclusions
        .or_else(|| previous.as_ref().map(|s| s.exclusions.as_str()))
        .unwrap_or("")
        .trim()
        .to_owned();
    let patterns = Exclusions::new(&exclusions);
    let mut catalog = Catalog {
        id: 0,
        name: source_name(&root),
        root,
        options,
        scanned: 0,
        count: 0,
        bytes: 0,
        skipped: 0,
        skipped_entries: Default::default(),
        identity: Some(volume.identity),
        identity_conflict: false,
        revision: previous.as_ref().map_or(1, |old| old.revision + 1),
        capacity: volume.capacity,
        available: volume.available,
        exclusions,
    };
    Scanner {
        library,
        db: &staging,
        draft: &draft,
        catalog: &mut catalog,
        cancel,
        progress,
        cache: previous.as_ref().filter(|s| {
            s.previews
                && s.preview_mode == options.preview_mode
                && s.identity.is_some()
                && !s.relinked
        }),
        original: &source,
        patterns,
        previous: previous.as_ref().map(|old| old.id),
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
    ensure!(
        catalog.is_online(),
        "The drive or folder changed during the scan."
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
        "INSERT INTO catalogs(root,scanned,item_count,bytes,skipped,hidden,previews,archives,max_depth,
            checksums,auto_refresh,exclusions,identity,capacity,available,preview_version,preview_mode,finder_comments)
         VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
         ON CONFLICT(root) DO UPDATE SET
            revision=revision+1, relinked=0, scanned=excluded.scanned, item_count=excluded.item_count,
            bytes=excluded.bytes, skipped=excluded.skipped, hidden=excluded.hidden,
            previews=excluded.previews, archives=excluded.archives, max_depth=excluded.max_depth,
            checksums=excluded.checksums, auto_refresh=excluded.auto_refresh, exclusions=excluded.exclusions,
            identity=excluded.identity, capacity=excluded.capacity, available=excluded.available,
            preview_version=excluded.preview_version, preview_mode=excluded.preview_mode,
            finder_comments=excluded.finder_comments
         RETURNING id",
        params![encode(&catalog.root),catalog.scanned,catalog.count,catalog.bytes,catalog.skipped,
                options.hidden,options.previews,options.archives,options.max_depth,options.checksums,
                options.auto_refresh,catalog.exclusions,catalog.identity,catalog.capacity,catalog.available,
                PREVIEW_VERSION,options.preview_mode.value(),options.finder_comments],
        |row| row.get(0),
    )?;
    // Publish examples in the same transaction as the snapshot. A canceled
    // refresh must not replace a previous scan's diagnostics.
    tx.execute("DELETE FROM scan_issues WHERE catalog_id=?", [catalog.id])?;
    if !catalog.skipped_entries.is_empty() {
        let mut insert =
            tx.prepare("INSERT INTO scan_issues(catalog_id,ordinal,path,reason) VALUES(?,?,?,?)")?;
        for (n, (path, reason)) in catalog.skipped_entries.iter().enumerate() {
            insert.execute(params![catalog.id, n, encode(path), reason])?;
        }
    }
    catalog.identity_conflict = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM catalogs WHERE id<>? AND identity=?)",
        params![catalog.id, catalog.identity],
        |r| r.get(0),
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
    let obsolete = if let Some(previous) = &previous {
        // A preview may have moved with its file or still be used by another hard link.
        let obsolete = tx
            .prepare(
                "SELECT thumbnail FROM items WHERE catalog_id=? AND thumbnail IS NOT NULL
                 EXCEPT SELECT thumbnail FROM staged WHERE thumbnail IS NOT NULL",
            )?
            .query_map([catalog.id], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        super::reconcile::apply(&tx, catalog.id, previous.relinked)?;
        obsolete
    } else {
        Vec::new()
    };
    tx.execute(
        "INSERT INTO items(catalog_id,path,folder,archived,size,modified,nanos,created,thumbnail,miniature,details,
            file_key,checksum,finder_tags,finder_color,finder_comment)
         SELECT ?,path,folder,archived,size,modified,nanos,created,thumbnail,miniature,details,
            file_key,checksum,finder_tags,finder_color,finder_comment FROM staged WHERE true
         ON CONFLICT(catalog_id,path) DO UPDATE SET
            folder=excluded.folder, archived=excluded.archived, size=excluded.size,
            modified=excluded.modified, nanos=excluded.nanos, created=excluded.created,
            thumbnail=excluded.thumbnail, miniature=excluded.miniature, details=excluded.details, file_key=excluded.file_key,
            checksum=excluded.checksum, finder_tags=excluded.finder_tags, finder_color=excluded.finder_color,
            finder_comment=excluded.finder_comment
         WHERE (folder,archived,size,modified,nanos,created,thumbnail,miniature,details,file_key,checksum,finder_tags,finder_color,finder_comment) IS NOT
               (excluded.folder,excluded.archived,excluded.size,excluded.modified,excluded.nanos,
                excluded.created,excluded.thumbnail,excluded.miniature,excluded.details,excluded.file_key,excluded.checksum,
                excluded.finder_tags,excluded.finder_color,excluded.finder_comment)",
        [catalog.id],
    )?;
    check_cancel(cancel)?;
    tx.commit()?;
    draft.committed = true;
    library.discard_thumbnails(obsolete);
    Ok(catalog)
}

/// A slash anchors the pattern to the catalog root. Other patterns apply
/// to any basename, including intermediate directories inside archives.
struct Exclusions(Vec<(bool, Vec<char>)>);

impl Exclusions {
    fn new(input: &str) -> Self {
        Self(
            input
                .split([',', '\n'])
                .filter_map(|s| {
                    let s = s.trim().trim_end_matches('/');
                    if s.is_empty() {
                        return None;
                    }
                    Some((
                        s.contains('/'),
                        s.trim_start_matches('/').to_lowercase().chars().collect(),
                    ))
                })
                .collect(),
        )
    }

    fn matches(&self, path: &Path) -> bool {
        if self.0.is_empty() {
            return false;
        }
        let text = path
            .to_string_lossy()
            .replace(std::path::MAIN_SEPARATOR, "/")
            .to_lowercase();
        let text: Vec<char> = text.chars().collect();
        let basename = text.iter().rposition(|&c| c == '/').map_or(0, |i| i + 1);
        self.0.iter().any(|(anchored, pattern)| {
            let name = if *anchored {
                &text[..]
            } else {
                &text[basename..]
            };
            let (mut i, mut p, mut star) = (0, 0, None);
            while i < name.len() {
                match pattern.get(p) {
                    Some('*') => {
                        p += 1;
                        star = Some((p, i));
                    }
                    Some(&c) if c == '?' || c == name[i] => {
                        p += 1;
                        i += 1;
                    }
                    _ => match star {
                        Some((resume, n)) => {
                            p = resume;
                            i = n + 1;
                            star = Some((p, i));
                        }
                        None => return false,
                    },
                }
            }
            pattern[p..].iter().all(|&c| c == '*')
        })
    }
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
    miniature: Option<Miniature>,
    details: String,
    key: Option<String>,
    checksum: Option<String>,
    finder_tags: String,
    finder_color: u8,
    finder_comment: String,
}

impl Entry {
    fn from_metadata(path: &Path, meta: &Metadata, original: &Metadata) -> Self {
        let modified = meta.modified().ok().map(DateTime::<Utc>::from);
        Self {
            folder: meta.is_dir(),
            size: if meta.is_dir() { 0 } else { meta.len() },
            modified: modified.map_or(0, |t| t.timestamp()),
            nanos: modified.map_or(0, |t| t.timestamp_subsec_nanos()),
            created: meta
                .created()
                .map_or(0, |t| DateTime::<Utc>::from(t).timestamp()),
            key: identity::file_key(path, meta, original),
            ..Self::default()
        }
    }
}

struct Scanner<'a> {
    library: &'a Library,
    db: &'a Connection,
    draft: &'a Draft,
    catalog: &'a mut Catalog,
    cancel: &'a AtomicBool,
    progress: &'a dyn Fn(usize, &Path),
    cache: Option<&'a Snapshot>,
    previous: Option<i64>,
    original: &'a Metadata,
    patterns: Exclusions,
}

impl Scanner<'_> {
    fn skipped(&mut self, relative: &Path, reason: &str) {
        self.catalog.skipped += 1;
        if self.catalog.skipped_entries.len() < 100 {
            std::sync::Arc::make_mut(&mut self.catalog.skipped_entries)
                .push((relative.to_owned(), reason.to_owned()));
        }
    }
    /// A transient permissions error must not turn into deletion of the old
    /// subtree (and possibly years of annotations) on an automatic refresh.
    fn inaccessible(&mut self, path: &Path) -> Result<()> {
        if let Some(id) = self.previous {
            let relative = path.strip_prefix(&self.catalog.root)?;
            let indexed: bool = self.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM items WHERE catalog_id=? AND path=?)",
                params![id, encode(relative)],
                |r| r.get(0),
            )?;
            ensure!(
                !indexed,
                "Cannot read {}. Previous catalog kept.",
                path.display()
            );
        }
        self.skipped(
            path.strip_prefix(&self.catalog.root)?,
            "Could not read file information",
        );
        Ok(())
    }

    /// An unreadable directory or ZIP only endangers a prior snapshot if
    /// it originally had members. Test the native path prefix as a range
    /// so a permanently unreadable directory doesn't block every refresh.
    fn unreadable_contents(&mut self, relative: &Path) -> Result<()> {
        if let Some(id) = self.previous {
            let prefix = relative.join("");
            let first = encode(&prefix);
            let mut end = first.to_vec();
            // The final separator ends in '/' on Unix or 0 on Windows.
            *end.last_mut().unwrap() += 1;
            let found: bool = self.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM items WHERE catalog_id=? AND path>=? AND path<?)",
                params![id, first, end],
                |r| r.get(0),
            )?;
            ensure!(
                !found,
                "Cannot read the contents of {}. Previous catalog kept.",
                relative.display()
            );
        }
        self.skipped(relative, "Could not read folder or archive contents");
        Ok(())
    }

    fn enumerate(
        &mut self,
        mut enqueue: impl FnMut(&mut Self, PathBuf, Entry) -> Result<()>,
    ) -> Result<()> {
        let options = self.catalog.options;
        let mut stack = vec![(self.catalog.root.clone(), 1)];
        while let Some((dir, depth)) = stack.pop() {
            check_cancel(self.cancel)?;
            let children = match fs::read_dir(&dir) {
                Ok(children) => children,
                Err(error) if depth == 1 => return Err(error).context("Cannot read source folder"),
                Err(_) => {
                    self.unreadable_contents(dir.strip_prefix(&self.catalog.root)?)?;
                    continue;
                }
            };
            for child in children {
                check_cancel(self.cancel)?;
                let Ok(child) = child else {
                    ensure!(
                        self.previous.is_none(),
                        "Cannot read a folder entry. Previous catalog kept."
                    );
                    self.skipped(
                        dir.strip_prefix(&self.catalog.root)?,
                        "Unreadable directory entry",
                    );
                    continue;
                };
                if !options.hidden && child.file_name().as_encoded_bytes().starts_with(b".") {
                    continue;
                }
                let path = child.path();
                let relative = path.strip_prefix(&self.catalog.root)?;
                if path == self.library.dir || self.patterns.matches(relative) {
                    continue;
                }
                // DirEntry::metadata does not follow symbolic links.
                let Ok(meta) = child.metadata() else {
                    self.inaccessible(&path)?;
                    continue;
                };
                if is_link(&meta) || (!meta.is_dir() && !meta.is_file()) {
                    self.skipped(
                        relative,
                        if is_link(&meta) {
                            "Link not followed"
                        } else {
                            "Special file"
                        },
                    );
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

                let mut entry = Entry::from_metadata(&path, &meta, self.original);
                #[cfg(target_os = "macos")]
                {
                    (entry.finder_tags, entry.finder_color) =
                        crate::platform::finder_tags(&path).unwrap_or_default();
                    if options.finder_comments {
                        entry.finder_comment =
                            crate::platform::finder_comment(&path).unwrap_or_default();
                    }
                }
                if options.checksums && meta.is_file() {
                    match checksums::hash(&path, &meta, self.cancel) {
                        Ok(value) => entry.checksum = Some(value),
                        Err(_) => {
                            check_cancel(self.cancel)?;
                            self.inaccessible(&path)?;
                        }
                    }
                }
                if options.previews
                    && meta.is_file()
                    && crate::media::has_reader(&path)
                    && !self.cached_preview(relative, &mut entry)?
                {
                    enqueue(self, path, entry)?;
                    continue;
                }
                self.add(relative, &entry)?;
                if meta.is_dir() && options.max_depth.is_none_or(|max| depth < max) {
                    stack.push((path, depth + 1));
                }
            }
        }
        Ok(())
    }

    fn cached_preview(&self, relative: &Path, entry: &mut Entry) -> Result<bool> {
        let Some(cache) = self.cache else {
            return Ok(false);
        };
        if entry.modified == 0 || entry.key.is_none() {
            return Ok(false);
        }
        // File identity survives a parent rename. The reader depends on the
        // extension, so never carry a preview from one format to another.
        let mut statement = self.db.prepare_cached(
            "SELECT path,thumbnail,details,miniature FROM items WHERE catalog_id=? AND file_key=?
             AND size=? AND modified=? AND nanos=? AND created=? AND folder=0 AND archived=0
             AND (? IS NULL OR checksum=?)",
        )?;
        let mut rows = statement.query(params![
            cache.id,
            entry.key,
            entry.size,
            entry.modified,
            entry.nanos,
            entry.created,
            entry.checksum,
            entry.checksum
        ])?;
        while let Some(row) = rows.next()? {
            let old = super::decode(row.get(0)?);
            if old.extension() != relative.extension() {
                continue;
            }
            let thumbnail: Option<String> = row.get(1)?;
            let reusable = match thumbnail.as_deref() {
                Some(name) => self.library.thumbnail(name).is_some_and(|p| p.is_file()),
                None => cache.preview_version == PREVIEW_VERSION,
            };
            if reusable {
                if thumbnail.is_some() {
                    entry.miniature = row
                        .get_ref(3)?
                        .as_blob()
                        .ok()
                        .and_then(Miniature::from_bytes);
                }
                entry.thumbnail = thumbnail;
                entry.details = clean_cached_exif(relative, row.get(2)?);
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn add(&mut self, relative: &Path, entry: &Entry) -> Result<()> {
        self.stage(relative, entry)?;
        // Both freshly rendered and cached archives arrive here. Index
        // members only after the containing file passed any worker checks.
        let options = self.catalog.options;
        if options.archives && !entry.folder && is_zip(relative) {
            let depth = relative.components().count();
            if options.max_depth.is_none_or(|max| depth < max) {
                let path = self.catalog.root.join(relative);
                self.archive(&path, relative, depth, entry.key.as_deref())?;
            }
        }
        Ok(())
    }

    fn stage(&mut self, relative: &Path, entry: &Entry) -> Result<()> {
        // ZIPs may contain directory records in addition to children with implied parents.
        let added = self.db.prepare_cached(
            "INSERT INTO staged(path,folder,archived,size,modified,nanos,created,thumbnail,miniature,details,
                file_key,checksum,finder_tags,finder_color,finder_comment)
             VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(path) DO NOTHING"
        )?.execute(params![encode(relative),entry.folder,entry.archived,entry.size,entry.modified,
                            entry.nanos,entry.created,entry.thumbnail,entry.miniature.as_ref().map(Miniature::bytes),entry.details,entry.key,
                            entry.checksum,entry.finder_tags,entry.finder_color,entry.finder_comment])?;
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
    fn archive(
        &mut self,
        path: &Path,
        relative: &Path,
        depth: usize,
        key: Option<&str>,
    ) -> Result<()> {
        let Ok(mut zip) = open_zip(path) else {
            self.unreadable_contents(relative)?;
            return Ok(());
        };
        let options = self.catalog.options;
        let mut last_folder = PathBuf::new();
        for index in 0..zip.len() {
            check_cancel(self.cancel)?;
            let Ok(file) = zip.by_index_raw(index) else {
                self.unreadable_contents(relative)?;
                continue;
            };
            let Ok(name) = file.name() else {
                self.unreadable_contents(relative)?;
                continue;
            };
            let name = name.replace('\\', "/");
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
                // Report the archive itself. Avoid storing untrusted member
                // paths that failed normalization or size checks.
                self.skipped(relative, "Unsupported ZIP member");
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
                // Consecutive members usually share parents. Each prefix of
                // the last staged folder has already passed every filter.
                if parts.peek().is_some() && last_folder.starts_with(&subpath) {
                    continue;
                }
                if self.patterns.matches(&subpath) {
                    break;
                }
                let folder = parts.peek().is_some() || file.is_dir();
                let modified = if parts.peek().is_none() {
                    file.last_modified().and_then(zip_time).unwrap_or(0)
                } else {
                    0
                };
                self.stage(
                    &subpath,
                    &Entry {
                        folder,
                        archived: true,
                        size: if folder { 0 } else { file.size() },
                        modified,
                        key: key.map(|key| {
                            format!(
                                "{key}/{}",
                                subpath.strip_prefix(relative).unwrap().display()
                            )
                        }),
                        ..Entry::default()
                    },
                )?;
                if folder {
                    last_folder.clone_from(&subpath);
                }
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
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    ["zip", "zipx", "jar", "war", "cbz", "apk", "ipa"]
        .iter()
        .any(|candidate| ext.eq_ignore_ascii_case(candidate))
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
