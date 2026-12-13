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
        let search = move || index.query(&loc, sort, desc, keep, &stop);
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
        let previous = self.index.clone();
        let rows = self.results.clone();
        let job = cx.background_spawn(async move {
            if let Scope::Folder(id, path) = &mut location.scope
                && !path.as_os_str().is_empty()
                && !index.contains_folder(*id, path)
            {
                path.clear();
            }
            let mut order = index
                .query(&location, sort, desc, keep, &AtomicBool::new(false))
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
                let old = std::mem::replace(&mut s.index, index);
                let old_rows = std::mem::take(&mut s.results);
                let history = std::mem::take(&mut s.history);
                cx.background_executor()
                    .spawn_with_priority(Priority::Low, async move {
                        drop((old, old_rows, history));
                    })
                    .detach();
                s.show_matches(order, !preserve_scroll);
                s.selection = selection;
                s.check_sources(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn watch_sources(&self, cx: &mut Cx) {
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

    fn check_sources(&mut self, cx: &mut Cx) {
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
                let previous = index.online.clone();
                let roots = index
                    .sources
                    .iter()
                    .map(|c| (c.id, c.root.clone()))
                    .collect::<Vec<_>>();
                drop(index);
                let online = roots
                    .into_iter()
                    .filter_map(|(id, path)| path.is_dir().then_some(id))
                    .collect::<HashSet<_>>();
                (online != *previous).then_some(online)
            });
        cx.spawn(async move |this, cx| {
            let online = job.await;
            let _ = this.update(cx, |s, cx| {
                s.checking = false;
                if !snapshot.ptr_eq(&Arc::downgrade(&s.index)) {
                    s.check_sources(cx);
                    return;
                }
                if let Some(online) = online {
                    Arc::make_mut(&mut s.index).online = Arc::new(online);
                    if s.loc.uses_availability() {
                        s.rebuild(s.current().map(|i| i.id), cx);
                    }
                    cx.notify();
                }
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
        let opts = self
            .index
            .sources
            .iter()
            .find(|s| &s.root == path)
            .map(|s| s.options)
            .unwrap_or(self.defaults);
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
        if roots.is_empty() {
            return;
        }
        if self.progress.is_some() || self.loading {
            self.flash("A task is already running.", cx);
            return;
        }
        let lib = self.lib.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(None));
        let updates = status.clone();
        let active = cancel.clone();
        self.progress = Some(Progress {
            cancel: cancel.clone(),
            status: (0, roots[0].display().to_string()),
        });
        let initial_location = self.loc.clone();
        let initial_offset = self.viewport().offset();
        let initial_selection = self.selection_revision;
        let total = roots.len();
        let job = cx
            .background_executor()
            .spawn_with_priority(Priority::Low, async move {
                let mut completed = Vec::new();
                let mut errors = Vec::new();
                let mut done = 0;
                for (n, root) in roots.iter().enumerate() {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let prefix = if total > 1 {
                        format!("{}/{}  ·  ", n + 1, total)
                    } else {
                        String::new()
                    };
                    *status.lock().unwrap() = Some((done, format!("{prefix}{}", root.display())));
                    let last = Cell::new(None::<Instant>);
                    let result = lib.scan(root, opts, &cancel, |count, path| {
                        if last
                            .get()
                            .is_some_and(|time| time.elapsed() < Duration::from_millis(100))
                        {
                            return;
                        }
                        last.set(Some(Instant::now()));
                        *status.lock().unwrap() =
                            Some((done + count, format!("{prefix}{}", path.display())));
                    });
                    match result {
                        Ok(catalog) => {
                            done += catalog.count;
                            completed.push(catalog);
                        }
                        Err(_) if cancel.load(Ordering::Relaxed) => break,
                        Err(e) => errors.push(format!("{} — {e:#}", root.display())),
                    }
                }
                (completed, errors, cancel.load(Ordering::Relaxed))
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
                            .filter(|p| Arc::ptr_eq(&p.cancel, &active))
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
        cx.spawn(async move |this, cx| {
            let (completed, errors, cancelled) = job.await;
            let _ = this.update(cx, |s, cx| {
                s.progress = None;
                if s.quit_after_save {
                    s.finish_close(cx);
                    return;
                }
                let message = if cancelled && completed.len() < total {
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
                    format!("{title}  ·  {items} items cataloged  ·  {skipped} skipped")
                };
                s.flash(message, cx);
                if let Some(last) = completed.last() {
                    // Completing an import must not interrupt ongoing browsing.
                    let untouched = s.loc == initial_location
                        && s.selection_revision == initial_selection
                        && s.viewport().offset() == initial_offset;
                    s.reload(untouched.then_some(last.id), cx);
                }
                cx.notify();
            });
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
        "Catalog,Relative path,Kind,Bytes,Modified,Created,Archived,Rating,Favorite,Tags,Note,Metadata"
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
            "{},{},{},{},{},{},{},{},{},{},{},{}",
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
            cell(&i.details)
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
