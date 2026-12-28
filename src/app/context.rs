//! Menus carry the identity of the item under the pointer. Opening a sidebar
//! menu must not replace a search, change the selection or push browser history.
use super::*;
use selection::CopyFormat;

#[derive(Clone)]
pub(super) enum Target {
    Background,
    Child(usize, i64),
    Catalog(i64),
    Breadcrumb(i64, PathBuf),
    Folder(String),
    Collection(i64),
    Search(i64),
    Tag(String),
    Field(String, Option<String>),
}

pub(super) fn popup(
    target: Target,
    cx: &Cx,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |s, event: &MouseDownEvent, w, cx| {
        cx.stop_propagation();
        s.command(
            Cmd::Show(Dialog::Navigation(event.position, target.clone())),
            w,
            cx,
        );
    })
}

pub(super) fn current(cx: &Cx) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    cx.listener(|s, event: &MouseDownEvent, w, cx| {
        cx.stop_propagation();
        if s.current().is_some() && s.query.is_none() {
            s.command(Cmd::Show(Dialog::Context(event.position)), w, cx);
        }
    })
}

pub(super) fn menu() -> Div {
    col()
        .w(px(244.))
        .p(px(5.))
        .bg(rgb(0x2a2c33))
        .border_1()
        .border_color(rgb(0x464955))
        .shadow_lg()
        .rounded(px(10.))
        .occlude()
}

pub(super) fn option(
    title: &'static str,
    key: &'static str,
    cmd: Cmd,
    checked: bool,
    cx: &Cx,
) -> Stateful<Div> {
    let destructive = key == "trash";
    let ink = if destructive {
        RED
    } else if checked {
        ACCENT
    } else {
        TEXT
    };
    row()
        .id(title)
        .debug_selector(move || format!("menu-{title}"))
        .role(Role::MenuItem)
        .aria_label(title)
        .tab_index(0)
        .focus_visible(|s| s.bg(rgb(0x3b507c)))
        .w_full()
        .flex_none()
        .gap(px(10.))
        .px(px(9.))
        .h(px(27.))
        .rounded(px(5.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x3d4351)))
        .on_click(click(cmd, cx))
        .child(
            glyph(key, 15., if destructive || checked { ink } else { SOFT })
                .when(key == "check" && !checked, |e| e.opacity(0.)),
        )
        .child(label(title, 12.5, ink).flex_1())
        .when(checked && key != "check", |e| {
            e.child(glyph("check", 14., ACCENT))
        })
}

fn divider() -> Div {
    div()
        .flex_none()
        .px(px(6.))
        .py(px(4.))
        .child(line().bg(rgb(0x434650)))
}

fn heading(title: String) -> Div {
    bold(title, 11.5, SOFT)
        .px(px(9.))
        .py(px(6.))
        .text_ellipsis_middle()
}

impl Workspace {
    pub(super) fn can_use_original(&self, item: &Item) -> bool {
        !item.archived && self.index.online.contains(&item.catalog_id)
    }

    pub(super) fn can_write_finder(&self, item: &Item) -> bool {
        cfg!(target_os = "macos")
            && self.can_use_original(item)
            && self
                .index
                .source(item.catalog_id)
                .is_some_and(Catalog::can_auto_refresh)
            && self.progress.is_none()
            && !self.loading
            && !self.history.busy
    }

    pub(super) fn item_menu(&self, cx: &Cx) -> Div {
        let count = self.selection_count();
        let Some(item) = self.current() else {
            return menu();
        };
        let mut panel = menu();
        let action = |title, icon, cmd| option(title, icon, cmd, false, cx);
        if count == 1 {
            let online = self.can_use_original(item);
            let container = self.index.container(item);
            if container {
                panel = panel.child(action("Browse Contents", "folder", Cmd::Open));
            } else if online {
                panel = panel.child(action("Open", "open", Cmd::Open));
            }
            let quick_look =
                cfg!(target_os = "macos") && (online || item.thumbnail.is_some()) && !item.archived;
            if quick_look {
                panel = panel.child(action(
                    if online {
                        "Quick Look"
                    } else {
                        "Quick Look Saved Preview"
                    },
                    "gallery",
                    Cmd::QuickLook,
                ));
            }
            let presentable = self.presentable(item);
            if presentable {
                panel = panel.child(action(
                    "Full Screen Gallery",
                    "fullscreen",
                    Cmd::FullScreenGallery,
                ));
            }
            if online {
                if cfg!(target_os = "macos") {
                    panel = panel.child(action("Open With…", "open", Cmd::OpenWith));
                }
                panel = panel.child(action(super::menus::REVEAL, "folder", Cmd::Reveal));
                if self.can_write_finder(item) {
                    panel = panel.child(
                        action("Finder Tags and Color…", "tag", Cmd::FinderTags).tooltip(
                            |_, cx| {
                                cx.new(|_| Tip("Edit Finder metadata on the original file".into()))
                                    .into()
                            },
                        ),
                    );
                }
            }
            if container || online || quick_look || presentable {
                panel = panel.child(divider());
            }
            if item.archived {
                panel = panel.child(action(
                    "Show Containing Archive",
                    "archive",
                    Cmd::LocateArchive,
                ));
            }
            panel = panel.child(action("Show in Catalog", "drive", Cmd::Locate));
            if self.index.has_copy_candidates(self.results[self.selected]) {
                panel = panel.child(action("Compare Copies…", "copy", Cmd::CompareCopies));
            }
            if !self.inspector {
                panel = panel.child(action("Show Inspector", "inspector", Cmd::Inspector));
            }
            panel = panel.child(divider());
        } else {
            panel = panel.child(heading(format!("{count} items selected")));
        }
        panel = panel
            .child(action("Edit Tags and Notes…", "edit", Cmd::Edit))
            .child(action(
                self.favorite_title(),
                if count == 1 && item.favorite {
                    "loved"
                } else {
                    "heart"
                },
                Cmd::Favorite,
            ))
            .child(action("Manage Collections…", "collection", Cmd::Organize));
        if let Scope::Collection(id) = self.loc.scope {
            panel = panel.child(action(
                "Remove from Collection",
                "minus",
                Cmd::Membership(id, false),
            ));
        }
        let rating = if count == 1 {
            item.rating
        } else {
            self.summary().and_then(|v| v.rating).unwrap_or(0)
        };
        let ratings = row().px(px(8.)).py(px(1.)).justify_between().children(
            [1, 2, 3, 4, 5, 0].into_iter().map(|n| {
                let title = if n == 0 {
                    "Clear rating".to_owned()
                } else {
                    format!("Rate {n} of 5")
                };
                let on = n != 0 && n <= rating;
                icon_btn(
                    ("pick-rating", n as usize),
                    if n == 0 {
                        "close"
                    } else if on {
                        "rated"
                    } else {
                        "star"
                    },
                    title.clone(),
                    false,
                )
                .role(Role::MenuItem)
                .aria_label(title)
                .tab_index(0)
                .focus_visible(|e| e.bg(rgb(0x3b507c)))
                .on_click(click(Cmd::Rate(n), cx))
            }),
        );
        panel
            .child(ratings)
            .child(divider())
            .child(action(
                if count > 1 { "Copy Names" } else { "Copy Name" },
                "copy",
                Cmd::CopyAs(CopyFormat::Name),
            ))
            .child(action(
                if count > 1 { "Copy Paths" } else { "Copy Path" },
                "copy",
                Cmd::Copy,
            ))
            .child(action(
                "Copy Details",
                "details",
                Cmd::CopyAs(CopyFormat::Details),
            ))
            .child(action(
                "Export Selection as CSV…",
                "export",
                Cmd::ExportSelection,
            ))
    }

    pub(super) fn navigation_menu(&self, target: Target, cx: &Cx) -> Div {
        let action = |title, icon, cmd| option(title, icon, cmd, false, cx);
        let mut panel = menu();
        match target {
            Target::Breadcrumb(id, path) => {
                let Some(source) = self.index.source(id) else {
                    return panel;
                };
                let mut ancestors = col()
                    .id("folder-ancestors")
                    .max_h(px(245.))
                    .overflow_y_scroll();
                for (n, (child, parent)) in
                    path.ancestors().zip(path.ancestors().skip(1)).enumerate()
                {
                    let title = parent.file_name().map_or_else(
                        || source.name.clone(),
                        |name| name.to_string_lossy().into_owned(),
                    );
                    let scope = Scope::Folder(id, parent.to_owned());
                    let cmd = match self.index.container_item(id, child) {
                        Some(item) => Cmd::ShowInFolder(item.id, scope),
                        None => Cmd::Scope(scope),
                    };
                    let icon = if parent.as_os_str().is_empty() {
                        "drive"
                    } else if self
                        .index
                        .container_item(id, parent)
                        .is_some_and(|i| i.kind == Kind::Archive)
                    {
                        "archive"
                    } else {
                        "folder"
                    };
                    let full = shell_path(source.root.join(parent)).display().to_string();
                    ancestors = ancestors.child(
                        row()
                            .id(("ancestor", n))
                            .debug_selector(move || format!("ancestor-{n}"))
                            .role(Role::MenuItem)
                            .aria_label(title.clone())
                            .tab_index(0)
                            .focus_visible(|e| e.bg(rgb(0x3b507c)))
                            .h(px(30.))
                            .w_full()
                            .flex_none()
                            .gap(px(10.))
                            .px(px(9.))
                            .rounded(px(5.))
                            .cursor_pointer()
                            .hover(|e| e.bg(rgb(0x3d4351)))
                            .on_click(click(cmd, cx))
                            .tooltip(move |_, cx| cx.new(|_| Tip(full.clone())).into())
                            .child(glyph(icon, 15., ACCENT))
                            .child(label(title, 12.5, TEXT).flex_1().text_ellipsis_middle()),
                    );
                }
                panel
                    .child(heading("Enclosing folders".into()))
                    .child(ancestors)
                    .child(divider())
                    .child(action(
                        "Copy Folder Path",
                        "copy",
                        Cmd::CopyText(shell_path(source.root.join(path)).display().to_string()),
                    ))
                    .child(action("Catalog Information…", "drive", Cmd::CatalogInfo))
            }
            Target::Child(idx, id) => {
                if idx >= self.index.items.len() || self.index.items[idx].id != id {
                    return panel.child(heading("Item unavailable".into()));
                }
                let item = &self.index.items[idx];
                panel = panel.child(heading(name(item).into_owned()));
                if self.index.container(item) {
                    panel = panel.child(action(
                        "Browse Contents",
                        "folder",
                        Cmd::Scope(Scope::Folder(item.catalog_id, item.path.clone())),
                    ));
                }
                let copy = |format| Cmd::CopyText(self.copy_item_text(format, item));
                panel
                    .child(action(
                        "Show in Catalog",
                        "drive",
                        Cmd::ShowInFolder(item.id, selection::parent_folder(item)),
                    ))
                    .child(divider())
                    .child(action("Copy Name", "copy", copy(CopyFormat::Name)))
                    .child(action("Copy Path", "copy", copy(CopyFormat::Path)))
                    .child(action("Copy Details", "details", copy(CopyFormat::Details)))
            }
            Target::Catalog(id) => {
                let Some(source) = self.index.source(id) else {
                    return panel;
                };
                let online = self.index.online.contains(&id);
                panel = panel
                    .child(heading(source.name.clone()))
                    .child(action(
                        "Browse Catalog",
                        "folder",
                        Cmd::Scope(Scope::Folder(id, PathBuf::new())),
                    ))
                    .child(action("Catalog Information…", "drive", Cmd::CatalogInfo))
                    .when(source.skipped > 0, |e| {
                        e.child(action(
                            "Show Skipped Entries…",
                            "list",
                            Cmd::ScanReport(Some(id)),
                        ))
                    })
                    .child(action(
                        "Copy Catalog Path",
                        "copy",
                        Cmd::CopyText(shell_path(source.root.clone()).display().to_string()),
                    ))
                    .child(divider())
                    .child(action(
                        "Organize Catalog…",
                        "folder",
                        Cmd::Library(library::Action::Card),
                    ))
                    .child(action("Rename Catalog…", "edit", Cmd::RenameCatalog));
                if online {
                    panel = panel.child(action("Refresh Catalog…", "refresh", Cmd::Refresh));
                    if source.options.checksums {
                        panel = panel.child(action("Verify Checksums…", "check", Cmd::Verify));
                    }
                }
                panel
                    .child(action("Reconnect Catalog…", "drive", Cmd::RelinkCatalog))
                    .child(divider())
                    .child(action(
                        "Remove Catalog…",
                        "trash",
                        Cmd::Show(Dialog::Remove(id)),
                    ))
            }
            Target::Collection(id) => {
                if let Some(collection) = self.index.collections.iter().find(|c| c.id == id) {
                    panel = panel.child(heading(collection.name.clone())).child(action(
                        "View Collection",
                        "collection",
                        Cmd::Scope(Scope::Collection(id)),
                    ));
                    if self.current().is_some() && self.query.is_none() && !self.loading {
                        let count = self.membership_count(collection);
                        if count != Some(self.selection_count()) {
                            panel = panel.child(action(
                                "Add Selection",
                                "plus",
                                Cmd::Membership(id, true),
                            ));
                        }
                        if count != Some(0) {
                            panel = panel.child(action(
                                "Remove Selection",
                                "minus",
                                Cmd::Membership(id, false),
                            ));
                        }
                    }
                }
                panel
                    .child(action(
                        "Rename Collection…",
                        "edit",
                        Cmd::NameCollection(id),
                    ))
                    .child(divider())
                    .child(action(
                        "Delete Collection…",
                        "trash",
                        Cmd::Show(Dialog::DeleteCollection(id)),
                    ))
            }
            Target::Folder(path) => {
                use library::{Action, Panel};
                panel
                    .child(action(
                        "Browse Catalogs",
                        "drive",
                        Cmd::Library(Action::Browse(path.clone())),
                    ))
                    .child(action(
                        "New Subfolder…",
                        "plus",
                        Cmd::Library(Action::New(format!("{path}/"))),
                    ))
                    .child(action(
                        "Edit Folder…",
                        "edit",
                        Cmd::Library(Action::Edit(path.clone())),
                    ))
                    .child(divider())
                    .child(action(
                        "Remove Folder…",
                        "trash",
                        Cmd::Show(Dialog::Library(Panel::Delete(path))),
                    ))
            }
            Target::Search(id) => {
                use searches::Action;
                panel
                    .child(action(
                        "Run Search",
                        "search",
                        Cmd::Searches(Action::Recall(id)),
                    ))
                    .child(action(
                        "Edit Search…",
                        "edit",
                        Cmd::Searches(Action::Edit(id)),
                    ))
                    .child(action(
                        "Duplicate Search…",
                        "copy",
                        Cmd::Searches(Action::Duplicate(id)),
                    ))
                    .child(divider())
                    .child(action(
                        "Delete Search…",
                        "trash",
                        Cmd::Show(Dialog::DeleteSearch(id)),
                    ))
            }
            Target::Tag(tag) => {
                use editor::Tag;
                panel = panel
                    .child(heading(tag.clone()))
                    .child(action(
                        "Show Tagged Items",
                        "tag",
                        Cmd::Scope(Scope::Tag(tag.clone())),
                    ))
                    .child(action("Copy Tag", "copy", Cmd::CopyText(tag.clone())));
                if !self.history.busy && !self.loading {
                    if self.current().is_some() && self.query.is_none() {
                        let members = self.selection_tag_count(&tag);
                        panel = panel.child(divider());
                        if members != Some(self.selection_count()) {
                            panel = panel.child(action(
                                "Add to Selection",
                                "plus",
                                Cmd::Tag(Tag::Apply(tag.clone(), false)),
                            ));
                        }
                        if members != Some(0) {
                            panel = panel.child(action(
                                "Remove from Selection",
                                "minus",
                                Cmd::Tag(Tag::Apply(tag.clone(), true)),
                            ));
                        }
                    }
                    panel = panel
                        .child(divider())
                        .child(action(
                            "Rename or Merge Tag…",
                            "edit",
                            Cmd::Tag(Tag::Manage(tag.clone(), false)),
                        ))
                        .child(action(
                            "Remove Tag Everywhere…",
                            "trash",
                            Cmd::Tag(Tag::Manage(tag, true)),
                        ));
                }
                panel
            }
            Target::Field(value, query) => panel
                .child(action("Copy Value", "copy", Cmd::CopyText(value)))
                .when_some(query, |e, query| {
                    e.child(action("Find Matching Items", "search", Cmd::Search(query)))
                }),
            Target::Background => {
                if !self.results.is_empty() {
                    panel = panel
                        .child(action("Select All", "check", Cmd::SelectAll))
                        .child(action("Export Results as CSV…", "export", Cmd::Export))
                        .child(divider());
                }
                panel
                    .child(action("Sort By…", "sort", Cmd::Show(Dialog::Sort)))
                    .child(action("Filters…", "filter", Cmd::Show(Dialog::Filter)))
                    .child(action(
                        if self.inspector {
                            "Hide Inspector"
                        } else {
                            "Show Inspector"
                        },
                        "inspector",
                        Cmd::Inspector,
                    ))
                    .child(divider())
                    .child(action("Add Catalog…", "plus", Cmd::New))
                    .child(action(
                        "New Empty Collection…",
                        "collection",
                        Cmd::EmptyCollection,
                    ))
            }
        }
    }

    pub(super) fn more_menu(&self, cx: &Cx) -> Div {
        let action = |title, icon, cmd| option(title, icon, cmd, false, cx);
        let mut destructive = None;
        let mut panel = menu()
            .child(action("Add Catalog…", "plus", Cmd::New))
            .child(action("Catalog Overview…", "library", Cmd::Overview))
            .child(action(
                "New Catalog Folder…",
                "folder",
                Cmd::Library(library::Action::New(String::new())),
            ));
        if !self.index.online.is_empty() {
            panel = panel.child(action("Refresh All Online", "refresh", Cmd::RefreshAll));
        }
        if let Some(c) = self.source() {
            panel = panel
                .child(divider())
                .child(action("Catalog Information…", "drive", Cmd::CatalogInfo))
                .child(action(
                    "Organize Catalog…",
                    "folder",
                    Cmd::Library(library::Action::Card),
                ))
                .child(action("Rename Catalog…", "edit", Cmd::RenameCatalog));
            if self.index.online.contains(&c.id) {
                panel = panel.child(action("Refresh Catalog…", "refresh", Cmd::Refresh));
                if c.options.checksums {
                    panel = panel.child(action("Verify Checksums…", "check", Cmd::Verify));
                }
            }
            panel = panel.child(action("Reconnect Catalog…", "drive", Cmd::RelinkCatalog));
            destructive = Some(("Remove Catalog…", Dialog::Remove(c.id)));
        }
        if let Scope::Collection(id) = self.loc.scope {
            panel = panel.child(divider()).child(action(
                "Rename Collection…",
                "edit",
                Cmd::NameCollection(id),
            ));
            destructive = Some(("Delete Collection…", Dialog::DeleteCollection(id)));
        }
        if self.current().is_some() {
            panel = panel
                .child(divider())
                .child(action("Edit Tags and Notes…", "edit", Cmd::Edit))
                .child(action(
                    if self.selection_count() > 1 {
                        "Copy Paths"
                    } else {
                        "Copy Path"
                    },
                    "copy",
                    Cmd::Copy,
                ))
                .child(action("Export Results as CSV…", "export", Cmd::Export));
        }
        panel
            .child(divider())
            .child(action(
                "All Actions…",
                "actions",
                Cmd::Show(Dialog::Actions),
            ))
            .child(action("Settings…", "settings", Cmd::Settings))
            .child(action(
                "Shortcuts and Search",
                "help",
                Cmd::Show(Dialog::Help),
            ))
            .when_some(destructive, |e, (title, dialog)| {
                e.child(divider())
                    .child(action(title, "trash", Cmd::Show(dialog)))
            })
    }
}

#[cfg(all(test, feature = "visual-test", debug_assertions))]
mod tests {
    use super::{Cmd, Dialog, MouseButton, Scope, Sort, name, px, size};
    use crate::app::tests::workspace;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};
    const MOD: &str = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };

    fn click_menu(cx: &mut VisualTestContext, label: &'static str) {
        let point = cx.debug_bounds(label).expect(label).center();
        cx.simulate_click(point, Modifiers::none());
    }

    #[gpui::test]
    fn full_image_menu_stays_inside_the_minimum_window_at_the_bottom_edge(cx: &mut TestAppContext) {
        use super::CollectionEdit;
        use std::fs;
        let (home, view, cx) = workspace(cx);
        cx.simulate_resize(size(px(870.), px(560.)));
        for folder in ["project", "backup"] {
            let dir = home.0.join("source").join(folder);
            fs::create_dir(&dir).unwrap();
            image::RgbImage::new(5, 3)
                .save(dir.join("proof.png"))
                .unwrap();
        }
        view.update_in(cx, |s, w, cx| s.command(Cmd::Refresh, w, cx));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            s.command(Cmd::Search("ext:png".into()), w, cx)
        });
        cx.run_until_parked();
        view.update_in(cx, |s, _, cx| {
            assert_eq!(s.results.len(), 2);
            s.edit_collection(CollectionEdit::Create("Proofs".into()), true, cx);
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            s.inspector = false;
            s.command(
                Cmd::Scope(Scope::Collection(s.index.collections[0].id)),
                w,
                cx,
            );
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            s.command(
                Cmd::Show(Dialog::Context(gpui::point(px(866.), px(554.)))),
                w,
                cx,
            );
        });
        cx.run_until_parked();
        for label in [
            "menu-Open",
            "menu-Full Screen Gallery",
            "menu-Compare Copies…",
            "menu-Show Inspector",
            "menu-Remove from Collection",
            "menu-Export Selection as CSV…",
        ] {
            let bounds = cx.debug_bounds(label).expect(label);
            assert!(
                bounds.top() >= px(8.) && bounds.bottom() <= px(552.),
                "{label} {bounds:?}"
            );
            assert!(
                bounds.left() >= px(8.) && bounds.right() <= px(862.),
                "{label} {bounds:?}"
            );
        }
    }

    #[gpui::test]
    fn menu_changes_apply_to_the_selection_and_support_the_keyboard(cx: &mut TestAppContext) {
        let (_home, view, cx) = workspace(cx);
        cx.simulate_resize(size(px(870.), px(560.)));
        cx.simulate_keystrokes("shift-right shift-f10");
        assert!(cx.debug_bounds("menu-Copy Names").is_some());
        assert!(cx.debug_bounds("menu-Open").is_none());
        click_menu(cx, "menu-Copy Names");
        cx.run_until_parked();
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "alpha.txt\nfirst.txt"
        );
        cx.simulate_keystrokes("shift-f10 down enter");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        view.read_with(cx, |s, _| {
            assert!(matches!(s.dialog, Some(Dialog::BatchTags(_))))
        });
        cx.simulate_keystrokes("escape shift-f10 4");
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert!(s.dialog.is_none());
            assert_eq!(s.selection_count(), 2);
            assert!(s.index.items.iter().all(|item| item.rating == 4));
        });
        cx.simulate_keystrokes("escape shift-f10 up enter");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        // The last item opens the CSV export picker, without touching disk.
        cx.simulate_new_path_selection(|_| None);
        cx.run_until_parked();
        view.read_with(cx, |s, _| assert!(s.dialog.is_none()));
    }

    #[gpui::test]
    fn sidebar_menus_do_not_navigate_or_discard_a_search(cx: &mut TestAppContext) {
        let (_home, view, cx) = workspace(cx);
        view.update_in(cx, |s, w, cx| s.command(Cmd::Search("alpha".into()), w, cx));
        cx.run_until_parked();
        let point = cx.debug_bounds("catalog-0").unwrap().center();
        cx.simulate_mouse_down(point, MouseButton::Right, Modifiers::none());
        cx.simulate_mouse_up(point, MouseButton::Right, Modifiers::none());
        click_menu(cx, "menu-Catalog Information…");
        view.read_with(cx, |s, _| {
            assert_eq!(s.loc.scope, Scope::All);
            assert_eq!(s.loc.search, "alpha");
            assert!(matches!(s.dialog, Some(Dialog::CatalogDetails(_))));
        });
        view.update_in(cx, |s, w, cx| s.command(Cmd::RenameCatalog, w, cx));
        cx.simulate_keystrokes(&format!("{MOD}-a"));
        cx.simulate_input("Shelf 7");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert_eq!(s.index.sources[0].name, "Shelf 7");
            assert_eq!(s.loc.scope, Scope::All);
            assert_eq!(s.loc.search, "alpha");
            assert_eq!(s.results.len(), 1);
        });
    }

    #[gpui::test]
    fn offline_menu_offers_catalog_actions_without_original_file_commands(cx: &mut TestAppContext) {
        let (home, view, cx) = workspace(cx);
        std::fs::rename(home.0.join("source"), home.0.join("moved")).unwrap();
        view.update(cx, |s, cx| s.check_sources(cx));
        cx.run_until_parked();
        for mode in 1..=5 {
            cx.simulate_keystrokes(&format!("{MOD}-{mode} shift-f10"));
            assert!(cx.debug_bounds("menu-Show in Catalog").is_some());
            for label in [
                "menu-Open",
                "menu-Open With…",
                "menu-Reveal in Finder",
                "menu-Show in File Explorer",
                "menu-Show in File Manager",
                "menu-Finder Tags and Color…",
            ] {
                assert!(cx.debug_bounds(label).is_none(), "{label}");
            }
            cx.simulate_keystrokes("escape");
        }
    }

    #[gpui::test]
    fn sorting_and_editing_keep_the_selection_in_result_order(cx: &mut TestAppContext) {
        let (_home, view, cx) = workspace(cx);
        cx.simulate_keystrokes("shift-right");
        view.update_in(cx, |s, w, cx| {
            s.command(Cmd::Reverse, w, cx);
            assert_eq!(s.selection_count(), 2);
            assert_eq!(name(s.current().unwrap()), "first.txt");
            s.command(Cmd::Sort(Sort::Rating), w, cx);
            s.command(Cmd::Rate(3), w, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert_eq!(s.selection_count(), 2);
            assert!(s.index.items.iter().all(|i| i.rating == 3));
        });
    }
}
