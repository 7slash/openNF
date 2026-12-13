use crate::{
    input::{Edit, TextField},
    style::*,
};
use gpui::{prelude::*, *};
use opennf::{
    browser::{Index, Location, Scope, Sort, byte_size, date, ext, name, tags},
    engine::{Catalog, Item, Library, ScanOptions},
    media::Kind,
};
use rusqlite::Connection;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
mod cache;
mod chrome;
mod dialogs;
mod jobs;
mod scrollbar;
#[cfg(all(test, feature = "visual-test"))]
mod tests;
mod views;
#[cfg(all(feature = "visual-test", target_os = "macos"))]
mod visual;
#[cfg(all(feature = "visual-test", target_os = "macos"))]
pub use visual::render_test;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Grid,
    List,
    Details,
    Columns,
    Gallery,
}
impl Mode {
    const ALL: [Self; 5] = [
        Self::Grid,
        Self::List,
        Self::Details,
        Self::Columns,
        Self::Gallery,
    ];
    fn icon(self) -> &'static str {
        match self {
            Self::Grid => "grid",
            Self::List => "list",
            Self::Details => "details",
            Self::Columns => "columns",
            Self::Gallery => "gallery",
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::Grid => "Grid",
            Self::List => "List",
            Self::Details => "Details",
            Self::Columns => "Columns",
            Self::Gallery => "Gallery",
        }
    }
}
pub struct Settings {
    db: Connection,
    saved: Vec<String>,
}
impl Settings {
    pub fn open(dir: &Path) -> anyhow::Result<Self> {
        let db = Connection::open(dir.join("preferences.sqlite3"))?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS settings(name TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS searches(query TEXT PRIMARY KEY);",
        )?;
        let saved = db
            .prepare("SELECT query FROM searches ORDER BY query COLLATE NOCASE")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Self { db, saved })
    }
    fn get(&self, key: &str) -> String {
        self.db
            .query_row("SELECT value FROM settings WHERE name=?", [key], |row| {
                row.get(0)
            })
            .unwrap_or_default()
    }
    fn set(&self, key: &str, value: &str) {
        if let Err(err) = self
            .db
            .execute("INSERT OR REPLACE INTO settings VALUES(?,?)", [key, value])
        {
            eprintln!("Could not save {key}. {err}");
        }
    }
    fn toggle(&mut self, q: &str) -> anyhow::Result<()> {
        if let Some(i) = self.saved.iter().position(|s| s == q) {
            self.db.execute("DELETE FROM searches WHERE query=?", [q])?;
            self.saved.remove(i);
        } else {
            self.db.execute("INSERT INTO searches VALUES(?)", [q])?;
            self.saved.push(q.into());
            self.saved.sort_by_key(|s| s.to_lowercase());
        }
        Ok(())
    }
}

#[derive(Clone)]
enum Dialog {
    Sort,
    Filter,
    More,
    Help,
    Annotate(i64),
    Remove(i64),
    Configure(Vec<PathBuf>, ScanOptions),
}
#[derive(Clone)]
enum Cmd {
    New,
    Dismiss,
    Show(Dialog),
    Back,
    Forward,
    Up,
    Scope(Scope),
    Recursive,
    Mode(Mode),
    Sidebar,
    Inspector,
    Zoom(i32),
    Sort(Sort),
    Reverse,
    Filter(&'static str),
    Search(String),
    Bookmark,
    Refresh,
    Scan,
    Cancel,
    Remove,
    Open,
    Reveal,
    Favorite,
    Rate(u8),
    Edit,
    Save,
    Copy,
    Export,
    Step(isize),
    Clear,
}
struct Progress {
    cancel: Arc<AtomicBool>,
    status: Arc<Mutex<(usize, String)>>,
}

pub struct Workspace {
    lib: Library,
    prefs: Settings,
    index: Arc<Index>,
    cache: Entity<cache::Previews>,
    query: Option<Task<()>>,
    checking: bool,
    pending_child: Option<i64>,
    loc: Location,
    past: Vec<Location>,
    next: Vec<Location>,
    sort: Sort,
    desc: bool,
    mode: Mode,
    return_mode: Mode,
    zoom: i32,
    sidebar: bool,
    inspector: bool,
    results: Vec<usize>,
    selected: usize,
    bytes: u64,
    columns: usize,
    scroll: UniformListScrollHandle,
    drag: Option<scrollbar::Drag>,
    focus: FocusHandle,
    search: Entity<TextField>,
    tag: Entity<TextField>,
    note: Entity<TextField>,
    dialog: Option<Dialog>,
    notice: Option<String>,
    notice_serial: usize,
    loading: bool,
    progress: Option<Progress>,
}

impl Workspace {
    pub fn new(lib: Library, prefs: Settings, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let search = cx.new(|cx| TextField::new("Search files, tags, metadata…", cx));
        let tag = cx.new(|cx| TextField::new("Separate tags with commas", cx));
        let note = cx.new(|cx| TextField::new("Add a note", cx));
        cx.subscribe_in(
            &search,
            window,
            |this: &mut Self, field, edit, window, cx| match edit {
                Edit::Changed => {
                    this.loc.search = field.read(cx).text().to_owned();
                    this.rebuild(None, cx);
                    cx.notify();
                }
                Edit::Cancel => this.command(Cmd::Clear, window, cx),
                Edit::Submit => this.focus.focus(window, cx),
            },
        )
        .detach();
        for field in [&tag, &note] {
            cx.subscribe_in(
                field,
                window,
                |this: &mut Self, _, edit, w, cx| match edit {
                    Edit::Submit => this.command(Cmd::Save, w, cx),
                    Edit::Cancel => this.command(Cmd::Dismiss, w, cx),
                    _ => {}
                },
            )
            .detach();
        }
        let stored = prefs.get("mode");
        let mode = Mode::ALL
            .into_iter()
            .find(|m| m.icon() == stored)
            .unwrap_or_default();
        let stored = prefs.get("sort");
        let sort = Sort::ALL
            .into_iter()
            .find(|s| s.label() == stored)
            .unwrap_or_default();
        let desc = prefs.get("desc") == "true";
        let zoom = prefs.get("zoom").parse().unwrap_or(2).clamp(0, 5);
        let inspector = prefs.get("inspector") != "false";
        let mut app = Self {
            lib,
            prefs,
            index: Arc::default(),
            cache: cache::Previews::new(cx),
            query: None,
            checking: false,
            pending_child: None,
            loc: Location::default(),
            past: vec![],
            next: vec![],
            mode,
            sort,
            desc,
            return_mode: Mode::Grid,
            zoom,
            sidebar: true,
            inspector,
            results: vec![],
            selected: 0,
            bytes: 0,
            columns: 1,
            scroll: UniformListScrollHandle::new(),
            drag: None,
            focus,
            search,
            tag,
            note,
            dialog: None,
            notice: None,
            notice_serial: 0,
            loading: true,
            progress: None,
        };
        app.reload(None, cx);
        app.watch_sources(cx);
        app
    }

    fn current(&self) -> Option<&Item> {
        self.results
            .get(self.selected)
            .map(|&i| &self.index.items[i])
    }
    fn source(&self) -> Option<&Catalog> {
        if let Scope::Folder(id, _) = self.loc.scope {
            self.index.source(id)
        } else {
            None
        }
    }
    fn current_path(&self) -> Option<PathBuf> {
        let item = self.current()?;
        Some(self.index.source(item.catalog_id)?.root.join(&item.path))
    }
    fn step(&mut self, pos: usize) {
        self.selected = pos.min(self.results.len().saturating_sub(1));
        self.scroll
            .scroll_to_item(self.selected / self.columns, ScrollStrategy::Nearest);
    }
    fn rebuild(&mut self, keep: Option<i64>, cx: &mut Cx) {
        // Dropping the prior task prevents stale matches appearing after another keystroke.
        self.query = None;
        let keep = self.pending_child.take().or(keep);
        let loc = self.loc.clone();
        let (sort, desc) = (self.sort, self.desc);
        let index = self.index.clone();
        let filter = move || {
            let results = index.results(&loc, sort, desc);
            let bytes = results
                .iter()
                .map(|&i| &index.items[i])
                .filter(|i| i.kind != Kind::Folder)
                .fold(0_u64, |s, i| s.saturating_add(i.size));
            let pos = keep
                .and_then(|id| results.iter().position(|&i| index.items[i].id == id))
                .unwrap_or_default();
            (results, bytes, pos)
        };
        if self.index.items.len() < 10_000 {
            let (results, bytes, pos) = filter();
            self.results = results;
            self.bytes = bytes;
            self.step(pos);
            return;
        }
        self.results.clear();
        self.bytes = 0;
        let job = cx.background_spawn(async move { filter() });
        self.query = Some(cx.spawn(async move |this, cx| {
            let (results, bytes, pos) = job.await;
            let _ = this.update(cx, |s, cx| {
                s.results = results;
                s.bytes = bytes;
                s.step(pos);
                s.query = None;
                cx.notify();
            });
        }));
    }
    fn apply(&mut self, location: Location, cx: &mut Context<Self>) {
        self.search
            .update(cx, |field, cx| field.set_text(location.search.clone(), cx));
        self.loc = location;
        self.rebuild(None, cx);
    }
    fn go(&mut self, loc: Location, cx: &mut Context<Self>) {
        if self.loc == loc {
            return;
        }
        self.past.push(self.loc.clone());
        self.next.clear();
        self.apply(loc, cx);
    }
    fn set_mode(&mut self, mode: Mode) {
        if self.mode != Mode::Gallery {
            self.return_mode = self.mode;
        }
        self.mode = mode;
        self.prefs.set("mode", mode.icon());
        self.columns = 1;
        self.step(self.selected);
    }

    fn flash(&mut self, msg: impl Into<String>, cx: &mut Context<Self>) {
        self.notice = Some(msg.into());
        self.notice_serial += 1;
        let serial = self.notice_serial;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            let _ = this.update(cx, |s, cx| {
                if s.notice_serial == serial {
                    s.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn annotate(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        let Some(&idx) = self.results.get(self.selected) else {
            return;
        };
        let mut item = self.index.items[idx].clone();
        match cmd {
            Cmd::Favorite => item.favorite = !item.favorite,
            Cmd::Rate(n) => item.rating = n,
            Cmd::Save => {
                let mut unique = HashSet::new();
                item.tags = tags(self.tag.read(cx).text())
                    .filter(|t| unique.insert(*t))
                    .collect::<Vec<_>>()
                    .join(", ");
                item.note = self.note.read(cx).text().trim().to_owned();
            }
            _ => return,
        }
        if let Err(e) =
            self.lib
                .annotate(item.id, item.rating, item.favorite, &item.tags, &item.note)
        {
            self.flash(format!("Could not save changes. {e}"), cx);
            return;
        }
        let id = item.id;
        let index = Arc::make_mut(&mut self.index);
        index.items[idx] = item;
        index.recount();
        self.rebuild(Some(id), cx);
    }
    fn open(&mut self, reveal: bool, cx: &mut Context<Self>) {
        let (Some(item), Some(path)) = (self.current(), self.current_path()) else {
            return;
        };
        if !reveal && self.index.container(item) {
            self.go(
                Location {
                    scope: Scope::Folder(item.catalog_id, item.path.clone()),
                    ..Default::default()
                },
                cx,
            );
        } else if item.archived {
            self.flash(
                "This is a ZIP entry. Open its containing archive to extract it.",
                cx,
            );
        } else {
            // A network volume may take several seconds to answer.
            let job = cx.background_spawn(async move { path.exists().then_some(path) });
            cx.spawn(async move |this, cx| {
                let result = job.await;
                let _ = this.update(cx, |s, cx| match result {
                    Some(path) if reveal => cx.reveal_path(&shell_path(path)),
                    Some(path) => cx.open_with_system(&shell_path(path)),
                    None => s.flash(
                        "Source unavailable. Reconnect the volume or refresh this catalog.",
                        cx,
                    ),
                });
            })
            .detach();
        }
    }
    fn command(&mut self, cmd: Cmd, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.dialog.take();
        self.focus.focus(window, cx);
        match cmd {
            Cmd::Dismiss => {}
            Cmd::Show(d) => self.dialog = Some(d),
            Cmd::Scope(scope) => self.go(
                Location {
                    scope,
                    ..Default::default()
                },
                cx,
            ),
            Cmd::Up => {
                if let Scope::Folder(id, folder) = &self.loc.scope {
                    let scope = folder
                        .parent()
                        .map_or(Scope::All, |p| Scope::Folder(*id, p.into()));
                    self.go(
                        Location {
                            scope,
                            ..Default::default()
                        },
                        cx,
                    );
                }
            }
            Cmd::Back => {
                if let Some(loc) = self.past.pop() {
                    self.next.push(self.loc.clone());
                    self.apply(loc, cx);
                }
            }
            Cmd::Forward => {
                if let Some(loc) = self.next.pop() {
                    self.past.push(self.loc.clone());
                    self.apply(loc, cx);
                }
            }
            Cmd::Recursive => {
                self.loc.recursive = !self.loc.recursive;
                self.rebuild(None, cx);
            }
            Cmd::Mode(m) => self.set_mode(m),
            Cmd::Sidebar => self.sidebar = !self.sidebar,
            Cmd::Inspector => {
                self.inspector = !self.inspector;
                self.prefs.set("inspector", &self.inspector.to_string());
            }
            Cmd::Zoom(d) => {
                self.zoom = (self.zoom + d).clamp(0, 5);
                self.prefs.set("zoom", &self.zoom.to_string());
            }
            Cmd::Step(delta) => self.step(self.selected.saturating_add_signed(delta)),
            Cmd::Sort(_) | Cmd::Reverse => {
                if let Cmd::Sort(s) = cmd
                    && s != self.sort
                {
                    self.sort = s;
                    self.desc = matches!(
                        s,
                        Sort::Size | Sort::Rating | Sort::Created | Sort::Modified
                    );
                } else {
                    self.desc = !self.desc;
                }
                self.prefs.set("sort", self.sort.label());
                self.prefs.set("desc", &self.desc.to_string());
                self.rebuild(self.current().map(|i| i.id), cx);
            }
            Cmd::Search(search) => self.go(
                Location {
                    search,
                    ..Default::default()
                },
                cx,
            ),
            Cmd::Filter(term) => {
                let remove = self.loc.search.split_whitespace().any(|t| t == term);
                let mut parts: Vec<_> = self
                    .loc
                    .search
                    .split_whitespace()
                    .filter(|&t| {
                        t != term
                            && !matches!(
                                (term, t),
                                ("is:online", "is:offline") | ("is:offline", "is:online")
                            )
                    })
                    .collect();
                if !remove {
                    parts.push(term);
                }
                self.apply(
                    Location {
                        search: parts.join(" "),
                        ..self.loc.clone()
                    },
                    cx,
                );
            }
            Cmd::Clear => self.apply(
                Location {
                    scope: self.loc.scope.clone(),
                    ..Default::default()
                },
                cx,
            ),
            Cmd::Bookmark => {
                let q = self.loc.search.clone();
                if !q.trim().is_empty() {
                    if let Err(err) = self.prefs.toggle(&q) {
                        self.flash(err.to_string(), cx)
                    } else if self.prefs.saved.contains(&q) {
                        self.flash("Saved search across all catalogs", cx)
                    } else {
                        self.flash("Removed saved search", cx)
                    }
                }
            }
            Cmd::New => self.choose(cx),
            Cmd::Refresh => {
                if let Some(s) = self.source() {
                    self.dialog = Some(Dialog::Configure(vec![s.root.clone()], s.options));
                }
            }
            Cmd::Scan => {
                if let Some(Dialog::Configure(path, opts)) = old {
                    self.scan(path, opts, cx);
                }
            }
            Cmd::Cancel => {
                if let Some(p) = &self.progress {
                    p.cancel.store(true, Ordering::Relaxed);
                }
            }
            Cmd::Remove => {
                if let Some(Dialog::Remove(id)) = old {
                    self.remove(id, cx);
                }
            }
            Cmd::Open => self.open(false, cx),
            Cmd::Reveal => self.open(true, cx),
            Cmd::Edit => {
                if let Some(item) = self.current() {
                    self.tag
                        .update(cx, |f, cx| f.set_text(item.tags.clone(), cx));
                    self.note
                        .update(cx, |f, cx| f.set_text(item.note.clone(), cx));
                    self.dialog = Some(Dialog::Annotate(item.id));
                    self.tag.focus_handle(cx).focus(window, cx);
                }
            }
            Cmd::Save if !matches!(old,Some(Dialog::Annotate(id)) if self.current().map(|i|i.id)==Some(id)) =>
            {
                self.flash("The selection changed. Reopen the item to edit it.", cx);
            }
            Cmd::Favorite | Cmd::Rate(_) | Cmd::Save => self.annotate(cmd, cx),
            Cmd::Copy => {
                if let Some(path) = self.current_path() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        path.to_string_lossy().into_owned(),
                    ));
                    self.flash("Path copied", cx);
                }
            }
            Cmd::Export => self.export(cx),
        }
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let key = k.key.as_str();
        if self.dialog.is_some() {
            match key {
                "escape" => self.command(Cmd::Dismiss, w, cx),
                "enter" if matches!(self.dialog, Some(Dialog::Configure(..))) => {
                    self.command(Cmd::Scan, w, cx)
                }
                "tab" if matches!(self.dialog, Some(Dialog::Annotate(_))) => {
                    let tag = self.tag.focus_handle(cx);
                    if tag.is_focused(w) {
                        self.note.focus_handle(cx).focus(w, cx)
                    } else {
                        tag.focus(w, cx)
                    }
                    cx.stop_propagation();
                }
                _ => {}
            }
            return;
        }
        if !self.focus.is_focused(w) {
            return;
        }
        let action = if k.modifiers.platform || k.modifiers.control {
            match key {
                "1" | "2" | "3" | "4" | "5" => {
                    Cmd::Mode(Mode::ALL[key.parse::<usize>().unwrap() - 1])
                }
                "r" => Cmd::Refresh,
                "c" => Cmd::Copy,
                "i" => Cmd::Inspector,
                "[" => Cmd::Back,
                "]" => Cmd::Forward,
                "up" => Cmd::Up,
                "down" => Cmd::Open,
                _ => return,
            }
        } else {
            match key {
                "escape" if !self.loc.search.is_empty() => Cmd::Clear,
                "escape" if self.mode == Mode::Gallery => Cmd::Mode(self.return_mode),
                "space" => Cmd::Mode(if self.mode == Mode::Gallery {
                    self.return_mode
                } else {
                    Mode::Gallery
                }),
                "enter" => Cmd::Open,
                "f" => Cmd::Favorite,
                "i" => Cmd::Inspector,
                "backspace" => Cmd::Back,
                "left" if self.mode == Mode::Columns => Cmd::Up,
                "right"
                    if self.mode == Mode::Columns
                        && self.current().is_some_and(|i| self.index.container(i)) =>
                {
                    Cmd::Open
                }
                "left" => Cmd::Step(-1),
                "right" => Cmd::Step(1),
                "up" => Cmd::Step(-(self.columns as isize)),
                "down" => Cmd::Step(self.columns as isize),
                "home" => Cmd::Step(isize::MIN),
                "end" => Cmd::Step(isize::MAX),
                "0" | "1" | "2" | "3" | "4" | "5" => Cmd::Rate(key.parse().unwrap()),
                "/" => {
                    self.search.focus_handle(cx).focus(w, cx);
                    cx.stop_propagation();
                    return;
                }
                _ => return,
            }
        };
        self.command(action, w, cx);
        cx.stop_propagation();
    }
}
type Cx<'a> = Context<'a, Workspace>;
fn click(cmd: Cmd, cx: &Cx) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(move |this, _, w, cx| {
        cx.stop_propagation();
        this.command(cmd.clone(), w, cx)
    })
}

fn shell_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        // Windows shell handlers expect DOS/UNC names, while filesystem I/O accepts verbatim paths.
        let mut parts = path.components();
        if let Some(Component::Prefix(prefix)) = parts.next() {
            let mut normal = match prefix.kind() {
                Prefix::VerbatimDisk(letter) => PathBuf::from(format!("{}:", letter as char)),
                Prefix::VerbatimUNC(host, share) => PathBuf::from(r"\\").join(host).join(share),
                _ => return path,
            };
            for part in parts {
                normal.push(part.as_os_str());
            }
            return normal;
        }
    }
    path
}
