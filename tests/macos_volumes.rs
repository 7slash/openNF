//! Opt in with cargo test --test macos_volumes -- --ignored.
//! Exercises real volume UUIDs using private, invisible disk images only.
#![cfg(target_os = "macos")]

use anyhow::{Context, Result, ensure};
use opennf::engine::{CollectionEdit, Library, ScanOptions};
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::SystemTime,
};

struct Images {
    home: PathBuf,
    mount: PathBuf,
    attached: Option<u64>,
}

fn hdiutil(cmd: &mut Command) -> Result<()> {
    let result = cmd.stdin(Stdio::null()).output()?;
    ensure!(
        result.status.success(),
        "{cmd:?} failed: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

impl Images {
    fn create() -> Result<Self> {
        let home = std::env::temp_dir().canonicalize()?.join(format!(
            "opennf-volumes-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::DirBuilder::new().mode(0o700).create(&home)?;
        let images = Self {
            mount: home.join("mount"),
            home,
            attached: None,
        };
        for name in ["original.dmg", "other.dmg"] {
            // hdiutil(1) create, -layout NONE gives a single filesystem.
            hdiutil(
                Command::new("/usr/bin/hdiutil")
                    .args([
                        "create",
                        "-size",
                        "16m",
                        "-layout",
                        "NONE",
                        "-fs",
                        "HFS+",
                        "-volname",
                        "openNF test",
                    ])
                    .arg(images.home.join(name)),
            )?;
        }
        Ok(images)
    }

    fn attach(&mut self, name: &str) -> Result<()> {
        ensure!(self.attached.is_none() && matches!(name, "original.dmg" | "other.dmg"));
        if !self.mount.try_exists()? {
            fs::create_dir(&self.mount)?;
        }
        let parent = self.home.metadata()?.dev();
        let before = self.mount.symlink_metadata()?;
        ensure!(
            before.is_dir() && before.dev() == parent && self.mount.read_dir()?.next().is_none()
        );
        // hdiutil(1) attach with a dedicated mountpoint. Never open Finder.
        hdiutil(
            Command::new("/usr/bin/hdiutil")
                .arg("attach")
                .arg(self.home.join(name))
                .args(["-nobrowse", "-noautoopen", "-mountpoint"])
                .arg(&self.mount),
        )?;
        let after = self.mount.symlink_metadata()?;
        ensure!(
            after.is_dir() && after.dev() != parent,
            "The image did not mount at the test path."
        );
        self.attached = Some(after.dev());
        Ok(())
    }

    fn detach(&mut self) -> Result<()> {
        let Some(dev) = self.attached else {
            return Ok(());
        };
        let meta = self.mount.symlink_metadata()?;
        ensure!(
            meta.is_dir() && meta.dev() == dev && dev != self.home.metadata()?.dev(),
            "Unexpected mount. Leaving it untouched."
        );
        // hdiutil(1) detach accepts a mountpoint. Never detach by a guessed
        // device number or force a busy disk to eject.
        hdiutil(
            Command::new("/usr/bin/hdiutil")
                .arg("detach")
                .arg(&self.mount),
        )?;
        self.attached = None;
        Ok(())
    }
}

impl Drop for Images {
    fn drop(&mut self) {
        if let Err(e) = self.detach() {
            eprintln!("Test cleanup stopped at {}: {e:#}", self.home.display());
            return;
        }
        // No recursive removal, even on a panic or a partial attach.
        if let Err(e) = fs::remove_dir(&self.mount)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("Leaving the image files at {}: {e}", self.home.display());
            return;
        }
        for file in [
            "original.dmg",
            "other.dmg",
            "library/catalog.sqlite3",
            "library/catalog.sqlite3-wal",
            "library/catalog.sqlite3-shm",
        ] {
            let _ = fs::remove_file(self.home.join(file));
        }
        let _ = fs::remove_dir(self.home.join("library/thumbnails"));
        let _ = fs::remove_dir(self.home.join("library"));
        let _ = fs::remove_dir(&self.home);
    }
}

#[test]
#[ignore = "attaches two private disk images with hdiutil"]
fn recognize_remount_and_reject_impostor_at_same_mountpoint() -> Result<()> {
    let mut images = Images::create()?;
    let library = Library::open(&images.home.join("library"))?;
    let cancel = AtomicBool::new(false);
    let options = ScanOptions {
        previews: false,
        auto_refresh: true,
        ..Default::default()
    };
    images.attach("original.dmg")?;
    let path = images.mount.join("sample.txt");
    fs::write(&path, b"original")?;
    let first = library.scan(&images.mount, options, &cancel, |_, _| {})?;
    ensure!(
        first.is_online() && first.can_auto_refresh(),
        "Missing persistent volume identity."
    );
    assert!(first.capacity.is_some_and(|n| n > 0) && first.available.is_some());
    let id = library
        .items()?
        .iter()
        .find(|item| item.path == std::path::Path::new("sample.txt"))
        .context("Missing image file")?
        .id;
    library.annotate(id, 5, true, "retain", "First drive")?;
    library.edit_collection(&CollectionEdit::Create("Keep".into()), [id])?;
    images.detach()?;
    assert!(!first.is_online());

    images.attach("other.dmg")?;
    fs::write(&path, b"impostor")?; // Same path, size, volume name and filesystem.
    assert!(!first.is_online());
    assert!(library.checked_path(id).is_err());
    assert!(library.refresh(&first, &cancel, |_, _| {}).is_err());
    assert_eq!(library.catalogs()?[0].identity, first.identity);
    images.detach()?;

    images.attach("original.dmg")?;
    assert!(first.is_online());
    assert_eq!(fs::read(library.checked_path(id)?)?, b"original");
    fs::rename(&path, images.mount.join("renamed.txt"))?;
    let refreshed = library.refresh(&first, &cancel, |_, _| {})?;
    assert_eq!(refreshed.identity, first.identity);
    let item = library
        .items()?
        .into_iter()
        .find(|i| i.id == id)
        .context("Lost entry across remount")?;
    assert_eq!(item.path, std::path::Path::new("renamed.txt"));
    assert_eq!(item.note, "First drive");
    assert_eq!(item.rating, 5);
    assert!(item.favorite);
    assert_eq!(item.tags, "retain");
    assert!(
        opennf::browser::Index::load(&library)?.collections[0]
            .members
            .contains(&id)
    );
    images.detach()?;
    Ok(())
}
