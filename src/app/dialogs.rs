use super::*;
use context::{menu, option};

pub(super) fn body(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(19.))
        .text_color(rgb(SOFT))
        .child(text.into())
}
pub(super) fn modal(title: &'static str, cx: &Cx) -> Div {
    col()
        .w(px(442.))
        .gap(px(15.))
        .p(px(22.))
        .rounded(px(12.))
        .shadow_lg()
        .border_1()
        .border_color(rgb(0x444650))
        .bg(rgb(BAR))
        .occlude()
        .child(
            row()
                .w_full()
                .justify_between()
                .child(bold(title, 18., TEXT))
                .child(
                    icon_btn("close-dialog", "close", "Close", false)
                        .size(px(24.))
                        .on_click(click(Cmd::Dismiss, cx)),
                ),
        )
}
pub(super) fn actions(title: &'static str, cmd: Cmd, cx: &Cx) -> Div {
    let scan = matches!(cmd, Cmd::Scan);
    let action = |button: Stateful<Div>, name: &'static str| {
        button.when(scan, |b| {
            b.role(Role::Button)
                .aria_label(name)
                .tab_index(0)
                .focus_visible(|s| s.border_color(rgb(ACCENT)))
                .debug_selector(|| format!("scan-{name}"))
        })
    };
    row()
        .mt(px(5.))
        .gap(px(9.))
        .justify_end()
        .child(
            action(button("cancel", "Cancel", "", false), "Cancel")
                .on_click(click(Cmd::Dismiss, cx)),
        )
        .child(
            action(button("confirm", title, "", true), title)
                .when(
                    matches!(
                        cmd,
                        Cmd::Remove
                            | Cmd::DeleteCollection
                            | Cmd::Searches(searches::Action::Delete(_))
                    ) || matches!(title, "Clear Notes" | "Remove Tag" | "Remove Folder"),
                    |e| e.bg(rgb(0xb2434d)).border_color(rgb(0xc94d5c)),
                )
                .on_click(click(cmd, cx)),
        )
}
#[derive(IntoElement)]
struct FieldBox(&'static str, Entity<TextField>);

impl RenderOnce for FieldBox {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        // Shared fields take on a different purpose in each sheet.
        self.1.update(cx, |field, _| field.set_label(self.0));
        let focus = self.1.focus_handle(cx);
        row()
            .id(self.0)
            .debug_selector(move || format!("field-{}", self.0))
            .w_full()
            .h(self.1.read(cx).height() + px(14.))
            .px(px(9.))
            .rounded(px(6.))
            .bg(rgb(BASE))
            .border_1()
            .border_color(rgb(if focus.is_focused(w) {
                ACCENT
            } else {
                0x474955
            }))
            .cursor_text()
            .on_click(move |_, w, cx| focus.focus(w, cx))
            .child(self.1)
    }
}

pub(super) fn field(title: &'static str, field: &Entity<TextField>) -> Div {
    col()
        .gap(px(6.))
        .child(bold(title, 12., SOFT))
        .child(FieldBox(title, field.clone()))
}
pub(super) fn note_field(title: &'static str, input: &Entity<TextField>) -> Div {
    let hint = if cfg!(target_os = "macos") {
        "Shift + Return for a new line"
    } else {
        "Shift + Enter for a new line"
    };
    col()
        .gap(px(6.))
        .child(
            row()
                .justify_between()
                .child(bold(title, 12., SOFT))
                .child(label(hint, 11.5, FAINT)),
        )
        .child(FieldBox(title, input.clone()))
}

fn check(
    title: &'static str,
    hint: &'static str,
    enabled: bool,
    toggle: fn(&mut ScanOptions),
    cx: &Cx,
) -> Stateful<Div> {
    row()
        .id(title)
        .role(Role::CheckBox)
        .aria_label(title)
        .aria_description(hint)
        .aria_toggled(enabled.into())
        .tab_index(0)
        .focus_visible(|s| s.bg(rgb(0x394c74)))
        .debug_selector(|| format!("scan-{title}"))
        .w_full()
        .items_start()
        .gap(px(11.))
        .cursor_pointer()
        .child(
            row()
                .mt(px(1.))
                .size(px(17.))
                .flex_none()
                .rounded(px(4.))
                .border_1()
                .bg(rgb(if enabled { BLUE } else { BASE }))
                .border_color(rgb(if enabled { 0x769cfe } else { 0x515361 }))
                .justify_center()
                .when(enabled, |e| e.child(glyph("check", 13., 0xffffff))),
        )
        .child(
            col()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(bold(title, 13., TEXT))
                .child(body(hint).text_size(px(12.)).line_height(px(16.))),
        )
        .on_click(cx.listener(move |s, _, _, cx| {
            if let Some(Dialog::Configure(_, opts)) = &mut s.dialog {
                toggle(opts);
                cx.notify();
            }
        }))
}

impl Workspace {
    fn scan_dialog(&self, paths: &[PathBuf], opts: ScanOptions, cx: &Cx) -> Div {
        let existing = self.index.sources.iter().find(|s| paths.contains(&s.root));
        let updating = existing.is_some();
        let batch = paths.len() > 1;
        let had_checksums = self
            .index
            .sources
            .iter()
            .any(|s| s.options.checksums && paths.contains(&s.root));
        let hint = if batch {
            "All folders will use the settings and exclusions shown above."
        } else if updating {
            "Refresh replaces the snapshot. Originals stay in place."
        } else {
            "The catalog stays on this computer. Original files stay in place."
        };
        let checksum_hint = if !opts.checksums && had_checksums {
            "Refreshing will remove previously saved checksums."
        } else if opts.checksums && opts.auto_refresh {
            "Each refresh on mount replaces the checksum baseline."
        } else if opts.checksums && had_checksums {
            "This replaces saved checksums. Verify first to check for changes."
        } else {
            "Read file contents for duplicate matching and integrity checks."
        };
        let source = row()
            .bg(rgb(PANEL))
            .px(px(11.))
            .py(px(8.))
            .rounded(px(6.))
            .gap(px(9.))
            .child(glyph("drive", 18., ACCENT))
            .child(
                label(
                    if batch {
                        format!(
                            "{} folders  ·  {}",
                            paths.len(),
                            paths
                                .iter()
                                .map(|p| p.file_name().unwrap_or(p.as_os_str()).to_string_lossy())
                                .collect::<Vec<_>>()
                                .join(", ")
                        )
                    } else {
                        paths[0].display().to_string()
                    },
                    12.,
                    TEXT,
                )
                .flex_1()
                .text_ellipsis_start(),
            );
        let title = if batch {
            "Scan multiple folders"
        } else if updating {
            "Refresh catalog"
        } else {
            "New catalog"
        };
        let panel = modal(title, cx)
            .id("scan-dialog")
            .role(Role::Dialog)
            .aria_label(title)
            .tab_group()
            .debug_selector(|| "scan-dialog".into())
            // GPUI activates focused controls on key release. Keep the Enter
            // press from also triggering the workspace's default scan action.
            .on_key_down(|e, _, cx| {
                if e.keystroke.key == "enter" {
                    cx.stop_propagation();
                }
            })
            .w(px(540.))
            .gap(px(8.))
            .p(px(16.))
            .child(source)
            .child(
                row()
                    .gap(px(12.))
                    .child(bold("Scan depth", 13., TEXT).flex_none())
                    .child(settings::scan_depth(opts, cx).flex_1()),
            )
            .child(check(
                "Save previews and metadata",
                if !batch
                    && opts.previews
                    && existing.is_some_and(|s| {
                        s.options.previews && s.options.preview_mode != opts.preview_mode
                    })
                {
                    "Changing this setting rebuilds saved previews on refresh."
                } else {
                    settings::preview_hint(opts)
                },
                opts.previews,
                |o| o.previews = !o.previews,
                cx,
            ))
            .when(opts.previews, |panel| {
                panel.child(div().pl(px(28.)).child(settings::preview_sizes(opts, cx)))
            })
            .child(
                row()
                    .gap(px(14.))
                    .child(
                        check(
                            "Browse ZIP contents",
                            "Index entries without extracting.",
                            opts.archives,
                            |o| o.archives = !o.archives,
                            cx,
                        )
                        .flex_1(),
                    )
                    .child(
                        check(
                            "Include hidden files",
                            "Scan hidden folders and dotfiles.",
                            opts.hidden,
                            |o| o.hidden = !o.hidden,
                            cx,
                        )
                        .flex_1(),
                    ),
            )
            .child(
                row()
                    .gap(px(14.))
                    .when(cfg!(target_os = "macos"), |pair| {
                        pair.child(
                            check(
                                "Finder comments",
                                "Save file comments for search.",
                                opts.finder_comments,
                                |o| o.finder_comments = !o.finder_comments,
                                cx,
                            )
                            .flex_1(),
                        )
                    })
                    .child(
                        check(
                            "Refresh on mount",
                            "Rescan when a drive returns.",
                            opts.auto_refresh,
                            |o| o.auto_refresh = !o.auto_refresh,
                            cx,
                        )
                        .flex_1(),
                    ),
            )
            .child(
                check(
                    "SHA-256 checksums",
                    checksum_hint,
                    opts.checksums,
                    |o| o.checksums = !o.checksums,
                    cx,
                )
                .when(had_checksums, |e| e.bg(rgb(0x393331)).rounded(px(5.))),
            )
            .child(field(
                "Exclude names or paths   ·   e.g.  *.tmp, Cache, build/*.log",
                &self.fields[0],
            ))
            .child(body(hint).text_size(px(12.)))
            .child(actions(
                if updating && !batch {
                    "Refresh"
                } else {
                    "Start Scan"
                },
                Cmd::Scan,
                cx,
            ));
        div().child(panel)
    }

    fn help(&self, cx: &Cx) -> Div {
        let key = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl"
        };
        let group = |title, rows: [(String, &'static str); 8]| {
            col()
                .flex_1()
                .gap(px(5.))
                .child(bold(title, 12., SOFT).mb(px(2.)))
                .children(rows.into_iter().map(|(key, text)| {
                    row()
                        .gap(px(5.))
                        .child(label(key, 12., ACCENT).w(px(108.)).flex_none())
                        .child(label(text, 12.5, TEXT).flex_1())
                }))
        };
        let browse = group(
            "BROWSE",
            [
                (format!("{key} O"), "Add catalog"),
                (format!("{key} Shift O"), "Catalog overview"),
                (format!("{key} F"), "Search"),
                (format!("{key} Shift F"), "Filters"),
                (format!("{key} 1 – 5"), "Switch views"),
                (format!("{key} R"), "Refresh catalog"),
                (
                    "Space / I".into(),
                    if cfg!(target_os = "macos") {
                        "Quick Look / Inspector"
                    } else {
                        "Gallery / Inspector"
                    },
                ),
                (format!("{key} ,"), "Settings"),
            ],
        );
        let manage = group(
            "ORGANIZE",
            [
                (format!("{key} Click"), "Toggle item"),
                ("Shift Click".into(), "Select a range"),
                (format!("{key} A"), "Select all"),
                ("0 – 5 / F".into(), "Rating / Favorite"),
                (format!("{key} T"), "Edit tags & notes"),
                (format!("{key} G"), "Collections"),
                ("Shift F10".into(), "Context menu"),
                (format!("{key} Shift E"), "Export selection"),
            ],
        );
        modal("Shortcuts & search",cx).w(px(612.)).gap(px(12.))
            .child(row().gap(px(20.)).child(browse).child(manage))
            .child(row().gap(px(5.))
                .child(label(if cfg!(target_os = "macos") { "⌘ Return" } else { "Ctrl Enter" },12.,ACCENT).w(px(108.)))
                .child(label("Full Screen Gallery",12.5,TEXT).flex_1())
                .child(label("← →",12.,ACCENT)).child(label("Browse",12.5,TEXT).mr(px(16.)))
                .child(label("Esc",12.,ACCENT)).child(label("Exit",12.5,TEXT)))
            .child(line()).child(bold("Search syntax",14.,TEXT))
            .child(body("Use quotes for phrases, minus to exclude and OR for alternatives. Click the magnifier to choose catalogs. The bookmark saves your search and its scope."))
            .child(col().gap(px(5.)).bg(rgb(PANEL)).rounded(px(6.)).p(px(11.))
                .child(label("kind:image   ext:jpg   rating:>=3   -tag:draft",13.,ACCENT))
                .child(label("name:\"final mix\"   size:>10MB   after:30d",13.,ACCENT))
                .child(label("camera:Sony   captured:>=2025-01-01   OR   width:>4000",13.,ACCENT)))
            .child(row().justify_between()
                .child(label(format!("{key} Shift P   ·   Find any action by name"),12.,SOFT))
                .child(button("help-actions","All Actions","actions",false)
                    .on_click(click(Cmd::Show(Dialog::Actions),cx))))
    }

    fn about(&self, cx: &Cx) -> Div {
        let title = col()
            .gap(px(4.))
            .child(bold("openNF", 22., TEXT))
            .child(label(
                format!("Version {}", env!("CARGO_PKG_VERSION")),
                13.,
                SOFT,
            ));
        modal("About openNF",cx)
            .child(row().gap(px(16.)).child(img("icon.svg").size(px(64.))).child(title))
            .child(body("A local catalog for your files, drives and collections. Search offline and keep originals where they are."))
            .child(line())
            .child(body("Built with Rust, GPUI and SQLite. Catalogs, previews and annotations are stored on this computer."))
            .child(button("shortcuts","Shortcuts and search","help",false)
                .on_click(click(Cmd::Show(Dialog::Help),cx)))
    }

    fn edit_group(&self, id: Option<i64>, include: bool, cx: &Cx) -> Div {
        let count = self.selection_count();
        let hint = if include {
            format!(
                "Add {} to the new collection. Files stay in place.",
                if count == 1 {
                    "the selected item".to_string()
                } else {
                    format!("{count} selected items")
                }
            )
        } else {
            "Collections group files across catalogs. Original files stay in place.".into()
        };
        modal(
            if id.is_some() {
                "Rename collection"
            } else {
                "New collection"
            },
            cx,
        )
        .child(field("Name", &self.collection_name))
        .child(body(hint))
        .child(actions(
            if id.is_some() { "Rename" } else { "Create" },
            Cmd::SaveCollection,
            cx,
        ))
    }

    pub(super) fn overlay(&self, d: Dialog, right: f32, top: f32, cx: &Cx) -> Div {
        let popup = matches!(
            d,
            Dialog::Sort
                | Dialog::Filter
                | Dialog::More
                | Dialog::Context(_)
                | Dialog::Navigation(..)
        );
        let anchor = if let Dialog::Context(pos) | Dialog::Navigation(pos, _) = d {
            Some(pos)
        } else {
            None
        };
        let x = right
            - match d {
                Dialog::Sort => 74.,
                Dialog::Filter => 41.,
                _ => 12.,
            };
        let panel = match d {
            Dialog::Configure(path, opts) => self.scan_dialog(&path, opts, cx),
            Dialog::Help => self.help(cx),
            Dialog::Metadata(c) => self.criteria_panel(c, cx),
            Dialog::Library(panel) => self.library_panel(panel, cx),
            Dialog::Searches(panel) => self.search_panel(panel, cx),
            Dialog::Verification => self.verification_panel(cx),
            Dialog::ScanReport(report) => self.scan_report_panel(report, cx),
            Dialog::Copies(review) => self.copies_panel(review, cx),
            Dialog::FinderTags(_, color, _) => self.finder_panel(color, cx),
            Dialog::CatalogDetails(id) => self.catalog_details(id, cx),
            Dialog::Overview => self.overview_panel(cx),
            Dialog::Relink(plan) => sources::relink_panel(&plan, cx),
            Dialog::RenameSource(_) => modal("Rename catalog", cx)
                .child(field("Display name", &self.collection_name))
                .child(body(
                    "Only the sidebar name changes. Leave it blank to use the folder name.",
                ))
                .child(actions("Save", Cmd::SaveCatalogName, cx)),
            Dialog::Actions => self.actions_menu(cx),
            Dialog::About => self.about(cx),
            Dialog::Settings(section) => self.settings_panel(section, cx),
            Dialog::Context(_) => self.item_menu(cx),
            Dialog::NameCollection(id, include) => self.edit_group(id, include, cx),
            Dialog::DeleteSearch(id) => {
                let name = self
                    .prefs
                    .saved
                    .iter()
                    .find(|q| q.id == id)
                    .map_or("this search", |s| s.name.as_str());
                modal("Delete saved search?", cx)
                    .child(body(format!("Remove “{name}” from your saved searches? The catalog and matching items will stay in place.")))
                    .child(actions("Delete Search", Cmd::Searches(searches::Action::Delete(id)), cx))
            }
            Dialog::DeleteCollection(id) => {
                let name = self
                    .index
                    .collections
                    .iter()
                    .find(|c| c.id == id)
                    .map_or("this collection", |c| c.name.as_str());
                modal("Delete collection?",cx).child(body(format!("Remove “{name}” from your sidebar? Its files, catalog entries, ratings and tags will remain.")))
                    .child(actions("Delete Collection",Cmd::DeleteCollection,cx))
            }
            Dialog::Organize => modal("Collections", cx)
                .child(body(if self.selection_count() > 1 {
                    "Use + to add selected items or − to remove them from a collection."
                } else {
                    "Use + to add this item or − to remove it from a collection."
                }))
                .child(self.collection_list(cx))
                .child(
                    button(
                        "create-collection",
                        "New Collection with Selection",
                        "plus",
                        false,
                    )
                    .on_click(click(Cmd::NewCollection, cx)),
                ),
            Dialog::BatchTags(remove) => self.edit_panel(Some(remove), cx),
            Dialog::Annotate(_) => self.edit_panel(None, cx),
            Dialog::ManageTag(tag, delete) => self.tag_panel(&tag, delete, cx),
            Dialog::Remove(id) => {
                let name = self
                    .index
                    .source(id)
                    .map_or("this catalog", |c| c.name.as_str());
                modal("Remove catalog?",cx)
                    .child(body(format!("Remove “{name}” from this library? Its offline index, previews, ratings, tags and notes will be deleted. Your original files will remain in place.")))
                    .child(actions("Remove Catalog",Cmd::Remove,cx))
            }
            Dialog::Sort => {
                let mut panel = menu();
                for key in Sort::ALL {
                    panel = panel.child(option(
                        key.label(),
                        "check",
                        Cmd::Sort(key),
                        key == self.sort,
                        cx,
                    ));
                }
                panel.child(line()).child(option(
                    if self.desc {
                        "Change to ascending"
                    } else {
                        "Change to descending"
                    },
                    if self.desc { "up" } else { "down" },
                    Cmd::Reverse,
                    false,
                    cx,
                ))
            }
            Dialog::Filter => self.filter_menu(cx),
            Dialog::More => self.more_menu(cx),
            Dialog::Navigation(_, target) => self.navigation_menu(target, cx),
        };
        let panel = if popup {
            div().child(
                div()
                    .id("workspace-popup")
                    .role(Role::Menu)
                    .tab_group()
                    .child(panel),
            )
        } else {
            panel
        };
        // A separate backdrop receives outside clicks without allowing them to reach the list.
        col()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .id("backdrop")
                    .occlude()
                    .when(!popup, |e| e.bg(rgba(0x05070bb0)))
                    .on_click(click(Cmd::Dismiss, cx)),
            )
            .child(if let Some(pos) = anchor {
                anchored()
                    .position(pos)
                    .snap_to_window_with_margin(px(8.))
                    .child(panel)
                    .into_any_element()
            } else if popup {
                anchored()
                    .anchor(Anchor::TopRight)
                    .position(point(px(x), px(top)))
                    .snap_to_window_with_margin(px(8.))
                    .child(panel)
                    .into_any_element()
            } else {
                panel.into_any_element()
            })
    }
}
