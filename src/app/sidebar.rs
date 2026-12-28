//! Compute navigation by row number. A library can have thousands of distinct
//! tags and sources. The main viewport must never lay them all out on scroll.
use super::chrome::nav;
use super::*;
use context::{Target, popup};

const MIN_WIDTH: f32 = 180.;

pub(super) fn width_limit(available: f32) -> f32 {
    available.floor().clamp(MIN_WIDTH, 480.)
}

pub(super) struct Resize {
    origin: Pixels,
    start: f32,
}

impl Resize {
    fn width(&self, x: Pixels, limit: f32) -> f32 {
        (self.start + f32::from(x - self.origin))
            .round()
            .clamp(MIN_WIDTH, limit)
    }
}

struct SidebarDrag;

struct CatalogDrag(i64);

type ItemDrag = opennf::platform::FileDrag<selection::DragSelection>;

fn highlight(style: StyleRefinement) -> StyleRefinement {
    style.bg(rgb(0x334b7a)).border_1().border_color(rgb(ACCENT))
}

fn folder_target(row: Stateful<Div>, folder: String, cx: &Cx) -> Stateful<Div> {
    row.drag_over::<CatalogDrag>(|style, _, _, _| highlight(style))
        .on_drop(cx.listener(move |s, drag: &CatalogDrag, _, cx| {
            cx.stop_propagation();
            s.move_catalog(drag.0, &folder, cx);
        }))
}

fn drop_target(row: Stateful<Div>, scope: Scope, cx: &Cx) -> Stateful<Div> {
    row.drag_over::<ItemDrag>(|style, _, _, _| highlight(style))
        .on_drop(cx.listener(move |s, drag: &ItemDrag, _, cx| {
            cx.stop_propagation();
            if let Some(selection) = drag.take_local() {
                s.organize_drop(selection, &scope, cx);
            }
        }))
}

const KINDS: [Kind; 9] = [
    Kind::Image,
    Kind::Video,
    Kind::Audio,
    Kind::Document,
    Kind::Design,
    Kind::Archive,
    Kind::Code,
    Kind::Folder,
    Kind::Other,
];

#[derive(Clone, Copy)]
enum Group {
    Catalogs,
    Collections,
    Searches,
    Types,
    Tags,
}
impl Group {
    fn title(self) -> &'static str {
        match self {
            Self::Catalogs => "CATALOGS",
            Self::Collections => "COLLECTIONS",
            Self::Searches => "SAVED SEARCHES",
            Self::Types => "FILE TYPES",
            Self::Tags => "TAGS",
        }
    }
}

impl Workspace {
    fn group_rows(&self, group: Group) -> usize {
        if self.collapsed & (1 << group as u8) != 0 {
            return 0;
        }
        match group {
            Group::Catalogs => self.prefs.tree.rows.len().max(1),
            Group::Collections => self.index.collections.len(),
            Group::Searches => self.prefs.saved.len(),
            Group::Types => KINDS.len(),
            Group::Tags => self.index.tag_count(),
        }
    }

    fn section(&self, group: Group, cx: &Cx) -> Div {
        let title = group.title();
        let open = self.collapsed & (1 << group as u8) == 0;
        let mut header = row().h(px(32.)).gap(px(2.)).pr(px(2.)).child(
            row()
                .id(title)
                .debug_selector(move || title.into())
                .pl(px(6.))
                .h_full()
                .flex_1()
                .gap(px(5.))
                .cursor_pointer()
                .child(glyph(if open { "down" } else { "next" }, 11., FAINT))
                .child(bold(title, 10.8, 0x969aa9))
                .when(matches!(group, Group::Catalogs), |row| {
                    folder_target(row, String::new(), cx)
                })
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.collapsed ^= 1 << group as u8;
                    s.prefs.set("sections", &s.collapsed.to_string());
                    s.motion.cancel();
                    cx.notify();
                })),
        );
        let extra = match group {
            Group::Catalogs => Some(("new", "Add catalog", Cmd::New)),
            Group::Collections => Some((
                "new-collection",
                "New empty collection",
                Cmd::EmptyCollection,
            )),
            _ => None,
        };
        if matches!(group, Group::Catalogs) {
            header = header.child(
                icon_btn("new-folder", "folder", "New catalog folder", false)
                    .size(px(24.))
                    .on_click(click(Cmd::Library(library::Action::New(String::new())), cx)),
            );
        }
        if let Some((id, tip, cmd)) = extra {
            header = header.child(
                icon_btn(id, "plus", tip, false)
                    .size(px(24.))
                    .on_click(click(cmd, cx)),
            );
        }
        header
    }
    fn navigation_count(&self) -> usize {
        6 + 3
            + usize::from(!self.prefs.saved.is_empty())
            + usize::from(self.index.tag_count() != 0)
            + [
                Group::Catalogs,
                Group::Collections,
                Group::Searches,
                Group::Types,
                Group::Tags,
            ]
            .into_iter()
            .map(|g| self.group_rows(g))
            .sum::<usize>()
    }
    fn navigation_row(&self, mut n: usize, cx: &Cx) -> AnyElement {
        let data = &self.index;
        if n == 0 {
            return row()
                .h(px(32.))
                .pl(px(10.))
                .child(bold("LIBRARY", 10.8, 0x969aa9))
                .into_any_element();
        }
        if n <= 5 {
            let (key, title, scope, count, tip) = match n {
                1 => (
                    "library",
                    "All Items",
                    Scope::All,
                    data.items.len(),
                    "Everything in your catalogs",
                ),
                2 => (
                    "clock",
                    "Recent Files",
                    Scope::Recent,
                    data.recent,
                    "Modified in the last 30 days",
                ),
                3 => (
                    "heart",
                    "Favorites",
                    Scope::Favorites,
                    data.favorites,
                    "Items marked as favorites",
                ),
                5 => (
                    "check",
                    "Verified Duplicates",
                    Scope::VerifiedCopies,
                    data.verified.len(),
                    "Copies with matching SHA-256 checksums at the last scan",
                ),
                _ => (
                    "copy",
                    "Possible Duplicates",
                    Scope::Copies,
                    data.copies.len(),
                    "Matches by name and size, without comparing file contents",
                ),
            };
            let active = self.loc.scope == scope;
            return nav(key, key, title.into(), SOFT, active)
                .child(
                    label(count.to_string(), 11.5, if active { ACCENT } else { FAINT }).flex_none(),
                )
                .tooltip(move |_, cx| cx.new(|_| Tip(tip.to_string())).into())
                .on_click(click(Cmd::Scope(scope), cx))
                .into_any_element();
        }
        if n == 6 {
            return self.section(Group::Catalogs, cx).into_any_element();
        }
        n -= 7;
        if self.prefs.tree.rows.is_empty() && n == 0 && self.group_rows(Group::Catalogs) > 0 {
            return nav(
                "add-source",
                "drive",
                "Add a folder or drive".into(),
                FAINT,
                false,
            )
            .on_click(click(Cmd::New, cx))
            .into_any_element();
        }
        if n < self.group_rows(Group::Catalogs) {
            let (depth, entry) = &self.prefs.tree.rows[n];
            let inset = (*depth).min(6) as f32 * 10.;
            let c = match entry {
                library::Entry::Catalog(row) => &data.sources[*row],
                library::Entry::Folder(path) => {
                    let p = path.clone();
                    let folded = self.prefs.tree.folders[path];
                    let title = path.rsplit('/').next().unwrap_or(path).to_owned();
                    return row()
                        .pl(px(inset))
                        .h(px(31.))
                        .gap(px(2.))
                        .child(
                            icon_btn(
                                ("fold", n),
                                if folded { "next" } else { "down" },
                                "Show or hide catalogs",
                                false,
                            )
                            .size(px(21.))
                            .on_click(click(
                                Cmd::Library(library::Action::Toggle(path.clone())),
                                cx,
                            )),
                        )
                        .child(
                            nav(("catalog-folder", n), "folder", title, ACCENT, false)
                                .debug_selector(move || format!("folder-{n}"))
                                .flex_1()
                                .min_w_0()
                                .px(px(4.))
                                .gap(px(6.))
                                .map(|row| folder_target(row, path.clone(), cx))
                                .on_click(click(
                                    Cmd::Library(library::Action::Browse(path.clone())),
                                    cx,
                                ))
                                .on_mouse_down(MouseButton::Right, popup(Target::Folder(p), cx)),
                        )
                        .child(
                            icon_btn(
                                ("folder-edit", n),
                                "more",
                                "Edit folder or add subfolder",
                                false,
                            )
                            .size(px(23.))
                            .on_click(click(Cmd::Library(library::Action::Edit(path.clone())), cx)),
                        )
                        .into_any_element();
                }
            };
            let selected = self.source().is_some_and(|s| s.id == c.id);
            let online = data.online.contains(&c.id);
            let tip = format!(
                "{}  ·  {}",
                c.root.display(),
                if online { "Online" } else { "Offline" }
            );
            let tip = if let Some(card) = self
                .prefs
                .tree
                .cards
                .get(&c.id)
                .filter(|v| !v.location.is_empty())
            {
                format!("{tip}  ·  {}", card.location)
            } else {
                tip
            };
            let drag_label = c.name.clone();
            return nav(
                ("source", c.id as usize),
                "drive",
                c.name.clone(),
                SOFT,
                selected,
            )
            .debug_selector(move || format!("catalog-{n}"))
            .pl(px(10. + inset))
            .child(dot(if online { GOOD } else { FAINT }))
            .child(label(c.count.to_string(), 11.5, FAINT).flex_none())
            .on_drag(CatalogDrag(c.id), move |_, _, _, cx| {
                cx.new(|_| Tip(drag_label.clone()))
            })
            .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
            .on_mouse_down(MouseButton::Right, popup(Target::Catalog(c.id), cx))
            .on_click(click(Cmd::Scope(Scope::Folder(c.id, PathBuf::new())), cx))
            .into_any_element();
        }
        n -= self.group_rows(Group::Catalogs);
        if n == 0 {
            return self.section(Group::Collections, cx).into_any_element();
        }
        if n <= self.group_rows(Group::Collections) {
            let c = &data.collections[n - 1];
            let scope = Scope::Collection(c.id);
            let row = nav(
                ("collection", c.id as usize),
                "collection",
                c.name.clone(),
                0x9caffc,
                self.loc.scope == scope,
            )
            .debug_selector(move || format!("collection-{n}"))
            .child(label(c.members.len().to_string(), 11.5, FAINT).flex_none())
            .on_mouse_down(MouseButton::Right, popup(Target::Collection(c.id), cx))
            .on_click(click(Cmd::Scope(scope.clone()), cx));
            return drop_target(row, scope, cx).into_any_element();
        }
        n -= self.group_rows(Group::Collections) + 1;
        if !self.prefs.saved.is_empty() {
            if n == 0 {
                return self.section(Group::Searches, cx).into_any_element();
            }
            if n <= self.group_rows(Group::Searches) {
                let q = &self.prefs.saved[n - 1];
                let id = q.id;
                let hint = format!(
                    "{}  ·  {}  ·  Right-click to edit",
                    self.scope_title(&q.location.scope),
                    q.location.search
                );
                return nav(
                    ("saved", n),
                    "bookmark",
                    q.name.clone(),
                    SOFT,
                    self.loc == q.location,
                )
                .tooltip(move |_, cx| cx.new(|_| Tip(hint.clone())).into())
                .on_mouse_down(MouseButton::Right, popup(Target::Search(id), cx))
                .on_click(click(Cmd::Searches(searches::Action::Recall(id)), cx))
                .into_any_element();
            }
            n -= self.group_rows(Group::Searches) + 1;
        }
        if n == 0 {
            return self.section(Group::Types, cx).into_any_element();
        }
        if n <= self.group_rows(Group::Types) {
            let kind = KINDS[n - 1];
            let count = data.counts.get(&kind).copied().unwrap_or(0);
            let (key, title, color) = kind_style(kind);
            return nav(
                key,
                key,
                title.into(),
                color,
                self.loc.scope == Scope::Kind(kind),
            )
            .child(label(count.to_string(), 11.5, FAINT).flex_none())
            .on_click(click(Cmd::Scope(Scope::Kind(kind)), cx))
            .into_any_element();
        }
        n -= self.group_rows(Group::Types) + 1;
        if n == 0 {
            return self.section(Group::Tags, cx).into_any_element();
        }
        let (tag, count) = data.tag_at(n - 1).expect("navigation row within tag count");
        let scope = Scope::Tag(tag.into());
        let row = nav(("t", n), "tag", tag.into(), SOFT, matches!(&self.loc.scope, Scope::Tag(active) if active.to_lowercase() == tag.to_lowercase()))
            .debug_selector(move || format!("tag-{n}"))
            .child(label(count.to_string(), 11.5, FAINT))
            .on_mouse_down(MouseButton::Right, popup(Target::Tag(tag.into()), cx))
            .on_click(click(Cmd::Scope(scope.clone()), cx));
        drop_target(row, scope, cx).into_any_element()
    }

    pub(super) fn visible_sidebar_width(&self, window: &Window, limit: f32) -> f32 {
        if !self.sidebar {
            return 0.;
        }
        // GPUI redraws on every drag move. Keep the preferred width untouched
        // until release, even when the window temporarily constrains it.
        match &self.sidebar_drag {
            Some(drag) => drag.width(window.mouse_position().x, limit),
            None => self.sidebar_width.clamp(MIN_WIDTH, limit),
        }
    }

    pub(super) fn sidebar_handle(&self, width: f32, limit: f32, cx: &Cx) -> Stateful<Div> {
        let release = move |s: &mut Self, e: &MouseUpEvent, _: &mut Window, cx: &mut Cx| {
            let Some(drag) = s.sidebar_drag.take() else {
                return;
            };
            let width = drag.width(e.position.x, limit);
            if width != drag.start {
                s.sidebar_width = width;
                s.prefs.set("sidebar_width", &width.to_string());
            }
            cx.notify();
        };
        div()
            .id("sidebar-resize")
            .debug_selector(|| "sidebar-resize".into())
            .absolute()
            .top_0()
            .left(px(width - 4.))
            .w(px(8.))
            .block_mouse_except_scroll()
            .cursor(CursorStyle::ResizeLeftRight)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, _, _| {
                    s.motion.cancel();
                    s.sidebar_drag = Some(Resize {
                        origin: e.position.x,
                        start: width,
                    });
                }),
            )
            .on_drag(SidebarDrag, |_, _, _, cx| cx.new(|_| Empty))
            .on_mouse_up(MouseButton::Left, cx.listener(release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(release))
    }

    pub(super) fn sidebar(&self, width: f32, cx: &Cx) -> Div {
        let side = uniform_list(
            "navigation",
            self.navigation_count(),
            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|n| {
                        col()
                            .w_full()
                            .h(px(33.))
                            .px(px(9.))
                            .child(s.navigation_row(n, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .with_decoration(
            scrollbar::Bar::new(cx, &self.side_scroll, "sidebar-scrollbar").inset(px(4.)),
        )
        .w_full()
        .flex_1()
        .min_h_0();
        col()
            .flex_none()
            .debug_selector(|| "sidebar".into())
            .w(px(width))
            .h_full()
            .bg(rgb(PANEL))
            .pt(px(6.))
            .border_r_1()
            .border_color(rgb(0x101115))
            .child(self.motion.sidebar(side, &self.side_scroll))
            .child(line())
            .child(
                row()
                    .px(px(9.))
                    .gap(px(2.))
                    .h(px(46.))
                    .flex_none()
                    .child(
                        nav("settings", "settings", "Settings".into(), SOFT, false)
                            .debug_selector(|| "settings".into())
                            .flex_1()
                            .on_click(click(Cmd::Settings, cx)),
                    )
                    .child(
                        icon_btn("actions", "actions", "All actions", false)
                            .on_click(click(Cmd::Show(Dialog::Actions), cx)),
                    )
                    .child(
                        icon_btn("help", "help", "Shortcuts and search", false)
                            .on_click(click(Cmd::Show(Dialog::Help), cx)),
                    ),
            )
    }
}

#[cfg(all(test, feature = "visual-test", debug_assertions))]
mod tests {
    use super::{Cmd, CollectionEdit, Group, Scope};
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};

    fn drop_on(cx: &mut VisualTestContext, from: &'static str, to: &'static str) {
        let origin = cx.debug_bounds(from).expect(from).center();
        let target = cx.debug_bounds(to).expect(to).center();
        cx.simulate_mouse_down(origin, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(
            point(origin.x - px(10.), origin.y),
            MouseButton::Left,
            Modifiers::none(),
        );
        cx.simulate_mouse_move(target, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn mixed_drag_can_add_archive_members_without_offering_them_as_originals(
        cx: &mut TestAppContext,
    ) {
        use std::{fs, io::Write, sync::atomic::AtomicBool};
        let (home, view, cx) = crate::app::tests::workspace(cx);
        let path = home.0.join("source/export.zip");
        let mut archive = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        archive
            .start_file("extra.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"inside").unwrap();
        archive.finish().unwrap();
        view.update_in(cx, |s, w, cx| s.command(Cmd::Refresh, w, cx));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            s.edit_collection(CollectionEdit::Create("Drafts".into()), false, cx);
            s.command(Cmd::Search("ext:txt".into()), w, cx);
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.results.len(), 3);
            s.command(Cmd::SelectAll, w, cx);
            let drag = s.drag_selection(0, s.index.items[s.results[0]].id).unwrap();
            assert!(drag.ids(&AtomicBool::new(false)).is_err());
        });
        cx.run_until_parked();
        drop_on(cx, "item-0", "collection-1");
        view.read_with(cx, |s, _| {
            assert_eq!(s.index.collections[0].members.len(), 3);
            assert_eq!(s.loc.search, "ext:txt");
            assert_eq!(s.selection_count(), 3);
        });
        assert!(!home.0.join("source/extra.txt").exists());
    }

    #[gpui::test]
    fn dragging_catalogs_changes_only_the_folder_on_the_existing_card(cx: &mut TestAppContext) {
        use crate::app::{Settings, library::Action};
        let (home, view, cx) = crate::app::tests::workspace(cx);
        let id = view.update_in(cx, |s, w, cx| {
            s.command(Cmd::Library(Action::Card), w, cx);
            s.source().unwrap().id
        });
        cx.simulate_input("Archive/Rushes");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("Shelf 8");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("Mirror");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let check = |folder: &str| {
            let settings = Settings::open(&home.0.join("db")).unwrap();
            let card = &settings.tree.cards[&id];
            assert_eq!(card.folder, folder);
            assert_eq!(card.location, "Shelf 8");
            assert_eq!(card.notes, "Mirror");
        };
        check("Archive/Rushes");
        drop_on(cx, "catalog-2", "folder-0");
        check("Archive");
        drop_on(cx, "catalog-1", "CATALOGS");
        check("");
        assert_eq!(
            std::fs::read(home.0.join("source/alpha.txt")).unwrap(),
            b"one"
        );
        view.read_with(cx, |s, _| {
            assert_eq!(s.source().unwrap().id, id);
            assert_eq!(s.results.len(), 2);
        });
    }

    #[gpui::test]
    fn offline_drag_organizes_only_dragged_rows_and_keeps_the_current_view(
        cx: &mut TestAppContext,
    ) {
        let (home, view, cx) = crate::app::tests::workspace(cx);
        let scope = view.update_in(cx, |s, _, cx| {
            s.collapsed = 1 << Group::Types as u8;
            s.tag_selection("Client".into(), false, cx);
            s.edit_collection(CollectionEdit::Create("Review".into()), false, cx);
            s.loc.scope.clone()
        });
        cx.run_until_parked();
        std::fs::rename(home.0.join("source"), home.0.join("away")).unwrap();
        view.update_in(cx, |s, _, cx| s.check_sources(cx));
        cx.run_until_parked();
        let before = view.update_in(cx, |s, _, cx| {
            assert!(s.index.online.is_empty());
            assert_eq!(s.selection_count(), 1);
            assert!(s.index.items[s.results[1]].tags.is_empty());
            cx.notify();
            s.drag_selection(1, s.index.items[s.results[1]].id).unwrap()
        });
        cx.run_until_parked();

        drop_on(cx, "item-1", "tag-1");
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.loc.scope, scope);
            assert_eq!(s.selected, 0);
            assert_eq!(s.index.items[s.results[1]].tags, "Client");
            assert!(before.rows(&s.index).is_none());
            s.organize_drop(before, &Scope::Collection(s.index.collections[0].id), cx);
            s.command(Cmd::UndoAnnotation, w, cx);
        });
        cx.run_until_parked();
        view.update_in(cx, |s, _, cx| {
            assert!(s.index.collections[0].members.is_empty());
            assert!(s.index.items[s.results[1]].tags.is_empty());
            assert_eq!(s.current().unwrap().tags, "Client");
            s.select_all();
            cx.notify();
        });
        cx.run_until_parked();
        drop_on(cx, "item-0", "collection-1");
        view.read_with(cx, |s, _| {
            assert_eq!(s.loc.scope, scope);
            assert_eq!(s.selection_count(), 2);
            assert_eq!(s.index.collections[0].members.len(), 2);
            assert_eq!(s.index.sources.len(), 1);
        });
    }
}
