//! Local annotations and the reusable catalog vocabulary. Finder changes
//! remain a separate operation with their own original-file checks.
use super::*;
use dialogs::{actions, body, field, modal};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum NoteMode {
    #[default]
    Keep,
    Append,
    Replace,
    Clear,
}

impl NoteMode {
    pub(super) fn has_input(self) -> bool {
        matches!(self, Self::Append | Self::Replace)
    }
}

#[derive(Default)]
pub(super) struct State {
    pub mode: NoteMode,
    pub error: Option<&'static str>,
}

#[derive(Clone)]
pub(super) enum Tag {
    Apply(String, bool),
    Manage(String, bool),
    Save,
}

impl Workspace {
    pub(super) fn selection_tag_count(&self, tag: &str) -> Option<usize> {
        let key = tag.to_lowercase();
        if self.selection_count() == 1 {
            return Some(usize::from(
                tags(&self.current()?.tags).any(|t| t.to_lowercase() == key),
            ));
        }
        Some(
            self.summary()?
                .tags
                .iter()
                .find(|(t, _)| t.to_lowercase() == key)
                .map_or(0, |(_, n)| *n),
        )
    }

    pub(super) fn save_batch(&mut self, remove: bool, window: &mut Window, cx: &mut Cx) {
        let needs_note =
            self.editor.mode.has_input() && self.note.read(cx).text().trim().is_empty();
        if needs_note
            || (self.editor.mode == NoteMode::Keep
                && tags(self.tag.read(cx).text()).next().is_none())
        {
            self.dialog = Some(Dialog::BatchTags(remove));
            self.editor.error = Some(if needs_note {
                self.note.focus_handle(cx).focus(window, cx);
                "Enter a note or choose Keep to leave notes unchanged."
            } else {
                self.tag.focus_handle(cx).focus(window, cx);
                "Enter at least one tag or choose a change to notes."
            });
            return;
        }
        self.annotate(Cmd::BatchTags(remove), cx)
    }

    pub(super) fn tag_command(
        &mut self,
        action: Tag,
        old: Option<Dialog>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        match action {
            Tag::Apply(tag, remove) => {
                if self.current().is_some() {
                    self.tag_selection(tag, remove, cx);
                }
            }
            Tag::Manage(tag, delete) => {
                self.editor = State::default();
                if !delete {
                    self.fill_fields([tag.clone(), String::new(), String::new()], w, cx);
                    self.fields[0].update(cx, |field, cx| field.highlight(cx));
                }
                self.dialog = Some(Dialog::ManageTag(tag, delete));
            }
            Tag::Save => {
                let Some(Dialog::ManageTag(tag, delete)) = old else {
                    return;
                };
                let replacement = self.fields[0].read(cx).text().trim().to_string();
                if !delete
                    && (replacement.is_empty() || replacement.contains(',') || replacement == tag)
                {
                    self.editor.error = Some("Enter one new tag name without commas.");
                    self.dialog = Some(Dialog::ManageTag(tag, delete));
                    self.fields[0].focus_handle(cx).focus(w, cx);
                    return;
                }
                self.edit_tag(tag, (!delete).then_some(replacement), cx);
            }
        }
    }

    pub(super) fn tag_panel(&self, tag: &str, delete: bool, cx: &Cx) -> Div {
        let count = self.index.tags.get(tag).map_or(0, |(_, n)| n);
        let items = format!("{count} catalog item{}", if count == 1 { "" } else { "s" });
        let replacement = self.fields[0].read(cx).text().trim();
        let merge = !delete
            && replacement.to_lowercase() != tag.to_lowercase()
            && self.index.tags.get(replacement).is_some();
        let (title, action) = if delete {
            ("Remove tag everywhere?", "Remove Tag")
        } else if merge {
            ("Merge tags", "Merge Tags")
        } else {
            ("Rename tag", "Rename Tag")
        };
        let mut panel = modal(title, cx).child(
            row()
                .w_full()
                .gap(px(8.))
                .child(glyph("tag", 16., ACCENT))
                .child(
                    bold(tag.to_owned(), 13., TEXT)
                        .min_w_0()
                        .text_ellipsis_middle(),
                )
                .child(label(items, 12., SOFT).flex_none()),
        );
        if !delete {
            panel = panel.child(field("New name", &self.fields[0]));
        }
        let explanation = if delete {
            "Remove this tag from every indexed item. Other tags, notes and Finder metadata stay unchanged."
        } else if merge {
            "This tag already exists. Items with either tag will share one tag. Saved searches keep their original terms."
        } else {
            "Use an existing name to merge tags. Saved searches keep their original terms. Changes stay in this library."
        };
        panel
            .child(body(explanation))
            .when_some(self.editor.error, |e, err| e.child(label(err, 12., RED)))
            .child(actions(action, Cmd::Tag(Tag::Save), cx))
    }

    fn suggest_tags(&self, remove: bool, cx: &Cx) -> Option<Div> {
        let raw = self.tag.read(cx).text();
        let (before, last) = raw.rsplit_once(',').unwrap_or(("", raw));
        let existing: HashSet<_> = tags(raw).map(str::to_lowercase).collect();
        let partial = last.trim();
        let complete = self.index.tags.get(partial).is_some();
        let prefix = if complete { "" } else { partial };
        let base = if complete { raw } else { before };
        let suggestions: Vec<_> = if remove {
            let prefix = prefix.to_lowercase();
            self.summary()?
                .tags
                .iter()
                .filter(|(t, _)| {
                    t.to_lowercase().starts_with(&prefix) && !existing.contains(&t.to_lowercase())
                })
                .take(4)
                .map(|(t, n)| (t.as_str(), *n))
                .collect()
        } else {
            self.index
                .tags
                .starting_with(prefix)
                .filter(|(t, _)| !existing.contains(&t.to_lowercase()))
                .take(4)
                .collect()
        };
        if suggestions.is_empty() {
            return None;
        }
        let label_text = if remove {
            "On selection"
        } else {
            "Suggestions"
        };
        Some(
            row()
                .gap(px(5.))
                .w_full()
                .child(label(label_text, 11.5, FAINT).flex_none())
                .children(suggestions.into_iter().enumerate().map(|(n, (tag, uses))| {
                    let replacement = edits::clean_tags(&format!("{base}, {tag}"));
                    let tip = if remove {
                        format!("{tag} · {uses} of {} selected", self.selection_count())
                    } else {
                        format!("{tag} · {uses} in library")
                    };
                    row()
                        .id(("suggest", n))
                        .debug_selector(move || format!("suggest-{n}"))
                        .role(Role::Button)
                        .aria_label(tip.clone())
                        .h(px(24.))
                        .min_w_0()
                        .max_w(px(182.))
                        .gap(px(5.))
                        .px(px(7.))
                        .bg(rgb(0x323d55))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(0x3d5077)))
                        .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
                        .child(label(tag.to_owned(), 12., ACCENT).min_w_0())
                        .child(label(uses.to_string(), 11., SOFT).flex_none())
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.tag.update(cx, |f, cx| f.replace(&replacement, w, cx));
                            s.tag.focus_handle(cx).focus(w, cx);
                        }))
                })),
        )
    }

    fn note_modes(&self, cx: &Cx) -> Div {
        use NoteMode::*;
        row().gap(px(4.)).w_full().children(
            [
                (Keep, "Keep"),
                (Append, "Append"),
                (Replace, "Replace"),
                (Clear, "Clear"),
            ]
            .into_iter()
            .map(|(mode, title)| {
                let selected = mode == self.editor.mode;
                button(title, title, "", selected)
                    .flex_1()
                    .min_w_0()
                    .debug_selector(move || format!("notes-{title}"))
                    .aria_toggled(selected.into())
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.editor.mode = mode;
                        s.editor.error = None;
                        let field = if mode.has_input() { &s.note } else { &s.tag };
                        field.focus_handle(cx).focus(w, cx);
                        cx.notify();
                    }))
            }),
        )
    }

    pub(super) fn edit_panel(&self, batch: Option<bool>, cx: &Cx) -> Div {
        let Some(item) = self.current() else {
            return modal("Selection changed", cx)
                .child(body("Reopen the editor for the current selection."));
        };
        let mut panel = modal("Edit tags & notes", cx).gap(px(12.)).w(px(498.));
        if let Some(remove) = batch {
            let n = self.selection_count();
            let detail = self
                .summary()
                .map(|s| format!("{} with notes  ·  {} tags", s.notes, s.tags.len()));
            panel = panel
                .child(
                    row()
                        .w_full()
                        .gap(px(8.))
                        .child(bold(format!("{n} selected"), 14., ACCENT).flex_1())
                        .when_some(detail, |e, n| e.child(label(n, 12., SOFT))),
                )
                .child(
                    row()
                        .gap(px(6.))
                        .w_full()
                        .child(
                            button("add-tags", "Add tags", "plus", !remove)
                                .flex_1()
                                .debug_selector(|| "add-tags".into())
                                .on_click(click(Cmd::BatchTags(false), cx)),
                        )
                        .child(
                            button("remove-tags", "Remove tags", "minus", remove)
                                .flex_1()
                                .debug_selector(|| "remove-tags".into())
                                .on_click(click(Cmd::BatchTags(true), cx)),
                        ),
                );
        } else {
            let source = self.index.source(item.catalog_id).unwrap();
            let tip = self.item_tip(item);
            panel = panel.child(
                row()
                    .id("edit-target")
                    .w_full()
                    .gap(px(11.))
                    .tooltip(move |_, cx| cx.new(|_| Tip(tip.clone())).into())
                    .child(
                        div()
                            .size(px(38.))
                            .flex_none()
                            .child(self.preview(item, 28.)),
                    )
                    .child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .gap(px(3.))
                            .child(bold(name(item).into_owned(), 13.5, TEXT).text_ellipsis_middle())
                            .child(label(
                                format!("{}  ·  {}", source.name, item.kind.label()),
                                12.,
                                SOFT,
                            )),
                    ),
            );
        }
        panel = panel
            .child(field("Tags", &self.tag))
            .children(self.suggest_tags(batch == Some(true), cx));
        let mut hint = "Saved in this library only. Original files stay unchanged.";
        let mut action = "Save";
        if batch.is_some() {
            action = "Apply Changes";
            panel = panel.child(
                col()
                    .gap(px(6.))
                    .child(bold("Notes", 12., SOFT))
                    .child(self.note_modes(cx)),
            );
            match self.editor.mode {
                NoteMode::Keep => hint = "Keeps individual notes and all other tags. Library only.",
                NoteMode::Append => {
                    panel = panel.child(dialogs::note_field("Text to append", &self.note));
                    hint =
                        "Adds this text after each existing note. Original files stay unchanged.";
                }
                NoteMode::Replace => {
                    panel = panel.child(dialogs::note_field("New note", &self.note));
                    hint = "Replaces the existing note on every selected catalog item.";
                    action = "Replace Notes";
                }
                NoteMode::Clear => {
                    hint = "Clears the note on every selected catalog item.";
                    action = "Clear Notes";
                }
            }
        } else {
            panel = panel.child(dialogs::note_field("Note", &self.note));
        }
        let warning =
            batch.is_some() && matches!(self.editor.mode, NoteMode::Clear | NoteMode::Replace);
        panel
            .child(label(
                self.editor.error.unwrap_or(hint),
                12.,
                if self.editor.error.is_some() {
                    RED
                } else if warning {
                    GOLD
                } else {
                    SOFT
                },
            ))
            .child(actions(action, Cmd::Save, cx))
    }
}

#[cfg(all(test, feature = "visual-test"))]
mod tests {
    use super::{Cmd, Dialog, NoteMode, Scope, Tag};
    use crate::app::tests::workspace;
    use gpui::TestAppContext;

    #[gpui::test]
    fn invalid_batch_edits_stay_open_and_a_combined_edit_is_one_undo(cx: &mut TestAppContext) {
        let (_home, view, cx) = workspace(cx);
        view.update_in(cx, |s, w, cx| s.command(Cmd::Edit, w, cx));
        cx.simulate_input("Sky, Meadow");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("Existing");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            s.command(Cmd::SelectAll, w, cx);
            s.command(Cmd::Edit, w, cx);
        });
        cx.simulate_keystrokes("enter");
        view.update_in(cx, |s, w, cx| {
            assert!(matches!(s.dialog, Some(Dialog::BatchTags(false))));
            assert!(s.editor.error.is_some());
            assert_eq!(s.summary().unwrap().notes, 1);
            s.command(Cmd::BatchTags(true), w, cx);
        });
        cx.simulate_input("sky");
        if cfg!(debug_assertions) {
            let rect = cx.debug_bounds("notes-Append").unwrap();
            cx.simulate_click(rect.center(), gpui::Modifiers::none());
        } else {
            view.update(cx, |s, _| s.editor.mode = NoteMode::Append);
        }
        cx.simulate_keystrokes("enter");
        view.read_with(cx, |s, cx| {
            assert!(s.editor.error.is_some());
            assert_eq!(s.tag.read(cx).text(), "sky");
        });
        cx.simulate_input("Review");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert!(s.dialog.is_none());
            assert_eq!(s.selection_count(), 2);
            assert_eq!(s.summary().unwrap().notes, 2);
            let a = s.current().unwrap();
            assert_eq!((&*a.note, &*a.tags), ("Existing · Review", "Meadow"));
            assert!(
                s.index
                    .items
                    .iter()
                    .any(|i| i.note == "Review" && i.tags.is_empty())
            );
            s.command(Cmd::UndoAnnotation, w, cx);
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.summary().unwrap().notes, 1);
            assert_eq!(s.current().unwrap().note, "Existing");
            assert_eq!(s.current().unwrap().tags, "Sky, Meadow");
            s.command(Cmd::RedoAnnotation, w, cx);
        });
        cx.run_until_parked();
        for (mode, new, expected) in [
            (NoteMode::Replace, "Shared", "Shared"),
            (NoteMode::Clear, "", ""),
        ] {
            view.update_in(cx, |s, w, cx| {
                s.command(Cmd::Edit, w, cx);
                s.editor.mode = mode;
                s.note.update(cx, |f, cx| f.set_text(new.into(), cx));
                s.command(Cmd::Save, w, cx);
            });
            cx.run_until_parked();
            view.read_with(cx, |s, _| {
                assert!(
                    s.lib
                        .items()
                        .unwrap()
                        .iter()
                        .all(|item| item.note == expected)
                );
                assert_eq!(s.current().unwrap().tags, "Meadow");
            });
        }
    }

    #[gpui::test]
    fn undoing_a_merge_while_browsing_the_destination_keeps_that_tag(cx: &mut TestAppContext) {
        let (_home, view, cx) = workspace(cx);
        view.update_in(cx, |s, w, cx| {
            s.command(Cmd::Tag(Tag::Apply("Destination".into(), false)), w, cx);
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            s.step(1);
            s.command(Cmd::Tag(Tag::Apply("Source".into(), false)), w, cx);
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            s.command(Cmd::Scope(Scope::Tag("Destination".into())), w, cx);
            s.edit_tag("Source".into(), Some("Destination".into()), cx);
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.results.len(), 2);
            s.command(Cmd::UndoAnnotation, w, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |s, _| {
            assert_eq!(s.loc.scope, Scope::Tag("Destination".into()));
            assert_eq!(s.results.len(), 1);
            assert_eq!(s.current().unwrap().tags, "Destination");
        });
    }

    #[gpui::test]
    fn renaming_merging_removing_and_undoing_tags_preserves_unrelated_notes(
        cx: &mut TestAppContext,
    ) {
        let (_home, view, cx) = workspace(cx);
        for (pos, tags) in [(0, "Café, street, CAFÉ"), (1, "CAFÉ, portraits")] {
            view.update_in(cx, |s, w, cx| {
                s.step(pos);
                s.command(Cmd::Edit, w, cx);
            });
            cx.simulate_input(tags);
            cx.simulate_keystrokes("tab");
            cx.simulate_input("Keep");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        }
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.index.tag_count(), 3);
            assert_eq!(s.index.tags["café"], 2);
            assert_eq!(s.index.tags.starting_with("CaF").count(), 1);
            s.command(Cmd::Scope(Scope::Tag("café".into())), w, cx);
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.results.len(), 2);
            s.command(Cmd::Tag(Tag::Manage("Café".into(), false)), w, cx)
        });
        cx.simulate_input("street, other");
        cx.simulate_keystrokes("enter");
        view.update_in(cx, |s, w, cx| {
            assert!(s.editor.error.is_some());
            assert!(matches!(s.dialog, Some(Dialog::ManageTag(_, false))));
            s.fields[0].update(cx, |f, cx| f.set_text("street".into(), cx));
            s.command(Cmd::Tag(Tag::Save), w, cx);
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.index.tag_count(), 2);
            assert_eq!(s.index.tags["street"], 2);
            assert_eq!(s.loc.scope, Scope::Tag("street".into()));
            assert!(s.lib.items().unwrap().iter().all(|i| i.note == "Keep"));
            s.command(Cmd::UndoAnnotation, w, cx);
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert_eq!(s.index.tags["street"], 1);
            assert_eq!(s.index.tags["Café"], 2);
            assert_eq!(s.results.len(), 2);
            s.command(Cmd::Tag(Tag::Manage("Café".into(), true)), w, cx);
            s.command(Cmd::Tag(Tag::Save), w, cx);
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            assert!(s.index.tags.get("café").is_none());
            assert!(s.results.is_empty());
            s.command(Cmd::UndoAnnotation, w, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |s, _| assert_eq!(s.results.len(), 2));
    }

    #[cfg(debug_assertions)]
    #[gpui::test]
    fn suggestion_replaces_only_the_partial_tag_and_allows_local_undo(cx: &mut TestAppContext) {
        let (_home, view, cx) = workspace(cx);
        view.update_in(cx, |s, w, cx| {
            s.command(Cmd::Tag(Tag::Apply("Architecture".into(), false)), w, cx)
        });
        cx.run_until_parked();
        view.update_in(cx, |s, w, cx| {
            s.step(1);
            s.command(Cmd::Edit, w, cx);
        });
        cx.simulate_input("Review, Ar");
        cx.run_until_parked();
        let chip = cx.debug_bounds("suggest-0").unwrap().center();
        cx.simulate_click(chip, gpui::Modifiers::none());
        view.read_with(cx, |s, cx| {
            assert_eq!(s.tag.read(cx).text(), "Review, Architecture")
        });
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-z"
        } else {
            "ctrl-z"
        });
        view.read_with(cx, |s, cx| {
            assert_eq!(s.tag.read(cx).text(), "Review, Ar");
            assert_eq!(s.index.tags["Architecture"], 1);
        });
    }
}
