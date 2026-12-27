//! Image-only presentation is temporary. Keep the underlying view, search,
//! expanded folders, panels and scroll handles exactly where they were.
use super::*;

#[derive(Default)]
pub(super) struct Presentation {
    restore_window: bool,
    // A platform fullscreen transition may finish several frames after entry.
    entered: bool,
    idle: Option<Task<()>>,
    backwards: bool,
    // Only remember failures for this presentation and snapshot. A file can
    // be eligible by extension but have neither a usable preview nor an original.
    unavailable: HashSet<i64>,
}

impl Workspace {
    // Keep at most one timer, even during continuous motion. Dropping the
    // presentation cancels the timer. The OS restores the pointer on motion.
    pub(super) fn hide_idle_cursor(&mut self, w: &Window, cx: &mut Cx) {
        let Some(presentation) = &mut self.presentation else {
            return;
        };
        if presentation
            .idle
            .as_ref()
            .is_some_and(|task| !task.is_ready())
        {
            return;
        }
        let mut last = w.mouse_position();
        presentation.idle = Some(w.spawn(cx, async move |cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1200))
                    .await;
                let moved = cx.update(|w, cx| {
                    if !w.is_window_active() || !w.is_window_hovered() {
                        return false;
                    }
                    if w.mouse_position() != last {
                        last = w.mouse_position();
                        return true;
                    }
                    if let Some(hide) = cx.try_global::<crate::HideCursor>() {
                        (hide.0)();
                    }
                    false
                });
                if !matches!(moved, Ok(true)) {
                    break;
                }
            }
        }));
    }

    pub(super) fn presentable(&self, item: &Item) -> bool {
        item.kind == Kind::Image
            && !item.archived
            && (item.thumbnail.is_some() || self.can_load_photo(item))
    }

    fn find_photo(&self, mut positions: impl Iterator<Item = usize>) -> Option<usize> {
        positions.find(|&pos| {
            let item = &self.index.items[self.results[pos]];
            self.presentable(item)
                && self
                    .presentation
                    .as_ref()
                    .is_none_or(|p| !p.unavailable.contains(&item.id))
        })
    }

    pub(super) fn reset_photo_failures(&mut self) {
        if let Some(p) = &mut self.presentation {
            p.unavailable.clear();
        }
    }

    pub(super) fn toggle_presentation(&mut self, w: &mut Window, cx: &mut Cx) {
        if let Some(presentation) = self.presentation.take() {
            #[cfg(target_os = "macos")]
            w.set_native_titlebar_visibility(true);
            if presentation.restore_window && w.is_fullscreen() {
                w.toggle_fullscreen();
            }
        } else {
            let Some(pos) =
                self.find_photo((self.selected..self.results.len()).chain(0..self.selected))
            else {
                self.flash("No images are available in these results.", cx);
                return;
            };
            if pos != self.selected {
                self.step(pos);
            }
            // Opening the viewer is an explicit retry after a transient read
            // failure. Keep an already loaded original or an in-flight read.
            if self.photo.failed(self.current().unwrap().id) {
                self.photo.clear(cx);
            }
            self.drag = None;
            self.sidebar_drag = None;
            let entered = w.is_fullscreen();
            self.presentation = Some(Presentation {
                restore_window: !entered,
                entered,
                ..Default::default()
            });
            #[cfg(target_os = "macos")]
            w.set_native_titlebar_visibility(false);
            if !entered {
                w.toggle_fullscreen();
            }
            self.hide_idle_cursor(w, cx);
        }
        cx.notify();
    }

    pub(super) fn presentation_key(&mut self, key: &str, w: &mut Window, cx: &mut Cx) {
        let next = match key {
            "escape" => return self.toggle_presentation(w, cx),
            "left" | "up" | "pageup" => self.find_photo((0..self.selected).rev()),
            "right" | "down" | "pagedown" | "space" => {
                self.find_photo(self.selected + 1..self.results.len())
            }
            "home" => self.find_photo(0..self.results.len()),
            "end" => self.find_photo((0..self.results.len()).rev()),
            _ => None,
        };
        if let Some(pos) = next
            && pos != self.selected
        {
            self.presentation.as_mut().unwrap().backwards =
                matches!(key, "left" | "up" | "pageup" | "end");
            self.step(pos);
            cx.notify();
        }
    }

    pub(super) fn sync_presentation(&mut self, w: &mut Window, cx: &mut Cx) {
        let Some(presentation) = &mut self.presentation else {
            return;
        };
        if w.is_fullscreen() {
            presentation.entered = true;
        } else if presentation.entered {
            // The window manager can exit fullscreen without an app action.
            self.toggle_presentation(w, cx);
            return;
        }
        let backwards = presentation.backwards;
        if let Some(item) = self.current() {
            let preview = item
                .thumbnail
                .as_ref()
                .is_some_and(|path| self.cache.read(cx).state(path) != cache::PreviewState::Failed);
            let original = !self.photo.failed(item.id) && self.can_load_photo(item);
            if original || (preview && item.kind == Kind::Image && !item.archived) {
                return;
            }
            let id = item.id;
            self.presentation.as_mut().unwrap().unavailable.insert(id);
            // Keep moving in the requested direction. If we reach a bad file
            // at the end of the list, go back to the nearest usable picture.
            let before = (0..self.selected).rev();
            let after = self.selected + 1..self.results.len();
            let next = if backwards {
                self.find_photo(before.chain(after))
            } else {
                self.find_photo(after.chain(before))
            };
            if let Some(pos) = next {
                self.step(pos);
                cx.notify();
                return;
            }
        }
        self.toggle_presentation(w, cx);
        self.flash("This image is unavailable.", cx);
    }
}
