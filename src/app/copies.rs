//! Compare catalog entries without touching an original or mounting a drive.
use super::*;
use opennf::browser::CopyEvidence;
use selection::{CopyFormat, parent_folder};

type Rows = Arc<Vec<(usize, CopyEvidence)>>;

#[derive(Clone)]
pub(super) struct Review {
    request: Arc<()>,
    rows: Option<Rows>,
    cursor: usize,
    scroll: UniformListScrollHandle,
}

impl Review {
    pub(super) fn chosen(&self, index: &Index) -> Option<Cmd> {
        let (row, _) = self.rows.as_ref()?.get(self.cursor)?;
        let item = &index.items[*row];
        Some(Cmd::ShowInFolder(item.id, parent_folder(item)))
    }

    pub(super) fn move_cursor(&mut self, key: &str) -> bool {
        let Some(rows) = &self.rows else { return false };
        self.cursor = match key {
            "up" => self.cursor.saturating_sub(1),
            "down" => self.cursor + 1,
            "pageup" => self.cursor.saturating_sub(4),
            "pagedown" => self.cursor + 4,
            "home" => 0,
            "end" => rows.len(),
            _ => return false,
        }
        .min(rows.len().saturating_sub(1));
        self.scroll
            .scroll_to_item(self.cursor, ScrollStrategy::Nearest);
        true
    }
}

impl Workspace {
    pub(super) fn compare_copies(&mut self, cx: &mut Cx) {
        let Some(&row) = self.results.get(self.selected) else {
            return;
        };
        if self.selection_count() != 1 || !self.index.has_copy_candidates(row) {
            self.flash("Select one file with possible or verified copies.", cx);
            return;
        }
        let request = Arc::new(());
        let token = Arc::downgrade(&request);
        self.dialog = Some(Dialog::Copies(Review {
            request,
            rows: None,
            cursor: 0,
            scroll: UniformListScrollHandle::new(),
        }));
        let index = self.index.clone();
        let job = cx.background_spawn(async move {
            index
                .compare_copies(row, || token.strong_count() == 0)
                .map(|rows| (token, rows))
        });
        cx.spawn(async move |this, cx| {
            let Some((token, rows)) = job.await else {
                return;
            };
            let _ = this.update(cx, |s, cx| {
                if let Some(Dialog::Copies(review)) = &mut s.dialog
                    && token.ptr_eq(&Arc::downgrade(&review.request))
                {
                    review.rows = Some(Arc::new(rows));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn copy_locations(&mut self, review: Review, cx: &mut Cx) {
        let Some(rows) = review.rows else { return };
        let index = self.index.clone();
        let count = rows.len();
        let job = cx.background_spawn(async move {
            let mut text = String::new();
            for &(row, _) in rows.iter() {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&CopyFormat::Path.item(&index, &index.items[row]));
            }
            text
        });
        cx.spawn(async move |this, cx| {
            let text = job.await;
            let _ = this.update(cx, |s, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                s.flash(format!("Copied all {count} paths"), cx);
            });
        })
        .detach();
    }

    fn copy_row(
        &self,
        position: usize,
        entry: (usize, CopyEvidence),
        active: bool,
        cx: &Cx,
    ) -> Stateful<Div> {
        let (row_number, evidence) = entry;
        let item = &self.index.items[row_number];
        let source = self.index.source(item.catalog_id).unwrap();
        let online = self.index.online.contains(&source.id);
        let drive = self
            .prefs
            .tree
            .cards
            .get(&source.id)
            .filter(|c| !c.location.is_empty())
            .map_or_else(
                || source.name.clone(),
                |c| format!("{} · {}", source.name, c.location),
            );
        let (kind, color) = match evidence {
            CopyEvidence::Reference => ("Selected file", ACCENT),
            CopyEvidence::SameChecksum => ("SHA-256 match", GOOD),
            CopyEvidence::NameAndSize => ("Name & size only", GOLD),
            CopyEvidence::DifferentChecksum => ("Different content", RED),
        };
        let path = item.path.display().to_string();
        let tip = format!(
            "{}\nScanned {} · Click to show in catalog",
            self.item_tip(item),
            date(source.scanned, true)
        );
        row()
            .id(("compare", position))
            .debug_selector(move || format!("compare-{position}"))
            .role(Role::Button)
            .aria_label(format!("{kind} · {drive} · {path}"))
            .w_full()
            .h(px(66.))
            .gap(px(12.))
            .px(px(12.))
            .bg(rgb(if active { ACTIVE } else { BASE }))
            .border_b_1()
            .border_color(rgb(LINE))
            .cursor_pointer()
            .hover(|e| e.bg(rgb(0x363b48)))
            .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
            .child(
                div()
                    .size(px(36.))
                    .flex_none()
                    .child(self.preview(item, 25.)),
            )
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(5.))
                    .child(
                        row()
                            .w_full()
                            .gap(px(6.))
                            .child(dot(if online { GOOD } else { GOLD }))
                            .child(bold(drive, 13., TEXT).min_w_0())
                            .child(
                                label(
                                    if online { "Online" } else { "Offline" },
                                    11.5,
                                    if online { FAINT } else { GOLD },
                                )
                                .flex_none(),
                            ),
                    )
                    .child(label(path, 12., SOFT).w_full().text_ellipsis_middle()),
            )
            .child(
                col()
                    .flex_none()
                    .items_end()
                    .gap(px(5.))
                    .child(bold(kind, 12., color))
                    .child(label(
                        format!("Modified {}", date(item.modified, true)),
                        11.5,
                        SOFT,
                    )),
            )
            .child(glyph("next", 14., FAINT))
            .on_click(click(Cmd::ShowInFolder(item.id, parent_folder(item)), cx))
    }

    pub(super) fn copies_panel(&self, review: Review, cx: &Cx) -> Div {
        let panel = dialogs::modal("Compare copies", cx)
            .w(px(676.))
            .gap(px(12.));
        let Some(rows) = review.rows else {
            return panel.child(dialogs::body("Comparing catalog records…"));
        };
        let first = &self.index.items[rows[0].0];
        let count = rows.len();
        let list = uniform_list(
            "copy-locations",
            count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|n| s.copy_row(n, rows[n], n == review.cursor, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .with_decoration(scrollbar::Bar::new(cx, &review.scroll, "copies-scrollbar"))
        .track_scroll(&review.scroll);
        panel
            .child(row().w_full().gap(px(12.))
                .child(bold(name(first).into_owned(),14.,TEXT).flex_1().min_w_0().text_ellipsis_middle())
                .child(label(format!("{}  ·  {count} entries", byte_size(first.size)),12.5,SOFT).flex_none()))
            .child(div().rounded(px(7.)).border_1().border_color(rgb(LINE)).overflow_hidden()
                .w_full().h(px((count.min(4) * 66 + 2) as f32)).child(list))
            .child(dialogs::body("Matches use the last scans. Only matching SHA-256 values confirm identical contents at scan time. Overlapping catalogs can include the same physical file."))
            .child(row().justify_between()
                .child(button("copy-all-paths", "Copy All Paths","copy",false)
                    .debug_selector(|| "copy-all-paths".into()).on_click(click(Cmd::CopyLocations,cx)))
                .child(label("↑ ↓ to select  ·  Return to show in catalog",12.,SOFT)))
    }
}

#[cfg(all(test, feature = "visual-test"))]
mod tests {
    use super::{Cmd, CopyEvidence, Dialog, ScanOptions, Scope, name};
    use crate::app::tests::workspace;
    use gpui::TestAppContext;
    use std::fs;

    #[gpui::test]
    fn compare_offline_matches_renames_and_conflicts_without_changing_the_query(
        cx: &mut TestAppContext,
    ) {
        let (home, view, cx) = workspace(cx);
        let backup = home.0.join("backup");
        let unknown = home.0.join("unknown");
        fs::create_dir(&backup).unwrap();
        fs::create_dir(&unknown).unwrap();
        fs::write(backup.join("renamed.txt"), b"one").unwrap();
        fs::write(backup.join("ALPHA.txt"), b"new").unwrap();
        fs::write(unknown.join("alpha.txt"), b"one").unwrap();
        view.update(cx, |s, cx| {
            s.scan(
                vec![home.0.join("source"), backup.clone()],
                ScanOptions {
                    checksums: true,
                    ..Default::default()
                },
                cx,
            );
        });
        cx.run_until_parked();
        view.update(cx, |s, cx| {
            s.scan(vec![unknown], ScanOptions::default(), cx)
        });
        cx.run_until_parked();
        fs::rename(&backup, home.0.join("shelf")).unwrap();
        view.update(cx, |s, cx| s.check_sources(cx));
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            s.command(Cmd::Search("catalog:source name:alpha".into()), w, cx)
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.results.len(), 1);
            assert_eq!(s.index.hashed, 4);
            assert!(s.index.compare_copies(s.results[0], || true).is_none());
            s.command(Cmd::CompareCopies, w, cx);
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            let Some(Dialog::Copies(review)) = &s.dialog else {
                panic!("Missing comparison")
            };
            let rows = review.rows.as_ref().unwrap();
            assert_eq!(
                rows.iter().map(|r| r.1).collect::<Vec<_>>(),
                [
                    CopyEvidence::Reference,
                    CopyEvidence::SameChecksum,
                    CopyEvidence::NameAndSize,
                    CopyEvidence::DifferentChecksum,
                ]
            );
            assert!(
                !s.index
                    .online
                    .contains(&s.index.items[rows[1].0].catalog_id)
            );
            assert_eq!(name(&s.index.items[rows[1].0]), "renamed.txt");
            s.command(Cmd::CopyLocations, w, cx);
        });
        cx.run_until_parked();
        assert_eq!(
            cx.read_from_clipboard()
                .unwrap()
                .text()
                .unwrap()
                .lines()
                .count(),
            4
        );
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.loc.search, "catalog:source name:alpha");
            s.command(Cmd::CompareCopies, w, cx);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert!(s.dialog.is_none());
            assert!(matches!(s.loc.scope, Scope::Folder(..)));
            assert_eq!(name(s.current().unwrap()), "renamed.txt");
            s.command(Cmd::Back, w, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert_eq!(s.loc.search, "catalog:source name:alpha")
        });
    }
}
