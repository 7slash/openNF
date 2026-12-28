//! Saved searches persist the actual search location, including native paths.
//! A removed catalog never silently turns a scoped search into a global one.
use super::*;
use anyhow::{Result, ensure};
use opennf::engine::{decode, encode};
use rusqlite::params;
use std::collections::BTreeSet;

pub(super) struct Saved {
    pub id: i64,
    pub name: String,
    pub location: Location,
}

#[derive(Clone)]
pub(super) enum Panel {
    Choose,
    Edit(Option<i64>),
}

#[derive(Clone)]
pub(super) enum Action {
    Choose,
    Recall(i64),
    Edit(i64),
    Duplicate(i64),
    Save,
    Delete(i64),
}

#[derive(Default)]
pub(super) struct Selection {
    pub scope: Scope,
    pub selected: BTreeSet<i64>,
    pub custom: bool,
    recursive: bool,
    pub scroll: UniformListScrollHandle,
}

impl Selection {
    fn new(location: &Location, choose: bool) -> Self {
        let selected = match &location.scope {
            Scope::Catalogs(ids) => ids.iter().copied().collect(),
            Scope::Folder(id, _) => BTreeSet::from([*id]),
            _ => BTreeSet::new(),
        };
        Self {
            scope: location.scope.clone(),
            custom: choose || matches!(location.scope, Scope::Catalogs(_)),
            selected,
            recursive: location.recursive,
            scroll: UniformListScrollHandle::new(),
        }
    }
    fn scope(&self) -> Scope {
        if self.custom {
            if self.selected.is_empty() {
                Scope::All
            } else {
                Scope::Catalogs(self.selected.iter().copied().collect())
            }
        } else {
            self.scope.clone()
        }
    }
}

impl Saved {
    pub fn load(db: &Connection) -> Result<Vec<Self>> {
        let mut stmt=db.prepare("SELECT id,name,query,scope,argument,path,recursive FROM saved_searches ORDER BY name COLLATE NOCASE, id")?;
        let mut rows = stmt.query([])?;
        let mut saved = Vec::new();
        while let Some(r) = rows.next()? {
            let a: String = r.get(4)?;
            let scope = match r.get::<_, String>(3)?.as_str() {
                "all" => Scope::All,
                "recent" => Scope::Recent,
                "favorites" => Scope::Favorites,
                "copies" => Scope::Copies,
                "verified" => Scope::VerifiedCopies,
                "catalogs" => Scope::Catalogs(
                    a.split(',')
                        .map(str::parse)
                        .collect::<Result<Vec<i64>, _>>()?,
                ),
                "folder" => Scope::Folder(a.parse()?, decode(r.get(5)?)),
                "collection" => Scope::Collection(a.parse()?),
                "tag" => Scope::Tag(a),
                "kind" => Scope::Kind(
                    Kind::ALL
                        .into_iter()
                        .find(|k| k.label() == a)
                        .ok_or_else(|| anyhow::anyhow!("Unknown saved file type"))?,
                ),
                _ => anyhow::bail!("Unknown saved search scope"),
            };
            saved.push(Self {
                id: r.get(0)?,
                name: r.get(1)?,
                location: Location {
                    search: r.get(2)?,
                    scope,
                    recursive: r.get(6)?,
                },
            });
        }
        Ok(saved)
    }

    pub(super) fn migrate(db: &mut Connection) -> Result<Vec<Self>> {
        let tx = db.transaction()?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS saved_searches(
            id INTEGER PRIMARY KEY, name TEXT NOT NULL,query TEXT NOT NULL,scope TEXT NOT NULL,
            argument TEXT NOT NULL DEFAULT '', path BLOB NOT NULL DEFAULT X'', recursive INTEGER NOT NULL DEFAULT 0);
            INSERT INTO saved_searches(name,query,scope) SELECT query,query,'all' FROM searches;
            DELETE FROM searches;")?;
        let saved = Self::load(&tx)?;
        tx.commit()?;
        Ok(saved)
    }
}

impl Settings {
    pub(super) fn saved_here(&self, location: &Location) -> Option<&Saved> {
        self.saved.iter().find(|s| s.location == *location)
    }
    fn save_search(&mut self, id: Option<i64>, name: &str, loc: &Location) -> Result<()> {
        let name = name.trim();
        ensure!(
            !loc.search.trim().is_empty(),
            "Enter search terms before saving."
        );
        ensure!(!name.is_empty(), "Enter a search name.");
        ensure!(
            !self
                .saved
                .iter()
                .any(|s| Some(s.id) != id && s.name.eq_ignore_ascii_case(name)),
            "Choose a different search name."
        );
        let (scope, arg) = match &loc.scope {
            Scope::All => ("all", String::new()),
            Scope::Favorites => ("favorites", String::new()),
            Scope::Copies => ("copies", String::new()),
            Scope::VerifiedCopies => ("verified", String::new()),
            Scope::Recent => ("recent", String::new()),
            Scope::Tag(t) => ("tag", t.clone()),
            Scope::Kind(k) => ("kind", k.label().into()),
            Scope::Collection(i) => ("collection", i.to_string()),
            Scope::Folder(i, _) => ("folder", i.to_string()),
            Scope::Catalogs(ids) => (
                "catalogs",
                ids.iter().map(i64::to_string).collect::<Vec<_>>().join(","),
            ),
        };
        let path = if let Scope::Folder(_, p) = &loc.scope {
            p.as_path()
        } else {
            Path::new("")
        };
        self.db.execute("INSERT INTO saved_searches(id,name,query,scope,argument,path,recursive) VALUES(?,?,?,?,?,?,?)
            ON CONFLICT(id) DO UPDATE SET name=excluded.name,query=excluded.query,scope=excluded.scope,
            argument=excluded.argument,path=excluded.path,recursive=excluded.recursive",
            params![id,name,loc.search,scope,arg,encode(path),loc.recursive])?;
        self.saved = Saved::load(&self.db)?;
        Ok(())
    }
}

impl Workspace {
    pub(super) fn bookmark(&mut self, id: Option<i64>, w: &mut Window, cx: &mut Cx) {
        let existing = id.and_then(|id| self.prefs.saved.iter().find(|s| s.id == id));
        let loc = existing.map_or(&self.loc, |s| &s.location);
        if loc.search.trim().is_empty() {
            return;
        }
        let name = existing.map_or_else(|| loc.search.clone(), |s| s.name.clone());
        let query = loc.search.clone();
        self.scope_choice = Selection::new(loc, false);
        self.dialog = Some(Dialog::Searches(Panel::Edit(id)));
        self.fill_fields([name, query, String::new()], w, cx);
        self.fields[0].update(cx, |f, cx| f.highlight(cx));
    }

    pub(super) fn search_command(
        &mut self,
        action: Action,
        old: Option<Dialog>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        match action {
            Action::Choose => {
                self.scope_choice = Selection::new(&self.loc, true);
                self.dialog = Some(Dialog::Searches(Panel::Choose));
                self.fields[2].update(cx, |f, cx| {
                    f.set_multiline(false);
                    f.set_text(String::new(), cx);
                });
                if self.can_filter_catalogs() {
                    self.fields[2].focus_handle(cx).focus(w, cx);
                }
            }
            Action::Edit(id) => self.bookmark(Some(id), w, cx),
            Action::Duplicate(id) => {
                if let Some(saved) = self.prefs.saved.iter().find(|s| s.id == id) {
                    let mut name = format!("{} copy", saved.name);
                    for n in 2.. {
                        if !self
                            .prefs
                            .saved
                            .iter()
                            .any(|s| s.name.eq_ignore_ascii_case(&name))
                        {
                            break;
                        }
                        name = format!("{} copy {n}", saved.name);
                    }
                    let query = saved.location.search.clone();
                    self.scope_choice = Selection::new(&saved.location, false);
                    self.dialog = Some(Dialog::Searches(Panel::Edit(None)));
                    self.fill_fields([name, query, String::new()], w, cx);
                    self.fields[0].update(cx, |f, cx| f.highlight(cx));
                }
            }
            Action::Recall(id) => {
                if let Some(saved) = self.prefs.saved.iter().find(|s| s.id == id) {
                    let location = saved.location.clone();
                    let missing = match &location.scope {
                        Scope::Folder(id, path) => {
                            self.index.source(*id).is_none()
                                || (!path.as_os_str().is_empty()
                                    && !self.index.contains_folder(*id, path))
                        }
                        Scope::Collection(id) => {
                            !self.index.collections.iter().any(|c| c.id == *id)
                        }
                        Scope::Tag(name) => self.index.tags.get(name).is_none(),
                        Scope::Catalogs(ids) => {
                            ids.iter().all(|id| self.index.source(*id).is_none())
                        }
                        _ => false,
                    };
                    if missing {
                        self.flash("Saved location is missing. Right-click the search to change its scope.",cx);
                        return;
                    }
                    if let Scope::Catalogs(ids) = &location.scope
                        && ids.iter().any(|id| self.index.source(*id).is_none())
                    {
                        self.flash("Some saved catalogs were removed. Showing matches in the remaining catalogs.",cx);
                    }
                    self.go(location, cx);
                }
            }
            Action::Save => {
                let mut scope = self.scope_choice.scope();
                if let Scope::Catalogs(ids) = &mut scope {
                    ids.retain(|id| self.index.source(*id).is_some());
                    if ids.is_empty() {
                        self.dialog = old;
                        self.flash("Those catalogs were removed. Choose another catalog or clear the selection.",cx);
                        return;
                    }
                }
                let mut location = Location {
                    recursive: self.scope_choice.recursive && matches!(scope, Scope::Folder(..)),
                    scope,
                    search: self.loc.search.clone(),
                };
                if let Some(Dialog::Searches(Panel::Edit(id))) = old {
                    location.search = self.fields[1].read(cx).text().trim().to_owned();
                    let name = self.fields[0].read(cx).text();
                    if let Err(e) = self.prefs.save_search(id, name, &location) {
                        self.dialog = old;
                        self.flash(e.to_string(), cx);
                        return;
                    }
                    self.collapsed &= !(1 << 2);
                    self.prefs.set("sections", &self.collapsed.to_string());
                    self.flash("Search saved", cx);
                }
                self.go(location, cx);
            }
            Action::Delete(id) => {
                let result = self
                    .prefs
                    .db
                    .execute("DELETE FROM saved_searches WHERE id=?", [id]);
                match result {
                    Ok(_) => self.prefs.saved.retain(|s| s.id != id),
                    Err(e) => self.flash(e.to_string(), cx),
                }
            }
        }
    }

    pub(super) fn can_filter_catalogs(&self) -> bool {
        self.scope_choice.custom && self.index.sources.len() > 4
    }

    pub(super) fn search_panel(&self, panel: Panel, cx: &Cx) -> Div {
        use dialogs::{body, field, modal};
        let editing = matches!(panel, Panel::Edit(_));
        let mut panel_view = modal(
            match panel {
                Panel::Choose => "Search catalogs",
                Panel::Edit(None) => "Save search",
                Panel::Edit(Some(_)) => "Edit saved search",
            },
            cx,
        )
        .w(px(486.))
        .gap(px(12.));
        if editing {
            panel_view = panel_view
                .child(field("Name", &self.fields[0]))
                .child(field("Search terms", &self.fields[1]));
        }
        let choice = &self.scope_choice;
        let summary = match choice.scope() {
            Scope::All => "All catalogs".into(),
            Scope::Catalogs(v) => {
                let missing = v
                    .iter()
                    .filter(|id| self.index.source(**id).is_none())
                    .count();
                if missing == 0 {
                    format!("{} selected", v.len())
                } else {
                    format!("{} selected  ·  {missing} removed", v.len() - missing)
                }
            }
            scope => self.scope_title(&scope),
        };
        let filterable = self.can_filter_catalogs();
        let query = if filterable {
            self.fields[2].read(cx).text().to_lowercase()
        } else {
            String::new()
        };
        let shown = Arc::new(
            self.index
                .sources
                .iter()
                .enumerate()
                .filter(|(_, c)| choice.custom && self.prefs.tree.matches(c, &query))
                .map(|(n, _)| n)
                .collect::<Vec<_>>(),
        );
        panel_view = panel_view.child(
            row()
                .gap(px(6.))
                .child(bold(summary, 13., ACCENT).flex_1())
                .when(!choice.custom, |e| {
                    e.child(
                        button("choose-locations", "Choose catalogs…", "drive", false).on_click(
                            cx.listener(|s, _, w, cx| {
                                s.scope_choice.custom = true;
                                if s.can_filter_catalogs() {
                                    s.fields[2].focus_handle(cx).focus(w, cx);
                                }
                                cx.notify()
                            }),
                        ),
                    )
                })
                .when(filterable && !shown.is_empty(), |e| {
                    let ids = shown
                        .iter()
                        .map(|&n| self.index.sources[n].id)
                        .collect::<Vec<_>>();
                    let remove = ids.iter().all(|id| choice.selected.contains(id));
                    e.child(
                        button(
                            "toggle-shown",
                            if remove {
                                "Deselect shown"
                            } else {
                                "Select shown"
                            },
                            "check",
                            false,
                        )
                        .debug_selector(|| "toggle-shown".into())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            for &id in &ids {
                                if remove {
                                    s.scope_choice.selected.remove(&id);
                                } else {
                                    s.scope_choice.selected.insert(id);
                                }
                            }
                            cx.notify()
                        })),
                    )
                })
                .when(choice.custom && !choice.selected.is_empty(), |e| {
                    e.child(
                        button("all-locations", "Clear selection", "library", false).on_click(
                            cx.listener(|s, _, _, cx| {
                                s.scope_choice.selected.clear();
                                cx.notify()
                            }),
                        ),
                    )
                }),
        );
        if choice.custom {
            if filterable {
                panel_view = panel_view.child(field(
                    "Filter by name, path, folder, location or note",
                    &self.fields[2],
                ));
            }
            let n = self
                .index
                .sources
                .len()
                .clamp(1, if editing { 3 } else { 6 });
            let height = px(n as f32 * 34.);
            panel_view = if shown.is_empty() {
                panel_view.child(
                    row()
                        .w_full()
                        .h(height)
                        .justify_center()
                        .rounded(px(6.))
                        .bg(rgb(BASE))
                        .child(label("No catalogs match", 13., SOFT)),
                )
            } else {
                panel_view.child(
                    uniform_list(
                        "scope-picker",
                        shown.len(),
                        cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|pos| {
                                    let n = shown[pos];
                                    let source = &s.index.sources[n];
                                    let id = source.id;
                                    let selected = s.scope_choice.selected.contains(&id);
                                    let location = s
                                        .prefs
                                        .tree
                                        .cards
                                        .get(&id)
                                        .map(|c| c.location.as_str())
                                        .unwrap_or_default();
                                    let path =
                                        shell_path(source.root.clone()).display().to_string();
                                    let description = if location.is_empty() {
                                        path.clone()
                                    } else {
                                        format!("{location}  ·  {path}")
                                    };
                                    let online = s.index.online.contains(&id);
                                    row()
                                        .id(("scope", n))
                                        .role(Role::CheckBox)
                                        .aria_label(source.name.clone())
                                        .aria_description(description.clone())
                                        .aria_toggled(selected.into())
                                        .tooltip(move |_, cx| {
                                            cx.new(|_| Tip(description.clone())).into()
                                        })
                                        .w_full()
                                        .min_w_0()
                                        .debug_selector(move || format!("scope-{n}"))
                                        .h(px(34.))
                                        .px(px(9.))
                                        .gap(px(9.))
                                        .cursor_pointer()
                                        .when(selected, |e| e.bg(rgb(ACTIVE)))
                                        .hover(|e| e.bg(rgb(0x393c46)))
                                        .child(glyph(
                                            if selected { "check" } else { "drive" },
                                            15.,
                                            if selected { ACCENT } else { FAINT },
                                        ))
                                        .child(
                                            label(source.name.clone(), 13., TEXT)
                                                .w(px(158.))
                                                .flex_none()
                                                .text_ellipsis_middle(),
                                        )
                                        .child(
                                            label(
                                                if location.is_empty() {
                                                    path
                                                } else {
                                                    location.to_owned()
                                                },
                                                11.,
                                                SOFT,
                                            )
                                            .min_w_0()
                                            .flex_1()
                                            .text_ellipsis_start(),
                                        )
                                        .child(
                                            row()
                                                .w(px(55.))
                                                .gap(px(5.))
                                                .flex_none()
                                                .child(dot(if online { GOOD } else { GOLD }))
                                                .child(label(
                                                    if online { "Online" } else { "Offline" },
                                                    11.,
                                                    SOFT,
                                                )),
                                        )
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            if !s.scope_choice.selected.insert(id) {
                                                s.scope_choice.selected.remove(&id);
                                            }
                                            cx.notify();
                                        }))
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .w_full()
                    .with_decoration(scrollbar::Bar::new(cx, &choice.scroll, "scope-scrollbar"))
                    .track_scroll(&choice.scroll)
                    .h(height)
                    .bg(rgb(BASE))
                    .rounded(px(6.)),
                )
            };
        }
        if !editing {
            panel_view=panel_view.child(body("Choose one or more catalogs, including offline drives. Leave all unchecked to search the entire library."))
        }
        panel_view.child(
            row()
                .gap(px(8.))
                .when_some(
                    if let Panel::Edit(id) = panel {
                        id
                    } else {
                        None
                    },
                    |e, id| {
                        e.child(
                            button("delete-search", "Delete", "trash", false)
                                .on_click(click(Cmd::Show(Dialog::DeleteSearch(id)), cx)),
                        )
                    },
                )
                .child(div().flex_1())
                .child(button("cancel", "Cancel", "", false).on_click(click(Cmd::Dismiss, cx)))
                .child(
                    button(
                        "apply-search",
                        if editing { "Save" } else { "Apply" },
                        "",
                        true,
                    )
                    .on_click(click(Cmd::Searches(Action::Save), cx)),
                ),
        )
    }
}
