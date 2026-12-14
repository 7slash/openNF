//! Rename a catalog locally or reconnect its existing snapshot to a moved folder.
//! No source files are opened or modified and no item IDs are replaced.
use super::*;
use rusqlite::OptionalExtension;
use std::path::Component;

const SAMPLE_LIMIT: usize = 32;

/// Evidence shown to the user before reconnecting. Private fields bind their
/// confirmation to this catalog revision, destination and set of matches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relink {
    pub id: i64,
    pub old_root: PathBuf,
    pub new_root: PathBuf,
    pub sampled: usize,
    pub matched: usize,
    revision: i64,
    identity: String,
    match_mask: u32,
    library: PathBuf,
}

fn folder_identity(root: &Path) -> Result<String> {
    // A trailing slash can make the OS follow a final symlink even for lstat.
    let root = root.components().as_path();
    Ok(identity::volume(root)
        .with_context(|| format!("Cannot access {}", root.display()))?
        .identity)
}

/// Old databases have no stored drive identifier. Never silently enroll a
/// source that disagrees with even one of the sampled entries.
pub(super) fn check_legacy(db: &Connection, id: i64, root: &Path, library: &Path) -> Result<()> {
    for sample in samples(db, id)? {
        ensure!(
            sample.matches(root, library, true)?,
            "This older catalog may belong to a different drive. Use Reconnect Catalog to review it first."
        );
    }
    Ok(())
}

struct Sample {
    path: PathBuf,
    folder: bool,
    size: u64,
    modified: i64,
    nanos: u32,
    created: i64,
}

// Walk the indexed paths in order and decode only the evenly spaced probes.
// Reserve some slots for directories but prefer regular files when available.
fn samples(db: &Connection, id: i64) -> Result<Vec<Sample>> {
    let (files, folders): (usize, usize) = db.query_row(
        "SELECT count(*) - count(NULLIF(folder, 0)), count(NULLIF(folder, 0))
         FROM items WHERE catalog_id=? AND archived=0",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let dirs = folders.min((SAMPLE_LIMIT / 8).max(SAMPLE_LIMIT.saturating_sub(files)));
    let mut statement = db.prepare(
        "SELECT path,size,modified,nanos,created FROM items
         WHERE catalog_id=? AND archived=0 AND folder=? ORDER BY path",
    )?;
    let mut samples = Vec::with_capacity(SAMPLE_LIMIT);
    for (folder, total, count) in [
        (false, files, files.min(SAMPLE_LIMIT - dirs)),
        (true, folders, dirs),
    ] {
        let mut rows = statement.query(params![id, folder])?;
        let mut next = 0;
        for i in 0..count {
            let target = i * (total - 1) / (count - 1).max(1);
            while next < target {
                rows.next()?;
                next += 1;
            }
            let row = rows.next()?.context("Incomplete catalog sample")?;
            samples.push(Sample {
                path: decode(row.get(0)?),
                folder,
                size: row.get(1)?,
                modified: row.get(2)?,
                nanos: row.get(3)?,
                created: row.get(4)?,
            });
            next += 1;
        }
    }
    Ok(samples)
}

impl Sample {
    fn matches(&self, root: &Path, library: &Path, legacy: bool) -> Result<bool> {
        let mut path = root.to_owned();
        let mut parts = self.path.components().peekable();
        while let Some(part) = parts.next() {
            let Component::Normal(name) = part else {
                anyhow::bail!("Invalid relative path in the catalog.");
            };
            path.push(name);
            ensure!(path != library, "A catalog entry points into the library.");
            let meta = match path.symlink_metadata() {
                Ok(meta) => meta,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(e) => {
                    return Err(e).with_context(|| format!("Cannot check {}", path.display()));
                }
            };
            ensure!(
                !scan::is_link(&meta),
                "A sampled path is a link. Choose the original folder."
            );
            if parts.peek().is_none() {
                if legacy {
                    // Size alone is particularly weak for a catalog with
                    // few files. Require all available time evidence before
                    // committing its first persistent root identity.
                    use chrono::{DateTime, Utc};
                    if self.created != 0
                        && !meta
                            .created()
                            .ok()
                            .is_some_and(|t| DateTime::<Utc>::from(t).timestamp() == self.created)
                    {
                        return Ok(false);
                    }
                    if !self.folder
                        && self.modified != 0
                        && !meta.modified().ok().is_some_and(|t| {
                            let time = DateTime::<Utc>::from(t);
                            time.timestamp() == self.modified
                                && time.timestamp_subsec_nanos() == self.nanos
                        })
                    {
                        return Ok(false);
                    }
                }
                return Ok(if self.folder {
                    meta.is_dir()
                } else {
                    meta.is_file() && meta.len() == self.size
                });
            }
            if !meta.is_dir() {
                return Ok(false);
            }
        }
        anyhow::bail!("Empty relative path in the catalog.")
    }
}

impl Library {
    /// An empty display name restores the folder name, including after a move.
    pub fn rename_catalog(&self, id: i64, name: &str) -> Result<()> {
        let name = name.trim();
        ensure!(
            name.chars().count() <= 100 && !name.chars().any(char::is_control),
            "Use a single line of up to 100 characters."
        );
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM catalogs WHERE id=?)",
            [id],
            |row| row.get(0),
        )?;
        ensure!(exists, "This catalog no longer exists.");
        if name.is_empty() {
            tx.execute("DELETE FROM catalog_names WHERE catalog_id=?", [id])?;
        } else {
            tx.execute(
                "INSERT INTO catalog_names(catalog_id, name) VALUES(?, ?)
              ON CONFLICT(catalog_id) DO UPDATE SET name=excluded.name",
                params![id, name],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn check_relink(&self, id: i64, root: &Path) -> Result<Relink> {
        let identity = folder_identity(root)?;
        let new_root = root.canonicalize()?;
        ensure!(
            !new_root.starts_with(&self.dir),
            "Choose a folder outside the catalog database."
        );
        fs::read_dir(&new_root).context("Cannot read the chosen folder.")?;

        let mut db = self.connect()?;
        let tx = db.transaction()?;
        let (old_root, revision, count, previous): (PathBuf, i64, usize, Option<String>) = tx
            .query_row(
                "SELECT root, revision, item_count, identity FROM catalogs WHERE id=?",
                [id],
                |row| Ok((decode(row.get(0)?), row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?
            .context("This catalog no longer exists.")?;
        ensure!(
            new_root != old_root || previous.as_ref() != Some(&identity),
            "This is already the catalog's folder."
        );
        let taken: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM catalogs WHERE root=? AND id!=?)",
            params![encode(&new_root), id],
            |row| row.get(0),
        )?;
        ensure!(!taken, "Another catalog already uses this folder.");
        let samples = samples(&tx, id)?;
        tx.commit()?;

        // Never keep a SQLite transaction open during removable/network I/O.
        let mut mask = 0u32;
        let mut file_match = false;
        for (i, sample) in samples.iter().enumerate() {
            if sample.matches(&new_root, &self.dir, false)? {
                mask |= 1 << i;
                file_match |= !sample.folder;
            }
        }
        ensure!(
            count == 0 || (mask != 0 && (file_match || samples.iter().all(|s| s.folder))),
            "The sampled items do not match. Choose the folder containing the original files."
        );
        ensure!(
            folder_identity(&new_root)? == identity,
            "The folder changed while being checked."
        );
        Ok(Relink {
            id,
            old_root,
            new_root,
            sampled: samples.len(),
            matched: mask.count_ones() as usize,
            identity,
            revision,
            match_mask: mask,
            library: self.dir.clone(),
        })
    }

    /// Recheck before taking the write lock, then guard against concurrent
    /// refreshes, removals and another catalog claiming this destination.
    pub fn relink(&self, plan: &Relink) -> Result<()> {
        let checked = self.check_relink(plan.id, &plan.new_root)?;
        ensure!(
            &checked == plan,
            "The catalog or folder changed. Check the new location again."
        );
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE catalogs SET root=?1, identity=?5, relinked=1, revision=revision+1
             WHERE id=?2 AND root=?3 AND revision=?4
             AND NOT EXISTS (SELECT 1 FROM catalogs WHERE root=?1 AND id!=?2)",
            params![
                encode(&plan.new_root),
                plan.id,
                encode(&plan.old_root),
                plan.revision,
                plan.identity
            ],
        )?;
        ensure!(
            changed == 1,
            "The catalog changed. Check the new location again."
        );
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::tests::Fixture;

    #[test]
    fn a_display_name_is_local_resettable_and_removed_with_the_catalog() -> Result<()> {
        let f = Fixture::new()?;
        let id = f.scan()?.id;
        let moved = f.home.join("unplugged");
        fs::rename(&f.root, &moved)?;
        f.library.rename_catalog(id, "  Cafés  ")?;
        let reopened = Library::open(&f.home.join("data"))?;
        assert_eq!(reopened.catalogs()?[0].name, "Cafés");
        assert!(reopened.rename_catalog(id, "two\nlines").is_err());
        assert!(reopened.rename_catalog(id, &"a".repeat(101)).is_err());
        fs::rename(&moved, &f.root)?;
        f.scan()?;
        assert_eq!(f.library.catalogs()?[0].name, "Cafés");
        reopened.rename_catalog(id, " ")?;
        assert_eq!(f.library.catalogs()?[0].name, "source");
        reopened.rename_catalog(id, "Alias")?;
        reopened.remove(id)?;
        assert!(reopened.rename_catalog(id, "Missing").is_err());
        assert!(reopened.rename_catalog(id, "").is_err());
        let remaining: i64 =
            reopened
                .connect()?
                .query_row("SELECT count(*) FROM catalog_names", [], |r| r.get(0))?;
        assert_eq!(remaining, 0);
        assert!(f.root.is_dir());
        Ok(())
    }

    #[test]
    fn moving_keeps_catalog_identity_previews_annotations_and_memberships() -> Result<()> {
        use std::io::Write;
        use zip::{ZipWriter, write::SimpleFileOptions};
        let f = Fixture::new()?;
        fs::create_dir(f.root.join("nested"))?;
        image::RgbImage::new(16, 9).save(f.root.join("nested/frame.png"))?;
        let mut zip = ZipWriter::new(fs::File::create(f.root.join("files.zip"))?);
        zip.start_file("virtual/entry.txt", SimpleFileOptions::default())?;
        zip.write_all(b"archived")?;
        zip.finish()?;
        let catalog = f.scan()?;
        let item = f
            .library
            .items()?
            .into_iter()
            .find(|item| item.thumbnail.is_some())
            .unwrap();
        let thumb = item.thumbnail.unwrap();
        f.library.rename_catalog(catalog.id, "Shoots")?;
        f.library
            .edit_collection(&CollectionEdit::Create("Review".into()), [item.id])?;
        let moved = f.home.join("relocated");
        fs::rename(&f.root, &moved)?;
        let plan = f.library.check_relink(catalog.id, &moved)?;
        assert_eq!((plan.sampled, plan.matched), (3, 3)); // no virtual members
        assert_eq!(plan.old_root, catalog.root);
        assert_eq!(plan.new_root, moved.canonicalize()?);
        // A local edit between check and commit must survive.
        f.library.annotate(item.id, 5, true, "portrait", "Keep")?;
        fs::write(moved.join("new.txt"), "new after scan")?;
        f.library.relink(&plan)?;
        let (catalogs, items, collections) = f.library.snapshot()?;
        assert_eq!(catalogs.len(), 1);
        let after = &catalogs[0];
        assert_eq!(after.root, plan.new_root);
        assert_eq!(after.name, "Shoots");
        assert_eq!(after.id, catalog.id);
        assert_eq!(after.scanned, catalog.scanned);
        assert_eq!(after.count, catalog.count);
        assert_eq!(after.options, catalog.options);
        assert_eq!(items.len(), catalog.count);
        let retained = items.iter().find(|entry| entry.id == item.id).unwrap();
        assert_eq!(retained.thumbnail.as_ref(), Some(&thumb));
        assert!(thumb.is_file());
        assert_eq!(
            (retained.rating, retained.favorite, retained.note.as_str()),
            (5, true, "Keep")
        );
        assert!(collections[0].members.contains(&item.id));
        f.library.rename_catalog(catalog.id, "")?;
        assert_eq!(f.library.catalogs()?[0].name, "relocated");
        let refreshed =
            f.library
                .scan(&moved, catalog.options, &AtomicBool::new(false), |_, _| {})?;
        assert_eq!(refreshed.id, catalog.id);
        assert_eq!(refreshed.count, catalog.count + 1);
        assert!(
            f.library
                .items()?
                .iter()
                .any(|i| i.id == item.id && i.favorite)
        );
        Ok(())
    }

    #[test]
    fn empty_and_folder_only_snapshots_have_distinct_evidence_rules() -> Result<()> {
        let f = Fixture::new()?;
        let empty = f.scan()?;
        let moved = f.home.join("empty");
        fs::create_dir(&moved)?;
        let plan = f.library.check_relink(empty.id, &moved)?;
        assert_eq!(plan.sampled, 0);
        f.library.relink(&plan)?;
        fs::create_dir(f.root.join("album"))?;
        let folders = f.scan()?;
        let other = f.home.join("other");
        fs::create_dir(&other)?;
        assert!(f.library.check_relink(folders.id, &other).is_err());
        fs::write(other.join("album"), "")?;
        assert!(f.library.check_relink(folders.id, &other).is_err());
        fs::remove_file(other.join("album"))?;
        fs::create_dir(other.join("album"))?;
        let candidate = f.library.check_relink(folders.id, &other)?;
        assert_eq!((candidate.sampled, candidate.matched), (1, 1));
        Ok(())
    }

    #[test]
    fn rejects_wrong_roots_conflicts_and_missing_or_wrong_size_files() -> Result<()> {
        let f = Fixture::new()?;
        fs::create_dir(f.root.join("album"))?;
        fs::write(f.root.join("album/photo"), "correct")?;
        let id = f.scan()?.id;
        let other = f.home.join("other");
        fs::create_dir_all(other.join("album"))?;
        for root in [
            &f.root,
            &other,
            &f.library.dir,
            &f.library.dir.join("thumbnails"),
            &f.root.join("album/photo"),
        ] {
            assert!(
                f.library.check_relink(id, root).is_err(),
                "{}",
                root.display()
            );
        }
        fs::write(other.join("album/photo"), "wrong size")?;
        assert!(f.library.check_relink(id, &other).is_err());
        fs::write(other.join("album/photo"), "correct")?;
        let candidate = f.library.check_relink(id, &other)?;
        f.library.scan(
            &other,
            ScanOptions::default(),
            &AtomicBool::new(false),
            |_, _| {},
        )?;
        assert!(f.library.check_relink(id, &other).is_err());
        assert!(f.library.relink(&candidate).is_err());
        assert_eq!(f.library.catalogs()?[0].root, f.root.canonicalize()?);
        Ok(())
    }

    #[test]
    fn samples_across_the_catalog_and_rechecks_which_paths_matched() -> Result<()> {
        let f = Fixture::new()?;
        for n in 0..125 {
            fs::write(f.root.join(format!("item{n:03}")), "x")?;
        }
        let id = f.scan()?.id;
        let moved = f.home.join("partial");
        fs::create_dir(&moved)?;
        // The 32 samples span 0..=124, including both endpoints.
        fs::write(moved.join("item124"), "x")?;
        let plan = f.library.check_relink(id, &moved)?;
        assert_eq!((plan.sampled, plan.matched), (32, 1));
        fs::rename(moved.join("item124"), moved.join("item000"))?;
        assert!(f.library.relink(&plan).is_err());
        assert_eq!(f.library.catalogs()?[0].root, f.root.canonicalize()?);
        Ok(())
    }

    #[test]
    fn stale_confirmation_cannot_replace_a_refreshed_or_removed_catalog() -> Result<()> {
        let f = Fixture::new()?;
        fs::write(f.root.join("item"), "x")?;
        let id = f.scan()?.id;
        let moved = f.home.join("other");
        fs::create_dir(&moved)?;
        fs::write(moved.join("item"), "x")?;
        let plan = f.library.check_relink(id, &moved)?;
        f.scan()?;
        assert!(f.library.relink(&plan).is_err());
        let current = f.library.check_relink(id, &moved)?;
        f.library.remove(id)?;
        assert!(f.library.relink(&current).is_err());
        assert!(f.library.catalogs()?.is_empty());
        Ok(())
    }

    #[test]
    fn publishing_a_relink_invalidates_an_in_flight_refresh() -> Result<()> {
        let f = Fixture::new()?;
        fs::write(f.root.join("item"), "x")?;
        let id = f.scan()?.id;
        let moved = f.home.join("other");
        fs::create_dir(&moved)?;
        fs::write(moved.join("item"), "x")?;
        let plan = f.library.check_relink(id, &moved)?;
        let stale = f.library.scan(
            &f.root,
            ScanOptions::default(),
            &AtomicBool::new(false),
            |_, _| {
                f.library.relink(&plan).unwrap();
            },
        );
        assert!(stale.is_err());
        assert_eq!(f.library.catalogs()?.len(), 1);
        assert_eq!(f.library.catalogs()?[0].root, plan.new_root);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn links_and_a_replaced_destination_are_rejected() -> Result<()> {
        use std::os::unix::fs::symlink;
        let f = Fixture::new()?;
        fs::create_dir(f.root.join("album"))?;
        fs::write(f.root.join("album/frame"), "x")?;
        let id = f.scan()?.id;
        let moved = f.home.join("new");
        symlink(&f.root, &moved)?;
        assert!(f.library.check_relink(id, &moved).is_err());
        assert!(f.library.check_relink(id, &moved.join("")).is_err());
        fs::remove_file(&moved)?;
        fs::create_dir(&moved)?;
        symlink(f.root.join("album"), moved.join("album"))?;
        assert!(f.library.check_relink(id, &moved).is_err());
        fs::remove_file(moved.join("album"))?;
        fs::create_dir(moved.join("album"))?;
        fs::write(moved.join("album/frame"), "x")?;
        let plan = f.library.check_relink(id, &moved)?;
        fs::rename(&moved, f.home.join("previous"))?;
        fs::create_dir_all(moved.join("album"))?;
        fs::write(moved.join("album/frame"), "x")?;
        assert!(f.library.relink(&plan).is_err());
        assert_eq!(f.library.catalogs()?[0].root, f.root.canonicalize()?);
        Ok(())
    }
}
