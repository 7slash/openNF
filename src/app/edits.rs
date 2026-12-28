//! Serialize catalog writes without waiting for SQLite on the UI thread.
//! A scan can finish while an edit is in flight. Publish its new snapshot
//! only after every edit queued against the previous row numbers settles.
use super::editor::NoteMode;
use super::*;
use opennf::browser::distinct_tags;
use opennf::engine::{Annotation, CollectionEdit};
use std::collections::VecDeque;

enum EditAction {
    Favorite,
    Rate(u8),
    Set(String, String),
    Batch {
        tags: String,
        remove: bool,
        mode: NoteMode,
        note: String,
    },
}

struct Delta {
    idx: usize,
    before: Annotation,
    after: Annotation,
}
struct Changes {
    edits: Vec<Delta>,
    rename: Option<(String, String)>,
}
type Patch = Arc<Changes>;

// Many different views can be open when an edit is published. In particular,
// undoing a merge must leave a pre-existing destination tag open if the user
// was browsing that tag, rather than the tag that was merged into it.
struct UndoEntry {
    patch: Patch,
    followed_rename: bool,
}

enum Work {
    Change(Arc<Vec<usize>>, EditAction),
    Vocabulary(String, Option<String>),
    Undo,
    Redo,
    Collection(CollectionEdit, Arc<Vec<usize>>),
}
enum Outcome {
    Changed(Patch),
    Undo,
    Redo,
    Collection(CollectionEdit, i64, usize),
}

#[derive(Default)]
pub(super) struct History {
    pub(super) busy: bool,
    undo: VecDeque<UndoEntry>,
    redo: Vec<Patch>,
    queue: VecDeque<Work>,
}

impl History {
    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub(super) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

pub(super) fn clean_tags(raw: &str) -> String {
    distinct_tags(raw).collect::<Vec<_>>().join(", ")
}

// Keep global vocabulary edits in the same transaction and undo history as
// normal edits. In particular a merge must preserve existing uses of the
// destination tag when undone.
fn vocabulary(index: &Index, old: String, new: Option<String>) -> Patch {
    let key = old.to_lowercase();
    let mut edits = Vec::new();
    for (idx, item) in index.items.iter().enumerate() {
        if !tags(&item.tags).any(|t| t.to_lowercase() == key) {
            continue;
        }
        let before = Annotation::from(item);
        let mut after = before.clone();
        let updated = tags(&before.tags)
            .filter_map(|t| {
                if t.to_lowercase() == key {
                    new.as_deref()
                } else {
                    Some(t)
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        after.tags = clean_tags(&updated);
        if before != after {
            edits.push(Delta { idx, before, after });
        }
    }
    Arc::new(Changes {
        edits,
        rename: new.map(|new| (old, new)),
    })
}

fn change(index: &Index, rows: &[usize], edit: EditAction) -> Patch {
    let favorite =
        matches!(edit, EditAction::Favorite) && rows.iter().any(|&i| !index.items[i].favorite);
    let removals = match &edit {
        EditAction::Batch {
            tags: raw,
            remove: true,
            ..
        } => tags(raw).map(str::to_lowercase).collect::<HashSet<_>>(),
        _ => HashSet::new(),
    };
    let mut changes = Vec::new();
    for &idx in rows {
        let before = Annotation::from(&index.items[idx]);
        let mut after = before.clone();
        match &edit {
            EditAction::Rate(n) => after.rating = *n,
            EditAction::Favorite => after.favorite = favorite,
            EditAction::Set(tags, note) => {
                after.tags = tags.clone();
                after.note = note.clone();
            }
            EditAction::Batch {
                tags: raw,
                remove,
                mode,
                note,
            } => {
                if !raw.is_empty() {
                    after.tags = if *remove {
                        tags(&before.tags)
                            .filter(|t| !removals.contains(&t.to_lowercase()))
                            .collect::<Vec<_>>()
                            .join(", ")
                    } else {
                        clean_tags(&format!("{}, {}", before.tags, raw))
                    };
                }
                match mode {
                    NoteMode::Keep => (),
                    NoteMode::Append if !before.note.is_empty() => {
                        after.note = format!("{} · {note}", before.note)
                    }
                    NoteMode::Append | NoteMode::Replace => after.note.clone_from(note),
                    NoteMode::Clear => after.note.clear(),
                }
            }
        }
        if before != after {
            changes.push(Delta { idx, before, after });
        }
    }
    Arc::new(Changes {
        edits: changes,
        rename: None,
    })
}

fn run(
    lib: Library,
    mut index: Index,
    work: Work,
    previous: Option<Patch>,
) -> anyhow::Result<(Index, Outcome)> {
    let outcome = match work {
        Work::Change(rows, edit) => Outcome::Changed(change(&index, &rows, edit)),
        Work::Vocabulary(old, new) => Outcome::Changed(vocabulary(&index, old, new)),
        Work::Undo => Outcome::Undo,
        Work::Redo => Outcome::Redo,
        Work::Collection(edit, rows) => {
            let ids = rows.iter().map(|&idx| index.items[idx].id);
            let affected = match edit {
                CollectionEdit::Add(id) | CollectionEdit::Remove(id) => {
                    let adding = matches!(edit, CollectionEdit::Add(_));
                    let collection = index.collections.iter().find(|c| c.id == id);
                    ids.clone()
                        .filter(|id| collection.is_some_and(|c| c.members.contains(id) != adding))
                        .count()
                }
                _ => rows.len(),
            };
            let (collections, id) = lib.edit_collection(&edit, ids)?;
            index.collections = Arc::new(collections);
            return Ok((index, Outcome::Collection(edit, id, affected)));
        }
    };
    let patch = if let Outcome::Changed(patch) = &outcome {
        patch
    } else {
        previous
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No more changes in this session."))?
    };
    let undo = matches!(outcome, Outcome::Undo);
    let values = patch
        .edits
        .iter()
        .map(|d| if undo { &d.before } else { &d.after });
    for (d, a) in patch.edits.iter().zip(values.clone()) {
        let mut item = index.items[d.idx].clone();
        anyhow::ensure!(
            item.id == a.id,
            "These items have changed. Reopen the selection."
        );
        item.rating = a.rating;
        item.favorite = a.favorite;
        item.tags = a.tags.clone();
        item.note = a.note.clone();
        index.update_annotation(d.idx, item);
    }
    if !patch.edits.is_empty() {
        lib.annotate_many(values)?;
    }
    Ok((index, outcome))
}

impl Workspace {
    pub(super) fn annotate(&mut self, cmd: Cmd, cx: &mut Cx) {
        let work = match cmd {
            Cmd::UndoAnnotation => Work::Undo,
            Cmd::RedoAnnotation => Work::Redo,
            _ if self.current().is_none() => return,
            cmd => {
                let edit = match cmd {
                    Cmd::Favorite => EditAction::Favorite,
                    Cmd::Rate(n) => EditAction::Rate(n),
                    Cmd::Save => EditAction::Set(
                        clean_tags(self.tag.read(cx).text()),
                        self.note.read(cx).text().trim().into(),
                    ),
                    Cmd::BatchTags(remove) => EditAction::Batch {
                        tags: clean_tags(self.tag.read(cx).text()),
                        remove,
                        mode: self.editor.mode,
                        note: self.note.read(cx).text().trim().to_owned(),
                    },
                    _ => return,
                };
                Work::Change(self.selected_rows(), edit)
            }
        };
        self.enqueue(work, cx);
    }

    pub(super) fn edit_tag(&mut self, old: String, new: Option<String>, cx: &mut Cx) {
        self.enqueue(Work::Vocabulary(old, new), cx);
    }

    pub(super) fn tag_selection(&mut self, tag: String, remove: bool, cx: &mut Cx) {
        self.tag_rows(self.selected_rows(), tag, remove, cx);
    }

    fn tag_rows(&mut self, rows: Arc<Vec<usize>>, tag: String, remove: bool, cx: &mut Cx) {
        let action = EditAction::Batch {
            tags: tag,
            remove,
            mode: NoteMode::Keep,
            note: String::new(),
        };
        self.enqueue(Work::Change(rows, action), cx);
    }

    pub(super) fn organize_drop(
        &mut self,
        drag: selection::DragSelection,
        target: &Scope,
        cx: &mut Cx,
    ) {
        if self.dialog.is_some() {
            return;
        }
        let Some(rows) = drag.rows(&self.index) else {
            self.flash(
                "The catalog changed during the drag. Select the items again.",
                cx,
            );
            return;
        };
        match target {
            Scope::Tag(tag) => self.tag_rows(rows, tag.clone(), false, cx),
            Scope::Collection(id) => {
                self.enqueue(Work::Collection(CollectionEdit::Add(*id), rows), cx)
            }
            _ => {}
        }
    }

    pub(super) fn edit_collection(
        &mut self,
        edit: CollectionEdit,
        include_selection: bool,
        cx: &mut Cx,
    ) {
        let rows = if include_selection {
            self.selected_rows()
        } else {
            Arc::default()
        };
        self.enqueue(Work::Collection(edit, rows), cx);
    }

    fn enqueue(&mut self, work: Work, cx: &mut Cx) {
        if self.loading {
            self.flash("The catalog is updating. Try again in a moment.", cx);
            return;
        }
        self.history.queue.push_back(work);
        self.start_write(cx);
    }

    fn start_write(&mut self, cx: &mut Cx) {
        if self.history.busy {
            return;
        }
        let Some(work) = self.history.queue.pop_front() else {
            if let Some(target) = self.deferred_reload.take() {
                self.reload(target, cx);
            }
            return;
        };
        let previous = match work {
            Work::Undo => self.history.undo.back().map(|entry| entry.patch.clone()),
            Work::Redo => self.history.redo.last().cloned(),
            _ => None,
        };
        let lib = self.lib.clone();
        let index = self.index.clone();
        self.history.busy = true;
        let job = cx.background_spawn(async move { run(lib, (*index).clone(), work, previous) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |s, cx| {
                s.history.busy = false;
                match result {
                    Err(error) => {
                        s.quit_after_save = false;
                        s.flash(format!("Could not save. {error}"), cx);
                    }
                    Ok((mut updated, outcome)) => {
                        updated.online = s.index.online.clone();
                        let old = std::mem::replace(&mut s.index, Arc::new(updated));
                        cx.background_spawn(async move { drop(old) }).detach();
                        s.published(outcome, cx);
                    }
                }
                s.start_write(cx);
                s.finish_close(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn published(&mut self, outcome: Outcome, cx: &mut Cx) {
        let rename = match &outcome {
            Outcome::Changed(patch) => patch.rename.as_ref(),
            Outcome::Undo => self.history.undo.back().and_then(|entry| {
                let names = entry.patch.rename.as_ref()?;
                (entry.followed_rename || self.index.tags.get(&names.1).is_none()).then_some(names)
            }),
            Outcome::Redo => self.history.redo.last().and_then(|p| p.rename.as_ref()),
            _ => None,
        };
        let mut followed_rename = false;
        if let Some((from, to)) = rename
            && let Scope::Tag(current) = &mut self.loc.scope
        {
            let (from, to) = if matches!(outcome, Outcome::Undo) {
                (to, from)
            } else {
                (from, to)
            };
            if current.to_lowercase() == from.to_lowercase() {
                current.clone_from(to);
                followed_rename = true;
            }
        }
        match outcome {
            Outcome::Changed(patch) => {
                if patch.edits.is_empty() {
                    self.flash("No changes needed.", cx);
                    return;
                }
                if patch.edits.len() > 1 {
                    self.flash(format!("Updated {} items", patch.edits.len()), cx);
                }
                let redo = std::mem::take(&mut self.history.redo);
                self.history.undo.push_back(UndoEntry {
                    patch,
                    followed_rename,
                });
                let mut retired = Vec::new();
                while self.history.undo.len() > 1
                    && (self.history.undo.len() > 50
                        || self
                            .history
                            .undo
                            .iter()
                            .map(|entry| entry.patch.edits.len())
                            .sum::<usize>()
                            > 50_000)
                {
                    retired.push(self.history.undo.pop_front().unwrap());
                }
                if !redo.is_empty() || !retired.is_empty() {
                    cx.background_spawn(async move { drop((retired, redo)) })
                        .detach();
                }
            }
            Outcome::Undo => {
                self.history
                    .redo
                    .push(self.history.undo.pop_back().unwrap().patch);
                self.flash("Undid catalog edit", cx);
            }
            Outcome::Redo => {
                self.history.undo.push_back(UndoEntry {
                    patch: self.history.redo.pop().unwrap(),
                    followed_rename,
                });
                self.flash("Redid catalog edit", cx);
            }
            Outcome::Collection(edit, id, count) => {
                self.collection_changed(edit, id, count, cx);
                return;
            }
        }
        if self.query.is_some()
            || !self.loc.search.is_empty()
            || matches!(self.sort, Sort::Rating | Sort::Tags)
            || matches!(self.loc.scope, Scope::Favorites | Scope::Tag(_))
        {
            self.rebuild(self.current().map(|i| i.id), cx);
        }
    }
}
