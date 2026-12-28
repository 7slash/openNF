use super::*;

const FOOTER_HEIGHT: f32 = 32.;

// Some Wayland compositors leave the resize handles to the client.
fn resize_areas() -> impl Iterator<Item = Div> {
    use ResizeEdge::*;
    [
        Left,
        Right,
        Top,
        Bottom,
        TopLeft,
        TopRight,
        BottomLeft,
        BottomRight,
    ]
    .into_iter()
    .map(|edge| {
        let e = div()
            .absolute()
            .occlude()
            .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                cx.stop_propagation();
                w.start_window_resize(edge);
            });
        match edge {
            Top | Bottom => e.w_full().h(px(4.)).cursor(CursorStyle::ResizeUpDown),
            Left | Right => e.h_full().w(px(4.)).cursor(CursorStyle::ResizeLeftRight),
            TopLeft | BottomRight => e.size(px(9.)).cursor(CursorStyle::ResizeUpLeftDownRight),
            TopRight | BottomLeft => e.size(px(9.)).cursor(CursorStyle::ResizeUpRightDownLeft),
        }
        .when(matches!(edge, Top | TopLeft | TopRight), |e| e.top_0())
        .when(matches!(edge, Bottom | BottomLeft | BottomRight), |e| {
            e.bottom_0()
        })
        .when(matches!(edge, Left | TopLeft | BottomLeft), |e| e.left_0())
        .when(matches!(edge, Right | TopRight | BottomRight), |e| {
            e.right_0()
        })
    })
}

pub(super) fn nav(
    id: impl Into<ElementId>,
    icon: &'static str,
    title: String,
    color: u32,
    active: bool,
) -> Stateful<Div> {
    row()
        .id(id)
        .px(px(10.))
        .gap(px(10.))
        .h(px(31.))
        .flex_none()
        .rounded(px(6.))
        .cursor_pointer()
        .when(active, |e| e.bg(rgb(ACTIVE)))
        .hover(move |e| e.bg(rgb(if active { 0x334361 } else { 0x2b2d34 })))
        .child(glyph(icon, 16., if active { ACCENT } else { color }))
        .child(label(title, 13., if active { 0xd8e3ff } else { 0xcdcfd9 }).flex_1())
}

impl Workspace {
    fn title(&self) -> String {
        self.scope_title(&self.loc.scope)
    }
    pub(super) fn scope_title(&self, scope: &Scope) -> String {
        match scope {
            Scope::VerifiedCopies => "Verified Duplicates".into(),
            Scope::Catalogs(ids) => {
                // Preserve the original saved scope for editing and the
                // bookmark indicator, but only count live catalogs here.
                let mut catalogs = ids.iter().filter_map(|&id| self.index.source(id));
                let Some(first) = catalogs.next() else {
                    return "Missing catalog".into();
                };
                match catalogs.count() {
                    0 => first.name.clone(),
                    n => format!("{} catalogs", n + 1),
                }
            }
            Scope::All => "All Items".into(),
            Scope::Favorites => "Favorites".into(),
            Scope::Recent => "Recent Files".into(),
            Scope::Copies => "Possible Duplicates".into(),
            Scope::Collection(id) => self
                .index
                .collections
                .iter()
                .find(|c| c.id == *id)
                .map_or_else(|| "Collection".into(), |c| c.name.clone()),
            Scope::Tag(t) => t.clone(),
            Scope::Kind(k) => kind_style(*k).1.to_owned(),
            Scope::Folder(id, path) => path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .or_else(|| self.index.source(*id).map(|s| s.name.clone()))
                .unwrap_or_default(),
        }
    }
    fn toolbar(&self, sidebar_width: f32, client: bool, window: &Window, cx: &Cx) -> Div {
        let is_mac = cfg!(target_os = "macos");
        let drag_area = || {
            let area = row().h_full();
            if cfg!(windows) {
                return area.window_control_area(WindowControlArea::Drag);
            }
            area.when(is_mac || client, |e| {
                e.on_mouse_down(MouseButton::Left, |event, window, _| {
                    if event.click_count == 2 {
                        window.zoom_window();
                    } else {
                        window.start_window_move();
                    }
                })
            })
        };
        let active = self.search.focus_handle(cx).is_focused(window);
        let search = row()
            .id("search-bar")
            .w(relative(0.44))
            .max_w(px(510.))
            .min_w(px(150.))
            .h(px(32.))
            .rounded(px(7.))
            .bg(rgb(0x18191e))
            .px(px(10.))
            .gap(px(9.))
            .border_1()
            .border_color(rgb(if active { 0x6386d9 } else { 0x3b3d46 }))
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, w, cx| s.search.focus_handle(cx).focus(w, cx)),
            )
            .child(
                icon_btn(
                    "scope-picker-button",
                    "search",
                    "Choose catalogs to search",
                    matches!(self.loc.scope, Scope::Catalogs(_)),
                )
                .size(px(23.))
                .debug_selector(|| "scope-picker-button".into())
                .on_click(click(Cmd::Searches(searches::Action::Choose), cx)),
            )
            .child(div().min_w_0().flex_1().child(self.search.clone()))
            .when(self.loc.search.is_empty(), |e| {
                e.child(label(if is_mac { "⌘ F" } else { "Ctrl F" }, 11., FAINT).flex_none())
            })
            .when(!self.loc.search.is_empty(), |e| {
                e.child(
                    icon_btn(
                        "save-search",
                        "bookmark",
                        "Save or edit this search",
                        self.prefs.saved_here(&self.loc).is_some(),
                    )
                    .debug_selector(|| "save-search".into())
                    .size(px(23.))
                    .on_click(click(Cmd::Bookmark, cx)),
                )
                .child(
                    icon_btn("clear", "close", "Clear search", false)
                        .size(px(22.))
                        .on_click(click(Cmd::Clear, cx)),
                )
            });
        // Keep the toggle clear of the macOS window controls when collapsed.
        let left = row()
            .flex_none()
            .h_full()
            .w(px(sidebar_width.max(if is_mac { 124. } else { 52. })))
            .mr(px(5.))
            .child(drag_area().flex_1())
            .child(
                icon_btn("sidebar", "sidebar", "Toggle sidebar", false)
                    .debug_selector(|| "sidebar-toggle".into())
                    .on_click(click(Cmd::Sidebar, cx)),
            )
            .child(
                rule()
                    .ml(px(8.))
                    .mr_0()
                    .debug_selector(|| "sidebar-divider".into()),
            );
        let mut bar = row()
            .flex_none()
            .bg(rgb(BAR))
            .border_b_1()
            .border_color(rgb(0x111215))
            .h(px(54.))
            .pr(px(14.))
            .gap(px(3.))
            .child(left);
        for (key, tip, cmd, on) in [
            ("prev", "Back", Cmd::Back, !self.past.is_empty()),
            ("next", "Forward", Cmd::Forward, !self.next.is_empty()),
        ] {
            bar = bar.child(
                icon_btn(key, key, tip, false)
                    .when(!on, |e| e.opacity(0.35).cursor_default())
                    .when(on, |e| e.on_click(click(cmd, cx))),
            );
        }
        bar.child(drag_area().flex_1())
            .child(search)
            .child(drag_area().flex_1())
            .child(button("add", "Add Catalog", "plus", true).on_click(click(Cmd::New, cx)))
            .child(rule())
            .child(
                icon_btn(
                    "inspector",
                    "inspector",
                    "Toggle inspector",
                    self.inspector && !self.index.sources.is_empty(),
                )
                .on_click(click(Cmd::Inspector, cx)),
            )
            .when(client, |bar| {
                bar.child(rule())
                    .child(
                        icon_btn("minimize", "minus", "Minimize", false)
                            .when(cfg!(windows), |e| {
                                e.window_control_area(WindowControlArea::Min)
                            })
                            .on_click(|_, w, _| w.minimize_window()),
                    )
                    .child(
                        icon_btn("maximize", "maximize", "Maximize or restore", false)
                            .when(cfg!(windows), |e| {
                                e.window_control_area(WindowControlArea::Max)
                            })
                            .on_click(|_, w, _| w.zoom_window()),
                    )
                    .child(
                        icon_btn("close", "close", "Close window", false)
                            .when(cfg!(windows), |e| {
                                e.window_control_area(WindowControlArea::Close)
                            })
                            .on_click(cx.listener(|s, _, w, cx| {
                                if s.ready_to_close(cx) {
                                    w.remove_window()
                                }
                            })),
                    )
            })
    }
    fn stack_browser_controls(&self, width: f32) -> bool {
        width < 490.
            && !matches!(
                self.loc.scope,
                Scope::All | Scope::Favorites | Scope::Recent | Scope::Kind(_)
            )
    }
    fn browser_top(&self, width: f32, cx: &Cx) -> Div {
        let n_filters = self.filter_count();
        let stacked = self.stack_browser_controls(width);
        let mut title = row().flex_1().min_w_0().gap(px(7.));
        if let Scope::Folder(id, path) = &self.loc.scope
            && !path.as_os_str().is_empty()
        {
            title = title.child(
                icon_btn("parent", "back", "Enclosing folder", false).on_click(click(Cmd::Up, cx)),
            );
            if width > 665.
                && let Some(s) = self.index.source(*id)
            {
                let root = Scope::Folder(*id, PathBuf::new());
                let cmd =
                    match path.components().next().and_then(|part| {
                        self.index.container_item(*id, Path::new(part.as_os_str()))
                    }) {
                        Some(folder) => Cmd::ShowInFolder(folder.id, root),
                        None => Cmd::Scope(root),
                    };
                title = title
                    .child(
                        label(s.name.clone(), 13., SOFT)
                            .id("crumb")
                            .max_w(px(130.))
                            .cursor_pointer()
                            .hover(|e| e.text_color(rgb(ACCENT)))
                            .on_click(click(cmd, cx)),
                    )
                    .child(glyph("next", 12., FAINT));
            }
        }
        let current_title = self.title();
        let target = match &self.loc.scope {
            Scope::Folder(id, path) if !path.as_os_str().is_empty() => {
                Some(context::Target::Breadcrumb(*id, path.clone()))
            }
            Scope::Folder(id, _) => Some(context::Target::Catalog(*id)),
            Scope::Tag(tag) => Some(context::Target::Tag(tag.clone())),
            Scope::Collection(id) => Some(context::Target::Collection(*id)),
            _ => None,
        };
        let tip = match &self.loc.scope {
            Scope::Folder(id, path) if let Some(s) = self.index.source(*id) => {
                shell_path(s.root.join(path)).display().to_string()
            }
            _ => current_title.clone(),
        };
        title = title.child(
            row()
                .id("scope-title")
                .debug_selector(|| "scope-title".into())
                .min_w_0()
                .gap(px(4.))
                .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
                .child(
                    bold(current_title.clone(), 15., TEXT)
                        .min_w_0()
                        .text_ellipsis_middle(),
                )
                .when_some(target, |e, target| {
                    e.cursor_pointer()
                        .role(Role::Button)
                        .aria_label(format!("{current_title} menu"))
                        .hover(|e| e.bg(rgb(LINE)))
                        .rounded(px(4.))
                        .on_mouse_down(MouseButton::Right, context::popup(target.clone(), cx))
                        .on_click(cx.listener(move |s, event: &ClickEvent, w, cx| {
                            s.command(
                                Cmd::Show(Dialog::Navigation(event.position(), target.clone())),
                                w,
                                cx,
                            );
                        }))
                        .child(glyph("down", 11., SOFT))
                }),
        );
        if let Some(source) = self.source() {
            if stacked {
                title = title.child(div().flex_1());
            }
            let online = self.index.online.contains(&source.id);
            title = title.child(if online {
                icon_btn("refresh", "refresh", "Refresh catalog", false)
                    .on_click(click(Cmd::Refresh, cx))
            } else {
                icon_btn("relink", "drive", "Offline · Reconnect catalog", false)
                    .on_click(click(Cmd::RelinkCatalog, cx))
            });
        }
        let mut modes = row()
            .flex_none()
            .gap(px(1.))
            .p(px(2.))
            .rounded(px(7.))
            .bg(rgb(0x15161a));
        for (i, m) in Mode::ALL.into_iter().enumerate() {
            let tip = format!(
                "{}   {}{}",
                m.title(),
                if cfg!(target_os = "macos") {
                    "⌘"
                } else {
                    "Ctrl+"
                },
                i + 1
            );
            modes = modes.child(
                icon_btn(m.icon(), m.icon(), tip, self.mode == m)
                    .h(px(25.))
                    .w(px(if width < 540. && !stacked { 24. } else { 30. }))
                    .on_click(click(Cmd::Mode(m), cx)),
            );
        }
        let sort = if width > 645. {
            row()
                .id("sort")
                .h(px(28.))
                .px(px(8.))
                .gap(px(7.))
                .rounded(px(5.))
                .cursor_pointer()
                .hover(|e| e.bg(rgb(LINE)))
                .child(glyph("sort", 15., SOFT))
                .child(label(self.sort.label(), 12., SOFT))
                .child(glyph(if self.desc { "down" } else { "up" }, 12., FAINT))
        } else {
            icon_btn("sort", "sort", "Sort items", false)
        };
        let controls = row()
            .flex_none()
            .gap(px(5.))
            .when(stacked, |e| e.w_full())
            .child(modes)
            .child(if stacked { div().flex_1() } else { rule() })
            .child(sort.on_click(click(Cmd::Show(Dialog::Sort), cx)))
            .child(
                row()
                    .id("filters")
                    .debug_selector(|| "filters".into())
                    .cursor_pointer()
                    .flex_none()
                    .px(px(7.))
                    .h(px(28.))
                    .gap(px(5.))
                    .rounded(px(5.))
                    .when(n_filters > 0, |e| e.bg(rgb(ACTIVE)))
                    .hover(|e| e.bg(rgb(LINE)))
                    .child(glyph(
                        "filter",
                        15.,
                        if n_filters > 0 { ACCENT } else { SOFT },
                    ))
                    .when(width >= 645. || stacked, |e| {
                        e.child(label("Filter", 12., SOFT))
                    })
                    .when(n_filters > 0, |e| {
                        e.child(bold(n_filters.to_string(), 12., ACCENT))
                    })
                    .on_click(click(Cmd::Show(Dialog::Filter), cx)),
            )
            .child(
                icon_btn("more", "more", "Catalog options and export", false)
                    .on_click(click(Cmd::Show(Dialog::More), cx)),
            );
        row()
            .w_full()
            .flex_none()
            .h(px(if stacked { 78. } else { 49. }))
            .pl(px(17.))
            .pr(px(12.))
            .gap(px(5.))
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(0x121317))
            .when(stacked, |e| e.flex_col().py(px(6.)).items_start())
            .child(title.when(stacked, |e| e.w_full()))
            .child(controls)
    }
    fn footer(&self, sidebar_width: f32, cx: &Cx) -> Div {
        let mut bar = row()
            .h(px(FOOTER_HEIGHT))
            .flex_none()
            .bg(rgb(PANEL))
            .border_t_1()
            .border_color(rgb(LINE))
            .px(px(16.))
            .gap(px(9.));
        let n = self.index.sources.len();
        bar = bar.child(
            row()
                .id("catalog-overview")
                .debug_selector(|| "catalog-overview".into())
                .role(Role::Button)
                .aria_label("Catalog overview")
                .tooltip(|_, cx| {
                    cx.new(|_| Tip("Catalog overview · Search drives and storage locations".into()))
                        .into()
                })
                .on_click(click(Cmd::Overview, cx))
                .h(px(25.))
                .rounded(px(5.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(LINE)))
                .when(self.sidebar, |v| v.w(px(sidebar_width - 16.)))
                .gap(px(8.))
                .child(dot(if self.index.online.is_empty() {
                    FAINT
                } else {
                    GOOD
                }))
                .child(label(
                    match n {
                        0 => "No catalogs".into(),
                        1 if self.index.online.is_empty() => "1 catalog offline".into(),
                        1 => "1 catalog online".into(),
                        _ => format!("{} of {n} catalogs online", self.index.online.len()),
                    },
                    11.5,
                    SOFT,
                ))
                .child(glyph("next", 12., FAINT)),
        );
        if let Some(p) = &self.progress {
            let (n, path) = p.status.clone();
            let cancelling = p.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed));
            return bar
                .child(
                    bold(
                        if cancelling {
                            "Canceling…".into()
                        } else {
                            format!(
                                "{}  ·  {n} {}",
                                p.verb,
                                match (matches!(self.transfer, settings::Transfer::Copying), n) {
                                    (true, 1) => "preview",
                                    (true, _) => "previews",
                                    (false, 1) => "item",
                                    (false, _) => "items",
                                }
                            )
                        },
                        12.,
                        ACCENT,
                    )
                    .flex_none(),
                )
                .child(label(path, 12., SOFT).flex_1().text_ellipsis_start())
                .when(p.cancel.is_some(), |e| {
                    e.child(
                        icon_btn("cancel-scan", "close", "Cancel task", false)
                            .on_click(click(Cmd::Cancel, cx)),
                    )
                });
        }
        if let Some(report) = &self.last_scan {
            bar = bar.child(
                icon_btn("scan-report", "list", "Last scan report", false)
                    .debug_selector(|| "scan-report".into())
                    .when(report.attention(), |e| e.child(dot(GOLD).size(px(5.))))
                    .on_click(click(Cmd::ScanReport(None), cx)),
            );
        }
        if self.verification.is_some() {
            bar = bar.child(
                icon_btn("last-report", "check", "Last checksum report", false)
                    .on_click(click(Cmd::Show(Dialog::Verification), cx)),
            );
        }
        let count = self.results.len();
        if self.history.busy || self.loading || self.query.is_some() {
            bar = bar.child(label(
                if self.history.busy {
                    "Saving changes…"
                } else if self.query.is_some() {
                    "Searching…"
                } else {
                    "Loading…"
                },
                11.5,
                ACCENT,
            ));
        }
        let selected = self.selection_count();
        if selected > 1 {
            let mut text = if selected == count {
                format!("All {count} selected")
            } else {
                format!("{selected} of {count} selected")
            };
            if let Some(summary) = self.summary() {
                text.push_str(&format!("  ·  {}", byte_size(summary.bytes)));
            }
            let total = format!("{count} items  ·  {} total", byte_size(self.bytes));
            bar = bar.child(
                bold(text, 11.5, ACCENT)
                    .id("selection-total")
                    .tooltip(move |_, cx| cx.new(|_| Tip(total.clone())).into()),
            );
        } else {
            bar = bar
                .child(label(
                    format!("{count} item{}", if count == 1 { "" } else { "s" }),
                    11.5,
                    SOFT,
                ))
                .child(dot(FAINT).size(px(3.)))
                .child(label(byte_size(self.bytes), 11.5, SOFT));
        }
        if let Some(c) = self.source() {
            bar = bar
                .child(rule())
                .child(label(
                    format!("Scanned {}", date(c.scanned, true)),
                    11.5,
                    FAINT,
                ))
                .when(c.skipped > 0, |e| {
                    e.child(
                        label(format!("{} skipped", c.skipped), 11.5, GOLD)
                            .id("footer-skipped")
                            .role(Role::Button)
                            .aria_label("Show skipped entries")
                            .cursor_pointer()
                            .hover(|e| e.underline())
                            .on_click(click(Cmd::ScanReport(Some(c.id)), cx)),
                    )
                });
        }
        bar = bar.child(div().flex_1());
        if self.mode == Mode::Grid {
            bar = bar.child(
                icon_btn("smaller", "minus", "Smaller thumbnails", false)
                    .size(px(22.))
                    .on_click(click(Cmd::Zoom(-1), cx)),
            );
            let mut slider = row().gap(px(2.));
            for i in 0..=5 {
                slider = slider.child(
                    row()
                        .id(("z", i as usize))
                        .h(px(20.))
                        .cursor_pointer()
                        .child(
                            div()
                                .rounded_full()
                                .h(px(3.))
                                .w(px(11.))
                                .bg(rgb(if i <= self.zoom { ACCENT } else { 0x454750 })),
                        )
                        .on_click(click(Cmd::Zoom(i - self.zoom), cx)),
                );
            }
            bar = bar.child(slider).child(
                icon_btn("bigger", "plus", "Larger thumbnails", false)
                    .size(px(22.))
                    .on_click(click(Cmd::Zoom(1), cx)),
            );
        }
        bar
    }

    fn empty(&self, cx: &Cx) -> Div {
        let base = col()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(px(10.));
        if self.query.is_some() {
            return base.child(label("Finding items…", 14., SOFT));
        }
        if self.loading {
            return base.child(label("Loading catalogs…", 14., SOFT));
        }
        if self.index.sources.is_empty()
            && self.loc.scope == Scope::All
            && self.loc.search.is_empty()
        {
            let scanning = self.progress.is_some();
            return base
                .child(
                    img("library.svg")
                        .w(px(388.))
                        .h(px(201.))
                        .object_fit(ObjectFit::Contain),
                )
                .child(bold(
                    if scanning {
                        "Building your catalog"
                    } else {
                        "Create your first catalog"
                    },
                    23.,
                    TEXT,
                ))
                .child(
                    col()
                        .items_center()
                        .gap(px(3.))
                        .child(label(
                            "Scan a folder or drive to browse its files and previews,",
                            14.,
                            SOFT,
                        ))
                        .child(label("even when the drive is disconnected.", 14., SOFT)),
                )
                .when(!scanning, |e| {
                    e.child(
                        button("create", "Choose Folder or Drive", "folder", true)
                            .h(px(36.))
                            .px(px(17.))
                            .mt(px(12.))
                            .on_click(click(Cmd::New, cx)),
                    )
                    .child(label("or drag a folder here", 12., FAINT))
                })
                .child(div().h(px(60.)));
        }
        if let Scope::Folder(id, path) = &self.loc.scope
            && !path.as_os_str().is_empty()
            && !self.index.contains_folder(*id, path)
        {
            return base
                .child(glyph("folder", 36., FAINT))
                .child(bold("Folder missing from this snapshot", 16., TEXT))
                .child(label(
                    "It may have moved or been excluded from the scan.",
                    12.,
                    SOFT,
                ))
                .child(
                    button("missing-up", "Go to enclosing folder", "up", false)
                        .on_click(click(Cmd::Up, cx)),
                );
        }
        let (key, title, hint) = if !self.loc.search.is_empty() {
            (
                "search",
                "No matches",
                "Try another search or clear the filters.",
            )
        } else {
            match self.loc.scope {
                Scope::Favorites => (
                    "heart",
                    "No favorites yet",
                    "Select an item and press F to mark it as a favorite.",
                ),
                Scope::Collection(_) => (
                    "collection",
                    "This collection is empty",
                    "Select items in any catalog, then choose Add to collection.",
                ),
                Scope::VerifiedCopies if self.index.hashed == 0 => (
                    "check",
                    "No checksums recorded",
                    "Enable SHA-256 when adding or refreshing a catalog.",
                ),
                Scope::VerifiedCopies => (
                    "check",
                    "No matching checksums",
                    "Only files scanned with SHA-256 can be compared.",
                ),
                Scope::Tag(_) => (
                    "tag",
                    "No items with this tag",
                    "Choose another tag or return to All Items.",
                ),
                Scope::Copies => (
                    "copy",
                    "No possible duplicates",
                    "Files with the same name and size appear here.",
                ),
                Scope::Recent => (
                    "clock",
                    "No recent files",
                    "Files modified in the last 30 days appear here.",
                ),
                _ => (
                    "folder",
                    "No items here",
                    "Add or refresh a catalog to find more items.",
                ),
            }
        };
        base.child(glyph(key, 40., FAINT))
            .child(bold(title, 18., TEXT))
            .child(label(hint, 13., SOFT))
            .when(
                self.loc.search.is_empty()
                    && self.loc.scope == Scope::VerifiedCopies
                    && self.index.hashed == 0,
                |e| {
                    e.child(
                        button("choose-source", "Catalog Overview…", "drive", false)
                            .on_click(click(Cmd::Overview, cx)),
                    )
                },
            )
            .when(!self.loc.search.is_empty(), |e| {
                e.child(
                    button("reset", "Clear Search", "close", false).on_click(click(Cmd::Clear, cx)),
                )
            })
    }
}

impl Render for Workspace {
    fn render(&mut self, w: &mut Window, cx: &mut Cx) -> impl IntoElement {
        self.motion.set_enabled(
            self.smooth_scroll && matches!(self.dialog, None | Some(Dialog::Organize)),
        );
        self.cache.update(cx, |cache, _| cache.begin_frame());
        self.sync_presentation(w, cx);
        self.prepare_photo(cx);
        self.prepare_summary(cx);
        let root = col()
            .id("root")
            .key_context("Workspace")
            .relative()
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .map(|e| self.menu_actions(e, cx))
            .text_color(rgb(TEXT))
            .text_size(px(13.))
            .line_height(relative(1.32))
            .on_action(cx.listener(|s, _: &crate::CloseWindow, w, cx| {
                if s.ready_to_close(cx) {
                    w.remove_window();
                }
            }))
            .on_action(cx.listener(|s, _: &crate::Quit, _, cx| {
                cx.stop_propagation();
                if s.ready_to_close(cx) {
                    cx.quit();
                }
            }))
            .capture_key_down(cx.listener(|s, _, _, _| s.motion.cancel()))
            .on_key_down(cx.listener(Self::key));
        if self.presentation.is_some() {
            return root
                .bg(rgb(0x000000))
                .debug_selector(|| "fullscreen-gallery".into())
                .on_mouse_move(cx.listener(|s, _, w, cx| s.hide_idle_cursor(w, cx)))
                .on_click(cx.listener(|s, e: &ClickEvent, w, cx| {
                    if e.click_count() == 2 {
                        s.toggle_presentation(w, cx);
                    }
                }))
                .child(self.photo_preview(self.current().unwrap(), None));
        }
        let width = f32::from(w.viewport_size().width);
        let client_resize = cfg!(target_os = "linux")
            && matches!(w.window_decorations(), Decorations::Client { .. });
        // Windows retains native edge resizing with a transparent title bar.
        let client = cfg!(windows) || client_resize;
        let right = self.inspector && self.current().is_some();
        let inspector_width = if right { RIGHT } else { 0. };
        // Reserve the browser's minimum layout and room for the toolbar controls.
        let toolbar_min = if client { 540. } else { 420. };
        let limit = sidebar::width_limit(width - (inspector_width + 384.).max(toolbar_min));
        let sidebar_width = self.visible_sidebar_width(w, limit);
        let workspace = width - sidebar_width - inspector_width;
        let content = if self.results.is_empty() {
            self.empty(cx).into_any_element()
        } else {
            self.content(workspace, w, cx)
        };
        let filters = self.filter_strip(workspace, cx);
        let main = col()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(BASE))
            .child(self.browser_top(workspace, cx))
            .children(filters)
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .on_mouse_down(
                        MouseButton::Right,
                        context::popup(context::Target::Background, cx),
                    )
                    .child(content),
            );
        let body = row()
            .flex_1()
            .min_h_0()
            .w_full()
            .items_start()
            .when(self.sidebar, |v| v.child(self.sidebar(sidebar_width, cx)))
            .child(main)
            .when(right, |v| v.child(self.inspector(cx)));
        root.bg(rgb(BASE))
            .on_action(cx.listener(|s, _: &crate::Find, w, cx| {
                if s.dialog.is_none() {
                    s.search.focus_handle(cx).focus(w, cx)
                }
            }))
            .on_action(cx.listener(|s, _: &crate::AddCatalog, w, cx| {
                if s.dialog.is_none() {
                    s.command(Cmd::New, w, cx)
                }
            }))
            .child(scrollbar::track(cx))
            .on_drop(cx.listener(|s, paths: &ExternalPaths, _, cx| {
                if s.dialog.is_none() {
                    s.configure(paths.paths().to_vec(), cx);
                }
            }))
            .child(self.toolbar(sidebar_width, client, w, cx))
            .child(body)
            .child(self.footer(sidebar_width, cx))
            .when(self.sidebar, |v| {
                v.child(
                    self.sidebar_handle(sidebar_width, limit, cx)
                        .bottom(px(FOOTER_HEIGHT)),
                )
            })
            .when(client_resize, |e| e.children(resize_areas()))
            .when(
                self.overview.is_some() && matches!(self.dialog, Some(Dialog::Navigation(..))),
                |v| v.child(self.overlay(Dialog::Overview, width, 94., cx)),
            )
            .when_some(self.dialog.clone(), |v, d| {
                let pinned = right || (matches!(d, Dialog::Filter) && self.inspector);
                let top = if self.stack_browser_controls(workspace) {
                    123.
                } else {
                    94.
                };
                v.child(self.overlay(d, if pinned { width - RIGHT } else { width }, top, cx))
            })
            .when_some(
                self.notice.clone().filter(|_| {
                    matches!(
                        self.dialog,
                        None | Some(
                            Dialog::RenameSource(_)
                                | Dialog::Overview
                                | Dialog::CatalogDetails(_)
                                | Dialog::ScanReport(_)
                                | Dialog::Relink(_)
                                | Dialog::NameCollection(..)
                                | Dialog::Library(_)
                                | Dialog::Searches(_)
                                | Dialog::FinderTags(..)
                                | Dialog::Metadata(_)
                        )
                    )
                }),
                |v, msg| {
                    v.child(
                        row()
                            .absolute()
                            .bottom(px(45.))
                            .right(px(16.))
                            .max_w(px(570.))
                            .bg(rgb(0x343844))
                            .border_1()
                            .border_color(rgb(0x464a57))
                            .rounded(px(7.))
                            .shadow_lg()
                            .px(px(12.))
                            .py(px(6.))
                            .gap(px(10.))
                            .child(div().max_w(px(485.)).child(msg))
                            .child(icon_btn("hide", "close", "Dismiss", false).on_click(
                                cx.listener(|s, _, _, cx| {
                                    s.notice = None;
                                    cx.notify();
                                }),
                            )),
                    )
                },
            )
            .when(self.mode == Mode::Grid && self.columns > 1, |el| {
                el.child(cache::grid_uploads(self.cache.clone()))
            })
    }
}
