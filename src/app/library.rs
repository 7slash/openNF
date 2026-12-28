//! Virtual catalog folders live in the workspace database. Moving a catalog
//! here changes neither the original path nor the identity of the drive.
use super::*;
use anyhow::{Result, ensure};
use rusqlite::params;
use std::collections::{BTreeMap, HashMap};

#[derive(Default, Clone)]
pub(super) struct Card {
    pub folder: String,
    pub location: String,
    pub notes: String,
}

#[derive(Clone)]
pub(super) enum Entry {
    Folder(String),
    Catalog(usize),
}

#[derive(Default)]
pub(super) struct Tree {
    pub cards: HashMap<i64, Card>,
    pub folders: BTreeMap<String, bool>,
    pub rows: Vec<(usize, Entry)>,
}

#[derive(Clone)]
pub(super) enum Panel {
    Folder(Option<String>),
    Delete(String),
    Card(i64),
}

#[derive(Clone)]
pub(super) enum Action {
    New(String),
    Edit(String),
    Toggle(String),
    Browse(String),
    Card,
    Save,
}

fn normalized(input: &str) -> Result<String> {
    let parts = input
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    ensure!(
        parts.len() <= 32
            && parts
                .iter()
                .all(|p| p.chars().count() <= 80 && !matches!(*p, "." | "..")),
        "Use up to 32 levels with names of 1–80 characters."
    );
    Ok(parts.join("/"))
}

fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    path.match_indices('/')
        .map(|(n, _)| &path[..n])
        .chain(std::iter::once(path))
        .filter(|s| !s.is_empty())
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(p, _)| p)
}

fn inside(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|tail| tail.starts_with('/'))
}

fn ensure_path(db: &Connection, path: &str) -> Result<()> {
    for component in ancestors(path) {
        db.execute(
            "INSERT INTO catalog_folders(path,folded) VALUES(?,0)
            ON CONFLICT(path) DO UPDATE SET folded=0",
            [component],
        )?;
    }
    Ok(())
}

impl Tree {
    /// Match all terms across the catalog and its local description. Never
    /// probe the source when narrowing a list of disconnected drives.
    pub(super) fn matches(&self, catalog: &Catalog, lowercase: &str) -> bool {
        if lowercase.trim().is_empty() {
            return true;
        }
        let mut haystack = format!("{}\n{}", catalog.name, catalog.root.display());
        if let Some(card) = self.cards.get(&catalog.id) {
            for field in [&card.location, &card.folder, &card.notes] {
                haystack.push('\n');
                haystack.push_str(field);
            }
        }
        let lower = haystack.to_lowercase();
        lowercase.split_whitespace().all(|q| lower.contains(q))
    }

    pub(super) fn load(db: &Connection) -> Result<Self> {
        db.execute_batch("CREATE TABLE IF NOT EXISTS catalog_folders(path TEXT PRIMARY KEY,folded INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS catalog_cards(catalog INTEGER PRIMARY KEY,folder TEXT NOT NULL,
                location TEXT NOT NULL,notes TEXT NOT NULL);")?;
        let folders = db
            .prepare("SELECT path,folded FROM catalog_folders")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let cards = db
            .prepare("SELECT catalog,folder,location,notes FROM catalog_cards")?
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    Card {
                        folder: r.get(1)?,
                        location: r.get(2)?,
                        notes: r.get(3)?,
                    },
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Self {
            folders,
            cards,
            rows: vec![],
        })
    }

    // Flatten once per change. Rendering or scrolling is O(visible rows).
    pub(super) fn rebuild(&mut self, sources: &[Catalog]) {
        let mut by_parent: HashMap<&str, Vec<&str>> = HashMap::new();
        for path in self.folders.keys() {
            by_parent.entry(parent(path)).or_default().push(path);
        }
        let mut disks: HashMap<&str, Vec<usize>> = HashMap::new();
        for (n, c) in sources.iter().enumerate() {
            let folder = self
                .cards
                .get(&c.id)
                .map(|c| c.folder.as_str())
                .filter(|p| self.folders.contains_key(*p))
                .unwrap_or("");
            disks.entry(folder).or_default().push(n);
        }
        self.rows.clear();
        let mut stack = vec![("", 0)];
        while let Some((path, depth)) = stack.pop() {
            if !path.is_empty() {
                self.rows.push((depth - 1, Entry::Folder(path.into())));
                if self.folders[path] {
                    continue;
                }
            }
            self.rows.extend(
                disks
                    .get(path)
                    .into_iter()
                    .flatten()
                    .map(|&i| (depth, Entry::Catalog(i))),
            );
            if let Some(children) = by_parent.get(path) {
                stack.extend(children.iter().rev().map(|&p| (p, depth + 1)));
            }
        }
    }

    fn save(&self, db: &mut Connection, panel: &Panel, values: [&str; 3]) -> Result<()> {
        let path = if matches!(panel, Panel::Delete(_)) {
            String::new()
        } else {
            normalized(values[0])?
        };
        let tx = db.transaction()?;
        match panel {
            Panel::Card(id) => {
                ensure_path(&tx, &path)?;
                tx.execute("INSERT OR REPLACE INTO catalog_cards(catalog,folder,location,notes) VALUES(?,?,?,?)",
                    params![id,path,values[1].trim(),values[2].trim()])?;
            }
            Panel::Folder(None) => {
                ensure!(
                    !path.is_empty() && !self.folders.contains_key(&path),
                    "Enter a new folder path."
                );
                ensure_path(&tx, &path)?;
            }
            Panel::Folder(Some(old)) | Panel::Delete(old) => {
                let deleting = matches!(panel, Panel::Delete(_));
                let dest = if deleting { parent(old) } else { &path };
                if !deleting && old == dest {
                    return Ok(());
                }
                ensure!(
                    deleting
                        || (!dest.is_empty()
                            && !inside(dest, old)
                            && !self.folders.contains_key(dest)),
                    "Choose a new path outside this folder."
                );
                let moved = |p: &str| -> Result<String> {
                    let suffix = &p[old.len()..];
                    normalized(&format!("{dest}{suffix}"))
                };
                ensure_path(&tx, parent(dest))?;
                // Move children up when removing a folder. Never merge names silently.
                for (p, folded) in &self.folders {
                    if !inside(p, old) {
                        continue;
                    }
                    if deleting && p == old {
                        tx.execute("DELETE FROM catalog_folders WHERE path=?", [p])?;
                    } else {
                        let new = moved(p)?;
                        ensure!(
                            !self.folders.contains_key(&new),
                            "Another folder has that name. Rename it before moving."
                        );
                        tx.execute(
                            "UPDATE catalog_folders SET path=?,folded=? WHERE path=?",
                            params![new, folded, p],
                        )?;
                    }
                }
                for (id, c) in &self.cards {
                    if inside(&c.folder, old) {
                        tx.execute(
                            "UPDATE catalog_cards SET folder=? WHERE catalog=?",
                            params![moved(&c.folder)?, id],
                        )?;
                    }
                }
            }
        }
        tx.commit()?;
        Ok(())
    }
}

impl Workspace {
    fn reload_tree(&mut self) -> Result<()> {
        let mut tree = Tree::load(&self.prefs.db)?;
        tree.rebuild(&self.index.sources);
        self.prefs.tree = tree;
        self.collapsed &= !1;
        self.prefs.set("sections", &self.collapsed.to_string());
        Ok(())
    }

    /// Move the catalog card only. Use its current shelf and notes even if
    /// the card changed after the gesture started.
    pub(super) fn move_catalog(&mut self, id: i64, folder: &str, cx: &mut Cx) {
        if self.dialog.is_some() || self.index.source(id).is_none() {
            return;
        }
        let tree = &self.prefs.tree;
        if !folder.is_empty() && !tree.folders.contains_key(folder) {
            self.flash("That catalog folder no longer exists.", cx);
            return;
        }
        let card = tree.cards.get(&id).cloned().unwrap_or_default();
        if card.folder == folder {
            return;
        }
        let result = tree
            .save(
                &mut self.prefs.db,
                &Panel::Card(id),
                [folder, &card.location, &card.notes],
            )
            .and_then(|_| self.reload_tree());
        match result {
            Ok(()) if folder.is_empty() => self.flash("Moved to the top level of Catalogs", cx),
            Ok(()) => self.flash(format!("Moved catalog to “{folder}”"), cx),
            Err(e) => self.flash(e.to_string(), cx),
        }
    }

    pub(super) fn library_command(
        &mut self,
        action: Action,
        old: Option<Dialog>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        let tree = &self.prefs.tree;
        let (panel, values) = match action {
            Action::Toggle(path) => {
                if let Some(open) = tree.folders.get(&path) {
                    match self.prefs.db.execute(
                        "UPDATE catalog_folders SET folded=? WHERE path=?",
                        params![!open, path],
                    ) {
                        Ok(_) => {
                            self.prefs.tree.folders.insert(path, !open);
                            self.prefs.tree.rebuild(&self.index.sources);
                        }
                        Err(e) => self.flash(e.to_string(), cx),
                    }
                }
                return;
            }
            Action::Browse(path) => {
                let mut ids = self
                    .index
                    .sources
                    .iter()
                    .filter(|c| {
                        tree.cards
                            .get(&c.id)
                            .is_some_and(|card| inside(&card.folder, &path))
                    })
                    .map(|c| c.id)
                    .collect::<Vec<_>>();
                ids.sort_unstable();
                if ids.is_empty() {
                    self.flash(
                        "This folder is empty. Drag a catalog here or edit its details.",
                        cx,
                    );
                } else {
                    self.go(
                        Location {
                            scope: Scope::Catalogs(ids),
                            ..Default::default()
                        },
                        cx,
                    );
                }
                return;
            }
            Action::New(path) => (Panel::Folder(None), [path, String::new(), String::new()]),
            Action::Edit(path) => (
                Panel::Folder(Some(path.clone())),
                [path, String::new(), String::new()],
            ),
            Action::Card => {
                let Some(source) = self.menu_source(&old) else {
                    return;
                };
                let card = tree.cards.get(&source.id).cloned().unwrap_or_default();
                (
                    Panel::Card(source.id),
                    [card.folder, card.location, card.notes],
                )
            }
            Action::Save => {
                let Some(Dialog::Library(panel)) = old else {
                    return;
                };
                let fields = self.fields.each_ref().map(|field| field.read(cx).text());
                let result = tree
                    .save(&mut self.prefs.db, &panel, fields)
                    .and_then(|_| self.reload_tree());
                match result {
                    Ok(()) => {
                        self.flash("Catalog library updated", cx);
                    }
                    Err(e) => {
                        self.dialog = Some(Dialog::Library(panel));
                        self.flash(e.to_string(), cx);
                    }
                }
                return;
            }
        };
        self.dialog = Some(Dialog::Library(panel));
        self.fill_fields(values, w, cx);
    }

    pub(super) fn library_panel(&self, panel: Panel, cx: &Cx) -> Div {
        use dialogs::{actions, body, field, modal};
        match panel {
            Panel::Card(id) => {
                let mut panel = modal("Organize catalog", cx).w(px(488.)).gap(px(10.));
                if let Some(source) = self.index.source(id) {
                    panel = panel.child(bold(source.name.clone(), 13., ACCENT).text_ellipsis_middle());
                }
                panel = panel.child(field("Catalog folder", &self.fields[0]));
                if !self.prefs.tree.folders.is_empty() {
                    panel = panel.child(self.folder_choices(id, cx));
                }
                let help = "Type a path like Clients/2026 or leave blank for the top level.";
                panel.child(body(help).text_size(px(12.)))
                    .child(field("Physical location", &self.fields[1]))
                    .child(dialogs::note_field("Catalog notes", &self.fields[2]))
                    .child(actions("Save", Cmd::Library(Action::Save), cx))
            }
            Panel::Folder(ref old) => {
                let title = if old.is_some() { "Edit catalog folder" } else { "New catalog folder" };
                let mut panel = modal(title, cx)
                    .child(field("Folder path", &self.fields[0]))
                    .child(body("Use / between levels, for example Archive/2026. Changes affect only the sidebar."));
                if let Some(p) = old {
                    let new = Cmd::Library(Action::New(format!("{p}/")));
                    let delete = Cmd::Show(Dialog::Library(Panel::Delete(p.clone())));
                    panel = panel.child(
                        row().gap(px(8.))
                            .child(button("subfolder", "New subfolder…", "plus", false).on_click(click(new, cx)))
                            .child(button("delete-folder", "Remove folder…", "trash", false).on_click(click(delete, cx)))
                    );
                }
                let action = if old.is_some() { "Save" } else { "Create" };
                panel.child(actions(action, Cmd::Library(Action::Save), cx))
            }
            Panel::Delete(p) => modal("Remove catalog folder?", cx)
                .child(bold(p, 13., TEXT).text_ellipsis_middle())
                .child(body("The catalogs and subfolders in this folder will move up one level. All original files and snapshots stay in place."))
                .child(actions("Remove Folder", Cmd::Library(Action::Save), cx))
        }
    }

    fn folder_choices(&self, id: i64, cx: &Cx) -> Div {
        let mut paths = std::iter::once(String::new())
            .chain(self.prefs.tree.folders.keys().cloned())
            .collect::<Vec<_>>();
        // Keep the saved folder in view. Don't reorder choices as the user types.
        if let Some(card) = self.prefs.tree.cards.get(&id)
            && let Some(pos) = paths.iter().position(|p| *p == card.folder)
            && pos > 1
        {
            paths[1..=pos].rotate_right(1);
        }
        let height = paths.len().min(3) as f32 * 26.;
        col().bg(rgb(BASE)).rounded(px(6.)).child(
            uniform_list(
                "folder-choices",
                paths.len(),
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|n| {
                            let p = paths[n].clone();
                            let selected = s.fields[0].read(cx).text() == p;
                            row()
                                .id(("choose-folder", n))
                                .h(px(26.))
                                .w_full()
                                .px(px(9.))
                                .gap(px(7.))
                                .cursor_pointer()
                                .when(selected, |row| row.bg(rgb(ACTIVE)))
                                .hover(|e| e.bg(rgb(ACTIVE)))
                                .child(glyph(if n == 0 { "library" } else { "folder" }, 14., SOFT))
                                .child(
                                    label(
                                        if n == 0 {
                                            "Top level".into()
                                        } else {
                                            p.clone()
                                        },
                                        12.,
                                        if selected { ACCENT } else { TEXT },
                                    )
                                    .flex_1()
                                    .text_ellipsis_middle(),
                                )
                                .when(selected, |e| e.child(glyph("check", 13., ACCENT)))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.fields[0].update(cx, |f, cx| f.set_text(p.clone(), cx));
                                    cx.notify();
                                }))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .with_decoration(scrollbar::Bar::new(
                cx,
                &self.panel_scroll,
                "folders-scrollbar",
            ))
            .track_scroll(&self.panel_scroll)
            .h(px(height))
            .w_full(),
        )
    }
}
