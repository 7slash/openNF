//! Manual and automatic maintenance share the scan queue and cancel button.
//! Only a transition after the first observation counts as a remount.
use super::*;
use std::{cell::Cell, sync::Mutex, time::Instant};

pub(super) struct Report {
    pub catalog: i64,
    title: String,
    baseline: i64,
    finished: i64,
    pub result: opennf::engine::Verification,
}

impl Report {
    fn dates(&self) -> String {
        format!(
            "Scanned {}   ·   Verified {}",
            date(self.baseline, true),
            date(self.finished, true)
        )
    }

    fn text(&self) -> String {
        use std::fmt::Write;
        let r = &self.result;
        let mut text = format!(
            "{}\n{}\n{} matched, {} changed, {} missing, {} unreadable, {} unchecked\n",
            self.title,
            self.dates(),
            r.matched,
            r.changed,
            r.missing,
            r.unreadable,
            r.unchecked
        );
        for (path, reason) in &r.issues {
            let _ = writeln!(text, "{reason}\t{}", path.display());
        }
        text
    }
}

impl Workspace {
    #[cfg(all(target_os = "macos", any(not(test), feature = "visual-test")))]
    pub(super) fn volume_changes(&mut self, changes: &[(PathBuf, bool)], cx: &mut Cx) {
        for (volume, mounted) in changes {
            for c in self
                .index
                .sources
                .iter()
                .filter(|c| c.root.starts_with(volume))
            {
                if *mounted && c.options.auto_refresh && c.can_auto_refresh() {
                    self.pending_mounts.insert(c.id);
                } else if !mounted {
                    self.pending_mounts.remove(&c.id);
                }
            }
        }
        // A poll started before these events can still see the previous disk.
        // Don't let that stale result discard the queued mount.
        if self.checking {
            self.recheck_mounts = true;
        } else {
            self.check_sources(cx);
        }
    }
    pub(super) fn mounted(&mut self, online: &HashSet<i64>) {
        self.pending_mounts.retain(|id| online.contains(id));
        for source in &self.index.sources {
            if !self.observed_sources.insert(source.id)
                && !self.index.online.contains(&source.id)
                && online.contains(&source.id)
                && source.options.auto_refresh
                && source.can_auto_refresh()
            {
                self.pending_mounts.insert(source.id);
            }
        }
    }

    pub(super) fn start_pending_mounts(&mut self, cx: &mut Cx) {
        if self.pending_mounts.is_empty()
            || self.progress.is_some()
            || self.loading
            || self.history.busy
            || self.dialog.is_some()
            || self.quit_after_save
        {
            return;
        }
        let scans = self
            .index
            .sources
            .iter()
            .filter(|c| {
                self.pending_mounts.contains(&c.id)
                    && c.options.auto_refresh
                    && c.can_auto_refresh()
                    && self.index.online.contains(&c.id)
            })
            .map(jobs::Scan::refresh)
            .collect::<Vec<_>>();
        self.pending_mounts.clear();
        if !scans.is_empty() {
            self.run_scans(scans, true, cx)
        }
    }

    pub(super) fn refresh_all(&mut self, cx: &mut Cx) {
        if self.progress.is_some() || self.loading || self.history.busy {
            self.flash("Wait for the current task to finish.", cx);
            return;
        }
        // Recheck on the worker. The last UI poll may be several seconds old.
        let scans = self.index.sources.iter().map(jobs::Scan::refresh).collect();
        self.pending_mounts.clear();
        self.run_scans(scans, true, cx);
    }

    pub(super) fn verify(&mut self, previous: &Option<Dialog>, cx: &mut Cx) {
        let Some(source) = self.menu_source(previous) else {
            return;
        };
        if self.progress.is_some() || self.loading || self.history.busy {
            self.flash("Wait for the current task to finish.", cx);
            return;
        }
        if !source.options.checksums {
            self.flash(
                "Enable SHA-256 checksums in Refresh Catalog to create a baseline first.",
                cx,
            );
            return;
        }
        let (id, title, baseline) = (source.id, source.name.clone(), source.scanned);
        let cancel = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(None));
        let lib = self.lib.clone();
        self.track_progress(
            "Verifying",
            title.clone(),
            cancel.clone(),
            status.clone(),
            cx,
        );
        let job = cx
            .background_executor()
            .spawn_with_priority(Priority::Low, async move {
                let last = Cell::new(None::<Instant>);
                let result = lib.verify(id, &cancel, |count, path| {
                    if last
                        .get()
                        .is_none_or(|t| t.elapsed() >= Duration::from_millis(100))
                    {
                        last.set(Some(Instant::now()));
                        *status.lock().unwrap() = Some((count, path.display().to_string()));
                    }
                });
                (result, cancel.load(Ordering::Relaxed))
            });
        cx.spawn(async move |this, cx| {
            let (result, cancelled) = job.await;
            let _ = this.update(cx, |s, cx| {
                s.progress = None;
                if s.quit_after_save {
                    s.finish_close(cx);
                    return;
                }
                match result {
                    Ok(report) => {
                        s.verification = Some(Arc::new(Report {
                            catalog: id,
                            title,
                            baseline,
                            finished: chrono::Utc::now().timestamp(),
                            result: report,
                        }));
                        if s.dialog.is_none() {
                            s.dialog = Some(Dialog::Verification)
                        } else {
                            s.flash(
                                "Verification complete. Open the report in the status bar.",
                                cx,
                            )
                        }
                    }
                    Err(_) if cancelled => s.flash("Verification canceled", cx),
                    Err(e) => s.flash(format!("Verification failed. {e:#}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn verification_panel(&self, cx: &Cx) -> Div {
        let mut panel = dialogs::modal("Checksum report", cx)
            .w(px(550.))
            .gap(px(12.));
        let Some(last) = &self.verification else {
            return panel;
        };
        let report = &last.result;
        let failures = report.changed + report.unreadable + report.missing;
        let summary = if failures == 1 {
            "1 issue found".into()
        } else if failures > 0 {
            format!("{failures} issues found")
        } else if report.matched == 0 {
            "No files verified".into()
        } else if report.unchecked > 0 {
            "Partial verification".into()
        } else {
            "All checksums match".into()
        };
        panel = panel
            .child(
                col()
                    .gap(px(4.))
                    .child(bold(last.title.clone(), 13., SOFT))
                    .child(label(last.dates(), 12., FAINT)),
            )
            .child(
                row()
                    .gap(px(8.))
                    .child(dot(
                        if failures > 0 || report.matched == 0 || report.unchecked > 0 {
                            GOLD
                        } else {
                            GOOD
                        },
                    ))
                    .child(bold(summary, 15., TEXT)),
            )
            .child(
                row().gap(px(6.)).children(
                    [
                        ("Matched", report.matched),
                        ("Changed", report.changed),
                        ("Missing", report.missing),
                        ("Unreadable", report.unreadable),
                        ("Unchecked", report.unchecked),
                    ]
                    .map(|(key, n)| {
                        col()
                            .flex_1()
                            .gap(px(4.))
                            .p(px(8.))
                            .rounded(px(5.))
                            .bg(rgb(PANEL))
                            .child(bold(n.to_string(), 16., TEXT))
                            .child(label(key, 11., SOFT))
                    }),
                ),
            );
        if !report.issues.is_empty() {
            // A disconnected subtree may affect thousands of entries. Render
            // just the visible rows, but include every issue in the copy.
            let len = report.issues.len();
            panel = panel.child(
                uniform_list(
                    "issues",
                    len,
                    cx.processor(|s, range: std::ops::Range<usize>, _, _| {
                        let Some(last) = &s.verification else {
                            return Vec::new();
                        };
                        range
                            .map(|i| {
                                let (path, reason) = &last.result.issues[i];
                                let path = path.display().to_string();
                                let detail = format!("{reason}  ·  {path}");
                                row()
                                    .id(("issue", i))
                                    .w_full()
                                    .min_w_0()
                                    .px(px(8.))
                                    .gap(px(10.))
                                    .h(px(27.))
                                    .child(label(reason.clone(), 12., GOLD).w(px(118.)).flex_none())
                                    .child(
                                        label(path, 12., TEXT)
                                            .min_w_0()
                                            .flex_1()
                                            .text_ellipsis_start(),
                                    )
                                    .tooltip(move |_, cx| cx.new(|_| Tip(detail.clone())).into())
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .w_full()
                .with_decoration(scrollbar::Bar::new(
                    cx,
                    &self.panel_scroll,
                    "issues-scrollbar",
                ))
                .track_scroll(&self.panel_scroll)
                .h(px(len.min(7) as f32 * 27.))
                .rounded(px(6.))
                .bg(rgb(BASE)),
            );
        }
        let copy = button("copy-report", "Copy report", "copy", false)
            .debug_selector(|| "copy-report".to_string())
            .on_click(cx.listener(|s, _, _, cx| {
                let Some(last) = s.verification.clone() else {
                    return;
                };
                let job = cx.background_spawn(async move { last.text() });
                cx.spawn(async move |this, cx| {
                    let text = job.await;
                    let _ = this.update(cx, |s, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        s.flash("Checksum report copied", cx);
                    });
                })
                .detach();
            }));
        panel
            .child(dialogs::body(
                "Verification left the saved SHA-256 checksums unchanged.",
            ))
            .child(
                row()
                    .gap(px(8.))
                    .justify_end()
                    .child(copy)
                    .child(button("done", "Done", "", true).on_click(click(Cmd::Dismiss, cx))),
            )
    }
}
