//! The native menus and the Actions palette share one command list. GPUI
//! validates native items by action type on the current focus path.
use super::*;
use crate::{AddCatalog, CloseWindow, Find, Quit, input};

pub(super) const REVEAL: &str = if cfg!(target_os = "macos") {
    "Reveal in Finder"
} else if cfg!(windows) {
    "Show in File Explorer"
} else {
    "Show in File Manager"
};

actions!(
    opennf,
    [
        GoBack,
        GoForward,
        GoUp,
        CatalogInfo,
        RenameCatalog,
        RelinkCatalog,
        RefreshCatalog,
        RefreshAll,
        VerifyCatalog,
        LastScanReport,
        CreateFolder,
        OrganizeCatalog,
        SearchCatalogs,
        QuickLook,
        FullScreenGallery,
        OpenWith,
        RevealOriginal,
        OpenOriginal,
        Locate,
        LocateArchive,
        CompareCopies,
        FinderTags,
        RemoveCatalog,
        StopScan,
        SaveSearch,
        ClearSearch,
        ExportResults,
        LargerThumbnails,
        SmallerThumbnails,
        ClearMultiSelection,
        RenameCollection,
        DeleteCollection,
    ]
);

#[derive(Action, Clone, Copy, Debug, PartialEq)]
#[action(namespace = opennf, no_json)]
enum Browse {
    Settings,
    About,
    Help,
    Actions,
    NewCollection,
    EmptyCollection,
    Filters,
    Metadata,
    Sidebar,
    Inspector,
    Mode(Mode),
    Sort(Sort),
    Reverse,
    Library,
    Favorites,
    Recent,
    Duplicates,
    Verified,
    Overview,
}

#[derive(Action, Clone, Copy, Debug, PartialEq)]
#[action(namespace = opennf, no_json)]
enum Selected {
    CopyPaths,
    CopyNames,
    CopyRelative,
    CopyDetails,
    Edit,
    Favorite,
    Rate(u8),
    Export,
    Organize,
}

#[derive(Action, Clone, Copy, Debug, PartialEq)]
#[action(namespace = opennf, no_json)]
enum WindowCommand {
    Minimize,
    Zoom,
    FullScreen,
    Hide,
    HideOthers,
    ShowAll,
}

impl Workspace {
    pub(crate) fn bind_menus(cx: &mut App) {
        use Browse as B;
        use Selected as S;
        use WindowCommand as W;
        let mac = cfg!(target_os = "macos");
        let key = |apple, other| if mac { apple } else { other };
        cx.bind_keys([
            KeyBinding::new(key("cmd-,", "ctrl-,"), B::Settings, None),
            KeyBinding::new(key("cmd-shift-p", "ctrl-shift-p"), B::Actions, None),
            KeyBinding::new(key("cmd-/", "f1"), B::Help, None),
            KeyBinding::new(key("cmd-shift-n", "ctrl-shift-n"), B::NewCollection, None),
            KeyBinding::new(key("cmd-shift-f", "ctrl-shift-f"), B::Filters, None),
            KeyBinding::new(key("cmd-d", "ctrl-d"), SaveSearch, None),
            KeyBinding::new(key("cmd-e", "ctrl-e"), ExportResults, None),
            KeyBinding::new(key("cmd-shift-e", "ctrl-shift-e"), S::Export, None),
            KeyBinding::new(
                key("cmd-down", "ctrl-down"),
                OpenOriginal,
                Some("!TextField"),
            ),
            KeyBinding::new(key("cmd-shift-r", "ctrl-shift-r"), RevealOriginal, None),
            KeyBinding::new(key("cmd-l", "ctrl-l"), Locate, None),
            KeyBinding::new(key("cmd-shift-c", "ctrl-shift-c"), S::CopyPaths, None),
            KeyBinding::new(key("cmd-t", "ctrl-t"), S::Edit, None),
            KeyBinding::new(key("cmd-g", "ctrl-g"), S::Organize, None),
            KeyBinding::new(key("cmd-shift-d", "ctrl-shift-d"), S::Favorite, None),
            KeyBinding::new(
                key("cmd-shift-a", "ctrl-shift-a"),
                ClearMultiSelection,
                None,
            ),
            KeyBinding::new(key("cmd-r", "ctrl-r"), RefreshCatalog, None),
            KeyBinding::new(key("cmd-alt-r", "ctrl-alt-r"), RefreshAll, None),
            KeyBinding::new(
                key("cmd-alt-f", "ctrl-alt-f"),
                SearchCatalogs,
                Some("!TextField"),
            ),
            KeyBinding::new(key("cmd-shift-i", "ctrl-shift-i"), CatalogInfo, None),
            KeyBinding::new(key("cmd-shift-o", "ctrl-shift-o"), B::Overview, None),
            KeyBinding::new(key("cmd-[", "alt-left"), GoBack, Some("!TextField")),
            KeyBinding::new(key("cmd-]", "alt-right"), GoForward, Some("!TextField")),
            KeyBinding::new(key("cmd-up", "alt-up"), GoUp, Some("!TextField")),
            KeyBinding::new(key("cmd-shift-l", "ctrl-shift-l"), B::Library, None),
            KeyBinding::new(key("cmd-b", "ctrl-b"), B::Sidebar, None),
            KeyBinding::new(key("cmd-i", "ctrl-i"), B::Inspector, None),
            KeyBinding::new(
                key("cmd-enter", "ctrl-enter"),
                FullScreenGallery,
                Some("!TextField"),
            ),
            KeyBinding::new(key("cmd-=", "ctrl-="), LargerThumbnails, None),
            KeyBinding::new(key("cmd-+", "ctrl-+"), LargerThumbnails, None),
            KeyBinding::new(key("cmd--", "ctrl--"), SmallerThumbnails, None),
            KeyBinding::new(key("cmd-m", "ctrl-m"), W::Minimize, None),
            KeyBinding::new(key("ctrl-cmd-f", "f11"), W::FullScreen, None),
        ]);
        for (mode, shortcut) in Mode::ALL.into_iter().zip([
            key("cmd-1", "ctrl-1"),
            key("cmd-2", "ctrl-2"),
            key("cmd-3", "ctrl-3"),
            key("cmd-4", "ctrl-4"),
            key("cmd-5", "ctrl-5"),
        ]) {
            cx.bind_keys([KeyBinding::new(shortcut, B::Mode(mode), None)]);
        }

        if mac {
            cx.bind_keys([
                KeyBinding::new("space", QuickLook, Some("!TextField")),
                KeyBinding::new("cmd-h", W::Hide, None),
                KeyBinding::new("cmd-alt-h", W::HideOthers, None),
            ]);
        } else {
            cx.bind_keys([
                KeyBinding::new("ctrl-[", GoBack, Some("!TextField")),
                KeyBinding::new("ctrl-]", GoForward, Some("!TextField")),
                KeyBinding::new("ctrl-up", GoUp, Some("!TextField")),
            ]);
        }
        cx.set_menus(Self::menu_bar());
    }

    fn menu_bar() -> [Menu; 8] {
        use Browse as B;
        use Selected as S;
        use WindowCommand as W;
        fn item(name: &'static str, action: impl Action) -> MenuItem {
            MenuItem::action(name, action)
        }
        let sep = MenuItem::separator;
        let submenu = MenuItem::submenu;
        let mac = cfg!(target_os = "macos");
        let mut app = vec![
            item("About openNF", B::About),
            sep(),
            item("Settings…", B::Settings),
        ];
        if mac {
            app.extend([
                sep(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                sep(),
                item("Hide openNF", W::Hide),
                item("Hide Others", W::HideOthers),
                item("Show All", W::ShowAll),
            ]);
        }
        app.extend([sep(), item("Quit openNF", Quit)]);
        let mut edit = Vec::from(input::edit_items());
        edit.extend([
            item("Clear Multiple Selection", ClearMultiSelection),
            sep(),
            item("Find…", Find),
            item("Filters…", B::Filters),
            item("Filter by Metadata…", B::Metadata),
            item("Clear Search and Filters", ClearSearch),
            item("Choose Search Catalogs…", SearchCatalogs),
            item("Save or Edit Search…", SaveSearch),
        ]);

        let mut sorts: Vec<_> = Sort::ALL
            .into_iter()
            .map(|s| item(s.label(), B::Sort(s)))
            .collect();
        sorts.extend([sep(), item("Reverse Order", B::Reverse)]);
        let mut view: Vec<_> = Mode::ALL
            .into_iter()
            .map(|mode| item(mode.title(), B::Mode(mode)))
            .collect();
        view.extend([
            item("Full Screen Gallery", FullScreenGallery),
            sep(),
            submenu(Menu::new("Sort By").items(sorts)),
            item("Larger Thumbnails", LargerThumbnails),
            item("Smaller Thumbnails", SmallerThumbnails),
            sep(),
            item("Toggle Sidebar", B::Sidebar),
            item("Toggle Inspector", B::Inspector),
            sep(),
            item("Toggle Full Screen", W::FullScreen),
        ]);
        let ratings = [
            "Clear Rating",
            "1 Star",
            "2 Stars",
            "3 Stars",
            "4 Stars",
            "5 Stars",
        ]
        .into_iter()
        .enumerate()
        .map(|(n, title)| item(title, S::Rate(n as u8)));
        let mut files = vec![
            item("Add Catalog…", AddCatalog),
            item("New Collection…", B::NewCollection),
            item("New Empty Collection…", B::EmptyCollection),
            sep(),
            item("Open", OpenOriginal),
        ];
        if mac {
            files.extend([
                item("Quick Look", QuickLook),
                item("Open With…", OpenWith),
                item("Finder Tags and Color…", FinderTags),
            ]);
        }
        files.extend([
            item(REVEAL, RevealOriginal),
            item("Show Containing Archive", LocateArchive),
            item("Compare Copies…", CompareCopies),
            sep(),
            item("Copy Names", S::CopyNames),
            item("Copy Relative Paths", S::CopyRelative),
            item("Copy Details", S::CopyDetails),
            item("Copy Paths", S::CopyPaths),
            sep(),
            item("Export Results as CSV…", ExportResults),
            item("Export Selection as CSV…", S::Export),
            sep(),
            item("Close Window", CloseWindow),
        ]);
        [
            Menu::new("openNF").items(app),
            Menu::new("File").items(files),
            Menu::new("Edit").items(edit),
            Menu::new("View").items(view),
            Menu::new("Go").items([
                item("Back", GoBack),
                item("Forward", GoForward),
                item("Up One Level", GoUp),
                item("Show in Catalog", Locate),
                sep(),
                item("All Items", B::Library),
                item("Recent Files", B::Recent),
                item("Favorites", B::Favorites),
                item("Possible Duplicates", B::Duplicates),
                item("Verified Duplicates", B::Verified),
            ]),
            Menu::new("Catalog").items([
                item("Catalog Overview…", B::Overview),
                item("New Catalog Folder…", CreateFolder),
                item("Catalog Information…", CatalogInfo),
                item("Organize Catalog…", OrganizeCatalog),
                item("Refresh Catalog…", RefreshCatalog),
                item("Refresh All Online", RefreshAll),
                item("Verify Checksums…", VerifyCatalog),
                item("Last Scan Report…", LastScanReport),
                item("Cancel Task", StopScan),
                sep(),
                item("Rename Catalog…", RenameCatalog),
                item("Reconnect Catalog…", RelinkCatalog),
                item("Remove Catalog…", RemoveCatalog),
                sep(),
                item("Edit Tags and Notes…", S::Edit),
                item("Manage Collections…", S::Organize),
                item("Toggle Favorite", S::Favorite),
                submenu(Menu::new("Rating").items(ratings)),
                sep(),
                item("Rename Collection…", RenameCollection),
                item("Delete Collection…", DeleteCollection),
            ]),
            Menu::new("Window").items([
                item("Minimize", W::Minimize),
                item(if mac { "Zoom" } else { "Maximize or Restore" }, W::Zoom),
            ]),
            Menu::new("Help").items([
                item("All Actions…", B::Actions),
                item("Shortcuts and Search", B::Help),
            ]),
        ]
    }

    pub(super) fn menu_actions(&self, root: Stateful<Div>, cx: &Cx) -> Stateful<Div> {
        let root = root.on_action(
            cx.listener(|s, action: &WindowCommand, w, cx| match action {
                WindowCommand::Minimize => w.minimize_window(),
                WindowCommand::Zoom => w.zoom_window(),
                WindowCommand::FullScreen if s.presentation.is_some() => {
                    s.toggle_presentation(w, cx)
                }
                WindowCommand::FullScreen => w.toggle_fullscreen(),
                WindowCommand::Hide => cx.hide(),
                WindowCommand::HideOthers => cx.hide_other_apps(),
                WindowCommand::ShowAll => cx.unhide_other_apps(),
            }),
        );
        if self.presentation.is_some() {
            return root.on_action(cx.listener(|s, _: &FullScreenGallery, w, cx| {
                s.toggle_presentation(w, cx);
            }));
        }
        // Keep the command list available when opening Actions from More or Help.
        // The palette dismisses itself and refocuses the browser before dispatch.
        if !matches!(
            self.dialog,
            None | Some(Dialog::More | Dialog::Help | Dialog::Actions)
        ) {
            return root;
        }
        let mut root = root.on_action(cx.listener(|s, a: &Browse, w, cx| {
            use Browse::*;
            let cmd = match *a {
                Settings => Cmd::Settings,
                About => Cmd::Show(Dialog::About),
                Help => Cmd::Show(Dialog::Help),
                Actions => Cmd::Show(Dialog::Actions),
                NewCollection => Cmd::NewCollection,
                EmptyCollection => Cmd::EmptyCollection,
                Filters => Cmd::Show(Dialog::Filter),
                Metadata => Cmd::Metadata,
                Sidebar => Cmd::Sidebar,
                Inspector => Cmd::Inspector,
                Mode(mode) => Cmd::Mode(mode),
                Sort(sort) => Cmd::Sort(sort),
                Reverse => Cmd::Reverse,
                Library => Cmd::Scope(Scope::All),
                Favorites => Cmd::Scope(Scope::Favorites),
                Recent => Cmd::Scope(Scope::Recent),
                Duplicates => Cmd::Scope(Scope::Copies),
                Verified => Cmd::Scope(Scope::VerifiedCopies),
                Overview => Cmd::Overview,
            };
            s.run_menu(cmd, w, cx);
        }));
        root = root
            .on_action(bound::<CreateFolder>(
                Cmd::Library(library::Action::New(String::new())),
                cx,
            ))
            .on_action(bound::<SearchCatalogs>(
                Cmd::Searches(searches::Action::Choose),
                cx,
            ));
        if self.last_scan.is_some() {
            root = root.on_action(bound::<LastScanReport>(Cmd::ScanReport(None), cx));
        }
        if !self.index.sources.is_empty()
            && self.progress.is_none()
            && !self.loading
            && !self.history.busy
        {
            root = root.on_action(bound::<RefreshAll>(Cmd::RefreshAll, cx));
        }
        if self.query.is_none() && !self.results.is_empty() {
            root = root
                .on_action(bound::<input::SelectEverything>(Cmd::SelectAll, cx))
                .on_action(bound::<FullScreenGallery>(Cmd::FullScreenGallery, cx))
                .on_action(bound::<ExportResults>(Cmd::Export, cx));
            let n = self.selection_count();
            if n > 0 {
                root = root
                    .on_action(bound::<input::CopySelection>(Cmd::Copy, cx))
                    .on_action(cx.listener(|s, action: &Selected, w, cx| {
                        let cmd = match *action {
                            Selected::CopyPaths => Cmd::Copy,
                            Selected::CopyNames => Cmd::CopyAs(selection::CopyFormat::Name),
                            Selected::CopyRelative => {
                                Cmd::CopyAs(selection::CopyFormat::RelativePath)
                            }
                            Selected::CopyDetails => Cmd::CopyAs(selection::CopyFormat::Details),
                            Selected::Edit => Cmd::Edit,
                            Selected::Favorite => Cmd::Favorite,
                            Selected::Rate(n) => Cmd::Rate(n),
                            Selected::Export => Cmd::ExportSelection,
                            Selected::Organize => Cmd::Organize,
                        };
                        s.run_menu(cmd, w, cx);
                    }));
            }
            if n == 1 {
                let item = self.current().unwrap();
                let original = self.can_use_original(item);
                if self.index.container(item) || original {
                    root = root.on_action(bound::<OpenOriginal>(Cmd::Open, cx));
                }
                if original {
                    root = root.on_action(bound::<RevealOriginal>(Cmd::Reveal, cx));
                }
                if item.archived {
                    root = root.on_action(bound::<LocateArchive>(Cmd::LocateArchive, cx));
                }
                if self.index.has_copy_candidates(self.results[self.selected]) {
                    root = root.on_action(bound::<CompareCopies>(Cmd::CompareCopies, cx));
                }
                if cfg!(target_os = "macos") {
                    if !item.archived && (original || item.thumbnail.is_some()) {
                        root = root.on_action(bound::<QuickLook>(Cmd::QuickLook, cx));
                    }
                    if original {
                        root = root.on_action(bound::<OpenWith>(Cmd::OpenWith, cx));
                    }
                    if self.can_write_finder(item) {
                        root = root.on_action(bound::<FinderTags>(Cmd::FinderTags, cx));
                    }
                }
                root = root.on_action(bound::<Locate>(Cmd::Locate, cx));
            } else if n > 1 {
                root = root.on_action(bound::<ClearMultiSelection>(Cmd::ClearSelection, cx));
            }
        }
        if let Some(source) = self.source() {
            root = root
                .on_action(bound::<CatalogInfo>(Cmd::CatalogInfo, cx))
                .on_action(bound::<OrganizeCatalog>(
                    Cmd::Library(library::Action::Card),
                    cx,
                ))
                .on_action(bound::<GoUp>(Cmd::Up, cx));
            if self.progress.is_none() && !self.loading && !self.history.busy {
                if self.index.online.contains(&source.id) {
                    root = root.on_action(bound::<RefreshCatalog>(Cmd::Refresh, cx));
                    if source.options.checksums {
                        root = root.on_action(bound::<VerifyCatalog>(Cmd::Verify, cx));
                    }
                }
                root = root
                    .on_action(bound::<RenameCatalog>(Cmd::RenameCatalog, cx))
                    .on_action(bound::<RelinkCatalog>(Cmd::RelinkCatalog, cx))
                    .on_action(bound::<RemoveCatalog>(
                        Cmd::Show(Dialog::Remove(source.id)),
                        cx,
                    ));
            }
        }
        if let Scope::Collection(id) = self.loc.scope {
            root = root
                .on_action(bound::<RenameCollection>(Cmd::NameCollection(id), cx))
                .on_action(bound::<DeleteCollection>(
                    Cmd::Show(Dialog::DeleteCollection(id)),
                    cx,
                ));
        }
        root.when(self.history.can_undo(), |e| {
            e.on_action(bound::<input::UndoEdit>(Cmd::UndoAnnotation, cx))
        })
        .when(self.history.can_redo(), |e| {
            e.on_action(bound::<input::RedoEdit>(Cmd::RedoAnnotation, cx))
        })
        .when(
            self.progress.as_ref().is_some_and(|p| p.cancel.is_some()),
            |e| e.on_action(bound::<StopScan>(Cmd::Cancel, cx)),
        )
        .when(!self.past.is_empty(), |e| {
            e.on_action(bound::<GoBack>(Cmd::Back, cx))
        })
        .when(!self.next.is_empty(), |e| {
            e.on_action(bound::<GoForward>(Cmd::Forward, cx))
        })
        .when(!self.loc.search.trim().is_empty(), |e| {
            e.on_action(bound::<SaveSearch>(Cmd::Bookmark, cx))
        })
        .when(!self.loc.search.is_empty() || self.loc.recursive, |e| {
            e.on_action(bound::<ClearSearch>(Cmd::Clear, cx))
        })
        .when(self.mode == Mode::Grid && self.zoom < 5, |e| {
            e.on_action(bound::<LargerThumbnails>(Cmd::Zoom(1), cx))
        })
        .when(self.mode == Mode::Grid && self.zoom > 0, |e| {
            e.on_action(bound::<SmallerThumbnails>(Cmd::Zoom(-1), cx))
        })
    }

    fn run_menu(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Cx) {
        if self.dialog.is_none() {
            self.motion.cancel();
            self.command(cmd, w, cx);
        }
    }

    pub(super) fn actions_menu(&self, cx: &Cx) -> Div {
        col().w(px(554.)).occlude().child(ActionsPanel {
            owner: cx.weak_entity(),
            browser: self.focus.clone(),
            smooth_scroll: self.smooth_scroll,
        })
    }
}

fn bound<A: Action>(cmd: Cmd, cx: &Cx) -> impl Fn(&A, &mut Window, &mut App) + 'static {
    cx.listener(move |s, _, w, cx| s.run_menu(cmd.clone(), w, cx))
}

// Build from the same definitions even when the platform has no global
// menu bar. Keep this view local to the open panel, with no idle work.
#[derive(IntoElement)]
struct ActionsPanel {
    owner: WeakEntity<Workspace>,
    browser: FocusHandle,
    smooth_scroll: bool,
}

impl RenderOnce for ActionsPanel {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        w.use_state(cx, |w, cx| Palette::new(self, w, cx))
    }
}

struct Entry {
    group: String,
    title: String,
    shortcut: String,
    search: String,
    action: Box<dyn Action>,
}

impl ActionsPanel {
    fn collect(&self, menu: OwnedMenu, entries: &mut Vec<Entry>, w: &Window, cx: &App) {
        for item in menu.items {
            match item {
                OwnedMenuItem::Submenu(child) => self.collect(child, entries, w, cx),
                OwnedMenuItem::Action {
                    name,
                    action,
                    disabled: false,
                    ..
                } if !action.partial_eq(&Browse::Actions)
                    && w.is_action_available_in(action.as_ref(), &self.browser, cx) =>
                {
                    let shortcut = w
                        .bindings_for_action_in(action.as_ref(), &self.browser)
                        .first()
                        .and_then(|key| key.keystrokes().first())
                        .map(|key| {
                            key.display(cx.platform_info().os)
                                .to_string()
                                .replace("⌘⇧", "⇧⌘")
                                .replace("ctrl-", "Ctrl+")
                                .replace("alt-", "Alt+")
                                .replace("shift-", "Shift+")
                        })
                        .unwrap_or_default();
                    let group = menu.name.to_string();
                    let aliases = if action.partial_eq(&Browse::Settings) {
                        "preferences options"
                    } else if action.partial_eq(&RevealOriginal) {
                        "reveal file manager"
                    } else if action.partial_eq(&Locate) {
                        "locate enclosing folder"
                    } else if action.partial_eq(&RelinkCatalog) {
                        "relink"
                    } else {
                        ""
                    };
                    let search = format!("{name} {group} {aliases}").to_lowercase();
                    entries.push(Entry {
                        group,
                        title: name,
                        shortcut,
                        search,
                        action,
                    });
                }
                _ => {}
            }
        }
    }
}

struct Palette {
    owner: WeakEntity<Workspace>,
    query: Entity<TextField>,
    entries: Vec<Entry>,
    matches: Vec<usize>,
    cursor: usize,
    scroll: UniformListScrollHandle,
    motion: motion::Motion,
}

impl Palette {
    fn new(panel: ActionsPanel, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut menus = Workspace::menu_bar().map(Menu::owned);
        // Start with the File menu, leaving app management actions at the end.
        menus.sort_by_key(|m| m.name.as_ref() == "openNF");
        let mut entries = Vec::new();
        for menu in menus {
            panel.collect(menu, &mut entries, w, cx);
        }
        let motion = motion::Motion::default();
        motion.set_enabled(panel.smooth_scroll);
        let query = cx.new(|cx| TextField::new("Find an action…", cx));
        query.focus_handle(cx).focus(w, cx);
        cx.subscribe_in(&query, w, |s, field, edit, w, cx| match edit {
            Edit::Changed => {
                let filter = field.read(cx).text().to_lowercase();
                s.matches = s
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| {
                        filter
                            .split_whitespace()
                            .all(|part| entry.search.contains(part))
                    })
                    .map(|(i, _)| i)
                    .collect();
                s.move_to(0, cx);
            }
            Edit::Submit => s.activate(s.cursor, w, cx),
            Edit::Cancel => s.close(None, w, cx),
        })
        .detach();
        Self {
            owner: panel.owner,
            query,
            matches: (0..entries.len()).collect(),
            entries,
            cursor: 0,
            scroll: UniformListScrollHandle::new(),
            motion,
        }
    }

    fn move_to(&mut self, n: usize, cx: &mut Context<Self>) {
        self.motion.cancel();
        self.cursor = n.min(self.matches.len().saturating_sub(1));
        self.scroll
            .scroll_to_item(self.cursor, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn close(&self, action: Option<&dyn Action>, w: &mut Window, cx: &mut Context<Self>) {
        self.motion.cancel();
        let _ = self.owner.update(cx, |s, cx| {
            if matches!(s.dialog, Some(Dialog::Actions)) {
                s.command(Cmd::Dismiss, w, cx);
                if let Some(action) = action {
                    w.dispatch_action(action.boxed_clone(), cx);
                }
            }
        });
    }

    fn activate(&self, n: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(&i) = self.matches.get(n) else {
            return;
        };
        self.close(Some(self.entries[i].action.as_ref()), w, cx);
    }

    fn result(&self, n: usize, cx: &Context<Self>) -> Stateful<Div> {
        let entry = &self.entries[self.matches[n]];
        let active = self.cursor == n;
        row()
            .id(("action", n))
            .w_full()
            .h(px(35.))
            .px(px(10.))
            .gap(px(10.))
            .cursor_pointer()
            .rounded(px(5.))
            .when(active, |e| e.bg(rgb(ACTIVE)))
            .when(!active, |e| e.hover(|e| e.bg(rgb(0x353840))))
            .child(
                label(
                    entry.group.clone(),
                    11.5,
                    if active { ACCENT } else { FAINT },
                )
                .w(px(70.))
                .flex_none(),
            )
            .child(label(entry.title.clone(), 13., TEXT).flex_1())
            .child(label(entry.shortcut.clone(), 12., SOFT).flex_none())
            .on_click(cx.listener(move |s, _, w, cx| s.activate(n, w, cx)))
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let results = uniform_list(
            "actions",
            self.matches.len(),
            cx.processor(|s, rows: std::ops::Range<usize>, _, cx| {
                rows.map(|i| s.result(i, cx)).collect::<Vec<_>>()
            }),
        )
        .size_full();
        let results = self.motion.primary(results, &self.scroll);
        col()
            .w_full()
            .rounded(px(11.))
            .shadow_lg()
            .overflow_hidden()
            .bg(rgb(BAR))
            .border_1()
            .border_color(rgb(0x474952))
            .on_key_down(cx.listener(|s, e: &KeyDownEvent, _, cx| {
                let next = match e.keystroke.key.as_str() {
                    "up" => s.cursor.saturating_sub(1),
                    "down" => s.cursor + 1,
                    "pageup" => s.cursor.saturating_sub(9),
                    "pagedown" => s.cursor + 9,
                    _ => return,
                };
                s.move_to(next, cx);
                cx.stop_propagation();
            }))
            .child(
                row()
                    .h(px(52.))
                    .px(px(15.))
                    .gap(px(10.))
                    .child(glyph("search", 17., ACCENT))
                    .child(div().flex_1().min_w_0().child(self.query.clone()))
                    .child(
                        icon_btn("dismiss-actions", "close", "Close", false)
                            .on_click(cx.listener(|s, _, w, cx| s.close(None, w, cx))),
                    ),
            )
            .child(line())
            .child(col().h(px(328.)).p(px(6.)).justify_center().when_else(
                self.matches.is_empty(),
                |e| {
                    e.items_center()
                        .child(label("No matching actions", 13., SOFT))
                },
                |e| e.child(results),
            ))
            .child(line())
            .child(
                row()
                    .h(px(34.))
                    .px(px(16.))
                    .justify_between()
                    .child(bold(
                        format!("Actions  ·  {}", self.matches.len()),
                        11.5,
                        SOFT,
                    ))
                    .child(label(
                        "↑ ↓  Navigate        Enter  Run        Esc  Close",
                        11.5,
                        SOFT,
                    )),
            )
    }
}

#[cfg(all(test, feature = "visual-test"))]
mod tests {
    use super::{Browse, Cmd, Dialog, Mode, OpenOriginal, RefreshCatalog, Selected, Sort, input};
    use crate::app::tests::workspace;
    use gpui::TestAppContext;

    const MOD: &str = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };

    #[gpui::test]
    fn menus_follow_browser_and_modal_focus(cx: &mut TestAppContext) {
        let (_home, view, cx) = workspace(cx);
        cx.update(|w, cx| {
            let menus = cx.get_menus().unwrap();
            assert_eq!(
                menus.iter().map(|m| m.name.as_ref()).collect::<Vec<_>>(),
                [
                    "openNF", "File", "Edit", "View", "Go", "Catalog", "Window", "Help"
                ]
            );
            assert!(w.is_action_available(&RefreshCatalog, cx));
            assert!(w.is_action_available(&super::CatalogInfo, cx));
            assert!(w.is_action_available(&super::RenameCatalog, cx));
            assert!(w.is_action_available(&super::RelinkCatalog, cx));
            assert!(!w.is_action_available(&input::UndoEdit, cx));
        });
        cx.simulate_keystrokes(&format!("{MOD}-a"));
        view.read_with(cx, |s, _| assert_eq!(s.selection_count(), 2));
        cx.update(|w, cx| {
            assert!(w.is_action_available(&Selected::Export, cx));
            assert!(!w.is_action_available(&OpenOriginal, cx));
        });
        cx.simulate_keystrokes(&format!("{MOD}-shift-a {MOD}-,"));
        cx.dispatch_action(Browse::Mode(Mode::List));
        view.read_with(cx, |s, _| {
            assert_eq!(s.selection_count(), 1);
            assert!(matches!(s.dialog, Some(Dialog::Settings(_))));
            assert_eq!(s.mode, Mode::Grid);
        });
        cx.simulate_keystrokes("escape");
        cx.dispatch_action(Browse::Sort(Sort::Size));
        view.read_with(cx, |s, _| assert_eq!(s.sort, Sort::Size));
        cx.dispatch_action(Selected::Favorite);
        cx.run_until_parked();
        view.read_with(cx, |s, _| assert_eq!(s.index.favorites, 1));
        cx.simulate_keystrokes(&format!("{MOD}-z"));
        cx.run_until_parked();
        view.read_with(cx, |s, _| assert_eq!(s.index.favorites, 0));
        cx.dispatch_action(input::RedoEdit);
        cx.run_until_parked();
        view.read_with(cx, |s, _| assert_eq!(s.index.favorites, 1));
    }

    #[gpui::test]
    fn actions_search_runs_native_command_and_keeps_field_edits_local(cx: &mut TestAppContext) {
        let (_home, view, cx) = workspace(cx);
        // The offscreen backend also discards installed menus.
        cx.update(|_, cx| cx.set_menus([]));
        cx.simulate_keystrokes(&format!("{MOD}-shift-p"));
        view.read_with(cx, |s, _| {
            assert!(matches!(s.dialog, Some(Dialog::Actions)))
        });
        cx.simulate_input("gallery");
        cx.dispatch_action(input::SelectEverything);
        cx.dispatch_action(input::CopySelection);
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "gallery");
        cx.simulate_keystrokes("enter");
        view.read_with(cx, |s, _| {
            assert_eq!(s.mode, Mode::Gallery);
            assert!(s.dialog.is_none());
            assert!(s.loc.search.is_empty());
            assert_eq!(s.selection_count(), 1);
        });
        view.update_in(cx, |s, w, cx| s.command(Cmd::Show(Dialog::More), w, cx));
        view.update_in(cx, |s, w, cx| s.command(Cmd::Show(Dialog::Actions), w, cx));
        cx.simulate_input("sort modified");
        cx.simulate_keystrokes("enter");
        view.read_with(cx, |s, _| assert_eq!(s.sort, Sort::Modified));
        cx.simulate_keystrokes(&format!("{MOD}-shift-p"));
        cx.simulate_input("view");
        cx.simulate_keystrokes("down enter");
        view.read_with(cx, |s, _| assert_eq!(s.mode, Mode::List));
        cx.simulate_keystrokes(&format!("{MOD}-shift-p"));
        cx.simulate_input("no such action");
        cx.simulate_keystrokes("enter");
        view.read_with(cx, |s, _| {
            assert!(matches!(s.dialog, Some(Dialog::Actions)))
        });
        cx.simulate_keystrokes("escape");
        view.read_with(cx, |s, _| assert!(s.dialog.is_none()));
    }
}
