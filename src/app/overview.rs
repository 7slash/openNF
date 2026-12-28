//! A catalog chooser and storage overview that reads snapshots only. Free
//! space is a per-volume observation. Multiple catalogs can share a volume.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Order {
    #[default]
    Name,
    LastScan,
    FreeSpace,
    Indexed,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Filter {
    #[default]
    All,
    Online,
    Offline,
    Skipped,
}

pub(super) struct Panel {
    filter: Filter,
    order: Order,
    descending: bool,
    search: Entity<TextField>,
    ids: Vec<i64>,
    cursor: usize,
    scroll: UniformListScrollHandle,
    _subscription: Subscription,
}

impl Panel {
    pub(super) fn chosen(&self) -> Option<i64> {
        self.ids.get(self.cursor).copied()
    }
    pub(super) fn move_cursor(&mut self, key: &str) -> bool {
        if self.ids.is_empty() {
            return false;
        }
        self.cursor = match key {
            "up" => self.cursor.saturating_sub(1),
            "down" => self.cursor + 1,
            "pageup" => self.cursor.saturating_sub(4),
            "pagedown" => self.cursor + 4,
            _ => return false,
        }
        .min(self.ids.len() - 1);
        self.scroll
            .scroll_to_item(self.cursor, ScrollStrategy::Nearest);
        true
    }
}

impl Workspace {
    pub(super) fn open_overview(&mut self, w: &mut Window, cx: &mut Cx) {
        let search =
            cx.new(|cx| TextField::new("Find a catalog, folder, path, location or note…", cx));
        let subscription = cx.subscribe_in(&search, w, |s, _, edit, w, cx| match edit {
            Edit::Changed => s.refresh_overview(true, cx),
            Edit::Submit => s.submit_dialog(w, cx),
            Edit::Cancel => s.command(Cmd::Dismiss, w, cx),
        });
        self.overview = Some(Panel {
            filter: Filter::All,
            order: Order::Name,
            descending: false,
            search,
            ids: Vec::new(),
            cursor: 0,
            scroll: UniformListScrollHandle::new(),
            _subscription: subscription,
        });
        self.refresh_overview(true, cx);
        self.resume_overview(w, cx);
    }

    pub(super) fn resume_overview(&mut self, w: &mut Window, cx: &mut Cx) {
        if let Some(panel) = &self.overview {
            self.dialog = Some(Dialog::Overview);
            panel.search.focus_handle(cx).focus(w, cx);
        }
    }

    pub(super) fn refresh_overview(&mut self, reset: bool, cx: &mut Cx) {
        let Some(panel) = &mut self.overview else {
            return;
        };
        let previous = panel.chosen();
        let text = panel.search.read(cx).text().to_lowercase();
        let mut sources: Vec<_> = self
            .index
            .sources
            .iter()
            .filter(|c| {
                let online = self.index.online.contains(&c.id);
                let include = match panel.filter {
                    Filter::All => true,
                    Filter::Online => online,
                    Filter::Offline => !online,
                    Filter::Skipped => c.skipped > 0,
                };
                include && self.prefs.tree.matches(c, &text)
            })
            .collect();
        let descending = panel.descending;
        let direction = |ord: std::cmp::Ordering| if descending { ord.reverse() } else { ord };
        match panel.order {
            Order::Name if descending => {
                sources.sort_by_cached_key(|c| std::cmp::Reverse(c.name.to_lowercase()))
            }
            Order::Name => sources.sort_by_cached_key(|c| c.name.to_lowercase()),
            Order::LastScan => sources.sort_by(|a, b| direction(a.scanned.cmp(&b.scanned))),
            Order::Indexed => sources.sort_by(|a, b| direction(a.bytes.cmp(&b.bytes))),
            Order::FreeSpace => sources.sort_by(|a, b| match (a.available, b.available) {
                (Some(a), Some(b)) => direction(a.cmp(&b)),
                // Keep drives without a capacity reading at the end in both orders.
                (a, b) => b.is_some().cmp(&a.is_some()),
            }),
        }
        panel.ids = sources.into_iter().map(|c| c.id).collect();
        panel.cursor = previous
            .filter(|_| !reset)
            .and_then(|id| panel.ids.iter().position(|v| *v == id))
            .unwrap_or(0);
        if !panel.ids.is_empty() {
            panel
                .scroll
                .scroll_to_item(panel.cursor, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn catalog_row(&self, n: usize, cx: &Cx) -> Stateful<Div> {
        let panel = self.overview.as_ref().unwrap();
        let id = panel.ids[n];
        let c = self.index.source(id).unwrap();
        let active = n == panel.cursor;
        let online = self.index.online.contains(&id);
        let card = self.prefs.tree.cards.get(&id);
        let path = shell_path(c.root.clone()).display().to_string();
        let location = card
            .map(|c| &c.location)
            .filter(|v| !v.is_empty())
            .cloned()
            .unwrap_or_else(|| path.clone());
        let mut hint = path;
        if let Some(card) = card {
            for text in [&card.folder, &card.location, &card.notes] {
                if !text.is_empty() {
                    hint.push('\n');
                    hint.push_str(text);
                }
            }
        }
        let (status, color) = if online {
            ("Online", GOOD)
        } else {
            ("Offline", GOLD)
        };
        let info = row()
            .w_full()
            .gap(px(6.))
            .child(
                bold(c.name.clone(), 13., TEXT)
                    .min_w_0()
                    .text_ellipsis_middle(),
            )
            .child(dot(color))
            .child(label(status, 11., color).flex_none());
        let capacity = if let (Some(capacity), Some(free)) = (c.capacity, c.available) {
            let used = 1. - (free as f32 / capacity.max(1) as f32).clamp(0., 1.);
            col()
                .gap(px(7.))
                .w(px(130.))
                .flex_none()
                .child(label(format!("{} free", byte_size(free)), 12., TEXT))
                .child(
                    div()
                        .w_full()
                        .h(px(5.))
                        .rounded(px(3.))
                        .bg(rgb(0x444854))
                        .child(
                            div()
                                .h_full()
                                .w(relative(used))
                                .rounded(px(3.))
                                .bg(rgb(if used > 0.95 { GOLD } else { BLUE })),
                        ),
                )
        } else {
            col()
                .w(px(130.))
                .flex_none()
                .child(label("Space unknown", 12., FAINT))
        };
        let detail = if c.skipped > 0 {
            label(format!("{} skipped", c.skipped), 11.5, GOLD)
        } else if c.options.checksums {
            label("SHA-256 enabled", 11.5, GOOD)
        } else {
            label("No checksums", 11.5, FAINT)
        };
        row()
            .id(("overview-row", id as usize))
            .w_full()
            .h(px(65.))
            .px(px(12.))
            .gap(px(14.))
            .debug_selector(move || format!("overview-{id}"))
            .role(Role::Button)
            .aria_label(format!("Browse {} · {status} · {location}", c.name))
            .bg(rgb(if active { ACTIVE } else { BASE }))
            .border_b_1()
            .border_color(rgb(LINE))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(0x363b48)))
            .tooltip(move |_, cx| cx.new(|_| Tip(hint.clone())).into())
            .child(glyph("drive", 20., ACCENT))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(info)
                    .child(label(location, 12., SOFT).text_ellipsis_middle()),
            )
            .child(
                col()
                    .w(px(91.))
                    .flex_none()
                    .gap(px(4.))
                    .child(label(byte_size(c.bytes), 12., TEXT))
                    .child(label(format!("{} items", c.count), 11.5, SOFT)),
            )
            .child(
                col()
                    .w(px(115.))
                    .flex_none()
                    .gap(px(4.))
                    .child(label(date(c.scanned, false), 12., TEXT))
                    .child(detail),
            )
            .child(capacity)
            .child(
                icon_btn(
                    ("overview-info", id as usize),
                    "inspector",
                    "Catalog information",
                    false,
                )
                .debug_selector(move || format!("overview-info-{id}"))
                .on_click(cx.listener(move |s, _, w, cx| {
                    cx.stop_propagation();
                    s.command(Cmd::Show(Dialog::CatalogDetails(id)), w, cx);
                })),
            )
            .on_mouse_down(
                MouseButton::Right,
                context::popup(context::Target::Catalog(id), cx),
            )
            .on_click(click(Cmd::Scope(Scope::Folder(id, PathBuf::new())), cx))
    }

    pub(super) fn overview_panel(&self, cx: &Cx) -> Div {
        let state = self.overview.as_ref().unwrap();
        let count = state.ids.len();
        let mut panel = dialogs::modal("Catalog overview", cx)
            .w(px(756.))
            .gap(px(11.));
        let search = state.search.clone();
        let header = row()
            .w_full()
            .gap(px(12.))
            .child(
                row()
                    .id("catalog-filter")
                    .h(px(34.))
                    .min_w_0()
                    .flex_1()
                    .bg(rgb(BASE))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(0x566994))
                    .gap(px(8.))
                    .px(px(10.))
                    .child(glyph("search", 15., SOFT))
                    .child(div().flex_1().min_w_0().child(search.clone()))
                    .when(!search.read(cx).text().is_empty(), |row| {
                        let field = search.clone();
                        row.child(
                            icon_btn("clear-overview", "close", "Clear catalog search", false)
                                .size(px(21.))
                                .debug_selector(|| "clear-overview".into())
                                .on_click(move |_, w, cx| {
                                    field.update(cx, |f, cx| f.replace("", w, cx));
                                    field.focus_handle(cx).focus(w, cx);
                                }),
                        )
                    })
                    .on_click(move |_, w, cx| search.focus_handle(cx).focus(w, cx)),
            )
            .child(
                label(
                    format!(
                        "{} of {} online",
                        self.index.online.len(),
                        self.index.sources.len()
                    ),
                    12.,
                    SOFT,
                )
                .flex_none(),
            );
        let toggles = row()
            .w_full()
            .gap(px(5.))
            .children(
                [
                    (Filter::All, "All"),
                    (Filter::Online, "Online"),
                    (Filter::Offline, "Offline"),
                    (Filter::Skipped, "Skipped files"),
                ]
                .into_iter()
                .map(|(filter, title)| {
                    button(title, title, "", state.filter == filter)
                        .h(px(26.))
                        .px(px(9.))
                        .debug_selector(move || format!("overview-{title}"))
                        .aria_toggled((state.filter == filter).into())
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.overview.as_mut().unwrap().filter = filter;
                            s.refresh_overview(true, cx);
                            s.resume_overview(w, cx);
                        }))
                }),
            )
            .child(div().flex_1())
            .child(label(
                format!("{count} result{}", if count == 1 { "" } else { "s" }),
                12.,
                SOFT,
            ));
        let sort = |order, title: &'static str| {
            let active = state.order == order;
            let next_descending = if active {
                !state.descending
            } else {
                order == Order::Indexed
            };
            let sort_label = format!(
                "Sort by {title}, {}",
                if next_descending {
                    "descending"
                } else {
                    "ascending"
                }
            );
            row()
                .id(title)
                .h(px(21.))
                .gap(px(5.))
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(sort_label.clone())
                .tooltip(move |_, cx| cx.new(|_| Tip(sort_label.clone())).into())
                .debug_selector(move || format!("overview-sort-{title}"))
                .hover(|s| s.bg(rgb(LINE)))
                .child(bold(title, 11.5, if active { ACCENT } else { SOFT }))
                .when(active, |s| {
                    s.child(glyph(
                        if state.descending { "down" } else { "up" },
                        12.,
                        ACCENT,
                    ))
                })
                .on_click(cx.listener(move |s, _, w, cx| {
                    let state = s.overview.as_mut().unwrap();
                    state.order = order;
                    state.descending = next_descending;
                    s.refresh_overview(false, cx);
                    s.resume_overview(w, cx);
                }))
        };
        let headings = row()
            .gap(px(14.))
            .w_full()
            .pl(px(47.))
            .pr(px(55.))
            .child(sort(Order::Name, "Catalog & location").flex_1())
            .child(sort(Order::Indexed, "Indexed").w(px(91.)))
            .child(sort(Order::LastScan, "Last scan").w(px(115.)))
            .child(sort(Order::FreeSpace, "Free at scan").w(px(130.)));
        panel = panel.child(header).child(toggles).child(headings);
        let list = div()
            .w_full()
            .h(px(65. * count.clamp(2, 4) as f32 + 2.))
            .overflow_hidden()
            .bg(rgb(BASE))
            .border_1()
            .border_color(rgb(LINE))
            .rounded(px(7.));
        let list = if count > 0 {
            list.child(
                uniform_list(
                    "overview",
                    count,
                    cx.processor(|s, rows: std::ops::Range<usize>, _, cx| {
                        rows.map(|i| s.catalog_row(i, cx)).collect::<Vec<_>>()
                    }),
                )
                .with_decoration(scrollbar::Bar::new(cx, &state.scroll, "overview-scrollbar"))
                .track_scroll(&state.scroll)
                .size_full(),
            )
        } else {
            list.child(
                col()
                    .size_full()
                    .gap(px(8.))
                    .items_center()
                    .justify_center()
                    .child(glyph("drive", 28., FAINT))
                    .child(bold(
                        if self.index.sources.is_empty() {
                            "No catalogs yet"
                        } else {
                            "No matching catalogs"
                        },
                        14.,
                        SOFT,
                    ))
                    .child(label(
                        if self.index.sources.is_empty() {
                            "Add a folder or drive to get started."
                        } else {
                            "Try another name, location or filter."
                        },
                        12.,
                        FAINT,
                    )),
            )
        };
        panel.child(list).child(
            row()
                .w_full()
                .justify_between()
                .child(label(
                    "Return to browse  ·  Right-click for catalog actions",
                    12.,
                    SOFT,
                ))
                .child(div().flex_1())
                .when(count>0, |e|e.child(
                    button("export-catalogs","Export CSV…","export",false).mr(px(8.))
                        .tooltip(|_,cx|cx.new(|_|Tip("Export the listed catalogs, including their storage locations and notes.".into())).into())
                        .on_click(cx.listener(|s,_,_,cx|{
                            if let Some(panel) = &s.overview {
                                s.export_catalogs(panel.ids.clone(),cx);
                            }
                        })),
                ))
                .child(
                    button("overview-add", "Add Catalog…", "plus", false)
                        .on_click(click(Cmd::New, cx)),
                ),
        )
    }
}

#[cfg(all(test, feature = "visual-test", debug_assertions))]
mod tests {
    use crate::app::{Cmd, Dialog, Scope, library::Card, tests::workspace};
    use gpui::{Modifiers, MouseButton, TestAppContext, px, size};
    use std::{fs, path::PathBuf};

    #[gpui::test]
    fn reverse_sorts_filter_and_drag_each_own_scrollbar(cx: &mut TestAppContext) {
        use gpui::{VisualTestContext, point};
        let (home, view, cx) = workspace(cx);
        cx.simulate_resize(size(px(870.), px(560.)));
        let mut roots = vec![];
        for i in 2..=7 {
            let root = home.0.join(format!("Drive {i}"));
            fs::create_dir(&root).unwrap();
            fs::write(root.join("alpha.txt"), b"one").unwrap();
            roots.push(root);
        }
        view.update(cx, |s, cx| s.scan(roots, Default::default(), cx));
        cx.run_until_parked();
        // Use deterministic scan values, including a volume that has no free
        // space reading. The seven sources live on the same test filesystem.
        rusqlite::Connection::open(home.0.join("db/catalog.sqlite3"))
            .unwrap()
            .execute_batch(
                "UPDATE catalogs SET scanned=1700000000+id, bytes=id*10,
                             available=CASE WHEN id=2 THEN NULL ELSE id*100 END;
                INSERT OR REPLACE INTO catalog_names SELECT id, 'Drive-' || id FROM catalogs;",
            )
            .unwrap();
        view.update(cx, |s, cx| s.reload(None, cx));
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.index.sources.len(), 7);
            s.command(Cmd::Scope(Scope::All), w, cx);
            s.command(Cmd::Search("alpha".into()), w, cx);
        });
        cx.run_until_parked();
        let drag = |cx: &mut VisualTestContext, id: &'static str| {
            let b = cx.debug_bounds(id).expect(id);
            let top = point(b.center().x, b.top() + px(8.));
            let end = point(top.x, b.bottom() - px(1.));
            cx.simulate_mouse_down(top, MouseButton::Left, Modifiers::none());
            cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::none());
            cx.run_until_parked();
            view.read_with(cx, |s, _| {
                assert!(s.drag.is_some(), "{id}");
                if id == "sidebar-scrollbar" {
                    assert!(s.side_scroll.0.borrow().base_handle.offset().y < px(0.));
                }
            });
            cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::none());
            cx.run_until_parked();
            view.read_with(cx, |s, _| assert!(s.drag.is_none()));
        };
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            let point = cx.debug_bounds(id).expect(id).center();
            cx.simulate_click(point, Modifiers::none());
            cx.run_until_parked();
        };
        drag(cx, "sidebar-scrollbar");
        view.update_in(cx, |s, w, cx| {
            assert!(s.side_scroll.0.borrow().base_handle.offset().y < px(0.));
            assert_eq!(s.scroll.0.borrow().base_handle.offset().y, px(0.));
            s.command(Cmd::Overview, w, cx);
        });
        cx.run_until_parked();
        drag(cx, "overview-scrollbar");
        view.read_with(cx, |s, _| {
            assert!(
                s.overview
                    .as_ref()
                    .unwrap()
                    .scroll
                    .0
                    .borrow()
                    .base_handle
                    .offset()
                    .y
                    < px(0.)
            );
            assert_eq!(s.scroll.0.borrow().base_handle.offset().y, px(0.));
        });
        for (id, first, last) in [
            ("overview-sort-Catalog & location", 7, 1),
            ("overview-sort-Catalog & location", 1, 7),
            ("overview-sort-Indexed", 7, 1),
            ("overview-sort-Indexed", 1, 7),
            ("overview-sort-Last scan", 1, 7),
            ("overview-sort-Last scan", 7, 1),
            ("overview-sort-Free at scan", 1, 2),
            ("overview-sort-Free at scan", 7, 2),
        ] {
            click(cx, id);
            view.read_with(cx, |s, _| {
                let panel = s.overview.as_ref().unwrap();
                assert_eq!(panel.chosen(), Some(1));
                assert_eq!((panel.ids[0], panel.ids[6]), (first, last), "{id}");
            });
        }
        cx.simulate_input("drive-3");
        cx.run_until_parked();
        view.read_with(cx, |s, _| assert_eq!(s.overview.as_ref().unwrap().ids, [3]));
        assert!(cx.debug_bounds("overview-scrollbar").is_none());
        click(cx, "clear-overview");
        view.read_with(cx, |s, _| {
            assert_eq!(s.overview.as_ref().unwrap().ids.len(), 7)
        });
        cx.simulate_keystrokes("escape");
        view.update_in(cx, |s, w, cx| s.command(Cmd::CompareCopies, w, cx));
        cx.run_until_parked();
        drag(cx, "copies-scrollbar");
        let last = cx.debug_bounds("compare-6").unwrap();
        assert!(last.bottom() < px(560.));
        view.read_with(cx, |s, _| {
            assert_eq!(s.scroll.0.borrow().base_handle.offset().y, px(0.))
        });
    }

    #[gpui::test]
    fn find_a_drive_and_return_from_its_context_menu_without_losing_the_search(
        cx: &mut TestAppContext,
    ) {
        let (home, view, cx) = workspace(cx);
        let other = home.0.join("negatives");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("proof.txt"), b"notes").unwrap();
        view.update(cx, |s, cx| {
            s.scan(vec![other.clone()], Default::default(), cx)
        });
        cx.run_until_parked();
        fs::rename(other, home.0.join("ejected")).unwrap();
        view.update(cx, |s, cx| s.check_sources(cx));
        cx.run_until_parked();
        cx.simulate_resize(size(px(870.), px(560.)));
        view.update_in(cx, |s, w, cx| {
            s.prefs.tree.cards.insert(
                2,
                Card {
                    location: "Rack 12".into(),
                    folder: "Archive".into(),
                    notes: "Darkroom prints".into(),
                },
            );
            s.command(Cmd::Search("alpha".into()), w, cx);
        });
        cx.run_until_parked();
        let toggle = cx.debug_bounds("catalog-overview").unwrap().center();
        cx.simulate_click(toggle, Modifiers::none());
        cx.simulate_input("RACK prints");
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert_eq!(s.overview.as_ref().unwrap().ids, [2]);
            assert_eq!(s.results.len(), 1);
        });
        let pos = cx.debug_bounds("overview-2").unwrap().center();
        cx.simulate_mouse_down(pos, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(pos, MouseButton::Right, Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds("menu-Refresh Catalog…").is_none());
        assert!(cx.debug_bounds("menu-Reconnect Catalog…").is_some());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        let info = cx.debug_bounds("overview-info-2").unwrap().center();
        cx.simulate_click(info, Modifiers::none());
        view.read_with(cx, |s, _| {
            assert!(matches!(s.dialog, Some(Dialog::CatalogDetails(2))));
            assert_eq!(s.loc.search, "alpha");
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        view.read_with(cx, |s, cx| {
            assert!(matches!(s.dialog, Some(Dialog::Overview)));
            assert_eq!(
                s.overview.as_ref().unwrap().search.read(cx).text(),
                "RACK prints"
            );
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert!(s.dialog.is_none() && s.overview.is_none());
            assert_eq!(s.loc.scope, Scope::Folder(2, PathBuf::new()));
            assert_eq!(s.current().unwrap().path, PathBuf::from("proof.txt"));
        });
    }
}
