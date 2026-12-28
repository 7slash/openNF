//! A batch can contain both committed snapshots and failures. Keep its full
//! outcome for the session. Per-catalog skipped entries also live in SQLite.
use super::*;

struct Entry {
    title: String,
    detail: String,
    color: u32,
}

#[derive(Default)]
pub(super) struct Report {
    entries: Vec<Entry>,
    pub completed: usize,
    pub offline: usize,
    pub failed: usize,
    pub canceled: usize,
    pub skipped: usize,
    pub items: usize,
    pub last_id: Option<i64>,
    title: String,
    manual: bool,
    finished: i64,
}

impl Report {
    fn push(&mut self, title: String, detail: String, color: u32) {
        self.entries.push(Entry {
            title,
            detail,
            color,
        });
    }

    pub(super) fn offline(&mut self, path: &Path) {
        self.offline += 1;
        self.push(
            "Offline · Left unchanged".into(),
            path.display().to_string(),
            FAINT,
        );
    }
    pub(super) fn canceled(&mut self, path: &Path) {
        self.canceled += 1;
        self.push(
            "Canceled · No changes saved".into(),
            path.display().to_string(),
            GOLD,
        );
    }
    pub(super) fn failed(&mut self, path: &Path, error: &anyhow::Error) {
        self.failed += 1;
        self.push(
            format!("Scan failed · {}", path.display()),
            format!("{error:#}"),
            RED,
        );
    }
    pub(super) fn scanned(&mut self, c: &Catalog) {
        self.completed += 1;
        self.last_id = Some(c.id);
        self.title.clone_from(&c.name);
        self.skipped += c.skipped;
        self.items += c.count;
        self.manual |= c.options.auto_refresh && !c.can_auto_refresh();
        self.push(
            format!("{}  ·  {} items  ·  {} skipped", c.name, c.count, c.skipped),
            c.root.display().to_string(),
            if c.skipped == 0 { GOOD } else { GOLD },
        );
        for (path, reason) in c.skipped_entries.iter() {
            self.push(
                reason.clone(),
                if path.as_os_str().is_empty() {
                    c.name.clone()
                } else {
                    path.display().to_string()
                },
                GOLD,
            );
        }
        if c.skipped > c.skipped_entries.len() {
            let more = c.skipped - c.skipped_entries.len();
            self.push(
                format!("{more} more skipped"),
                if c.skipped_entries.is_empty() {
                    "This scan saved the count only. Refresh to record examples."
                } else {
                    "Only the first 100 skipped entries per catalog are shown."
                }
                .into(),
                SOFT,
            );
        }
    }
    pub(super) fn finish(&mut self) {
        self.finished = chrono::Utc::now().timestamp();
    }
    pub(super) fn attention(&self) -> bool {
        self.failed + self.canceled + self.skipped > 0
    }
    pub(super) fn message(&self) -> String {
        let total = self.completed + self.canceled + self.failed;
        if total == 0 {
            return "No matching drives are online. Reconnect a source and try again.".into();
        }
        if self.canceled + self.failed > 0 {
            let start = if self.canceled > 0 {
                "Scan canceled. "
            } else {
                ""
            };
            return format!(
                "{start}{} of {total} catalogs completed. See the scan report.",
                self.completed
            );
        }
        let title = if total == 1 {
            self.title.clone()
        } else {
            format!("{total} catalogs")
        };
        let detail = if self.manual {
            "Drives without persistent IDs need manual refresh.".into()
        } else if self.skipped > 0 {
            format!("{} skipped. See the scan report.", self.skipped)
        } else {
            "0 skipped".into()
        };
        format!("{title}  ·  {} items cataloged  ·  {detail}", self.items)
    }
    fn summary(&self) -> String {
        format!(
            "{} completed   ·   {} failed   ·   {} offline   ·   {} canceled   ·   {} skipped entries",
            self.completed, self.failed, self.offline, self.canceled, self.skipped
        )
    }
    pub(super) fn text(&self) -> String {
        use std::fmt::Write;
        let mut text = format!(
            "Scan report · {}\n{}\n",
            date(self.finished, true),
            self.summary()
        );
        for entry in &self.entries {
            let _ = writeln!(text, "{}\t{}", entry.title, entry.detail);
        }
        text
    }
}

impl Workspace {
    pub(super) fn scan_report(&mut self, id: Option<i64>) {
        let report = if let Some(id) = id {
            let Some(catalog) = self.index.source(id) else {
                return;
            };
            let mut report = Report::default();
            report.scanned(catalog);
            report.finished = catalog.scanned;
            Arc::new(report)
        } else if let Some(last) = &self.last_scan {
            last.clone()
        } else {
            return;
        };
        self.dialog = Some(Dialog::ScanReport(report));
    }

    pub(super) fn scan_report_panel(&self, report: Arc<Report>, cx: &Cx) -> Div {
        let count = report.entries.len();
        let rows = report.clone();
        let list = uniform_list(
            "scan-details",
            count,
            cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let entry = &rows.entries[i];
                        let detail = format!("{}\n{}", entry.title, entry.detail);
                        let tip = detail.clone();
                        col()
                            .id(("scan-entry", i))
                            .w_full()
                            .h(px(54.))
                            .gap(px(4.))
                            .justify_center()
                            .px(px(12.))
                            .cursor_pointer()
                            .hover(|e| e.bg(rgb(LINE)))
                            .border_b_1()
                            .border_color(rgb(LINE))
                            .role(Role::Button)
                            .aria_label(format!("Copy {detail}"))
                            .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
                            .child(
                                bold(entry.title.clone(), 12.5, entry.color).text_ellipsis_middle(),
                            )
                            .child(label(entry.detail.clone(), 12., SOFT).text_ellipsis_middle())
                            .on_click(cx.listener(move |s, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(detail.clone()));
                                s.flash("Entry copied", cx);
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .with_decoration(scrollbar::Bar::new(
            cx,
            &self.panel_scroll,
            "report-scrollbar",
        ))
        .track_scroll(&self.panel_scroll)
        .size_full();
        dialogs::modal("Scan report", cx)
            .w(px(646.))
            .gap(px(12.))
            .child(label(
                format!(
                    "{}   ·   {} items indexed",
                    date(report.finished, true),
                    report.items
                ),
                12.,
                SOFT,
            ))
            .child(bold(report.summary(), 13., TEXT))
            .child(
                div()
                    .w_full()
                    .h(px(count.min(5) as f32 * 54. + 2.))
                    .rounded(px(7.))
                    .overflow_hidden()
                    .bg(rgb(BASE))
                    .border_1()
                    .border_color(rgb(LINE))
                    .child(list),
            )
            .child(
                row()
                    .justify_between()
                    .child(label("Click any entry to copy its details.", 12., SOFT))
                    .child(
                        button("copy-scan-report", "Copy Report", "copy", false)
                            .debug_selector(|| "copy-scan-report".into())
                            .on_click(cx.listener(move |s, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(report.text()));
                                s.flash("Scan report copied", cx);
                            })),
                    ),
            )
    }
}

#[cfg(all(test, feature = "visual-test"))]
mod tests {
    use super::{Cmd, Dialog};
    use crate::app::tests::workspace;
    use gpui::TestAppContext;
    use std::fs;

    #[gpui::test]
    fn a_mixed_scan_records_all_errors_and_preserves_completed_imports(cx: &mut TestAppContext) {
        let (home, view, cx) = workspace(cx);
        let photos = home.0.join("Photos");
        fs::create_dir(&photos).unwrap();
        fs::write(photos.join("incoming.zip"), b"damaged").unwrap();
        view.update(cx, |s, cx| {
            s.scan(
                vec![
                    photos,
                    home.0.join("Departed drive"),
                    home.0.join("Another drive"),
                ],
                Default::default(),
                cx,
            )
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            let report = s.last_scan.as_ref().unwrap();
            assert_eq!((report.completed, report.failed, report.skipped), (1, 2, 1));
            assert_eq!(s.index.sources.len(), 2);
            assert!(report.attention());
            for part in ["Photos", "incoming.zip", "Departed drive", "Another drive"] {
                assert!(report.text().contains(part));
            }
            s.command(Cmd::ScanReport(None), w, cx);
        });
        cx.run_until_parked();
        if cfg!(debug_assertions) {
            let rect = cx.debug_bounds("copy-scan-report").unwrap();
            cx.simulate_click(rect.center(), gpui::Modifiers::none());
            assert!(
                cx.read_from_clipboard()
                    .unwrap()
                    .text()
                    .unwrap()
                    .contains("Another drive")
            );
        }
        view.update_in(cx, |s, w, cx| {
            s.command(Cmd::ScanReport(Some(2)), w, cx);
            let Some(Dialog::ScanReport(report)) = &s.dialog else {
                panic!("Missing report")
            };
            assert!(report.text().contains("incoming.zip"));
            assert!(!report.text().contains("Departed drive"));
        });
    }
}
