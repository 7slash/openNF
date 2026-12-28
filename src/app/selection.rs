use super::*;
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) enum CopyFormat {
    Path,
    RelativePath,
    Name,
    Details,
}

impl CopyFormat {
    pub(super) fn item(self, index: &Index, item: &Item) -> String {
        use std::fmt::Write;
        let Some(source) = index.source(item.catalog_id) else {
            return String::new();
        };
        let path = || {
            shell_path(source.root.join(&item.path))
                .display()
                .to_string()
        };
        match self {
            Self::Name => name(item).into_owned(),
            Self::Path => path(),
            Self::RelativePath => item.path.display().to_string(),
            Self::Details => {
                let mut text = format!(
                    "{}\nCatalog: {}\nAvailability: {}\nLast scan: {}\nPath: {}\nKind: {}\nSize: {} bytes\nModified: {}\nCreated: {}",
                    name(item),
                    source.name,
                    if index.online.contains(&source.id) {
                        "Online"
                    } else {
                        "Offline"
                    },
                    date(source.scanned, true),
                    path(),
                    item.kind.label(),
                    item.size,
                    date(item.modified, true),
                    date(item.created, true)
                );
                if item.archived {
                    text.push_str("\nStorage: Inside archive")
                }
                if !item.details.is_empty() {
                    let _ = write!(text, "\n{}", item.details);
                }
                if item.rating > 0 {
                    let _ = write!(text, "\nRating: {} / 5", item.rating);
                }
                if item.favorite {
                    text.push_str("\nFavorite: Yes")
                }
                for (label, value) in [
                    ("Tags", item.tags.as_str()),
                    ("Note", &item.note),
                    ("Finder tags", &item.finder_tags),
                    ("Finder comment", &item.finder_comment),
                    ("SHA-256", item.checksum.as_deref().unwrap_or("")),
                ] {
                    if !value.is_empty() {
                        let _ = write!(text, "\n{label}: {value}");
                    }
                }
                text
            }
        }
    }

    fn add_context(text: &mut String, card: Option<&library::Card>, collections: &[&str]) {
        use std::fmt::Write;
        if let Some(card) = card.filter(|c| !c.location.is_empty()) {
            let _ = write!(text, "\nPhysical location: {}", card.location);
        }
        if !collections.is_empty() {
            let _ = write!(text, "\nCollections: {}", collections.join(", "));
        }
    }

    fn message(self, count: usize) -> String {
        match (self, count) {
            (Self::Details, _) => format!(
                "Copied details for {count} item{}",
                if count == 1 { "" } else { "s" }
            ),
            (Self::Name, 1) => "Name copied".into(),
            (Self::Name, _) => format!("Copied {count} names"),
            (_, 1) => "Path copied".into(),
            _ => format!("Copied {count} paths"),
        }
    }
}

/// A range with individual toggles. Selecting a million results takes the same
/// space and time as extending the selection by one row.
#[derive(Clone)]
pub(super) struct Selection {
    anchor: usize,
    range: Range<usize>,
    // Drag and refresh snapshots can share even a large, sparse selection.
    toggled: Arc<HashSet<usize>>,
    count: usize,
}

impl Selection {
    /// Match stable item IDs on a worker when the database publishes new row
    /// numbers. Preserve the anchor as well as discontiguous selections.
    pub(super) fn remap(
        &self,
        previous: &Index,
        rows: &[usize],
        index: &Index,
        order: &mut opennf::browser::Matches,
    ) -> Option<Self> {
        let anchor = previous.items[rows[self.anchor]].id;
        let ids: HashSet<_> = self
            .positions()
            .map(|p| previous.items[rows[p]].id)
            .collect();
        let mut positions = order
            .rows
            .iter()
            .enumerate()
            .filter_map(|(pos, &idx)| ids.contains(&index.items[idx].id).then_some(pos));
        let first = positions.next()?;
        let mut selection = Self::between(first, first);
        for pos in positions {
            if index.items[order.rows[pos]].id == anchor {
                selection.anchor = pos;
            }
            if selection.range.end == pos {
                selection.range.end += 1;
                selection.count += 1;
            } else {
                selection.toggle(pos);
            }
        }
        if !selection.contains(order.selected) {
            order.selected = first;
        }
        (selection.count > 1).then_some(selection)
    }
    fn between(anchor: usize, end: usize) -> Self {
        let range = anchor.min(end)..anchor.max(end) + 1;
        Self {
            anchor,
            count: range.len(),
            range,
            toggled: Arc::default(),
        }
    }
    fn contains(&self, pos: usize) -> bool {
        self.range.contains(&pos) ^ self.toggled.contains(&pos)
    }
    fn toggle(&mut self, pos: usize) {
        if self.contains(pos) {
            if self.count == 1 {
                return;
            }
            self.count -= 1;
        } else {
            self.count += 1;
        }
        let toggled = Arc::make_mut(&mut self.toggled);
        if !toggled.remove(&pos) {
            toggled.insert(pos);
        }
    }
    pub(super) fn positions(&self) -> impl Iterator<Item = usize> + Clone + '_ {
        self.range
            .clone()
            .filter(|p| !self.toggled.contains(p))
            .chain(
                self.toggled
                    .iter()
                    .filter(|p| !self.range.contains(p))
                    .copied(),
            )
    }

    fn rows(&self, results: &Arc<Vec<usize>>) -> Arc<Vec<usize>> {
        if self.count == results.len() {
            return results.clone();
        }
        let mut positions: Vec<usize> = self.positions().collect();
        positions.sort_unstable();
        Arc::new(positions.into_iter().map(|pos| results[pos]).collect())
    }
}

/// Keep a matching index and result order while a worker expands the range.
/// A refresh during the gesture cannot retarget a row to a different item.
#[derive(Clone)]
pub(super) struct DragSelection {
    index: Arc<Index>,
    results: Arc<Vec<usize>>,
    selection: Selection,
}

impl DragSelection {
    pub(super) fn rows(&self, index: &Arc<Index>) -> Option<Arc<Vec<usize>>> {
        Arc::ptr_eq(index, &self.index).then(|| self.selection.rows(&self.results))
    }

    fn available(index: &Index, item: &Item) -> bool {
        !item.archived
            && index.online.contains(&item.catalog_id)
            && index
                .source(item.catalog_id)
                .is_some_and(|s| s.identity.is_some())
    }

    pub(super) fn ids(self, cancel: &AtomicBool) -> anyhow::Result<Vec<i64>> {
        let rows = self.selection.rows(&self.results);
        let mut ids = Vec::with_capacity(rows.len());
        for &idx in rows.iter() {
            anyhow::ensure!(!cancel.load(Ordering::Relaxed), "Drag cancelled.");
            let item = &self.index.items[idx];
            anyhow::ensure!(
                Self::available(&self.index, item),
                "Select online originals from refreshed catalogs."
            );
            ids.push(item.id);
        }
        Ok(ids)
    }
}

impl Workspace {
    pub(super) fn item_tip(&self, item: &Item) -> String {
        let path = CopyFormat::Path.item(&self.index, item);
        let drive = self.index.source(item.catalog_id).unwrap();
        let status = if self.index.online.contains(&item.catalog_id) {
            "Online"
        } else {
            "Offline"
        };
        let archive = if item.archived {
            " · Inside archive"
        } else {
            ""
        };
        format!("{} · {status}{archive}\n{path}", drive.name)
    }
    pub(super) fn selection_count(&self) -> usize {
        self.selection
            .as_ref()
            .map_or_else(|| usize::from(self.current().is_some()), |s| s.count)
    }

    pub(super) fn selected_rows(&self) -> Arc<Vec<usize>> {
        if let Some(selection) = &self.selection {
            selection.rows(&self.results)
        } else {
            Arc::new(
                self.results
                    .get(self.selected)
                    .copied()
                    .into_iter()
                    .collect(),
            )
        }
    }

    pub(super) fn is_selected(&self, pos: usize) -> bool {
        self.selection
            .as_ref()
            .map_or(pos == self.selected, |s| s.contains(pos))
    }

    pub(super) fn select_all(&mut self) {
        if !self.results.is_empty() {
            self.selection = Some(Selection::between(0, self.results.len() - 1));
            self.selection_revision += 1;
        }
    }

    pub(super) fn extend_selection(&mut self, pos: usize) {
        if self.results.is_empty() {
            return;
        }
        let anchor = self.selection.as_ref().map_or(self.selected, |s| s.anchor);
        let end = pos.min(self.results.len() - 1);
        self.selection = Some(Selection::between(anchor, end));
        self.selected = end;
        self.selection_revision += 1;
        self.ensure_visible();
    }

    pub(super) fn toggle_selection(&mut self, pos: usize) {
        let selection = self
            .selection
            .get_or_insert_with(|| Selection::between(self.selected, self.selected));
        selection.toggle(pos);
        if selection.contains(pos) {
            self.selected = pos;
        } else if self.selected == pos {
            self.selected = selection.positions().next().unwrap();
        }
        selection.anchor = self.selected;
        self.selection_revision += 1;
    }

    pub(super) fn item_events(
        &self,
        mut element: Stateful<Div>,
        pos: usize,
        cx: &Cx,
    ) -> Stateful<Div> {
        let item = &self.index.items[self.results[pos]];
        let id = item.id;
        // GPUI holds the pending mouse-down across paints by element ID.
        // Reusing a row for a different item must not transfer that gesture.
        if let Some(ElementId::NamedInteger(_, key)) = &mut element.interactivity().element_id {
            *key = id as u64;
        }
        let element = if self.query.is_none() {
            let workspace = cx.weak_entity();
            let target = workspace.clone();
            opennf::platform::drag_items(
                element,
                move |cx| {
                    let view = workspace.upgrade()?;
                    let s = view.read(cx);
                    let drag = s.drag_selection(pos, id)?;
                    let label = match drag.selection.count {
                        1 => name(&s.index.items[s.results[pos]])
                            .chars()
                            .take(64)
                            .collect(),
                        n => format!("{n} items"),
                    };
                    let verify = DragSelection::available(&s.index, &s.index.items[s.results[pos]])
                        .then(|| {
                            let lib = s.lib.clone();
                            let drag = drag.clone();
                            move |cancel: &AtomicBool| {
                                let ids = drag.ids(cancel)?;
                                let paths = lib.checked_drag_paths(&ids, cancel)?;
                                Ok(paths
                                    .into_iter()
                                    .map(|(path, folder)| (shell_path(path), folder))
                                    .collect())
                            }
                        });
                    Some((label, drag, verify))
                },
                move |message, cx| {
                    let _ = target.update(cx, |s, cx| s.flash(message, cx));
                },
            )
        } else {
            element
        };
        let owner = cx.weak_entity();
        element
            .debug_selector(move || format!("item-{pos}"))
            .tooltip(move |_, cx| {
                let tip = owner
                    .upgrade()
                    .and_then(|s| {
                        let s = s.read(cx);
                        let item = &s.index.items[*s.results.get(pos)?];
                        (item.id == id).then(|| s.item_tip(item))
                    })
                    .unwrap_or_default();
                cx.new(|_| Tip(tip)).into()
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    if s.query.is_some()
                        || !s
                            .results
                            .get(pos)
                            .is_some_and(|&row| s.index.items[row].id == id)
                    {
                        return;
                    }
                    if !s.is_selected(pos) {
                        s.step(pos);
                    }
                    s.command(Cmd::Show(Dialog::Context(e.position)), w, cx);
                }),
            )
            .on_click(cx.listener(move |s, event, w, cx| s.choose_item(pos, event, w, cx)))
    }

    pub(super) fn drag_selection(&self, pos: usize, expected: i64) -> Option<DragSelection> {
        let item = &self.index.items[*self.results.get(pos)?];
        if self.query.is_some() || item.id != expected {
            return None;
        }
        let selection = self
            .selection
            .as_ref()
            .filter(|s| s.contains(pos))
            .cloned()
            .unwrap_or_else(|| Selection::between(pos, pos));
        Some(DragSelection {
            index: self.index.clone(),
            results: self.results.clone(),
            selection,
        })
    }

    pub(super) fn copy_item_text(&self, format: CopyFormat, item: &Item) -> String {
        let mut text = format.item(&self.index, item);
        if matches!(format, CopyFormat::Details) {
            let collections = self
                .index
                .collections
                .iter()
                .filter(|c| c.members.contains(&item.id))
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>();
            CopyFormat::add_context(
                &mut text,
                self.prefs.tree.cards.get(&item.catalog_id),
                &collections,
            );
        }
        text
    }

    pub(super) fn copy_selection(&mut self, format: CopyFormat, cx: &mut Cx) {
        let count = self.selection_count();
        if count == 0 {
            return;
        }
        if count == 1 {
            let text = self.copy_item_text(format, self.current().unwrap());
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.flash(format.message(count), cx);
            return;
        }
        let selection = self.selection.clone().unwrap();
        let results = self.results.clone();
        let index = self.index.clone();
        let cards = matches!(format, CopyFormat::Details).then(|| self.prefs.tree.cards.clone());
        let job = cx.background_spawn(async move {
            let mut text = String::new();
            let rows = selection.rows(&results);
            let memberships = cards.as_ref().map(|_| export::memberships(&index, &rows));
            for &idx in rows.iter() {
                if !text.is_empty() {
                    text.push_str(if matches!(format, CopyFormat::Details) {
                        "\n\n"
                    } else {
                        "\n"
                    });
                }
                let item = &index.items[idx];
                text.push_str(&format.item(&index, item));
                if let (Some(cards), Some(names)) = (&cards, &memberships) {
                    CopyFormat::add_context(
                        &mut text,
                        cards.get(&item.catalog_id),
                        names.get(&item.id).map_or(&[], Vec::as_slice),
                    );
                }
            }
            text
        });
        cx.spawn(async move |this, cx| {
            let text = job.await;
            let _ = this.update(cx, |s, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                s.flash(format.message(count), cx);
            });
        })
        .detach();
    }

    pub(super) fn locate_archive(&mut self, cx: &mut Cx) {
        let Some(item) = self.current().filter(|item| item.archived) else {
            return;
        };
        let Some(archive) = self.index.containing_archive(item) else {
            self.flash("The containing archive is missing from this catalog.", cx);
            return;
        };
        self.show_in_folder(archive.id, parent_folder(archive), cx);
    }

    pub(super) fn show_in_folder(&mut self, id: i64, scope: Scope, cx: &mut Cx) {
        let location = Location {
            scope,
            ..Default::default()
        };
        if location == self.loc {
            if self.current().is_some_and(|item| item.id == id) {
                self.ensure_visible();
            } else {
                self.pending_child = Some(id);
                self.rebuild(None, cx);
            }
        } else {
            self.pending_child = Some(id);
            self.go(location, cx);
        }
    }

    pub(super) fn locate(&mut self, cx: &mut Cx) {
        if let Some(item) = self.current() {
            self.show_in_folder(item.id, parent_folder(item), cx)
        }
    }
}

pub(super) fn parent_folder(item: &Item) -> Scope {
    Scope::Folder(
        item.catalog_id,
        item.path.parent().unwrap_or(Path::new("")).into(),
    )
}

#[cfg(test)]
mod tests {
    use super::Selection;
    #[test]
    fn toggling_inside_outside_and_reversing_range() {
        let mut s = Selection::between(15, 10);
        s.toggle(12);
        s.toggle(20);
        s.toggle(20);
        s.toggle(19);
        assert_eq!(s.count, 6);
        assert_eq!(s.positions().collect::<Vec<_>>(), [10, 11, 13, 14, 15, 19]);
        assert!(!s.contains(12));
        let mut s = Selection::between(0, 999_999);
        s.toggle(124);
        assert_eq!(s.toggled.len(), 1);
        assert_eq!(s.count, 999_999);
        let snapshot = s.clone();
        assert!(std::sync::Arc::ptr_eq(&snapshot.toggled, &s.toggled));
        s.toggle(124);
        assert!(!snapshot.contains(124));
        assert!(s.contains(124));
    }
}
