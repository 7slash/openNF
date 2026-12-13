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
        .h(px(30.))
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
fn body(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(19.))
        .text_color(rgb(SOFT))
        .child(text.into())
}
fn modal(title: &'static str, cx: &Cx) -> Div {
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
fn actions(title: &'static str, cmd: Cmd, cx: &Cx) -> Div {
    row()
        .mt(px(5.))
        .gap(px(9.))
        .justify_end()
        .child(button("cancel", "Cancel", "", false).on_click(click(Cmd::Dismiss, cx)))
        .child(
            button("confirm", title, "", true)
                .when(matches!(cmd, Cmd::Remove), |e| {
                    e.bg(rgb(0xb2434d)).border_color(rgb(0xc94d5c))
                })
                .on_click(click(cmd, cx)),
        )
}
fn field(title: &'static str, field: &Entity<TextField>) -> Div {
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
                .child(body(hint).text_size(px(12.))),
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
        let updating = self.index.sources.iter().any(|s| paths.contains(&s.root));
        let batch = paths.len() > 1;
        let mut levels = row().gap(px(4.)).p(px(3.)).bg(rgb(BASE)).rounded(px(6.));
        for (level, title) in [
            (Some(1), "Top level"),
            (Some(2), "2 levels"),
            (Some(5), "5 levels"),
            (None, "All levels"),
        ] {
            let on = opts.max_depth == level;
            levels = levels.child(
                row()
                    .id(title)
                    .h(px(26.))
                    .flex_1()
                    .justify_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .when(on, |e| e.bg(rgb(0x3c455b)))
                    .hover(|s| s.bg(rgb(0x3a404d)))
                    .child(label(title, 12., if on { 0xd5e2ff } else { SOFT }))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(Dialog::Configure(_, opts)) = &mut s.dialog {
                            opts.max_depth = level;
                            cx.notify();
                        }
                    })),
            );
        }
        let hint = if batch {
            "One catalog per folder. These options also apply to refreshes. Removed or excluded paths lose their annotations."
        } else if updating {
            "Refresh replaces the snapshot. Removed or excluded paths lose their annotations."
        } else {
            "The catalog stays on this computer. Original files stay in place."
        };
        let source = row()
            .bg(rgb(PANEL))
            .p(px(11.))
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
        modal(
            if batch {
                "Scan multiple folders"
            } else if updating {
                "Refresh catalog"
            } else {
                "New catalog"
            },
            cx,
        )
        .child(source)
        .child(
            col()
                .gap(px(7.))
                .child(bold("Scan depth", 12., SOFT))
                .child(levels),
        )
        .child(check(
            "Save previews and metadata",
            "Cache thumbnails, tags and short text excerpts.",
            opts.previews,
            |o| o.previews = !o.previews,
            cx,
        ))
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
        .child(line())
        .child(body(hint).text_size(px(12.)))
        .child(actions(
            if updating && !batch {
                "Refresh"
            } else {
                "Start Scan"
            },
            Cmd::Scan,
            cx,
        ))
    }

    fn filter_menu(&self, cx: &Cx) -> Div {
        let mut m = menu();
        if self.source().is_some() {
            m = m
                .child(option(
                    "Include subfolders",
                    "folder",
                    Cmd::Recursive,
                    self.loc.recursive,
                    cx,
                ))
                .child(
                    label("Search always includes subfolders", 11., FAINT)
                        .px(px(8.))
                        .pb(px(6.)),
                )
                .child(line());
        }
        for (title, key, term) in [
            ("Favorites", "heart", "is:favorite"),
            ("Rated 4 or higher", "star", "rating:>=4"),
            ("Larger than 100 MB", "drive", "size:>100MB"),
            ("Online", "drive", "is:online"),
            ("Offline", "drive", "is:offline"),
            ("Inside archives", "archive", "is:archived"),
        ] {
            let on = self.loc.search.split_whitespace().any(|t| t == term);
            m = m.child(option(title, key, Cmd::Filter(term), on, cx));
        }
        m.child(line())
            .child(option(
                "Clear search & filters",
                "close",
                Cmd::Clear,
                false,
                cx,
            ))
            .child(option(
                "More search options",
                "help",
                Cmd::Show(Dialog::Help),
                false,
                cx,
            ))
    }

    fn help(&self, cx: &Cx) -> Div {
        let modifier = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl +"
        };
        let mut panel = modal("Shortcuts & search", cx).w(px(495.));
        let mut shortcuts = col().gap(px(6.));
        for (key, desc) in [
            (format!("{modifier} O"), "Add a folder or volume"),
            (format!("{modifier} F"), "Search the current view"),
            (
                format!("{modifier} 1 – 5"),
                "Grid, List, Details, Columns, Gallery",
            ),
            (format!("{modifier} R"), "Refresh the current catalog"),
            ("Arrows  /  Enter".into(), "Select and open items"),
            ("Space  /  I".into(), "Toggle gallery or inspector"),
            ("0 – 5  /  F".into(), "Set rating or toggle favorite"),
            (format!("{modifier} C"), "Copy the selected path"),
        ] {
            shortcuts = shortcuts.child(
                row()
                    .child(label(key, 12., ACCENT).w(px(145.)))
                    .child(label(desc, 13., TEXT)),
            );
        }
        panel=panel.child(shortcuts).child(line()).child(bold("Search syntax",14.,TEXT))
            .child(body("Combine words in any order. Use quotes for phrases and a minus sign to exclude terms. Searches include subfolders."))
            .child(col().gap(px(5.)).child(label("kind:image   ext:jpg   rating:>=3   -tag:draft",13.,ACCENT))
                .child(label("name:\"final mix\"   size:>10MB   after:2024-01-01",13.,ACCENT))
                .child(label("catalog:Studio   path:Photos   is:offline",13.,ACCENT)))
            .child(body("Use the bookmark in the search bar to save a search across all catalogs. Click it again to remove the search."));
        panel
    }

    pub(super) fn overlay(&self, d: Dialog, right: f32, cx: &Cx) -> Div {
        let popup = matches!(d, Dialog::Sort | Dialog::Filter | Dialog::More);
        let x = right
            + match d {
                Dialog::Sort => 74.,
                Dialog::Filter => 41.,
                _ => 12.,
            };
        let panel = match d {
            Dialog::Configure(path, opts) => self.scan_dialog(&path, opts, cx),
            Dialog::Help => self.help(cx),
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
            Dialog::More => {
                let mut panel = menu().child(option("Add catalog…", "plus", Cmd::New, false, cx));
                if let Some(source) = self.source() {
                    panel = panel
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
                if self.current().is_some() {
                    panel = panel
                        .child(line())
                        .child(option("Edit tags & notes", "edit", Cmd::Edit, false, cx))
                        .child(option("Copy path", "copy", Cmd::Copy, false, cx))
                        .child(option(
                            "Export results as CSV…",
                            "export",
                            Cmd::Export,
                            false,
                            cx,
                        ));
                }
                panel.child(line()).child(option(
                    "Shortcuts & search",
                    "help",
                    Cmd::Show(Dialog::Help),
                    false,
                    cx,
                ))
            }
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
            .child(panel.when(popup, |e| e.absolute().right(px(x)).top(px(94.))))
    }
}
