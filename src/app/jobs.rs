use super::*;
use opennf::browser::Matches;
use std::{
    cell::Cell,
    fs::File,
    io::{BufWriter, Write},
    sync::Mutex,
    time::Instant,
};

// Dropping the GPUI task suppresses publication. The flag also lets a CPU-bound
// filter or sort already running on a worker stop between batches.
pub(super) struct Query {
    cancel: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for Query {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub(super) struct Scan {
    pub root: PathBuf,
    pub existing: Option<Catalog>,
    pub options: ScanOptions,
    pub exclusions: String,
}
impl Scan {
    pub(super) fn refresh(c: &Catalog) -> Self {
        Self {
            root: c.root.clone(),
            options: c.options,
            exclusions: c.exclusions.clone(),
            existing: Some(c.clone()),
        }
    }
}

impl Workspace {
    fn show_matches(&mut self, matches: Matches, reveal_selection: bool) {
        self.query = None;
        self.results = matches.rows;
        self.bytes = matches.bytes;
        self.reset_selection();
        self.selected = matches.selected;
        if reveal_selection {
            self.ensure_visible();
        }
    }

    pub(super) fn rebuild(&mut self, keep: Option<i64>, cx: &mut Cx) {
        self.query = None;
        let keep = self.pending_child.take().or(keep);
        let offset = self.pending_offset.take();
        let index = self.index.clone();
        let loc = self.loc.clone();
        let (sort, desc) = (self.sort, self.desc);
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let expanded = self.expanded_folders();
        let search =
            move || index.query_with_folders(&loc, sort, desc, keep, &stop, expanded.as_deref());
        if self.index.items.len() <= 128 && self.loc.search.len() <= 256 {
            self.show_matches(search().unwrap(), offset.is_none());
            if let Some(offset) = offset {
                self.set_viewport(offset);
            }
            return;
        }
        // Keep the visible rows scrollable while a query over this snapshot runs.
        let job = cx.background_spawn(async move { search() });
        let task = cx.spawn(async move |this, cx| {
            if let Some(matches) = job.await {
                let _ = this.update(cx, |s, cx| {
                    s.show_matches(matches, offset.is_none());
                    if let Some(offset) = offset {
                        s.set_viewport(offset);
                    }
                    cx.notify();
                });
            }
        });
        self.query = Some(Query {
            cancel,
            _task: task,
        });
    }

    pub(super) fn reload(&mut self, target: Option<i64>, cx: &mut Cx) {
        if self.history.busy || self.selection_dialog_open() {
            self.deferred_reload = Some(target);
            return;
        }
        self.loading = true;
        let lib = self.lib.clone();
        let original = self.loc.clone();
        let revision = self.selection_revision;
        let offset = self.viewport().offset();
        let online = self.index.online.clone();
        let job = cx.background_spawn(async move {
            let mut index = Index::snapshot(&lib)?;
            index.online = Arc::new(
                index
                    .sources
                    .iter()
                    .filter(|source| online.contains(&source.id) || Some(source.id) == target)
                    .map(|source| source.id)
                    .collect(),
            );
            Ok::<_, anyhow::Error>(index)
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                let index = match result {
                    Ok(index) => index,
                    Err(e) => {
                        s.loading = false;
                        s.flash(format!("Cannot read catalogs. {e:#}"), cx);
                        return;
                    }
                };
                let navigate = target.filter(|&id| {
                    s.source().map(|c| c.id) != Some(id)
                        && s.loc == original
                        && revision == s.selection_revision
                        && offset == s.viewport().offset()
                });
                s.prepare_snapshot(Arc::new(index), navigate, cx);
            });
        })
        .detach();
    }

    /// The old index stays live until the new index, result order and selection
    /// can all be swapped together. A later interaction may supersede the initial
    /// navigation request. In that case reuse the loaded index for the new view.
    fn prepare_snapshot(&mut self, index: Arc<Index>, navigate: Option<i64>, cx: &mut Cx) {
        let original = self.loc.clone();
        let offset = self.viewport().offset();
        let revision = self.selection_revision;
        let mut location = navigate.map_or_else(
            || original.clone(),
            |id| Location {
                scope: Scope::Folder(id, PathBuf::new()),
                ..Default::default()
            },
        );
        let (sort, desc) = (self.sort, self.desc);
        let keep = self
            .current()
            .filter(|_| navigate.is_none() && self.query.is_none())
            .map(|item| item.id);
        let selection = self.selection.clone().filter(|_| keep.is_some());
        let expanded = self.expanded_folders();
        let tree = expanded.clone();
        let previous = self.index.clone();
        let rows = self.results.clone();
        let job = cx.background_spawn(async move {
            if let Scope::Folder(id, path) = &mut location.scope
                && !path.as_os_str().is_empty()
                && let Some(parent) = path.parent()
                && let Some(old) = previous
                    .children(*id, parent)
                    .iter()
                    .map(|&row| &previous.items[row])
                    .find(|item| item.path == *path)
                && let Some(moved) = index.items.iter().find(|item| {
                    item.id == old.id && item.catalog_id == *id && index.container(item)
                })
            {
                // Follow a rename by ID, even if another folder took its old name.
                // If it was removed, keep the missing scope instead of searching
                // the entire catalog and silently widening an active search.
                path.clone_from(&moved.path);
            }
            let mut order = index
                .query_with_folders(
                    &location,
                    sort,
                    desc,
                    keep,
                    &AtomicBool::new(false),
                    tree.as_deref(),
                )
                .unwrap();
            let selection = selection
                .and_then(|selection| selection.remap(&previous, &rows, &index, &mut order));
            (index, location, order, selection)
        });
        cx.spawn(async move |this, cx| {
            let (index, location, order, selection) = job.await;
            let _ = this.update(cx, |s, cx| {
                if s.loc != original
                    || s.sort != sort
                    || s.desc != desc
                    || revision != s.selection_revision
                    || expanded != s.expanded_folders()
                    || (navigate.is_some() && offset != s.viewport().offset())
                {
                    s.prepare_snapshot(index, None, cx);
                    return;
                }
                let preserve_scroll = s.loc == location && !s.results.is_empty();
                if navigate.is_some() {
                    s.past.push(s.visit());
                    s.next.clear();
                    s.search
                        .update(cx, |field, cx| field.set_text(String::new(), cx));
                }
                s.loc = location;
                s.loading = false;
                // A refresh or relink can retain the item ID but change the file.
                s.photo.clear(cx);
                s.reset_photo_failures();
                let old = std::mem::replace(&mut s.index, index);
                let old_rows = std::mem::take(&mut s.results);
                let history = std::mem::take(&mut s.history);
                // A deliberate reconnect changes the baseline for this watch.
                // Its first availability check isn't a fresh mount.
                for c in &s.index.sources {
                    if old
                        .source(c.id)
                        .is_some_and(|prev| prev.root != c.root || prev.identity != c.identity)
                    {
                        s.observed_sources.remove(&c.id);
                        s.pending_mounts.remove(&c.id);
                    }
                }
                cx.background_executor()
                    .spawn_with_priority(Priority::Low, async move {
                        drop((old, old_rows, history));
                    })
                    .detach();
                s.prefs.tree.rebuild(&s.index.sources);
                s.show_matches(order, !preserve_scroll);
                s.selection = selection;
                s.check_sources(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn watch_sources(&self, cx: &mut Cx) {
        #[cfg(all(target_os = "macos", not(test)))]
        {
            let events = opennf::platform::watch_volumes();
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(750))
                        .await;
                    if this.upgrade().is_none() {
                        break;
                    }
                    let changes = events.try_iter().collect::<Vec<_>>();
                    if !changes.is_empty()
                        && this
                            .update(cx, |s, cx| s.volume_changes(&changes, cx))
                            .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(12))
                    .await;
                if this.update(cx, |s, cx| s.check_sources(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn check_sources(&mut self, cx: &mut Cx) {
        if self.checking || self.index.sources.is_empty() {
            return;
        }
        self.checking = true;
        let index = self.index.clone();
        let snapshot = Arc::downgrade(&index);
        let job = cx
            .background_executor()
            .spawn_with_priority(Priority::Low, async move {
                // Never retain the full catalog while a network volume is slow.
                let sources = index.sources.clone();
                drop(index);
                sources
                    .into_iter()
                    .filter(|c| c.is_online())
                    .map(|c| c.id)
                    .collect::<HashSet<_>>()
            });
        cx.spawn(async move |this, cx| {
            let online = job.await;
            let _ = this.update(cx, |s, cx| {
                s.checking = false;
                if std::mem::take(&mut s.recheck_mounts)
                    || !snapshot.ptr_eq(&Arc::downgrade(&s.index))
                {
                    s.check_sources(cx);
                    return;
                }
                s.mounted(&online);
                if online != *s.index.online {
                    Arc::make_mut(&mut s.index).online = Arc::new(online);
                    s.reset_photo_failures();
                    if s.loc.uses_availability() {
                        s.rebuild(s.current().map(|i| i.id), cx);
                    }
                    cx.notify();
                }
                s.start_pending_mounts(cx);
            });
        })
        .detach();
    }

    pub(super) fn configure(&mut self, paths: Vec<PathBuf>, cx: &mut Cx) {
        if self.progress.is_some() || self.loading {
            self.flash("Wait for the current task to finish.", cx);
            return;
        }
        let Some(path) = paths.first() else { return };
        let current = self.index.sources.iter().find(|s| &s.root == path);
        let opts = current.map_or(self.defaults, |s| s.options);
        let exclusions = current.map(|s| s.exclusions.clone()).unwrap_or_default();
        self.fields[0].update(cx, |f, cx| f.set_text(exclusions, cx));
        self.dialog = Some(Dialog::Configure(paths, opts));
        cx.notify();
    }

    pub(super) fn choose(&mut self, cx: &mut Cx) {
        if self.progress.is_some() || self.loading {
            self.flash("Wait for the current task to finish.", cx);
            return;
        }
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Select folders or volumes".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |s, cx| match result {
                Ok(Ok(Some(paths))) => {
                    s.configure(paths, cx);
                }
                Ok(Err(e)) => s.flash(format!("Could not open the folder picker. {e}"), cx),
                _ => {}
            });
        })
        .detach();
    }

    pub(super) fn scan(&mut self, roots: Vec<PathBuf>, opts: ScanOptions, cx: &mut Cx) {
        let exclusions = self.fields[0].read(cx).text().trim().to_string();
        let scans = roots
            .into_iter()
            .map(|root| {
                let existing = self.index.sources.iter().find(|c| c.root == root).cloned();
                Scan {
                    root,
                    existing,
                    options: opts,
                    exclusions: exclusions.clone(),
                }
            })
            .collect();
        self.run_scans(scans, false, cx)
    }

    pub(super) fn run_scans(&mut self, scans: Vec<Scan>, online_only: bool, cx: &mut Cx) {
        if scans.is_empty() {
            self.flash("No catalogs to refresh.", cx);
            return;
        }
        if self.progress.is_some() || self.loading {
            self.flash("A task is already running.", cx);
            return;
        }
        let lib = self.lib.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(None));
        self.track_progress(
            "Scanning",
            scans[0].root.display().to_string(),
            cancel.clone(),
            status.clone(),
            cx,
        );
        let initial_location = self.loc.clone();
        let initial_offset = self.viewport().offset();
        let initial_selection = self.selection_revision;
        let requested = scans.len();
        let job = cx
            .background_executor()
            .spawn_with_priority(Priority::Low, async move {
                let mut completed = Vec::new();
                let mut errors = Vec::new();
                let mut done = 0;
                let mut offline = 0;
                for (n, scan) in scans.into_iter().enumerate() {
                    let root = &scan.root;
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    if online_only && scan.existing.as_ref().is_some_and(|c| !c.is_online()) {
                        offline += 1;
                        continue;
                    }
                    let prefix = if requested > 1 {
                        format!("{}/{}  ·  ", n + 1, requested)
                    } else {
                        String::new()
                    };
                    *status.lock().unwrap() = Some((done, format!("{prefix}{}", root.display())));
                    let last = Cell::new(None::<Instant>);
                    let progress = |count: usize, path: &Path| {
                        if last
                            .get()
                            .is_some_and(|time| time.elapsed() < Duration::from_millis(100))
                        {
                            return;
                        }
                        last.set(Some(Instant::now()));
                        *status.lock().unwrap() =
                            Some((done + count, format!("{prefix}{}", path.display())));
                    };
                    let result = if let Some(mut c) = scan.existing {
                        c.options = scan.options;
                        c.exclusions = scan.exclusions;
                        lib.refresh(&c, &cancel, progress)
                    } else {
                        lib.scan_with_exclusions(
                            root,
                            scan.options,
                            &scan.exclusions,
                            &cancel,
                            progress,
                        )
                    };
                    match result {
                        Ok(catalog) => {
                            done += catalog.count;
                            completed.push(catalog);
                        }
                        Err(_) if cancel.load(Ordering::Relaxed) => break,
                        Err(e) => errors.push(format!("{} — {e:#}", root.display())),
                    }
                }
                (completed, errors, cancel.load(Ordering::Relaxed), offline)
            });
        cx.spawn(async move |this, cx| {
            let (completed, errors, cancelled, offline) = job.await;
            let total = requested - offline;
            let _ = this.update(cx, |s, cx| {
                s.progress = None;
                if s.quit_after_save {
                    s.finish_close(cx);
                    return;
                }
                let message = if total == 0 {
                    "No matching drives are online. Reconnect a source and try again.".into()
                } else if cancelled && completed.len() < total {
                    format!(
                        "Scan canceled. {} of {total} catalogs completed.",
                        completed.len()
                    )
                } else if let Some(first) = errors.first() {
                    format!("{} of {total} catalogs completed. {first}", completed.len())
                } else {
                    let items = completed.iter().map(|c| c.count).sum::<usize>();
                    let skipped = completed.iter().map(|c| c.skipped).sum::<usize>();
                    let title = if total == 1 {
                        completed[0].name.clone()
                    } else {
                        format!("{total} catalogs")
                    };
                    if completed.iter().any(|s|s.options.auto_refresh && !s.can_auto_refresh()) {
                        format!("{title}  ·  {items} items cataloged. Drives without persistent IDs need manual refresh.")
                    } else {
                        format!("{title}  ·  {items} items cataloged  ·  {skipped} skipped")
                    }
                };
                s.flash(message, cx);
                if let Some(last) = completed.last() {
                    // Completing an import must not interrupt ongoing browsing.
                    let untouched = !online_only
                        && s.loc == initial_location
                        && s.selection_revision == initial_selection
                        && s.viewport().offset() == initial_offset;
                    s.reload(untouched.then_some(last.id), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn track_progress(
        &mut self,
        verb: &'static str,
        path: String,
        active: Arc<AtomicBool>,
        updates: Arc<Mutex<Option<(usize, String)>>>,
        cx: &mut Cx,
    ) {
        self.progress = Some(Progress {
            verb,
            cancel: Some(active.clone()),
            status: (0, path),
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                if !this
                    .update(cx, |s, cx| {
                        let Some(progress) = s
                            .progress
                            .as_mut()
                            .filter(|p| p.cancel.as_ref().is_some_and(|c| Arc::ptr_eq(c, &active)))
                        else {
                            return false;
                        };
                        if let Ok(mut pending) = updates.try_lock()
                            && let Some(status) = pending.take()
                        {
                            progress.status = status;
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }
    pub(super) fn remove(&mut self, id: i64, cx: &mut Cx) {
        if self.progress.is_some() || self.loading || self.history.busy {
            self.flash("Wait for the current task to finish.", cx);
            return;
        }
        let lib = self.lib.clone();
        self.loading = true;
        let job = cx.background_spawn(async move { lib.remove(id) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                if let Err(e) = result {
                    s.loading = false;
                    s.flash(e.to_string(), cx);
                    return;
                }
                if s.verification.as_ref().is_some_and(|r| r.catalog == id) {
                    s.verification = None;
                }
                s.pending_mounts.remove(&id);
                s.observed_sources.remove(&id);
                s.prefs.tree.cards.remove(&id);
                if let Err(e) = s
                    .prefs
                    .db
                    .execute("DELETE FROM catalog_cards WHERE catalog=?", [id])
                {
                    s.flash(format!("Could not remove catalog notes. {e}"), cx);
                }
                s.past.clear();
                s.next.clear();
                s.loc = Location::default();
                s.search
                    .update(cx, |field, cx| field.set_text(String::new(), cx));
                s.reload(None, cx);
            });
        })
        .detach();
    }
    pub(super) fn export(&self, cx: &mut Cx) {
        self.export_rows(self.results.clone(), cx);
    }

    pub(super) fn export_selection(&self, cx: &mut Cx) {
        self.export_rows(self.selected_rows(), cx);
    }

    fn export_rows(&self, rows: Arc<Vec<usize>>, cx: &mut Cx) {
        let index = self.index.clone();
        let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let request = cx.prompt_for_new_path(&home, Some("openNF.csv"));
        let job = cx.background_spawn(async move {
            match request.await {
                Ok(Ok(Some(dest))) => Some(write_csv(&dest, &index, &rows)),
                Ok(Err(e)) => Some(Err(e)),
                _ => None,
            }
        });
        cx.spawn(async move |this, cx| {
            let Some(result) = job.await else {
                return;
            };
            let _ = this.update(cx, |s, cx| match result {
                Ok(n) => s.flash(format!("Exported {n} items"), cx),
                Err(e) => s.flash(format!("Export failed. {e}"), cx),
            });
        })
        .detach();
    }
}
fn cell(value: &str) -> String {
    let guard = if value.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{guard}{}\"", value.replace('"', "\"\""))
}
pub(super) fn write_csv(path: &Path, index: &Index, rows: &[usize]) -> anyhow::Result<usize> {
    let mut out = BufWriter::new(File::create_new(path)?);
    writeln!(
        out,
        "Catalog,Relative path,Kind,Bytes,Modified,Created,Archived,Rating,Favorite,Tags,Note,Metadata,SHA-256,Finder Tags,Finder Color"
    )?;
    let n = rows.len();
    for &idx in rows {
        let i = &index.items[idx];
        let catalog = &index
            .source(i.catalog_id)
            .ok_or_else(|| anyhow::anyhow!("Catalog unavailable"))?
            .name;
        writeln!(
            out,
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
            cell(catalog),
            cell(&i.path.to_string_lossy()),
            i.kind.label(),
            i.size,
            cell(&date(i.modified, true)),
            cell(&date(i.created, true)),
            i.archived,
            i.rating,
            i.favorite,
            cell(&i.tags),
            cell(&i.note),
            cell(&i.details),
            cell(i.checksum.as_deref().unwrap_or("")),
            cell(&i.finder_tags),
            i.finder_color
        )?;
    }
    out.flush()?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::cell;
    #[test]
    fn escapes_cells_and_formula_prefixes() {
        assert_eq!(cell("a,\"b\""), "\"a,\"\"b\"\"\"");
        assert_eq!(cell("=1+1"), "\"'=1+1\"");
    }

    #[cfg(feature = "visual-test")]
    #[gpui::test]
    fn a_replaced_search_stays_scrollable_and_only_publishes_the_newest_results(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::app::{Cmd, tests::workspace};
        let (home, view, cx) = workspace(cx);
        let source = home.0.join("source");
        for n in 0..140 {
            std::fs::write(source.join(format!("page{n}.txt")), "draft").unwrap();
        }
        view.update_in(cx, |s, w, cx| s.command(Cmd::Refresh, w, cx));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.results.len(), 142);
            s.command(Cmd::Search("page".into()), w, cx);
            let previous = s.query.as_ref().unwrap().cancel.clone();
            s.command(Cmd::Search("name:first".into()), w, cx);
            assert!(previous.load(std::sync::atomic::Ordering::Relaxed));
            assert_eq!(s.results.len(), 142);
        });
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert!(s.query.is_none());
            assert_eq!(s.results.len(), 1);
            assert_eq!(s.current().unwrap().path, std::path::Path::new("first.txt"));
        });
    }
}
