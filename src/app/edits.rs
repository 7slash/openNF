//! Serialize catalog writes without waiting for SQLite on the UI thread.
//! A scan can finish while an edit is in flight. Publish its new snapshot
//! only after every edit queued against the previous row numbers settles.
use super::*;
use opennf::engine::{Annotation, CollectionEdit};
use std::collections::VecDeque;

enum EditAction {
    Favorite,
    Rate(u8),
    Set(String, String),
    Tags(String, bool),
}

struct Delta {
    idx: usize,
    before: Annotation,
    after: Annotation,
}
type Patch = Arc<Vec<Delta>>;

enum Work {
    Change(Arc<Vec<usize>>, EditAction),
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
    undo: VecDeque<Patch>,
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

fn clean_tags(raw: &str) -> String {
    let mut seen = HashSet::new();
    tags(raw)
        .filter(|tag| seen.insert(tag.to_lowercase()))
        .collect::<Vec<_>>()
        .join(", ")
}

fn change(index: &Index, rows: &[usize], edit: EditAction) -> Patch {
    let favorite =
        matches!(edit, EditAction::Favorite) && rows.iter().any(|&i| !index.items[i].favorite);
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
            EditAction::Tags(raw, false) => {
                after.tags = clean_tags(&format!("{}, {}", before.tags, raw))
            }
            EditAction::Tags(raw, true) => {
                after.tags = tags(&before.tags)
                    .filter(|t| !tags(raw).any(|r| r.to_lowercase() == t.to_lowercase()))
                    .collect::<Vec<_>>()
                    .join(", ");
            }
        }
        if before != after {
            changes.push(Delta { idx, before, after });
        }
    }
    Arc::new(changes)
}

fn run(
    lib: Library,
    mut index: Index,
    work: Work,
    previous: Option<Patch>,
) -> anyhow::Result<(Index, Outcome)> {
    let outcome = match work {
        Work::Change(rows, edit) => Outcome::Changed(change(&index, &rows, edit)),
        Work::Undo => Outcome::Undo,
        Work::Redo => Outcome::Redo,
        Work::Collection(edit, rows) => {
            let ids = rows.iter().map(|&idx| index.items[idx].id);
            let (collections, id) = lib.edit_collection(&edit, ids)?;
            index.collections = Arc::new(collections);
            return Ok((index, Outcome::Collection(edit, id, rows.len())));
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
        .iter()
        .map(|d| if undo { &d.before } else { &d.after });
    for (d, a) in patch.iter().zip(values.clone()) {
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
    if !patch.is_empty() {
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
                    Cmd::BatchTags(remove) => {
                        let tags = clean_tags(self.tag.read(cx).text());
                        if tags.is_empty() {
                            self.flash("Enter a tag first.", cx);
                            return;
                        }
                        EditAction::Tags(tags, remove)
                    }
                    _ => return,
                };
                Work::Change(self.selected_rows(), edit)
            }
        };
        self.enqueue(work, cx);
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
            Work::Undo => self.history.undo.back().cloned(),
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
        match outcome {
            Outcome::Changed(patch) => {
                if patch.is_empty() {
                    return;
                }
                if patch.len() > 1 {
                    self.flash(format!("Updated {} items", patch.len()), cx);
                }
                let redo = std::mem::take(&mut self.history.redo);
                self.history.undo.push_back(patch);
                let mut retired = Vec::new();
                while self.history.undo.len() > 1
                    && (self.history.undo.len() > 50
                        || self.history.undo.iter().map(|p| p.len()).sum::<usize>() > 50_000)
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
                    .push(self.history.undo.pop_back().unwrap());
                self.flash("Undid catalog edit", cx);
            }
            Outcome::Redo => {
                self.history
                    .undo
                    .push_back(self.history.redo.pop().unwrap());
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
