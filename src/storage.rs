//! Keep the location pointer outside the data being transferred.
pub(crate) mod backup;
use anyhow::{Context, Result, ensure};
use opennf::engine::{decode, encode};
use rusqlite::{Connection, MAIN_DB, OpenFlags, backup::NO_PROGRESS};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub struct Storage {
    pub active: PathBuf,
    pub pending: Option<PathBuf>,
    pub restoring: bool,
    pub error: Option<String>,
    location: Option<Connection>,
}

impl Storage {
    pub fn open() -> Result<Self> {
        if let Some(dir) = env::var_os("OPENNF_DATA_DIR").filter(|p| !p.is_empty()) {
            return Ok(Self {
                active: dir.into(),
                location: None,
                pending: None,
                restoring: false,
                error: None,
            });
        }
        Self::load(&crate::default_path()?)
    }

    pub(crate) fn load(base: &Path) -> Result<Self> {
        fs::create_dir_all(base)?;
        let mut db = Connection::open(base.join("location.sqlite3"))?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS location(id INTEGER PRIMARY KEY, active BLOB, pending BLOB);
            INSERT OR IGNORE INTO location(id) VALUES(1);
            CREATE TABLE IF NOT EXISTS prepared_restore(id INTEGER PRIMARY KEY, marker TEXT NOT NULL);")?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (active, pending): (Option<Vec<u8>>, Option<Vec<u8>>) =
            tx.query_row("SELECT active,pending FROM location WHERE id=1", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        let mut active = match active {
            Some(bytes) => {
                let path = decode(bytes);
                ensure!(
                    path.join("catalog.sqlite3").is_file()
                        && path.join("preferences.sqlite3").is_file(),
                    "Library unavailable at {}. Reconnect the storage and reopen openNF.",
                    path.display()
                );
                path
            }
            None => base.canonicalize()?,
        };
        let mut error = None;
        if let Some(bytes) = pending {
            let dest = decode(bytes);
            let marker: Option<String> = tx.query_row(
                "SELECT (SELECT marker FROM prepared_restore WHERE id=1)",
                [],
                |r| r.get(0),
            )?;
            let result = if let Some(marker) = marker {
                backup::check_restored(&dest, &marker)
            } else {
                copy_library(&active, &dest)
            };
            match result {
                Ok(()) => {
                    tx.execute("UPDATE location SET active=? WHERE id=1", [encode(&dest)])?;
                    active = dest;
                }
                Err(e) => {
                    error = Some(format!(
                        "Could not switch folders. Your original library is still active. {e:#}"
                    ))
                }
            }
            tx.execute("UPDATE location SET pending=NULL WHERE id=1", [])?;
            tx.execute("DELETE FROM prepared_restore", [])?;
        }
        tx.commit()?;
        Ok(Self {
            active,
            location: Some(db),
            pending: None,
            restoring: false,
            error,
        })
    }

    pub fn overridden(&self) -> bool {
        self.location.is_none()
    }

    pub fn schedule(&mut self, path: Option<&Path>) -> Result<()> {
        let dest = path.map(Path::canonicalize).transpose()?;
        if let Some(dir) = &dest {
            validate(&self.active, dir)?;
        }
        self.queue(dest, None)
    }

    pub(crate) fn restore(&mut self, prepared: &backup::Snapshot) -> Result<()> {
        self.queue(Some(prepared.path.clone()), Some(prepared.marker()))
    }

    fn queue(&mut self, dest: Option<PathBuf>, marker: Option<String>) -> Result<()> {
        let tx = self
            .location
            .as_mut()
            .context("OPENNF_DATA_DIR controls storage.")?
            .transaction()?;
        tx.execute("DELETE FROM prepared_restore", [])?;
        if let Some(stamp) = &marker {
            tx.execute("INSERT INTO prepared_restore VALUES(1, ?)", [stamp])?;
        }
        tx.execute(
            "UPDATE location SET pending=? WHERE id=1",
            [dest.as_deref().map(encode)],
        )?;
        tx.commit()?;
        self.restoring = marker.is_some();
        self.pending = dest;
        Ok(())
    }
}

fn validate(source: &Path, dest: &Path) -> Result<()> {
    ensure!(
        dest.canonicalize()? == dest && !dest.starts_with(source),
        "Select a folder outside the current library."
    );
    ensure!(
        fs::read_dir(dest)?.next().is_none(),
        "Choose an empty folder."
    );
    let db = Connection::open_with_flags(
        source.join("catalog.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    let mut query = db.prepare("SELECT root FROM catalogs")?;
    for root in query.query_map([], |row| row.get::<_, Vec<u8>>(0))? {
        let root = decode(root?);
        ensure!(
            !dest.starts_with(&root),
            "Choose a folder outside your catalog sources."
        );
    }
    Ok(())
}

fn copy_library(source: &Path, dest: &Path) -> Result<()> {
    validate(source, dest)?;
    for name in ["catalog.sqlite3", "preferences.sqlite3"] {
        let db = Connection::open_with_flags(source.join(name), OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let target = dest.join(name);
        fs::File::create_new(&target)?;
        db.backup(MAIN_DB, target, NO_PROGRESS)?;
    }
    copy_previews(&source.join("thumbnails"), &dest.join("thumbnails"))
}

fn copy_previews(source: &Path, dest: &Path) -> Result<()> {
    ensure!(
        source.symlink_metadata()?.is_dir(),
        "Invalid preview directory."
    );
    fs::create_dir(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let target = dest.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_previews(&entry.path(), &target)?;
        } else {
            ensure!(
                kind.is_file(),
                "Unexpected link or special file in previews."
            );
            let mut output = fs::File::create_new(target)?;
            std::io::copy(&mut fs::File::open(entry.path())?, &mut output)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use opennf::engine::Library;

    #[test]
    fn switch_only_after_successful_restart() -> Result<()> {
        let root = env::temp_dir()
            .canonicalize()?
            .join(format!("opennf-switch-{}", std::process::id()));
        fs::create_dir(&root)?;
        let base = root.join("base");
        let dest = root.join("new");
        fs::create_dir(&dest)?;
        let mut storage = Storage::load(&base)?;
        Library::open(&base)?;
        let prefs = Connection::open(base.join("preferences.sqlite3"))?;
        prefs.execute_batch("CREATE TABLE test(value TEXT)")?;
        fs::create_dir(base.join("thumbnails/scan"))?;
        fs::write(base.join("thumbnails/scan/a"), b"preview")?;
        assert!(
            storage
                .schedule(Some(&base.join("thumbnails/scan")))
                .is_err()
        );
        storage.schedule(Some(&dest))?;
        storage.schedule(None)?;
        drop(storage);
        let mut storage = Storage::load(&base)?;
        assert_eq!(storage.active, base);
        storage.schedule(Some(&dest))?;
        fs::write(dest.join("keep"), b"important")?;
        drop(storage);
        let mut storage = Storage::load(&base)?;
        assert!(storage.error.is_some());
        assert_eq!(storage.active, base);
        assert_eq!(fs::read(dest.join("keep"))?, b"important");
        fs::remove_file(dest.join("keep"))?;
        storage.schedule(Some(&dest))?;
        prefs.execute_batch("INSERT INTO test VALUES('latest')")?;
        drop(prefs);
        drop(storage);
        assert_eq!(Storage::load(&base)?.active, dest);
        assert_eq!(Storage::load(&base)?.active, dest);
        assert_eq!(fs::read(dest.join("thumbnails/scan/a"))?, b"preview");
        assert!(base.join("catalog.sqlite3").exists());
        let copied = Connection::open(dest.join("preferences.sqlite3"))?;
        assert_eq!(
            copied.query_row("SELECT value FROM test", [], |r| r.get::<_, String>(0))?,
            "latest"
        );
        drop(copied);
        fs::rename(&dest, root.join("offline"))?;
        assert!(Storage::load(&base).is_err());
        assert!(!dest.exists());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
