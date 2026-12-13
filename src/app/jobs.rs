use super::*;
use std::{
    fs::File,
    io::{BufWriter, Write},
};

impl Workspace {
    pub(super) fn reload(&mut self, target: Option<i64>, cx: &mut Cx) {
        self.loading = true;
        let lib = self.lib.clone();
        let job = cx.background_spawn(async move { Index::snapshot(&lib) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                s.loading = false;
                match result {
                    Ok(index) => {
                        let mut index = index;
                        index.online = index
                            .sources
                            .iter()
                            .filter(|c| s.index.online.contains(&c.id) || Some(c.id) == target)
                            .map(|c| c.id)
                            .collect();
                        s.index = Arc::new(index);
                        s.check_sources(cx);
                        if let Some(id) = target {
                            if s.source().map(|c| c.id) != Some(id) {
                                s.go(
                                    Location {
                                        scope: Scope::Folder(id, PathBuf::new()),
                                        ..Default::default()
                                    },
                                    cx,
                                );
                            } else {
                                if let Scope::Folder(_, path) = &mut s.loc.scope
                                    && !path.as_os_str().is_empty()
                                    && !s
                                        .index
                                        .items
                                        .iter()
                                        .any(|i| i.catalog_id == id && i.path == *path)
                                {
                                    path.clear();
                                }
                                s.rebuild(None, cx);
                            }
                        } else {
                            s.rebuild(None, cx);
                        }
                    }
                    Err(e) => s.flash(format!("Cannot read catalogs. {e:#}"), cx),
                }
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
        let roots = self
            .index
            .sources
            .iter()
            .map(|c| (c.id, c.root.clone()))
            .collect::<Vec<_>>();
        let job = cx.background_spawn(async move {
            roots
                .into_iter()
                .map(|(id, path)| (id, path.is_dir()))
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let probes = job.await;
            let _ = this.update(cx, |s, cx| {
                s.checking = false;
                let mut online = s.index.online.clone();
                for (id, found) in probes {
                    if found && s.index.source(id).is_some() {
                        online.insert(id);
                    } else {
                        online.remove(&id);
                    }
                }
                if online != s.index.online {
                    Arc::make_mut(&mut s.index).online = online;
                    if !s.loc.search.is_empty() {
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
            .unwrap_or_default();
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
        if self.progress.is_some() || self.loading {
            self.flash("A task is already running.", cx);
            return;
        }
        let lib = self.lib.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new((0, String::new())));
        self.progress = Some(Progress {
            cancel: cancel.clone(),
            status: status.clone(),
        });
        let total = roots.len();
        let job = cx.background_spawn(async move {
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
                *status.lock().unwrap() = (done, format!("{prefix}{}", root.display()));
                let result = lib.scan(root, opts, &cancel, |count, path| {
                    if let Ok(mut v) = status.try_lock() {
                        v.0 = done + count;
                        if count < 50 || count.is_multiple_of(20) {
                            v.1 = format!("{prefix}{}", path.display());
                        }
                    }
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
                        cx.notify();
                        s.progress.is_some()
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
                    s.reload(Some(last.id), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn remove(&mut self, id: i64, cx: &mut Cx) {
        if self.progress.is_some() || self.loading {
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
                s.apply(Location::default(), cx);
                s.reload(None, cx);
            });
        })
        .detach();
    }
    pub(super) fn export(&self, cx: &mut Cx) {
        let home = std::env::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let request = cx.prompt_for_new_path(&home, Some("openNF.csv"));
        cx.spawn(async move |this, cx| {
            let dest = match request.await {
                Ok(Ok(Some(path))) => path,
                Ok(Err(e)) => {
                    let _ = this.update(cx, |s, cx| s.flash(e.to_string(), cx));
                    return;
                }
                _ => return,
            };
            let Ok((index, rows)) = this.update(cx, |s, _| (s.index.clone(), s.results.clone()))
            else {
                return;
            };
            let result = cx
                .background_spawn(async move { write_csv(&dest, &index, &rows) })
                .await;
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
}
