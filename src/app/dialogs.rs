use super::*;

fn option(
    title: &'static str,
    key: &'static str,
    cmd: Cmd,
    checked: bool,
    cx: &Cx,
) -> Stateful<Div> {
    row()
        .id(title)
        .w_full()
        .gap(px(9.))
        .px(px(9.))
        .h(px(29.))
        .rounded(px(5.))
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x393c46)))
        .on_click(click(cmd, cx))
        .child(
            glyph(key, 15., if checked { ACCENT } else { SOFT })
                .when(key == "check" && !checked, |e| e.opacity(0.)),
        )
        .child(label(title, 12.5, if checked { ACCENT } else { TEXT }).flex_1())
        .when(checked && key != "check", |e| {
            e.child(glyph("check", 14., ACCENT))
        })
}
fn menu() -> Div {
    col()
        .w(px(231.))
        .p(px(5.))
        .bg(rgb(0x292b32))
        .border_1()
        .border_color(rgb(0x42444f))
        .shadow_lg()
        .rounded(px(9.))
        .occlude()
}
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
                .when(matches!(cmd, Cmd::Remove | Cmd::DeleteCollection), |e| {
                    e.bg(rgb(0xb2434d)).border_color(rgb(0xc94d5c))
                })
                .on_click(click(cmd, cx)),
        )
}
pub(super) fn field(title: &'static str, field: &Entity<TextField>) -> Div {
    col().gap(px(7.)).child(bold(title, 12., SOFT)).child(
        row()
            .w_full()
            .h(px(36.))
            .px(px(9.))
            .rounded(px(6.))
            .bg(rgb(BASE))
            .border_1()
            .border_color(rgb(0x474955))
            .child(field.clone()),
    )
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
        let hint = if opts.checksums && opts.auto_refresh {
            "Each refresh on mount will replace the saved checksum baseline."
        } else if batch {
            "All selected folders will use these options, including exclusions."
        } else if updating {
            "Refresh updates this snapshot and its checksum baseline."
        } else {
            "The catalog stays on this computer. Original files stay in place."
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
            .child(check(
                "Browse ZIP contents",
                "Index names and sizes without extracting files.",
                opts.archives,
                |o| o.archives = !o.archives,
                cx,
            ))
            .child(check(
                "Include hidden files",
                "Also scan hidden folders and dotfiles.",
                opts.hidden,
                |o| o.hidden = !o.hidden,
                cx,
            ))
            .child(check(
                "SHA-256 checksums",
                "Read file contents for duplicate matching and integrity checks.",
                opts.checksums,
                |o| o.checksums = !o.checksums,
                cx,
            ))
            .child(check(
                "Refresh on mount",
                "Automatically rescan recognized drives while openNF is running.",
                opts.auto_refresh,
                |o| o.auto_refresh = !o.auto_refresh,
                cx,
            ))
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
        let group = |title, rows: [(String, &'static str); 7]| {
            col()
                .flex_1()
                .gap(px(7.))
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
                (format!("{key} T"), "Edit tags"),
                (format!("{key} G"), "Collections"),
                (format!("{key} Shift E"), "Export selection"),
            ],
        );
        modal("Shortcuts & search",cx).w(px(612.))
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

    fn navigation_menu(&self, more: bool, cx: &Cx) -> Div {
        let mut panel = menu();
        if more {
            panel = panel
                .child(option("Add catalog…", "plus", Cmd::New, false, cx))
                .child(option(
                    "Refresh all online",
                    "refresh",
                    Cmd::RefreshAll,
                    false,
                    cx,
                ));
        }
        if let Scope::Collection(id) = self.loc.scope {
            panel = panel
                .child(option(
                    "Rename collection…",
                    "edit",
                    Cmd::NameCollection(id),
                    false,
                    cx,
                ))
                .child(option(
                    "Delete collection…",
                    "trash",
                    Cmd::Show(Dialog::DeleteCollection(id)),
                    false,
                    cx,
                ));
        }
        if let Some(source) = self.source() {
            panel = panel
                .child(option(
                    "Catalog information…",
                    "drive",
                    Cmd::CatalogInfo,
                    false,
                    cx,
                ))
                .child(option(
                    "Organize catalog…",
                    "folder",
                    Cmd::Library(library::Action::Card),
                    false,
                    cx,
                ))
                .child(option(
                    "Verify checksums…",
                    "search",
                    Cmd::Verify,
                    false,
                    cx,
                ))
                .child(option(
                    "Rename catalog…",
                    "edit",
                    Cmd::RenameCatalog,
                    false,
                    cx,
                ))
                .child(option(
                    "Reconnect catalog…",
                    "folder",
                    Cmd::RelinkCatalog,
                    false,
                    cx,
                ))
                .child(option(
                    "Refresh catalog…",
                    "refresh",
                    Cmd::Refresh,
                    false,
                    cx,
                ))
                .child(option(
                    "Remove catalog…",
                    "trash",
                    Cmd::Show(Dialog::Remove(source.id)),
                    false,
                    cx,
                ));
        }
        if !more {
            return panel;
        }
        if self.current().is_some() {
            let multiple = self.selection_count() > 1;
            panel = panel
                .child(line())
                .child(option(
                    if multiple {
                        "Edit tags…"
                    } else {
                        "Edit tags and note…"
                    },
                    "edit",
                    Cmd::Edit,
                    false,
                    cx,
                ))
                .child(option(
                    if multiple { "Copy paths" } else { "Copy path" },
                    "copy",
                    Cmd::Copy,
                    false,
                    cx,
                ))
                .child(option(
                    "Export results as CSV…",
                    "export",
                    Cmd::Export,
                    false,
                    cx,
                ));
        }
        panel
            .child(line())
            .child(option(
                "All actions…",
                "actions",
                Cmd::Show(Dialog::Actions),
                false,
                cx,
            ))
            .child(option("Settings…", "settings", Cmd::Settings, false, cx))
            .child(option(
                "Shortcuts & search",
                "help",
                Cmd::Show(Dialog::Help),
                false,
                cx,
            ))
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

    fn batch_tags(&self, remove: bool, cx: &Cx) -> Div {
        let hint = format!(
            "Update {} selected items. Other tags and individual notes are preserved.",
            self.selection_count()
        );
        modal("Edit tags", cx)
            .child(body(hint))
            .child(
                row()
                    .gap(px(6.))
                    .child(
                        button("add-tags", "Add tags", "plus", !remove)
                            .on_click(click(Cmd::BatchTags(false), cx)),
                    )
                    .child(
                        button("remove-tags", "Remove tags", "minus", remove)
                            .on_click(click(Cmd::BatchTags(true), cx)),
                    ),
            )
            .child(field("Tags", &self.tag))
            .child(actions("Apply", Cmd::Save, cx))
    }

    fn item_menu(&self, cx: &Cx) -> Div {
        let count = self.selection_count();
        let mut m = menu();
        if let Some(item) = self.current()
            && count == 1
        {
            if self.index.container(item) || !item.archived {
                m = m.child(option(
                    if self.index.container(item) {
                        "Browse"
                    } else {
                        "Open"
                    },
                    "open",
                    Cmd::Open,
                    false,
                    cx,
                ));
            }
            if self.presentable(item) {
                m = m.child(option(
                    "Full Screen Gallery",
                    "fullscreen",
                    Cmd::FullScreenGallery,
                    false,
                    cx,
                ));
            }
            if !item.archived {
                if cfg!(target_os = "macos") {
                    m = m
                        .child(option("Quick Look", "gallery", Cmd::QuickLook, false, cx))
                        .child(option("Open With…", "open", Cmd::OpenWith, false, cx))
                        .child(option(
                            "Finder tags and color…",
                            "tag",
                            Cmd::FinderTags,
                            false,
                            cx,
                        ));
                }
                m = m.child(option("Reveal original", "folder", Cmd::Reveal, false, cx));
            }
            m = m.child(option("Show in catalog", "drive", Cmd::Locate, false, cx));
        } else {
            m = m.child(
                bold(format!("{count} items selected"), 12., SOFT)
                    .px(px(9.))
                    .py(px(7.)),
            );
        }
        m = m
            .child(line())
            .child(option(
                if count > 1 {
                    "Edit tags…"
                } else {
                    "Edit tags and note…"
                },
                "edit",
                Cmd::Edit,
                false,
                cx,
            ))
            .child(option(
                if count == 1 && self.current().is_some_and(|i| i.favorite) {
                    "Remove from favorites"
                } else if count > 1 {
                    "Toggle favorites"
                } else {
                    "Mark as favorite"
                },
                "heart",
                Cmd::Favorite,
                false,
                cx,
            ))
            .child(option(
                "Add to collection…",
                "collection",
                Cmd::Organize,
                false,
                cx,
            ));
        if let Scope::Collection(id) = self.loc.scope {
            m = m.child(option(
                "Remove from collection",
                "minus",
                Cmd::Membership(id, false),
                false,
                cx,
            ));
        }
        let mut ratings = row().px(px(8.)).py(px(4.)).gap(px(3.));
        for i in 1..=5u8 {
            let on = count == 1 && self.current().is_some_and(|item| item.rating >= i);
            ratings = ratings.child(
                icon_btn(
                    ("pick-rating", i as usize),
                    if on { "rated" } else { "star" },
                    format!("Rate {i}"),
                    on,
                )
                .on_click(click(Cmd::Rate(i), cx)),
            );
        }
        m.child(
            ratings.child(
                icon_btn("clear-rating", "close", "Clear rating", false)
                    .on_click(click(Cmd::Rate(0), cx)),
            ),
        )
        .child(line())
        .child(option(
            if count > 1 { "Copy paths" } else { "Copy path" },
            "copy",
            Cmd::Copy,
            false,
            cx,
        ))
        .child(option(
            "Export selection as CSV…",
            "export",
            Cmd::ExportSelection,
            false,
            cx,
        ))
    }

    pub(super) fn overlay(&self, d: Dialog, right: f32, cx: &Cx) -> Div {
        let popup = matches!(
            d,
            Dialog::Sort
                | Dialog::Filter
                | Dialog::More
                | Dialog::Context(_)
                | Dialog::Navigation(_)
        );
        let anchor = if let Dialog::Context(pos) | Dialog::Navigation(pos) = d {
            Some(pos)
        } else {
            None
        };
        let x = right
            + match d {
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
            Dialog::FinderTags(_, color, _) => self.finder_panel(color, cx),
            Dialog::CatalogDetails => self.catalog_details(cx),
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
            Dialog::BatchTags(remove) => self.batch_tags(remove, cx),
            Dialog::Annotate(_) => modal("Edit tags & notes", cx)
                .child(field("Tags", &self.tag))
                .child(field("Note", &self.note))
                .child(actions("Save", Cmd::Save, cx)),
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
            Dialog::More => self.navigation_menu(true, cx),
            Dialog::Navigation(_) => self.navigation_menu(false, cx),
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
            } else {
                panel
                    .when(popup, |e| e.absolute().right(px(x)).top(px(94.)))
                    .into_any_element()
            })
    }
}
