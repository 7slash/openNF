//! Only uncached enrichment runs in parallel. The scanner owns traversal,
//! SQLite, progress callbacks and publication for the lifetime of the scan.
use super::*;
use crate::media::{Buffered, BufferedFormat, Target, inspect_to};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock, mpsc},
    thread,
};

struct Job {
    path: PathBuf,
    entry: Entry,
    index: usize,
}

#[derive(Clone)]
struct Preview {
    thumbnail: Option<String>,
    miniature: Option<Miniature>,
    details: String,
}

type Key = (BufferedFormat, [u8; 32]);
#[derive(Default)]
struct Copies(Mutex<HashMap<Key, Arc<OnceLock<Preview>>>>);

impl Copies {
    fn render(&self, input: &Buffered<'_>, create: impl FnOnce() -> Preview) -> Preview {
        // Match the format and all bytes. Store only the digest and outcome,
        // never a decoded image or a persistent verification baseline.
        let key = (input.format, checksums::digest_bytes(input.bytes));
        let cell = {
            let mut seen = self.0.lock().unwrap();
            if seen.len() >= 4096 {
                seen.clear();
            }
            seen.entry(key).or_default().clone()
        };
        // Concurrent copies can wait on one another without holding the map lock.
        cell.get_or_init(create).clone()
    }
}

impl Job {
    fn inspect(
        mut self,
        draft: &Draft,
        copies: &Copies,
        original: &Metadata,
        mode: PreviewMode,
        buffer: &mut Vec<u8>,
    ) -> Result<Self, PathBuf> {
        // A path can be replaced while waiting in the queue. In particular,
        // don't open a FIFO or follow a link in place of the regular file.
        let Ok(meta) = self.path.symlink_metadata() else {
            return Err(self.path);
        };
        if !meta.is_file() || is_link(&meta) {
            return Err(self.path);
        }
        let now = Entry::from_metadata(&self.path, &meta, original);
        if self.entry.size != now.size
            || self.entry.modified != now.modified
            || self.entry.nanos != now.nanos
            || self.entry.created != now.created
            || self.entry.key != now.key
        {
            return Err(self.path);
        }
        let input = Buffered::load(&self.path, self.entry.size, buffer);
        // Grayscale text compresses much better as lossless PNG.
        let suffix = match &input {
            #[cfg(target_os = "macos")]
            Some(input) if input.format == BufferedFormat::Text => "png",
            _ => "jpg",
        };
        let file = format!("{}.{suffix}", self.index);
        let path = draft.dir.join(&file);
        let target = Target { path: &path, mode };
        let preview = |details| {
            let thumbnail = path.is_file().then(|| file.clone());
            Preview {
                miniature: thumbnail.as_ref().and_then(|_| Miniature::create(&path)),
                thumbnail,
                details,
            }
        };
        let result = if let Some(input) = input {
            let result = copies.render(&input, || preview(input.inspect(target)));
            // Installed providers can depend on the filename. Only share
            // the rendering that depends solely on the buffered input.
            #[cfg(target_os = "macos")]
            let result = if result.thumbnail.is_none()
                && input.can_try_provider()
                && target.quick_look(&self.path)
            {
                preview(result.details)
            } else {
                result
            };
            result
        } else {
            preview(inspect_to(&self.path, target))
        };
        self.entry.details = result.details;
        self.entry.miniature = result.miniature;
        if let Some(name) = result.thumbnail {
            // The UI caches and tracks paints by thumbnail path. Give each
            // copy its own path while sharing the same encoded data.
            if name != file {
                let source = draft.dir.join(&name);
                if fs::hard_link(&source, &path).is_err()
                    && !fs::read(&source)
                        .is_ok_and(|bytes| crate::media::save_preview(&path, &bytes).is_ok())
                {
                    // Even a full disk must not discard a usable preview.
                    self.entry.thumbnail = Some(format!("{}/{name}", draft.token));
                    return Ok(self);
                }
            }
            self.entry.thumbnail = Some(format!("{}/{file}", draft.token));
        }
        Ok(self)
    }
}

type Completed = Result<Job, PathBuf>;

struct Workers<'a> {
    incoming: Mutex<mpsc::Receiver<Job>>,
    copies: Copies,
    draft: &'a Draft,
    original: &'a Metadata,
    mode: PreviewMode,
    cancel: &'a AtomicBool,
}

impl Workers<'_> {
    fn run(&self, completed: mpsc::Sender<Completed>) {
        let mut buffer = Vec::new();
        loop {
            // Drop the receiver lock before reading a file.
            let next = self.incoming.lock().unwrap().recv();
            let Ok(job) = next else { break };
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            let result = job.inspect(
                self.draft,
                &self.copies,
                self.original,
                self.mode,
                &mut buffer,
            );
            if completed.send(result).is_err() {
                break;
            }
        }
    }
}

impl Scanner<'_> {
    pub(super) fn walk(&mut self) -> Result<()> {
        let (jobs, incoming) = mpsc::channel();
        let workers = Workers {
            incoming: Mutex::new(incoming),
            copies: Copies::default(),
            draft: self.draft,
            original: self.original,
            mode: self.catalog.options.preview_mode,
            cancel: self.cancel,
        };
        // Join before checking the source, publishing, or removing the draft.
        thread::scope(|scope| {
            let (completed, results) = mpsc::channel();
            let mut start = Some(completed);
            let mut limit = 0;
            let mut pending = 0;
            let mut index = 0;
            self.enumerate(|scanner, path, entry| {
                // Don't start a pool for a warm refresh or metadata-free inventory.
                if let Some(sender) = start.take() {
                    let count = thread::available_parallelism()
                        .map_or(2, usize::from)
                        .min(10);
                    for _ in 0..count {
                        let sender = sender.clone();
                        let workers = &workers;
                        thread::Builder::new().spawn_scoped(scope, move || workers.run(sender))?;
                    }
                    limit = count * 3;
                }
                // Bound queued and completed work together, even on slow storage.
                if pending == limit {
                    scanner.stage_preview(&results)?;
                    pending -= 1;
                }
                check_cancel(scanner.cancel)?;
                jobs.send(Job { path, entry, index })
                    .map_err(|_| anyhow::anyhow!("Preview workers stopped"))?;
                pending += 1;
                index += 1;
                Ok(())
            })?;
            drop(jobs);
            for _ in 0..pending {
                self.stage_preview(&results)?;
            }
            Ok(())
        })
    }

    fn stage_preview(&mut self, results: &mpsc::Receiver<Completed>) -> Result<()> {
        check_cancel(self.cancel)?;
        let job = results.recv();
        check_cancel(self.cancel)?;
        match job? {
            Ok(job) => self.add(job.path.strip_prefix(&self.catalog.root)?, &job.entry),
            Err(path) => self.inaccessible(&path),
        }
    }
}

#[cfg(test)]
#[test]
fn queued_file_is_rechecked_before_opening() -> Result<()> {
    let f = crate::engine::tests::Fixture::new()?;
    let original = f.root.metadata()?;
    let path = f.root.join("note.txt");
    fs::write(&path, "first")?;
    let meta = path.metadata()?;
    let draft = Draft {
        dir: f.home.join("draft"),
        token: "draft".into(),
        committed: false,
    };
    fs::create_dir(&draft.dir)?;
    let inspect_queued = || {
        Job {
            path: path.clone(),
            entry: Entry::from_metadata(&path, &meta, &original),
            index: 0,
        }
        .inspect(
            &draft,
            &Copies::default(),
            &original,
            PreviewMode::default(),
            &mut Vec::new(),
        )
        .err()
    };
    fs::write(&path, "other contents")?;
    assert_eq!(inspect_queued().as_ref(), Some(&path));
    fs::remove_file(&path)?;
    assert_eq!(inspect_queued().as_ref(), Some(&path));
    #[cfg(unix)]
    {
        let other = f.home.join("other.txt");
        fs::write(&other, "other")?;
        std::os::unix::fs::symlink(&other, &path)?;
        assert_eq!(inspect_queued().as_ref(), Some(&path));
    }
    Ok(())
}
