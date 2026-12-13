use super::*;

impl Workspace {
    pub(super) fn collection_command(
        &mut self,
        cmd: Cmd,
        previous: Option<Dialog>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        match cmd {
            Cmd::NewCollection | Cmd::EmptyCollection | Cmd::NameCollection(_) => {
                let id = if let Cmd::NameCollection(id) = cmd {
                    Some(id)
                } else {
                    None
                };
                let initial = self
                    .index
                    .collections
                    .iter()
                    .find(|c| Some(c.id) == id)
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                let include = matches!(cmd, Cmd::NewCollection) && self.current().is_some();
                self.edit_revision = self.selection_revision;
                self.dialog = Some(Dialog::NameCollection(id, include));
                self.collection_name
                    .update(cx, |f, cx| f.set_text(initial, cx));
                self.collection_name.focus_handle(cx).focus(w, cx);
            }
            Cmd::SaveCollection => {
                if let Some(Dialog::NameCollection(id, include)) = previous {
                    if include && self.edit_revision != self.selection_revision {
                        self.flash("The selection changed. Choose the items again.", cx);
                        return;
                    }
                    let name = self.collection_name.read(cx).text().trim().to_string();
                    let taken = self
                        .index
                        .collections
                        .iter()
                        .any(|c| Some(c.id) != id && c.name.eq_ignore_ascii_case(&name));
                    if name.is_empty() || name.chars().count() > 100 || taken {
                        self.dialog = Some(Dialog::NameCollection(id, include));
                        self.collection_name.focus_handle(cx).focus(w, cx);
                        self.flash(
                            if taken {
                                "A collection with that name already exists."
                            } else {
                                "Use a name of 1 to 100 characters."
                            },
                            cx,
                        );
                        return;
                    }
                    let edit = match id {
                        Some(id) => CollectionEdit::Rename(id, name),
                        None => CollectionEdit::Create(name),
                    };
                    self.edit_collection(edit, include, cx);
                }
            }
            Cmd::Organize => {
                if self.current().is_none() {
                    return;
                }
                self.edit_revision = self.selection_revision;
                if self.index.collections.is_empty() {
                    self.collection_command(Cmd::NewCollection, None, w, cx);
                } else {
                    self.dialog = Some(Dialog::Organize);
                }
            }
            Cmd::Membership(id, add) => {
                if matches!(previous, Some(Dialog::Organize))
                    && self.edit_revision != self.selection_revision
                {
                    self.flash("The selection changed. Choose the items again.", cx);
                    return;
                }
                self.edit_collection(
                    if add {
                        CollectionEdit::Add(id)
                    } else {
                        CollectionEdit::Remove(id)
                    },
                    true,
                    cx,
                );
            }
            Cmd::DeleteCollection => {
                if let Some(Dialog::DeleteCollection(id)) = previous {
                    self.edit_collection(CollectionEdit::Delete(id), false, cx);
                }
            }
            _ => unreachable!(),
        }
    }

    pub(super) fn collection_changed(
        &mut self,
        edit: CollectionEdit,
        id: i64,
        count: usize,
        cx: &mut Cx,
    ) {
        let scope = Scope::Collection(id);
        let label = self
            .index
            .collections
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.as_str())
            .unwrap_or("");
        let message = match edit {
            CollectionEdit::Create(_) if count == 0 => format!("Created “{label}”"),
            CollectionEdit::Create(_) => format!("Added {count} to “{label}”"),
            CollectionEdit::Rename(..) => format!("Renamed collection to “{label}”"),
            CollectionEdit::Delete(_) => "Collection removed".into(),
            CollectionEdit::Add(_) => format!("Added selection to “{label}”"),
            CollectionEdit::Remove(_) => format!("Removed selection from “{label}”"),
        };
        self.flash(message, cx);
        match edit {
            CollectionEdit::Delete(_) => {
                if self.loc.scope == scope {
                    self.apply(Location::default(), cx);
                }
                self.past.retain(|loc| loc.location.scope != scope);
                self.next.retain(|loc| loc.location.scope != scope);
            }
            CollectionEdit::Add(_) | CollectionEdit::Remove(_) if self.loc.scope == scope => {
                self.rebuild(self.current().map(|i| i.id), cx)
            }
            _ => {}
        }
    }

    pub(super) fn collection_list(&self, cx: &Cx) -> impl IntoElement {
        let list = uniform_list(
            "collections-list",
            self.index.collections.len(),
            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let collection = &s.index.collections[i];
                        let id = collection.id;
                        let member = s.selection_count() == 1
                            && s.current()
                                .is_some_and(|item| collection.members.contains(&item.id));
                        row()
                            .h(px(40.))
                            .gap(px(9.))
                            .px(px(8.))
                            .child(glyph("collection", 16., ACCENT))
                            .child(label(collection.name.clone(), 13., TEXT).min_w_0().flex_1())
                            .child(label(collection.members.len().to_string(), 11.5, FAINT))
                            .when(!member, |e| {
                                e.child(
                                    icon_btn(("add-to", i), "plus", "Add selection", false)
                                        .on_click(click(Cmd::Membership(id, true), cx)),
                                )
                            })
                            .when(member || s.selection_count() > 1, |e| {
                                e.child(
                                    icon_btn(("take-out", i), "minus", "Remove selection", false)
                                        .on_click(click(Cmd::Membership(id, false), cx)),
                                )
                            })
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .h(px(self.index.collections.len().min(6) as f32 * 40.))
        .w_full()
        .rounded(px(6.))
        .bg(rgb(PANEL));
        self.motion.chooser(list)
    }
}
