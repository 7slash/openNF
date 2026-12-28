use super::*;
use opennf::engine::Collection;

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
            CollectionEdit::Add(_) if count == 0 => format!("Already in “{label}”"),
            CollectionEdit::Remove(_) if count == 0 => format!("No selected items in “{label}”"),
            CollectionEdit::Add(_) => format!("Added {count} to “{label}”"),
            CollectionEdit::Remove(_) => format!("Removed {count} from “{label}”"),
        };
        self.flash(message, cx);
        match edit {
            CollectionEdit::Delete(_) => {
                if self.loc.scope == scope {
                    self.apply(Location::default(), cx);
                } else if !self.loc.search.is_empty() {
                    self.rebuild(self.current().map(|i| i.id), cx);
                }
                self.past.retain(|loc| loc.location.scope != scope);
                self.next.retain(|loc| loc.location.scope != scope);
            }
            _ if !self.loc.search.is_empty() || self.loc.scope == scope => {
                self.rebuild(self.current().map(|i| i.id), cx)
            }
            _ => {}
        }
    }

    pub(super) fn membership_count(&self, collection: &Collection) -> Option<usize> {
        if self.selection_count() == 1 {
            return Some(usize::from(
                collection.members.contains(&self.current()?.id),
            ));
        }
        self.summary()?.memberships.get(&collection.id).copied()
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
                        let selected = s.selection_count();
                        let member = s.membership_count(collection);
                        let status = match member {
                            None => "Checking…".into(),
                            Some(1) if selected == 1 => "Included".into(),
                            Some(0) if selected == 1 => {
                                format!("{} total", collection.members.len())
                            }
                            Some(n) => format!("{n} of {selected} included"),
                        };
                        row()
                            .h(px(40.))
                            .w_full()
                            .gap(px(9.))
                            .px(px(8.))
                            .child(glyph("collection", 16., ACCENT))
                            .child(label(collection.name.clone(), 13., TEXT).min_w_0().flex_1())
                            .child(
                                label(
                                    status,
                                    11.5,
                                    if member == Some(selected) {
                                        GOOD
                                    } else {
                                        FAINT
                                    },
                                )
                                .flex_none(),
                            )
                            .when(member == Some(selected), |e| {
                                e.child(div().size(px(29.)).flex_none())
                            })
                            .when(member.is_some_and(|n| n < selected), |e| {
                                e.child(
                                    icon_btn(
                                        ("add-to", i),
                                        "plus",
                                        format!("Add to {}", collection.name),
                                        false,
                                    )
                                    .debug_selector(move || format!("add-to-{id}"))
                                    .on_click(click(Cmd::Membership(id, true), cx)),
                                )
                            })
                            .when(member.is_some_and(|n| n > 0), |e| {
                                e.child(
                                    icon_btn(
                                        ("take-out", i),
                                        "minus",
                                        format!("Remove from {}", collection.name),
                                        false,
                                    )
                                    .debug_selector(move || format!("take-out-{id}"))
                                    .on_click(click(Cmd::Membership(id, false), cx)),
                                )
                            })
                            .when(member == Some(0), |e| {
                                e.child(div().size(px(29.)).flex_none())
                            })
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .with_decoration(scrollbar::Bar::new(
            cx,
            &self.panel_scroll,
            "collections-scrollbar",
        ))
        .h(px(self.index.collections.len().min(6) as f32 * 40.))
        .w_full()
        .rounded(px(6.))
        .bg(rgb(PANEL));
        self.motion.chooser(list, &self.panel_scroll)
    }
}

#[cfg(all(test, feature = "visual-test"))]
mod tests {
    use super::Cmd;
    #[gpui::test]
    fn mixed_membership_and_changes_are_counted_once(cx: &mut gpui::TestAppContext) {
        let (_home, view, cx) = crate::app::tests::workspace(cx);
        view.update_in(cx, |s, w, cx| s.command(Cmd::NewCollection, w, cx));
        cx.simulate_input("Prints");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            s.command(Cmd::SelectAll, w, cx);
            s.command(Cmd::Organize, w, cx);
        });
        cx.run_until_parked();
        let id = view.read_with(cx, |s, _| {
            let c = &s.index.collections[0];
            assert_eq!(s.membership_count(c), Some(1));
            c.id
        });
        if cfg!(debug_assertions) {
            assert!(cx.debug_bounds("add-to-1").is_some());
            assert!(cx.debug_bounds("take-out-1").is_some());
        }
        view.update_in(cx, |s, w, cx| s.command(Cmd::Membership(id, true), w, cx));
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert!(s.notice.as_ref().unwrap().contains("Added 1"));
            assert_eq!(s.membership_count(&s.index.collections[0]), Some(2));
            s.command(Cmd::Organize, w, cx);
        });
        cx.run_until_parked();
        if cfg!(debug_assertions) {
            assert!(cx.debug_bounds("add-to-1").is_none());
            assert!(cx.debug_bounds("take-out-1").is_some());
        }
        view.update_in(cx, |s, w, cx| s.command(Cmd::Membership(id, false), w, cx));
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert_eq!(s.membership_count(&s.index.collections[0]), Some(0));
            assert!(
                opennf::browser::Index::snapshot(&s.lib)
                    .unwrap()
                    .collections[0]
                    .members
                    .is_empty()
            );
        });
    }
}
