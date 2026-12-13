//! Back and forward track the item separately from the viewport. A user may
//! have scrolled far away from the selected item before changing locations.
use super::*;

#[derive(PartialEq)]
struct Layout {
    sort: Sort,
    desc: bool,
    mode: Mode,
    columns: usize,
    zoom: i32,
    compact: bool,
    grid_info: bool,
}

pub(super) struct Visit {
    pub(super) location: Location,
    item: Option<i64>,
    offset: Point<Pixels>,
    layout: Layout,
}

impl Workspace {
    pub(super) fn viewport(&self) -> ScrollHandle {
        if self.mode == Mode::Gallery {
            self.filmstrip.clone()
        } else {
            self.scroll.0.borrow().base_handle.clone()
        }
    }

    fn layout(&self) -> Layout {
        Layout {
            sort: self.sort,
            desc: self.desc,
            mode: self.mode,
            columns: self.columns,
            zoom: self.zoom,
            compact: self.compact,
            grid_info: self.grid_info,
        }
    }

    pub(super) fn visit(&self) -> Visit {
        Visit {
            location: self.loc.clone(),
            item: self
                .current()
                .filter(|_| self.query.is_none())
                .map(|i| i.id),
            offset: self.viewport().offset(),
            layout: self.layout(),
        }
    }

    pub(super) fn restore_visit(&mut self, previous: Visit, cx: &mut Cx) {
        self.pending_child = previous.item;
        self.pending_offset = (previous.layout == self.layout()).then_some(previous.offset);
        self.apply(previous.location, cx);
    }

    pub(super) fn set_viewport(&mut self, offset: Point<Pixels>) {
        self.motion.cancel();
        if self.mode == Mode::Gallery {
            self.reveal_thumbnail = false;
            self.filmstrip.set_offset(offset);
            return;
        }
        let mut state = self.scroll.0.borrow_mut();
        state.deferred_scroll_to_item = None;
        state.base_handle.set_offset(offset);
    }
}
