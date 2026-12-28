//! Live workspace preferences. Scan defaults apply only to new catalogs.
use super::*;
use opennf::media::PreviewMode;
mod storage;
pub(super) use storage::Transfer;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Section {
    #[default]
    General,
    Browsing,
    Scanning,
    Storage,
    Reset,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Browsing => "Browsing",
            Self::Scanning => "Scanning",
            Self::Storage => "Storage",
            Self::Reset => "Reset settings?",
        }
    }
}

const DEPTHS: [(Option<usize>, &str); 4] = [
    (Some(1), "Top level"),
    (Some(2), "2 levels"),
    (Some(5), "5 levels"),
    (None, "All levels"),
];

pub(super) fn defaults(prefs: &Settings) -> ScanOptions {
    let base = ScanOptions::default();
    let depth = prefs.get("scan_depth").parse().ok();
    ScanOptions {
        checksums: prefs.get("scan_checksums") == "true",
        finder_comments: cfg!(target_os = "macos") && prefs.get("scan_comments") == "true",
        auto_refresh: prefs.get("scan_mount") == "true",
        hidden: prefs.get("scan_hidden").parse().unwrap_or(base.hidden),
        previews: prefs.get("scan_previews").parse().unwrap_or(base.previews),
        preview_mode: prefs
            .get("scan_preview_mode")
            .parse()
            .map(PreviewMode::from_value)
            .unwrap_or_default(),
        archives: prefs.get("scan_archives").parse().unwrap_or(base.archives),
        max_depth: depth.filter(|n| DEPTHS.iter().any(|(level, _)| *level == Some(*n))),
    }
}

fn control(el: Stateful<Div>, name: &'static str) -> Stateful<Div> {
    el.role(Role::Button)
        .aria_label(name)
        .tab_index(0)
        .focus_visible(|s| s.bg(rgb(0x394c74)))
        .debug_selector(|| format!("settings-{name}"))
}

// Use the same actions as the toolbar without dismissing this panel or
// moving keyboard focus back to the browser after each change.
fn apply(cmd: Cmd, cx: &Cx) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |s, _, w, cx| {
        let panel = s.dialog.take();
        let focus = w.focused(cx);
        s.command(cmd.clone(), w, cx);
        s.dialog = panel;
        if let Some(focus) = focus {
            focus.focus(w, cx);
        }
        cx.stop_propagation();
    })
}

fn caption(title: &'static str, hint: &'static str) -> Div {
    col()
        .gap(px(4.))
        .child(bold(title, 13., TEXT))
        .child(label(hint, 12., SOFT))
}

fn switch(
    title: &'static str,
    hint: &'static str,
    on: bool,
    key: &'static str,
    field: fn(&mut Workspace) -> &mut bool,
    cx: &Cx,
) -> Stateful<Div> {
    let toggle = row()
        .w(px(33.))
        .h(px(19.))
        .p(px(2.))
        .rounded_full()
        .bg(rgb(if on { BLUE } else { 0x51535e }))
        .when(on, |s| s.justify_end())
        .child(div().size(px(15.)).bg(rgb(0xffffff)).rounded_full());
    control(row().id(key), title)
        .role(Role::Switch)
        .aria_description(hint)
        .aria_toggled(on.into())
        .h(px(if key.starts_with("scan_") { 48. } else { 68. }))
        .justify_between()
        .mx(px(-8.))
        .px(px(8.))
        .cursor_pointer()
        .rounded(px(5.))
        .hover(|s| s.bg(rgb(0x2d2f36)))
        .child(caption(title, hint))
        .child(toggle)
        .on_click(cx.listener(move |s, _, _, cx| {
            let value = field(s);
            *value = !*value;
            let stored = if *value { "true" } else { "false" };
            s.prefs.set(key, stored);
            cx.notify();
        }))
}

fn strip() -> Div {
    row()
        .w_full()
        .bg(rgb(BASE))
        .rounded(px(8.))
        .p(px(3.))
        .gap(px(3.))
}

fn choice(title: &'static str, on: bool) -> Stateful<Div> {
    control(col().id(title), title)
        .role(Role::RadioButton)
        .aria_toggled(on.into())
        .flex_1()
        .h(px(29.))
        .rounded(px(5.))
        .items_center()
        .justify_center()
        .cursor_pointer()
        .when(on, |v| v.bg(rgb(0x38496e)))
        .when(!on, |v| v.hover(|s| s.bg(rgb(0x30333d))))
}

// The scan dialog edits a draft. Only the Settings panel changes defaults.
fn scan_strip<T: Copy + Eq + 'static>(
    name: &'static str,
    current: T,
    items: [(T, &'static str); 4],
    set: fn(&mut ScanOptions, T),
    save: fn(&Settings, T),
    cx: &Cx,
) -> Stateful<Div> {
    strip()
        .id(name)
        .role(Role::RadioGroup)
        .aria_label(name)
        .children(items.map(|(value, title)| {
            let selected = current == value;
            choice(title, selected)
                .child(label(title, 12., if selected { TEXT } else { SOFT }))
                .on_click(cx.listener(move |s, _, _, cx| {
                    match &mut s.dialog {
                        Some(Dialog::Configure(_, opts)) => set(opts, value),
                        Some(Dialog::Settings(Section::Scanning)) => {
                            set(&mut s.defaults, value);
                            save(&s.prefs, value);
                        }
                        _ => return,
                    }
                    cx.notify();
                }))
        }))
}

pub(super) fn scan_depth(opts: ScanOptions, cx: &Cx) -> Stateful<Div> {
    scan_strip(
        "Scan depth",
        opts.max_depth,
        DEPTHS,
        |o, depth| o.max_depth = depth,
        |prefs, depth| prefs.set("scan_depth", &depth.unwrap_or(0).to_string()),
        cx,
    )
}

pub(super) fn preview_hint(opts: ScanOptions) -> &'static str {
    if !opts.previews {
        "Cache thumbnails, tags and short text excerpts."
    } else if opts.preview_mode == PreviewMode::Embedded {
        "Use a built-in preview or generate one up to 640 px."
    } else {
        "Generate previews up to the selected size on the longest edge."
    }
}

pub(super) fn preview_sizes(opts: ScanOptions, cx: &Cx) -> Stateful<Div> {
    scan_strip(
        "Saved preview size",
        opts.preview_mode,
        [
            (PreviewMode::Embedded, "Embedded"),
            (PreviewMode::Small, "256 px"),
            (PreviewMode::Medium, "640 px"),
            (PreviewMode::Large, "1280 px"),
        ],
        |o, mode| o.preview_mode = mode,
        |prefs, mode| prefs.set("scan_preview_mode", &mode.value().to_string()),
        cx,
    )
    .aria_description(preview_hint(opts))
}

fn navigation(section: Section, cx: &Cx) -> Div {
    let mut rail = col()
        .w(px(155.))
        .h_full()
        .flex_none()
        .p(px(12.))
        .bg(rgb(0x1c1d22))
        .rounded_l(px(12.))
        .border_r_1()
        .border_color(rgb(LINE))
        .gap(px(5.))
        .child(
            row()
                .h(px(43.))
                .px(px(8.))
                .gap(px(8.))
                .child(glyph("settings", 18., SOFT))
                .child(bold("Settings", 16., TEXT)),
        );
    for (tab, icon) in [
        (Section::General, "sidebar"),
        (Section::Browsing, "grid"),
        (Section::Scanning, "drive"),
        (Section::Storage, "folder"),
    ] {
        let active = tab == section;
        let name = tab.title();
        rail = rail.child(
            control(row().id(name), name)
                .role(Role::Tab)
                .aria_selected(active)
                .h(px(35.))
                .gap(px(9.))
                .px(px(10.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(active, |s| s.bg(rgb(ACTIVE)))
                .when(!active, |s| s.hover(|v| v.bg(rgb(BAR))))
                .child(glyph(icon, 16., if active { ACCENT } else { SOFT }))
                .child(label(name, 13., if active { 0xd9e6ff } else { TEXT }))
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.dialog = Some(Dialog::Settings(tab));
                    cx.notify();
                })),
        );
    }
    rail.child(div().flex_1()).child(
        control(row().id("reset-settings"), "Reset defaults")
            .h(px(32.))
            .px(px(7.))
            .gap(px(7.))
            .rounded(px(6.))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(BAR)))
            .child(glyph("refresh", 14., SOFT))
            .child(label("Reset defaults…", 12., SOFT))
            .on_click(click(Cmd::Show(Dialog::Settings(Section::Reset)), cx)),
    )
}

impl Workspace {
    pub(super) fn settings_tab(&self, backwards: bool, w: &mut Window, cx: &mut Cx) {
        // GPUI's tab groups order controls but don't trap focus in a modal.
        // Skip the underlying toolbar's search field in either direction.
        let advance = if backwards {
            Window::focus_prev
        } else {
            Window::focus_next
        };
        advance(w, cx);
        if self.search.read(cx).focus_handle(cx).is_focused(w) {
            advance(w, cx);
        }
    }

    pub(super) fn settings_panel(&self, section: Section, cx: &Cx) -> Div {
        let title = row()
            .h(px(65.))
            .flex_none()
            .justify_between()
            .child(bold(section.title(), 19., TEXT))
            .child(
                control(
                    icon_btn("close-settings", "close", "Close settings", false),
                    "Close",
                )
                .on_click(click(Cmd::Dismiss, cx)),
            );
        let content = match section {
            Section::General => self.general_settings(cx),
            Section::Browsing => self.browsing_settings(cx),
            Section::Scanning => self.scan_settings(cx),
            Section::Storage => self.storage_settings(cx),
            Section::Reset => reset_panel(),
        };
        let footer = row()
            .h(px(58.))
            .flex_none()
            .gap(px(8.))
            .justify_end()
            .border_t_1()
            .border_color(rgb(LINE));
        let actions = if section == Section::Reset {
            footer
                .child(
                    control(button("cancel-reset", "Cancel", "", false), "Cancel")
                        .on_click(click(Cmd::Show(Dialog::Settings(Section::General)), cx)),
                )
                .child(
                    control(
                        button("confirm-reset", "Reset settings", "", true),
                        "Reset settings",
                    )
                    .on_click(cx.listener(|s, _, w, cx| {
                        s.focus.focus(w, cx);
                        s.reset_settings(cx);
                    })),
                )
        } else {
            footer
                .child(
                    label(
                        if section == Section::Scanning {
                            "New catalogs only. Refreshes keep their settings."
                        } else if section == Section::Storage {
                            "Keep original files backed up separately."
                        } else {
                            "Changes are saved automatically."
                        },
                        11.5,
                        SOFT,
                    )
                    .flex_1(),
                )
                .child(
                    control(button("settings-done", "Done", "", true), "Done")
                        .px(px(19.))
                        .on_click(click(Cmd::Dismiss, cx)),
                )
        };
        let panel = row()
            .id("workspace-settings")
            .role(Role::Dialog)
            .aria_label("Settings")
            .w(px(630.))
            .h(px(532.))
            .tab_group()
            .occlude()
            .bg(rgb(BAR))
            .shadow_lg()
            .border_1()
            .border_color(rgb(0x454751))
            .rounded(px(13.))
            .overflow_hidden()
            .child(navigation(section, cx))
            .child(
                col()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .px(px(23.))
                    .child(title)
                    .child(content.flex_1())
                    .child(actions),
            );
        div().child(panel)
    }

    fn general_settings(&self, cx: &Cx) -> Div {
        let modes = strip().children(Mode::ALL.map(|mode| {
            let on = self.mode == mode;
            choice(mode.title(), on)
                .h(px(59.))
                .gap(px(5.))
                .child(glyph(mode.icon(), 19., if on { 0xb5ceff } else { SOFT }))
                .child(label(mode.title(), 12., if on { 0xf6f8ff } else { SOFT }))
                .on_click(apply(Cmd::Mode(mode), cx))
        }));
        col()
            .child(bold("View mode", 12., SOFT))
            .child(modes.mt(px(9.)).mb(px(12.)))
            .child(switch(
                "Show sidebar",
                "Keep catalogs, favorites and tags in view.",
                self.sidebar,
                "sidebar",
                |s| &mut s.sidebar,
                cx,
            ))
            .child(line())
            .child(switch(
                "Show inspector",
                "See a preview and file details beside the results.",
                self.inspector,
                "inspector",
                |s| &mut s.inspector,
                cx,
            ))
            .child(line())
            .child(switch(
                "Smooth scrolling",
                "Smooth wheel steps, trackpad scrolling and momentum.",
                self.smooth_scroll,
                "smooth_scroll",
                |s| &mut s.smooth_scroll,
                cx,
            ))
    }

    fn browsing_settings(&self, cx: &Cx) -> Div {
        let scale = row()
            .child(
                control(
                    icon_btn("shrink", "minus", "Smaller thumbnails", false),
                    "Smaller",
                )
                .on_click(apply(Cmd::Zoom(-1), cx)),
            )
            .children((0..=5).map(|n| {
                let on = n <= self.zoom;
                let title =
                    ["Smallest", "Small", "Medium", "Large", "Larger", "Largest"][n as usize];
                control(row().id(("size", n as usize)), title)
                    .role(Role::RadioButton)
                    .aria_description("Grid thumbnail size")
                    .aria_toggled((n == self.zoom).into())
                    .w(px(21.))
                    .h(px(29.))
                    .justify_center()
                    .cursor_pointer()
                    .rounded(px(4.))
                    .hover(|s| s.bg(rgb(0x383b44)))
                    .child(div().w(px(18.)).h(px(5.)).rounded(px(2.)).bg(rgb(if on {
                        ACCENT
                    } else {
                        0x4b4d58
                    })))
                    .on_click(apply(Cmd::Zoom(n - self.zoom), cx))
            }))
            .child(
                control(
                    icon_btn("grow", "plus", "Larger thumbnails", false),
                    "Larger thumbnails",
                )
                .on_click(apply(Cmd::Zoom(1), cx)),
            );
        let order = if self.desc { "Descending" } else { "Ascending" };
        let sorts = Sort::ALL.chunks(4).map(|group| {
            row()
                .w_full()
                .gap(px(3.))
                .children(group.iter().map(|&sort| {
                    let selected = self.sort == sort;
                    choice(sort.label(), selected)
                        .child(label(sort.label(), 12., if selected { TEXT } else { SOFT }))
                        .when(!selected, |s| s.on_click(apply(Cmd::Sort(sort), cx)))
                }))
        });
        col()
            .child(
                row()
                    .h(px(51.))
                    .justify_between()
                    .child(bold("Grid thumbnail size", 13., TEXT))
                    .child(scale),
            )
            .child(line())
            .child(switch(
                "Show grid details",
                "Show size, type or catalog below each name.",
                self.grid_info,
                "grid_info",
                |s| {
                    s.ensure_visible();
                    &mut s.grid_info
                },
                cx,
            ))
            .child(line())
            .child(switch(
                "Compact rows",
                "Fit more files in List and Details views.",
                self.compact,
                "compact",
                |s| {
                    s.ensure_visible();
                    &mut s.compact
                },
                cx,
            ))
            .child(line())
            .child(
                row()
                    .h(px(49.))
                    .justify_between()
                    .child(bold("Sort by", 13., TEXT))
                    .child(
                        control(
                            button("order", order, if self.desc { "down" } else { "up" }, false),
                            order,
                        )
                        .h(px(27.))
                        .on_click(apply(Cmd::Reverse, cx)),
                    ),
            )
            .child(
                col()
                    .rounded(px(8.))
                    .p(px(3.))
                    .gap(px(3.))
                    .bg(rgb(BASE))
                    .children(sorts),
            )
    }

    fn scan_settings(&self, cx: &Cx) -> Div {
        col()
            .child(bold("Scan depth", 13., TEXT))
            .child(scan_depth(self.defaults, cx).mt(px(8.)).mb(px(9.)))
            .child(switch(
                "Save previews and metadata",
                preview_hint(self.defaults),
                self.defaults.previews,
                "scan_previews",
                |s| &mut s.defaults.previews,
                cx,
            ))
            .when(self.defaults.previews, |panel| {
                panel.child(preview_sizes(self.defaults, cx).mb(px(10.)))
            })
            .child(line())
            .child(switch(
                "Browse ZIP contents",
                "Index names and sizes without extracting files.",
                self.defaults.archives,
                "scan_archives",
                |s| &mut s.defaults.archives,
                cx,
            ))
            .child(line())
            .child(switch(
                "Include hidden files",
                "Scan hidden folders and dotfiles too.",
                self.defaults.hidden,
                "scan_hidden",
                |s| &mut s.defaults.hidden,
                cx,
            ))
            .when(cfg!(target_os = "macos"), |panel| {
                panel.child(line()).child(switch(
                    "Finder comments",
                    "Save attached comments for search. Can slow network scans.",
                    self.defaults.finder_comments,
                    "scan_comments",
                    |s| &mut s.defaults.finder_comments,
                    cx,
                ))
            })
            .child(line())
            .child(switch(
                "SHA-256 checksums",
                "Read file contents to verify copies and integrity.",
                self.defaults.checksums,
                "scan_checksums",
                |s| &mut s.defaults.checksums,
                cx,
            ))
            .child(line())
            .child(switch(
                "Refresh on mount",
                "Refresh recognized drives when they reconnect.",
                self.defaults.auto_refresh,
                "scan_mount",
                |s| &mut s.defaults.auto_refresh,
                cx,
            ))
    }

    fn reset_settings(&mut self, cx: &mut Cx) {
        // Reset these preferences atomically and preserve saved searches and
        // any unrelated settings in this user's library.
        if let Err(err) = self.prefs.db.execute(
            "DELETE FROM settings WHERE name IN (
                'mode', 'sections', 'sidebar', 'sidebar_width', 'inspector', 'inspector_hidden', 'smooth_scroll', 'zoom', 'grid_info',
                'compact', 'sort', 'desc', 'scan_depth', 'scan_previews', 'scan_preview_mode', 'scan_archives', 'scan_hidden','list_columns','list_widths','scan_checksums','scan_comments','scan_mount'
            )", []) {
            self.flash(format!("Could not reset settings. {err}"), cx);
            return;
        }
        let expanded = !self.list.expanded.is_empty();
        let multi_catalog = self.list.multi_catalog;
        self.list = list::List::default();
        self.list.multi_catalog = multi_catalog;
        self.mode = Mode::default();
        self.return_mode = self.mode;
        self.collapsed = 0;
        self.sidebar = true;
        self.sidebar_width = DEFAULT_SIDEBAR_WIDTH;
        self.sidebar_drag = None;
        self.inspector = true;
        self.inspector_hidden = 0;
        self.smooth_scroll = true;
        self.zoom = 2;
        self.grid_info = true;
        self.compact = false;
        self.defaults = ScanOptions::default();
        if expanded || self.sort != Sort::default() || self.desc {
            self.sort = Sort::default();
            self.desc = false;
            self.rebuild(self.current().map(|item| item.id), cx);
        } else {
            self.ensure_visible();
        }
        self.dialog = Some(Dialog::Settings(Section::General));
        cx.notify();
    }
}

fn reset_panel() -> Div {
    col()
        .justify_center()
        .gap(px(22.))
        .child(caption(
            "Restore the default layout",
            "Grid view with the sidebar and inspector visible.",
        ))
        .child(caption(
            "Restore browsing preferences",
            "Standard rows, medium thumbnails and sorting by name.",
        ))
        .child(caption(
            "Restore defaults for new catalogs",
            "Scan all levels, save 640 px previews and browse ZIP contents.",
        ))
        .child(line())
        .child(label(
            "Catalogs, annotations and saved searches stay intact.",
            12.,
            SOFT,
        ))
}

#[cfg(all(test, feature = "visual-test", debug_assertions))]
mod tests {
    use super::{
        Cmd, Dialog, Library, Mode, PathBuf, PreviewMode, ScanOptions, Settings, Sort, Workspace,
        defaults,
    };
    use gpui::{Focusable, Modifiers, VisualTestContext, px, size};

    fn press(cx: &mut VisualTestContext, id: &'static str) {
        let bounds = cx.debug_bounds(id).expect(id);
        assert!(
            bounds.left() >= px(0.) && bounds.right() <= px(870.),
            "{id}"
        );
        assert!(
            bounds.top() >= px(0.) && bounds.bottom() <= px(560.),
            "{id}"
        );
        cx.simulate_click(bounds.center(), Modifiers::none());
    }

    #[gpui::test]
    fn storage_copy_flow_asks_for_a_distinct_working_folder(cx: &mut gpui::TestAppContext) {
        use crate::storage::{Storage, backup::Snapshot};
        use std::fs;
        let (home, view, cx) = super::super::tests::workspace(cx);
        let active = home.0.join("db").canonicalize().unwrap();
        let backup = home.0.join("backup");
        let restored = home.0.join("restored");
        fs::create_dir(&backup).unwrap();
        fs::create_dir(&restored).unwrap();
        cx.simulate_resize(size(px(870.), px(560.)));
        view.update_in(cx, |s, w, cx| {
            s.prefs.storage = Some(Storage::load(&active).unwrap());
            s.command(Cmd::Show(Dialog::Settings(super::Section::Storage)), w, cx);
        });
        cx.run_until_parked();
        let choose = |cx: &mut VisualTestContext, button: &'static str, dir: &PathBuf| {
            press(cx, button);
            cx.simulate_path_prompt_response(|options| {
                assert!(options.directories && !options.files && !options.multiple);
                Some(vec![dir.clone()])
            });
            cx.run_until_parked();
        };
        choose(cx, "settings-Back Up Library…", &backup);
        let info = Snapshot::read(&backup).unwrap();
        assert_eq!(info.items, 2);
        view.read_with(cx, |s, _| {
            assert!(matches!(s.transfer, super::Transfer::Saved(_)));
            assert!(s.progress.is_none());
            assert!(s.prefs.storage.as_ref().unwrap().pending.is_none());
        });
        choose(cx, "settings-Restore Backup…", &backup);
        view.read_with(cx, |s, _| {
            assert!(matches!(s.transfer, super::Transfer::Selected(_)));
            assert!(s.prefs.storage.as_ref().unwrap().pending.is_none());
        });
        choose(cx, "settings-Restore to Folder…", &restored);
        view.read_with(cx, |s, _| {
            let storage = s.prefs.storage.as_ref().unwrap();
            assert!(storage.restoring);
            assert_eq!(storage.active, active);
            assert_eq!(
                storage.pending.as_ref(),
                Some(&restored.canonicalize().unwrap())
            );
        });
        press(cx, "settings-Cancel Change");
        cx.run_until_parked();
        assert_eq!(Storage::load(&active).unwrap().active, active);
        assert!(restored.join("catalog.sqlite3").is_file());
        assert_eq!(Snapshot::read(&backup).unwrap(), info);
    }

    #[gpui::test]
    fn scan_preview_size_is_per_catalog_and_keyboard_accessible(cx: &mut gpui::TestAppContext) {
        let (home, view, cx) = super::super::tests::workspace(cx);
        cx.simulate_resize(size(px(870.), px(560.)));
        let new = home.0.join("new");
        std::fs::create_dir(&new).unwrap();
        std::fs::write(new.join("file.txt"), "test").unwrap();
        view.update_in(cx, |s, _, cx| {
            s.defaults.preview_mode = PreviewMode::Large;
            s.configure(vec![new], cx);
        });
        let draft = |cx: &mut VisualTestContext| {
            view.read_with(cx, |s, _| match s.dialog {
                Some(Dialog::Configure(_, opts)) => opts.preview_mode,
                _ => panic!("Expected a scan dialog"),
            })
        };
        assert_eq!(draft(cx), PreviewMode::Large);
        let panel = cx.debug_bounds("scan-dialog").unwrap();
        assert!(
            panel.top() >= px(0.) && panel.bottom() <= px(560.),
            "{panel:?}"
        );
        press(cx, "settings-Embedded");
        assert_eq!(draft(cx), PreviewMode::Embedded);
        cx.simulate_keystrokes("tab enter");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        assert_eq!(draft(cx), PreviewMode::Small);
        press(cx, "scan-Save previews and metadata");
        assert!(cx.debug_bounds("settings-256 px").is_none());
        press(cx, "scan-Save previews and metadata");
        assert_eq!(draft(cx), PreviewMode::Small);
        #[cfg(target_os = "macos")]
        press(cx, "scan-Finder comments");
        press(cx, "scan-Start Scan");
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| s.command(Cmd::Refresh, w, cx));
        assert_eq!(draft(cx), PreviewMode::Small);
        press(cx, "settings-Embedded");
        press(cx, "scan-Refresh");
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert_eq!(
                s.source().unwrap().options.finder_comments,
                cfg!(target_os = "macos")
            );
            assert!(!s.defaults.finder_comments);
            assert_eq!(
                s.source().unwrap().options.preview_mode,
                PreviewMode::Embedded
            );
            assert_eq!(s.defaults.preview_mode, PreviewMode::Large);
            assert_eq!(s.prefs.get("scan_preview_mode"), "");
        });
    }

    #[gpui::test]
    fn settings_work_at_minimum_size_and_preserve_user_data(cx: &mut gpui::TestAppContext) {
        struct Sandbox(PathBuf);
        impl Drop for Sandbox {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("opennf-settings-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        let home = Sandbox(path);
        let lib = Library::open(&home.0).unwrap();
        let prefs = Settings::open(&home.0).unwrap();
        prefs
            .db
            .execute("INSERT INTO searches(query) VALUES('kind:image')", [])
            .unwrap();
        let mut prefs = Settings::open(&home.0).unwrap();
        prefs.storage = Some(crate::storage::Storage::load(&home.0).unwrap());
        prefs.set("unrelated", "untouched");
        let (view, cx) = cx.add_window_view(|w, cx| Workspace::new(lib, prefs, w, cx));
        cx.simulate_resize(size(px(870.), px(560.)));
        view.update_in(cx, |s, w, cx| s.command(Cmd::Settings, w, cx));
        for id in [
            "settings-List",
            "settings-Show sidebar",
            "settings-Show inspector",
            "settings-Smooth scrolling",
            "settings-Browsing",
            "settings-Compact rows",
            "settings-Show grid details",
            "settings-Largest",
            "settings-Size",
            "settings-Descending",
            "settings-Scanning",
            "settings-2 levels",
            "settings-1280 px",
            "settings-Embedded",
            "settings-Include hidden files",
            "settings-Browse ZIP contents",
            "settings-Save previews and metadata",
        ] {
            press(cx, id);
        }
        #[cfg(target_os = "macos")]
        press(cx, "settings-Finder comments");
        let saved = Settings::open(&home.0).unwrap();
        view.read_with(cx, |app, _| {
            assert!(!app.sidebar && !app.inspector && !app.smooth_scroll);
            assert!(app.compact && !app.grid_info);
            assert_eq!(
                (app.mode, app.zoom, app.sort, app.desc),
                (Mode::List, 5, Sort::Size, false)
            );
            assert_eq!(
                app.defaults,
                ScanOptions {
                    hidden: true,
                    finder_comments: cfg!(target_os = "macos"),
                    previews: false,
                    preview_mode: PreviewMode::Embedded,
                    archives: false,
                    max_depth: Some(2),
                    ..Default::default()
                }
            );
            assert_eq!(app.defaults, defaults(&saved));
        });
        press(cx, "settings-Storage");
        let description = cx.debug_bounds("storage-description").unwrap();
        assert!(description.size.height >= px(38.), "{description:?}");
        for id in ["settings-Close", "settings-Done", "storage-description"] {
            assert!(cx.debug_bounds(id).unwrap().right() <= px(750.), "{id}");
        }
        press(cx, "settings-Choose Folder");
        let dest = Sandbox(home.0.with_extension("destination"));
        std::fs::create_dir(&dest.0).unwrap();
        cx.simulate_path_prompt_response(|_| Some(vec![dest.0.clone()]));
        cx.run_until_parked();
        press(cx, "settings-Cancel Change");
        view.read_with(cx, |app, _| {
            assert!(app.prefs.storage.as_ref().unwrap().pending.is_none())
        });
        assert_eq!(saved.get("mode"), "list");
        assert_eq!(saved.get("compact"), "true");
        assert_eq!(saved.get("sidebar"), "false");
        assert_eq!(saved.get("scan_preview_mode"), "0");
        press(cx, "settings-Reset defaults");
        press(cx, "settings-Cancel");
        assert_eq!(saved.get("zoom"), "5");
        press(cx, "settings-Reset defaults");
        press(cx, "settings-Reset settings");
        press(cx, "settings-Done");
        view.read_with(cx, |app, _| {
            assert!(app.dialog.is_none());
            assert!(
                app.sidebar && app.inspector && app.smooth_scroll && app.grid_info && !app.compact
            );
            assert_eq!(
                (app.mode, app.zoom, app.sort, app.desc),
                (Mode::Grid, 2, Sort::Name, false)
            );
            assert_eq!(app.defaults, ScanOptions::default());
        });
        let reopened = Settings::open(&home.0).unwrap();
        assert_eq!(reopened.get("scan_preview_mode"), "");
        assert_eq!(defaults(&reopened), ScanOptions::default());
        assert_eq!(reopened.saved[0].name, "kind:image");
        assert_eq!(reopened.get("unrelated"), "untouched");
        view.update_in(cx, |s, w, cx| s.command(Cmd::Settings, w, cx));
        cx.simulate_keystrokes("tab");
        cx.update(|w, cx| assert!(!view.read(cx).search.read(cx).focus_handle(cx).is_focused(w)));
        cx.simulate_keystrokes("tab");
        cx.simulate_keystrokes("enter");
        // GPUI synthesizes the focused button's click on key release.
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        assert!(cx.debug_bounds("settings-Compact rows").is_some());
        cx.simulate_keystrokes("escape");
        view.read_with(cx, |app, _| assert!(app.dialog.is_none()));
        cx.update(|w, _| w.remove_window());
    }
}
