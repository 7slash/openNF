//! The backup is a standalone copy, never the live location pointer. Only
//! publish its receipt after both databases and the saved previews succeeded.
use super::validate;
use anyhow::{Context, Result, ensure};
use opennf::engine::Library;
use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
};
use std::{
    env,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const BACKUP: &str = "openNF Backup.txt";
const RESTORED: &str = ".openNF-restored";
const CATALOG: &str = "catalog.sqlite3";
const PREFERENCES: &str = "preferences.sqlite3";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub path: PathBuf,
    pub created: i64,
    pub catalogs: usize,
    pub items: usize,
    pub previews: usize,
    pub missing: usize,
}

impl Snapshot {
    pub(super) fn marker(&self) -> String {
        format!(
            "openNF backup 1 {}\n{} {} {} {} {}\n",
            env::consts::OS,
            self.created,
            self.catalogs,
            self.items,
            self.previews,
            self.missing
        )
    }

    pub fn read(dir: &Path) -> Result<Self> {
        let path = dir.canonicalize()?;
        let text =
            read_marker(&path.join(BACKUP)).context("Choose a completed openNF backup folder.")?;
        Self::parse(path, &text)
    }

    fn parse(path: PathBuf, text: &str) -> Result<Self> {
        let values: Vec<_> = text
            .lines()
            .nth(1)
            .unwrap_or_default()
            .split_ascii_whitespace()
            .collect();
        ensure!(values.len() == 5, "Invalid backup description.");
        let copy = Self {
            path,
            created: values[0].parse()?,
            catalogs: values[1].parse()?,
            items: values[2].parse()?,
            previews: values[3].parse()?,
            missing: values[4].parse()?,
        };
        ensure!(
            copy.marker() == text,
            "Choose a backup from this platform and a supported version of openNF."
        );
        Ok(copy)
    }
}

fn read_marker(path: &Path) -> Result<String> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= 256,
        "Invalid backup description."
    );
    Ok(fs::read_to_string(path)?)
}

fn database(dir: &Path, name: &str) -> Result<Connection> {
    let path = dir.join(name);
    ensure!(
        path.symlink_metadata()?.is_file(),
        "Expected a regular {name} file."
    );
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.pragma_update(None, "trusted_schema", false)?;
    Ok(db)
}

fn check(db: &Connection) -> Result<()> {
    let result: String = db.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    ensure!(result == "ok", "Database check failed. {result}");
    ensure!(
        !db.prepare("PRAGMA foreign_key_check")?.exists([])?,
        "A database reference is missing."
    );
    Ok(())
}

fn counts(db: &Connection) -> Result<(usize, usize)> {
    Ok(db.query_row(
        "SELECT (SELECT count(*) FROM catalogs), (SELECT count(*) FROM items)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

pub(super) fn check_restored(dir: &Path, marker: &str) -> Result<()> {
    ensure!(
        dir.canonicalize()? == dir && read_marker(&dir.join(RESTORED))? == marker,
        "The prepared library has moved or changed."
    );
    let expected = Snapshot::parse(dir.to_owned(), marker)?;
    let previews = dir.join("thumbnails");
    ensure!(
        previews.symlink_metadata()?.is_dir(),
        "The restored preview folder is missing."
    );
    let db = database(dir, CATALOG)?;
    check(&db)?;
    ensure!(
        counts(&db)? == (expected.catalogs, expected.items),
        "The prepared catalog has changed."
    );
    let settings = database(dir, PREFERENCES)?;
    check(&settings)?;
    settings.query_row("SELECT count(*) FROM settings", [], |_| Ok(()))?;
    // A removable destination can lose files after preparation. Check it once,
    // just before switching the pointer. Never contact an original volume.
    let mut found = 0;
    let mut missing = 0;
    for name in preview_names(&db)?.query_map([], |row| row.get::<_, String>(0))? {
        if preview_file(&previews, &name?)?.is_some() {
            found += 1;
        } else {
            missing += 1;
        }
    }
    ensure!(
        (found, missing) == (expected.previews, expected.missing),
        "The prepared preview files have changed."
    );
    Ok(())
}

fn running(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Relaxed), "Copy canceled.");
    Ok(())
}

// The SQLite online backup API includes committed WAL changes. Pin a read
// snapshot across page batches, then check the destination, never the live DB.
fn copy_database(src: &Path, dest: &Path, name: &str, stop: &AtomicBool) -> Result<()> {
    let mut source = database(src, name)?;
    let tx = source.transaction()?;
    tx.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))?;
    let target = dest.join(name);
    File::create_new(&target)?;
    let mut db = Connection::open_with_flags(target, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    db.pragma_update(None, "trusted_schema", false)?;
    {
        let backup = Backup::new(&tx, &mut db)?;
        let mut retries = 0;
        loop {
            running(stop)?;
            match backup.step(256)? {
                StepResult::Done => break,
                StepResult::More => retries = 0,
                _ => {
                    ensure!(retries < 30, "The library is busy. Try again shortly.");
                    retries += 1;
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }
    tx.commit()?;
    // Keep the completed backup portable and readable from read-only media.
    db.pragma_update(None, "journal_mode", "DELETE")?;
    check(&db)?;
    if name == PREFERENCES {
        db.query_row("SELECT count(*) FROM settings", [], |_| Ok(()))?;
    }
    Ok(())
}

fn preview_names(db: &Connection) -> Result<rusqlite::Statement<'_>> {
    Ok(db.prepare("SELECT DISTINCT thumbnail FROM items WHERE thumbnail IS NOT NULL")?)
}

fn preview_file<'a>(src: &Path, name: &'a str) -> Result<Option<&'a Path>> {
    let relative = Library::preview_name(name).context("Invalid preview path in library.")?;
    let folder = relative.parent().unwrap();
    let input = src.join(relative);
    let regular = || -> std::io::Result<bool> {
        Ok(src.join(folder).symlink_metadata()?.is_dir() && input.symlink_metadata()?.is_file())
    };
    match regular() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        other => ensure!(other?, "Unexpected link or special file in previews."),
    }
    Ok(Some(relative))
}

fn copy_preview(src: &Path, dest: &Path, name: &str) -> Result<bool> {
    let Some(relative) = preview_file(src, name)? else {
        return Ok(false);
    };
    let folder = relative.parent().unwrap();
    let out_dir = dest.join(folder);
    if let Err(e) = fs::create_dir(&out_dir) {
        ensure!(
            e.kind() == std::io::ErrorKind::AlreadyExists && out_dir.symlink_metadata()?.is_dir(),
            "Cannot create preview folder. {e}"
        );
    }
    let mut original = File::open(src.join(relative))?;
    let mut output = File::create_new(dest.join(relative))?;
    let copied = std::io::copy(&mut original, &mut output)?;
    ensure!(
        copied == original.metadata()?.len(),
        "Preview changed during copy."
    );
    output.flush()?;
    Ok(true)
}

/// Restore always prepares a new working folder. Neither copy direction writes
/// to the source, replaces files, or consults any drive holding originals.
pub(crate) fn copy(
    active: &Path,
    folder: &Path,
    restore: Option<&Snapshot>,
    stop: &AtomicBool,
    mut progress: impl FnMut(usize, &str),
) -> Result<Snapshot> {
    let active = active.canonicalize()?;
    let dest = folder.canonicalize()?;
    running(stop)?;
    validate(&active, &dest)?;
    let source = if let Some(backup) = restore {
        ensure!(
            Snapshot::read(&backup.path)? == *backup,
            "The selected backup has changed."
        );
        validate(&backup.path, &dest)?;
        &backup.path
    } else {
        &active
    };
    let previews = source.join("thumbnails");
    ensure!(
        previews.symlink_metadata()?.is_dir(),
        "Invalid preview folder."
    );
    let mut copy = Snapshot {
        path: dest.clone(),
        created: chrono::Utc::now().timestamp(),
        catalogs: 0,
        items: 0,
        previews: 0,
        missing: 0,
    };
    let output = dest.join("thumbnails");
    fs::create_dir(&output)?;
    progress(0, "Copying settings and saved searches");
    copy_database(source, &dest, PREFERENCES, stop)?;
    progress(0, "Copying and checking catalogs");
    copy_database(source, &dest, CATALOG, stop)?;
    let db = database(&dest, CATALOG)?;
    (copy.catalogs, copy.items) = counts(&db)?;
    let mut query = preview_names(&db)?;
    for name in query.query_map([], |r| r.get::<_, String>(0))? {
        running(stop)?;
        let name = name?;
        if copy_preview(&previews, &output, &name)
            .with_context(|| format!("Cannot copy preview {name}"))?
        {
            copy.previews += 1;
        } else {
            copy.missing += 1;
        }
        progress(copy.previews, "Copying saved previews");
    }
    running(stop)?;
    if let Some(backup) = restore {
        ensure!(
            (copy.catalogs, copy.items, copy.previews, copy.missing)
                == (
                    backup.catalogs,
                    backup.items,
                    backup.previews,
                    backup.missing
                ),
            "The backup is incomplete or has changed."
        );
    }
    let name = if restore.is_some() { RESTORED } else { BACKUP };
    let mut receipt = File::create_new(dest.join(name))?;
    receipt.write_all(copy.marker().as_bytes())?;
    receipt.sync_all()?;
    Ok(copy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Storage;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Result<Self> {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos();
            let dir = env::temp_dir()
                .canonicalize()?
                .join(format!("opennf-copy-{}-{stamp}", std::process::id()));
            fs::create_dir(&dir)?;
            Ok(Self(dir))
        }
        fn folder(&self, name: &str) -> Result<PathBuf> {
            let folder = self.0.join(name);
            fs::create_dir(&folder)?;
            Ok(folder)
        }
        fn active(&self) -> Result<PathBuf> {
            let source = self.folder("source")?;
            fs::write(source.join("letter.txt"), "A draft")?;
            let active = self.folder("active")?;
            let lib = Library::open(&active)?;
            lib.scan(
                &source,
                opennf::engine::ScanOptions {
                    previews: false,
                    ..Default::default()
                },
                &AtomicBool::new(false),
                |_, _| {},
            )?;
            let item = lib.items()?.remove(0);
            lib.annotate(item.id, 4, true, "review", "First version")?;
            let prefs = Connection::open(active.join(PREFERENCES))?;
            prefs.execute_batch("CREATE TABLE settings(name TEXT, value TEXT); INSERT INTO settings VALUES('mode', 'list');")?;
            let preview = "0123456789abcdef0123456789abcdef/7.jpg";
            let file = active.join("thumbnails").join(preview);
            fs::create_dir(file.parent().unwrap())?;
            fs::write(file, b"cached")?;
            Connection::open(active.join(CATALOG))?
                .execute("UPDATE items SET thumbnail=?1", [preview])?;
            Ok(active)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn verified_offline_backup_and_restore_keep_current_library_and_backup() -> Result<()> {
        let fixture = Fixture::new()?;
        let active = fixture.active()?;
        fs::rename(fixture.0.join("source"), fixture.0.join("offline"))?;
        let dest = fixture.folder("backup")?;
        let prepared = fixture.folder("working")?;
        let stop = AtomicBool::new(false);
        let live = Library::open(&active)?;
        let wal = Connection::open(active.join(CATALOG))?;
        wal.execute("UPDATE items SET note='Committed in WAL'", [])?;
        let snapshot = copy(&active, &dest, None, &stop, |_, _| {})?;
        assert_eq!(Snapshot::read(&dest)?, snapshot);
        assert_eq!(
            (
                snapshot.catalogs,
                snapshot.items,
                snapshot.previews,
                snapshot.missing
            ),
            (1, 1, 1, 0)
        );
        assert!(!dest.join("location.sqlite3").exists());
        wal.execute("UPDATE items SET note='Later edit'", [])?;
        let restored = copy(&active, &prepared, Some(&snapshot), &stop, |_, _| {})?;
        let mut storage = Storage::load(&active)?;
        storage.restore(&restored)?;
        assert_eq!(storage.active, active);
        storage.schedule(None)?;
        assert_eq!(Storage::load(&active)?.active, active);
        storage.restore(&restored)?;
        let next = Storage::load(&active)?;
        assert_eq!(next.active, prepared);
        let item = Library::open(&next.active)?.items()?.remove(0);
        assert_eq!(item.note, "Committed in WAL");
        assert_eq!(fs::read(item.thumbnail.unwrap())?, b"cached");
        assert_eq!(live.items()?[0].note, "Later edit");
        assert_eq!(Snapshot::read(&dest)?, snapshot);
        assert_eq!(
            database(&prepared, PREFERENCES)?
                .query_row("SELECT value FROM settings", [], |r| r.get::<_, String>(0))?,
            "list"
        );
        Ok(())
    }

    #[test]
    fn restart_rechecks_prepared_records_and_previews_before_switching() -> Result<()> {
        let fixture = Fixture::new()?;
        let active = fixture.active()?;
        let stop = AtomicBool::new(false);
        let backup = copy(&active, &fixture.folder("saved")?, None, &stop, |_, _| {})?;
        let mut storage = Storage::load(&active)?;
        for damage in ["records", "preview", "settings"] {
            let dir = fixture.folder(damage)?;
            let prepared = copy(&active, &dir, Some(&backup), &stop, |_, _| {})?;
            storage.restore(&prepared)?;
            match damage {
                "records" => {
                    Connection::open(dir.join(CATALOG))?.execute_batch("DELETE FROM items")?
                }
                "preview" => {
                    fs::remove_file(dir.join("thumbnails/0123456789abcdef0123456789abcdef/7.jpg"))?
                }
                _ => {
                    Connection::open(dir.join(PREFERENCES))?.execute_batch("DROP TABLE settings")?
                }
            }
            storage = Storage::load(&active)?;
            assert_eq!(storage.active, active);
            assert!(storage.error.is_some());
            assert!(storage.pending.is_none());
        }
        Ok(())
    }

    #[test]
    fn previews_already_missing_at_backup_are_reported_and_can_be_restored() -> Result<()> {
        let fixture = Fixture::new()?;
        let active = fixture.active()?;
        let stop = AtomicBool::new(false);
        fs::remove_file(active.join("thumbnails/0123456789abcdef0123456789abcdef/7.jpg"))?;
        let snapshot = copy(&active, &fixture.folder("saved")?, None, &stop, |_, _| {})?;
        assert_eq!((snapshot.previews, snapshot.missing), (0, 1));
        let dir = fixture.folder("recovered")?;
        let prepared = copy(&active, &dir, Some(&snapshot), &stop, |_, _| {})?;
        Storage::load(&active)?.restore(&prepared)?;
        assert_eq!(Storage::load(&active)?.active, dir);
        Ok(())
    }

    #[test]
    fn canceled_incomplete_or_replaced_copies_do_not_activate() -> Result<()> {
        let fixture = Fixture::new()?;
        let active = fixture.active()?;
        let dest = fixture.folder("backup")?;
        let stop = AtomicBool::new(false);
        let partial = fixture.folder("partial")?;
        assert!(
            copy(&active, &partial, None, &stop, |_, _| stop
                .store(true, Ordering::Relaxed))
            .is_err()
        );
        assert!(Snapshot::read(&partial).is_err());
        stop.store(false, Ordering::Relaxed);
        assert!(
            copy(
                &active,
                &fixture.folder("source/backup")?,
                None,
                &stop,
                |_, _| {}
            )
            .is_err()
        );
        let backup = copy(&active, &dest, None, &stop, |_, _| {})?;
        assert!(copy(&active, &dest, None, &stop, |_, _| {}).is_err());
        let intact = fixture.folder("intact")?;
        let restored = copy(&active, &intact, Some(&backup), &stop, |_, _| {})?;
        Storage::load(&active)?.restore(&restored)?;
        fs::remove_file(intact.join(CATALOG))?;
        let unchanged = Storage::load(&active)?;
        assert_eq!(unchanged.active, active);
        assert!(unchanged.error.is_some());
        fs::remove_file(dest.join("thumbnails/0123456789abcdef0123456789abcdef/7.jpg"))?;
        let recovery = fixture.folder("new")?;
        assert!(copy(&active, &recovery, Some(&backup), &stop, |_, _| {}).is_err());
        assert!(!recovery.join(RESTORED).exists());
        Ok(())
    }
}
