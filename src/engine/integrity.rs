//! Validation against the committed snapshot. Verification never updates a
//! saved checksum, so a second run can still identify the same discrepancies.
use super::*;
use std::{fs::Metadata, path::Component, sync::atomic::Ordering};

#[derive(Debug, Default)]
pub struct Verification {
    pub matched: usize,
    pub changed: usize,
    pub missing: usize,
    pub unreadable: usize,
    pub unchecked: usize,
    /// Failures only, with paths relative to the catalog.
    pub issues: Vec<(PathBuf, String)>,
}

fn validated_path(root: &Path, relative: &Path, library: &Path) -> Result<(PathBuf, Metadata)> {
    let mut path = root.to_owned();
    let mut parts = relative.components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(name) = part else {
            anyhow::bail!("Invalid path in catalog.");
        };
        path.push(name);
        ensure!(path != library, "Path points into the catalog database.");
        let meta = path.symlink_metadata()?;
        ensure!(!scan::is_link(&meta), "Path contains a link.");
        if parts.peek().is_none() {
            ensure!(meta.is_file() || meta.is_dir(), "Not a file or folder.");
            return Ok((path, meta));
        }
        ensure!(meta.is_dir(), "A parent folder was replaced.");
    }
    anyhow::bail!("Empty path in catalog.")
}

fn validate_root(root: &Path, id: Option<&str>) -> Result<Metadata> {
    let id = id.context("Refresh this legacy catalog before accessing originals.")?;
    let current = identity::volume(root)?;
    ensure!(
        current.identity == id && root.canonicalize()? == root,
        "The original drive or folder has changed. Reconnect the catalog."
    );
    Ok(root.symlink_metadata()?)
}

struct Original {
    root: PathBuf,
    relative: PathBuf,
    identity: Option<String>,
    key: Option<String>,
    folder: bool,
    size: u64,
    modified: i64,
    nanos: u32,
}

impl Original {
    fn read(db: &Connection, id: i64) -> Result<Self> {
        db.prepare_cached(
            "SELECT c.root,i.path,c.identity,i.file_key,i.folder,i.size,i.modified,i.nanos
             FROM catalogs c JOIN items i ON i.catalog_id=c.id WHERE i.id=? AND i.archived=0",
        )?
        .query_row([id], |row| {
            Ok(Self {
                root: decode(row.get(0)?),
                relative: decode(row.get(1)?),
                identity: row.get(2)?,
                key: row.get(3)?,
                folder: row.get(4)?,
                size: row.get(5)?,
                modified: row.get(6)?,
                nanos: row.get(7)?,
            })
        })
        .context("No original is available for this item.")
    }

    fn check(&self, library: &Path) -> Result<(PathBuf, Metadata)> {
        let source = validate_root(&self.root, self.identity.as_deref())?;
        Ok((self.check_file(library, &source)?, source))
    }

    fn check_file(&self, library: &Path, source: &Metadata) -> Result<PathBuf> {
        let (path, meta) = validated_path(&self.root, &self.relative, library)?;
        let matches = match &self.key {
            Some(expected) => identity::file_key(&path, &meta, source).as_ref() == Some(expected),
            None => {
                let time = chrono::DateTime::<chrono::Utc>::from(meta.modified()?);
                (self.folder || self.size == meta.len())
                    && self.modified == time.timestamp()
                    && self.nanos == time.timestamp_subsec_nanos()
            }
        };
        ensure!(
            matches && meta.is_dir() == self.folder,
            "The original was replaced. Refresh this catalog."
        );
        Ok(path)
    }
}

impl Library {
    pub fn checked_path(&self, id: i64) -> Result<PathBuf> {
        Ok(Original::read(&self.connect()?, id)?.check(&self.dir)?.0)
    }

    /// Verify the entire gesture before offering anything to the desktop.
    /// Reuse one connection and cache root metadata per source, without holding
    /// a SQLite read transaction across potentially slow filesystem calls.
    pub fn checked_drag_paths(
        &self,
        ids: &[i64],
        cancel: &AtomicBool,
    ) -> Result<Vec<(PathBuf, bool)>> {
        use std::collections::HashMap;
        ensure!(!ids.is_empty(), "No originals selected.");
        let db = self.connect()?;
        let mut sources = HashMap::new();
        let mut paths = Vec::new();
        for &id in ids {
            ensure!(!cancel.load(Ordering::Relaxed), "Drag cancelled.");
            let original = Original::read(&db, id)?;
            let source = match sources.get(&original.root) {
                Some((identity, meta)) => {
                    ensure!(
                        identity == &original.identity,
                        "The catalog changed during the drag."
                    );
                    meta
                }
                None => {
                    let meta = validate_root(&original.root, original.identity.as_deref())?;
                    &sources
                        .entry(original.root.clone())
                        .or_insert((original.identity.clone(), meta))
                        .1
                }
            };
            paths.push((original.check_file(&self.dir, source)?, original.folder));
        }
        // A drive may have disconnected while we were checking later items.
        if ids.len() > 1 {
            for (root, (identity, _)) in sources {
                ensure!(!cancel.load(Ordering::Relaxed), "Drag cancelled.");
                validate_root(&root, identity.as_deref())?;
            }
        }
        Ok(paths)
    }

    /// Write the actual Finder attributes only on an explicitly identified
    /// original. The bridge checks a native file-reference URL against this
    /// descriptor. Increment revision to invalidate any concurrent scan.
    pub fn set_finder_tags(
        &self,
        id: i64,
        tags: &str,
        color: u8,
        expected: &(String, u8),
    ) -> Result<()> {
        let mut db = self.connect()?;
        let original = Original::read(&db, id)?;
        ensure!(
            original.identity.as_deref().is_some_and(identity::strong) && original.key.is_some(),
            "Cannot verify this file's identity. Refresh on a supported volume first."
        );
        let (path, source) = original.check(&self.dir)?;
        let file = fs::File::open(&path)?;
        ensure!(
            identity::file_key(&path, &file.metadata()?, &source) == original.key,
            "The original changed while opening."
        );
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = Original::read(&tx, id)?;
        let unique: bool = tx.query_row(
            "SELECT count(*)=1 FROM catalogs WHERE identity=?",
            [&original.identity],
            |row| row.get(0),
        )?;
        ensure!(
            unique,
            "More than one catalog has this drive and folder identity."
        );
        ensure!(
            current.key == original.key
                && current.relative == original.relative
                && current.root == original.root
                && current.identity == original.identity,
            "The catalog changed while opening the file."
        );
        ensure!(
            &crate::platform::finder_tags(&path)? == expected,
            "Finder tags changed during editing. Reopen the editor to see the new values."
        );
        let (tags, color) = crate::platform::set_finder_tags(&file, tags, color)?;
        tx.execute(
            "UPDATE items SET finder_tags=?, finder_color=? WHERE id=?",
            params![tags, color, id],
        )?;
        tx.execute("UPDATE catalogs SET revision=revision+1 WHERE id=(SELECT catalog_id FROM items WHERE id=?)", [id])?;
        tx.commit()
            .context("Finder updated. Refresh the catalog to load those changes.")?;
        Ok(())
    }

    pub fn verify(
        &self,
        id: i64,
        cancel: &AtomicBool,
        progress: impl Fn(usize, &Path),
    ) -> Result<Verification> {
        let db = self.connect()?;
        let (root, identity, revision): (PathBuf, Option<String>, i64) = db.query_row(
            "SELECT root,identity,revision FROM catalogs WHERE id=?",
            [id],
            |row| Ok((decode(row.get(0)?), row.get(1)?, row.get(2)?)),
        )?;
        validate_root(&root, identity.as_deref())?;
        let mut report = Verification::default();
        let mut last = 0;
        let mut count = 0;
        // Release each read transaction before slow removable/network reads.
        let mut statement = db.prepare(
            "SELECT id,path,checksum FROM items WHERE catalog_id=? AND id>? AND folder=0 AND archived=0
             ORDER BY id LIMIT 512"
        )?;
        loop {
            ensure!(!cancel.load(Ordering::Relaxed), "Verification cancelled");
            let batch = statement
                .query_map(params![id, last], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        decode(row.get(1)?),
                        row.get::<_, Option<String>>(2)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            if batch.is_empty() {
                break;
            }
            for (item_id, relative, checksum) in batch {
                last = item_id;
                ensure!(!cancel.load(Ordering::Relaxed), "Verification cancelled");
                count += 1;
                progress(count, &relative);
                let Some(expected) = checksum else {
                    report.unchecked += 1;
                    continue;
                };
                let result =
                    validated_path(&root, &relative, &self.dir).and_then(|(path, meta)| {
                        ensure!(meta.is_file(), "Replaced with a folder.");
                        checksums::hash(&path, &meta, cancel)
                    });
                ensure!(!cancel.load(Ordering::Relaxed), "Verification cancelled");
                let problem = match result {
                    Ok(actual) if actual == expected => {
                        report.matched += 1;
                        continue;
                    }
                    Ok(_) => {
                        report.changed += 1;
                        "Checksum changed".into()
                    }
                    Err(e)
                        if e.downcast_ref::<std::io::Error>()
                            .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
                    {
                        report.missing += 1;
                        "Missing".into()
                    }
                    Err(e) => {
                        report.unreadable += 1;
                        e.to_string()
                    }
                };
                report.issues.push((relative, problem));
            }
            let current: i64 =
                db.query_row("SELECT revision FROM catalogs WHERE id=?", [id], |r| {
                    r.get(0)
                })?;
            ensure!(
                revision == current,
                "The catalog changed during verification."
            );
        }
        validate_root(&root, identity.as_deref())?;
        Ok(report)
    }
}

#[cfg(test)]
mod drag_tests {
    use super::*;
    use crate::engine::tests::Fixture;

    #[test]
    fn drag_preflight_preserves_order_and_requires_every_original() -> Result<()> {
        let f = Fixture::new()?;
        let folder = f.root.join("Folder");
        fs::create_dir(&folder)?;
        let file = f.root.join("file.txt");
        fs::write(&file, "original")?;
        let catalog = f.scan()?;
        let items = f.library.items()?;
        let id = |path: &str| {
            items
                .iter()
                .find(|item| item.path == Path::new(path))
                .unwrap()
                .id
        };
        let ids = [id("file.txt"), id("Folder")];
        let cancel = AtomicBool::new(false);
        assert_eq!(
            f.library.checked_drag_paths(&ids, &cancel)?,
            [
                (catalog.root.join("file.txt"), false),
                (catalog.root.join("Folder"), true)
            ]
        );
        assert!(
            f.library
                .checked_drag_paths(&ids, &AtomicBool::new(true))
                .is_err()
        );
        assert!(
            f.library
                .checked_drag_paths(&[ids[0], -1], &cancel)
                .is_err()
        );
        fs::rename(&folder, f.root.join("original folder"))?;
        fs::write(&folder, "replacement")?;
        assert!(f.library.checked_drag_paths(&ids, &cancel).is_err());
        fs::rename(&file, f.root.join("original file"))?;
        fs::write(&file, "another file")?;
        assert!(f.library.checked_drag_paths(&ids[..1], &cancel).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn drag_preflight_rejects_substituted_ancestors_and_drives() -> Result<()> {
        let f = Fixture::new()?;
        let folder = f.root.join("Folder");
        fs::create_dir(&folder)?;
        fs::write(folder.join("file.txt"), "original")?;
        f.scan()?;
        let id = f
            .library
            .items()?
            .into_iter()
            .find(|i| i.path == Path::new("Folder/file.txt"))
            .unwrap()
            .id;
        let check = || f.library.checked_drag_paths(&[id], &AtomicBool::new(false));
        let moved = f.home.join("moved");
        fs::rename(&folder, &moved)?;
        std::os::unix::fs::symlink(&moved, &folder)?;
        assert!(check().is_err());
        fs::remove_file(&folder)?;
        fs::rename(&f.root, f.home.join("unmounted"))?;
        fs::create_dir(&f.root)?;
        fs::rename(moved, folder)?;
        // Even with the exact same file and parent in place, the root differs.
        assert!(check().is_err());
        Ok(())
    }
}
