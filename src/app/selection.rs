use super::*;
use std::ops::Range;

/// A range with individual toggles. Selecting a million results takes the same
/// space and time as extending the selection by one row.
#[derive(Clone)]
pub(super) struct Selection {
    anchor: usize,
    range: Range<usize>,
    toggled: HashSet<usize>,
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
            toggled: HashSet::new(),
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
        if !self.toggled.remove(&pos) {
            self.toggled.insert(pos);
        }
    }
    pub(super) fn positions(&self) -> impl Iterator<Item = usize> + '_ {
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
}

impl Workspace {
    pub(super) fn selection_count(&self) -> usize {
        self.selection
            .as_ref()
            .map_or_else(|| usize::from(self.current().is_some()), |s| s.count)
    }

    pub(super) fn selected_rows(&self) -> Arc<Vec<usize>> {
        if let Some(selection) = &self.selection {
            if selection.count == self.results.len() {
                return self.results.clone();
            }
            let mut positions: Vec<usize> = selection.positions().collect();
            positions.sort_unstable();
            Arc::new(positions.into_iter().map(|pos| self.results[pos]).collect())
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

    pub(super) fn item_events(&self, element: Stateful<Div>, pos: usize, cx: &Cx) -> Stateful<Div> {
        element
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                    if !s.is_selected(pos) {
                        s.step(pos);
                    }
                    s.command(Cmd::Show(Dialog::Context(e.position)), w, cx);
                    cx.stop_propagation();
                }),
            )
            .on_click(cx.listener(move |s, event, w, cx| s.choose_item(pos, event, w, cx)))
    }

    pub(super) fn copy_paths(&mut self, cx: &mut Cx) {
        if self.selection_count() <= 1 {
            if let Some(path) = self.current_path() {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    shell_path(path).to_string_lossy().into_owned(),
                ));
                self.flash("Path copied", cx);
            }
            return;
        }
        let rows = self.selected_rows();
        let index = self.index.clone();
        let job = cx.background_spawn(async move {
            let mut paths = String::new();
            for &idx in rows.iter() {
                let item = &index.items[idx];
                if let Some(src) = index.source(item.catalog_id) {
                    if !paths.is_empty() {
                        paths.push('\n');
                    }
                    paths.push_str(&shell_path(src.root.join(&item.path)).to_string_lossy());
                }
            }
            (paths, rows.len())
        });
        cx.spawn(async move |this, cx| {
            let (paths, n) = job.await;
            let _ = this.update(cx, |s, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(paths));
                s.flash(format!("Copied {n} paths"), cx);
            });
        })
        .detach();
    }

    pub(super) fn locate(&mut self, cx: &mut Cx) {
        if let Some(item) = self.current() {
            let loc = Location {
                scope: Scope::Folder(
                    item.catalog_id,
                    item.path.parent().unwrap_or(Path::new("")).into(),
                ),
                ..Default::default()
            };
            if self.loc == loc {
                self.ensure_visible();
            } else {
                self.pending_child = Some(item.id);
                self.go(loc, cx);
            }
        }
    }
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
    }
}
