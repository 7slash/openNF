//! Compute selection information once per selection and snapshot. Select All
//! and large Shift ranges must stay cheap while the browser is scrolling.
use super::*;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Summary {
    pub folders: usize,
    pub archived: usize,
    pub online: usize,
    pub catalogs: usize,
    pub bytes: u64,
    pub seconds: u64,
    pub favorites: usize,
    pub rating: Option<u8>,
    pub tags: Vec<(String, usize)>,
    pub notes: usize,
    pub memberships: HashMap<i64, usize>,
}

pub(super) struct Cached {
    revision: u64,
    index: std::sync::Weak<Index>,
    value: Option<Summary>,
    stop: Arc<AtomicBool>,
    _task: Option<Task<()>>,
}

impl Drop for Cached {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Summary {
    fn collect(
        index: &Index,
        rows: &[usize],
        selection: &selection::Selection,
        stop: &AtomicBool,
    ) -> Option<Self> {
        let mut result = Summary::default();
        let mut catalogs = HashSet::new();
        let mut counts = HashMap::new();
        let mut ids = HashSet::new();
        let mut may_overlap = false;
        for (n, p) in selection.positions().enumerate() {
            if n.is_multiple_of(256) && stop.load(Ordering::Relaxed) {
                return None;
            }
            let i = &index.items[rows[p]];
            result.bytes = result.bytes.saturating_add(i.size);
            may_overlap |= matches!(i.kind, Kind::Folder | Kind::Archive);
            if !index.collections.is_empty() {
                ids.insert(i.id);
            }
            catalogs.insert(i.catalog_id);
            result.folders += usize::from(i.kind == Kind::Folder);
            result.archived += usize::from(i.archived);
            result.online += usize::from(index.online.contains(&i.catalog_id));
            result.favorites += usize::from(i.favorite);
            result.notes += usize::from(!i.note.is_empty());
            result.rating = if n == 0 || result.rating == Some(i.rating) {
                Some(i.rating)
            } else {
                None
            };
            if let Some(duration) = i.details.lines().find_map(|line| {
                line.strip_prefix("Duration: ")
                    .and_then(opennf::browser::parse_duration)
            }) {
                result.seconds = result.seconds.saturating_add(duration);
            }
            for tag in opennf::browser::distinct_tags(&i.tags) {
                counts
                    .entry(tag.to_lowercase())
                    .or_insert((tag.to_owned(), 0))
                    .1 += 1;
            }
        }
        if may_overlap {
            result.bytes = index.total_bytes(selection.positions().map(|p| rows[p]), stop)?;
        }
        result.catalogs = catalogs.len();
        result.tags = counts.into_values().collect();
        result
            .tags
            .sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        for collection in index.collections.iter() {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let count = ids.intersection(&collection.members).count();
            result.memberships.insert(collection.id, count);
        }
        Some(result)
    }
}

impl Workspace {
    pub(super) fn summary(&self) -> Option<&Summary> {
        self.summary
            .as_ref()
            .filter(|state| {
                state.revision == self.selection_revision
                    && state.index.ptr_eq(&Arc::downgrade(&self.index))
            })?
            .value
            .as_ref()
    }

    pub(super) fn prepare_summary(&mut self, cx: &mut Cx) {
        if self.selection_count() < 2 {
            self.summary = None;
            return;
        }
        let revision = self.selection_revision;
        let key = Arc::downgrade(&self.index);
        if self
            .summary
            .as_ref()
            .is_some_and(|state| state.revision == revision && state.index.ptr_eq(&key))
        {
            return;
        }
        let index = self.index.clone();
        let rows = self.results.clone();
        let selection = self.selection.clone().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let mut cached = Cached {
            revision,
            index: key,
            value: None,
            stop: stop.clone(),
            _task: None,
        };
        if self.selection_count() <= 128 && index.collections.len() <= 32 {
            cached.value = Summary::collect(&index, &rows, &selection, &stop);
        } else {
            let job =
                cx.background_spawn(
                    async move { Summary::collect(&index, &rows, &selection, &stop) },
                );
            cached._task = Some(cx.spawn(async move |this, cx| {
                let Some(value) = job.await else { return };
                let _ = this.update(cx, |s, cx| {
                    if let Some(state) = &mut s.summary
                        && state.revision == revision
                        && s.selection_revision == revision
                        && state.index.ptr_eq(&Arc::downgrade(&s.index))
                    {
                        state.value = Some(value);
                        cx.notify();
                    }
                });
            }));
        }
        self.summary = Some(cached);
    }

    pub(super) fn favorite_title(&self) -> &'static str {
        if self.selection_count() > 1 {
            match self.summary() {
                Some(summary) if summary.favorites == self.selection_count() => {
                    "Remove from Favorites"
                }
                Some(_) => "Add to Favorites",
                None => "Toggle Favorites",
            }
        } else if self.current().is_some_and(|item| item.favorite) {
            "Remove from Favorites"
        } else {
            "Add to Favorites"
        }
    }
}

#[cfg(all(test, feature = "visual-test"))]
mod tests {
    use super::{Cmd, Scope, name};
    use gpui::TestAppContext;
    use std::{fs, io::Write};

    #[gpui::test]
    fn sizes_agree_for_folders_archives_and_large_selections(cx: &mut TestAppContext) {
        let (home, view, cx) = super::super::tests::workspace(cx);
        let folder = home.0.join("source/Folder/Nested");
        fs::create_dir_all(&folder).unwrap();
        for i in 0..130 {
            fs::write(folder.join(format!("copy {i}")), b"one").unwrap();
        }
        let path = folder.join("exports.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        zip.start_file("Drafts/test.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"abcdef").unwrap();
        zip.finish().unwrap();
        let stored = fs::metadata(path).unwrap().len();
        view.update_in(cx, |s, w, cx| s.command(Cmd::Refresh, w, cx));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.bytes, 396 + stored);
            s.command(Cmd::Scope(Scope::All), w, cx)
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| s.command(Cmd::SelectAll, w, cx));
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            let summary = s.summary().unwrap();
            assert_eq!(summary.archived, 2);
            assert_eq!(summary.catalogs, 1);
            assert_eq!(summary.folders, 3);
            assert_eq!(summary.bytes, 396 + stored);
            assert_eq!(s.bytes, summary.bytes);
            assert_eq!(s.index.sources[0].bytes, s.bytes);
        });
        view.update_in(cx, |s, w, cx| {
            s.command(Cmd::Search("is:archived".into()), w, cx)
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| s.command(Cmd::SelectAll, w, cx));
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.bytes, 6);
            assert_eq!(s.summary().unwrap().bytes, 6);
            s.command(Cmd::ClearSelection, w, cx);
            s.command(Cmd::LocateArchive, w, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert_eq!(name(s.current().unwrap()), "exports.zip");
            assert!(s.summary().is_none());
        });
    }
}
