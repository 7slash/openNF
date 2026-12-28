//! Use the same commands as the native Edit menu and the keyboard. The menu
//! stays inside the field's focus context, including in an open sheet.
use super::*;
use crate::style::{BAR, BASE, FAINT, LINE, TEXT, col, label, line, row};
use gpui::{Div, KeyDownEvent, Stateful, anchored, deferred};

#[derive(Clone, Copy)]
pub(super) struct Menu {
    position: Point<Pixels>,
    cursor: Option<usize>,
}

impl TextField {
    pub(super) fn show_menu(
        &mut self,
        event: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(w, cx);
        self.dragging = false;
        let position = self.index_at(event.position);
        let selected = self.line.range();
        if selected.is_empty() || position < selected.start || position > selected.end {
            self.select(position, position, w, cx);
        }
        self.menu = Some(Menu {
            position: event.position,
            cursor: None,
        });
        cx.stop_propagation();
        cx.notify();
    }

    fn menu_items(&self) -> Vec<(FieldKey, &'static str, &'static str)> {
        use FieldKey::*;
        let mut entries = Vec::new();
        if !self.undo.is_empty() {
            entries.push((Undo, "Undo", "Z"));
        }
        if !self.redo.is_empty() {
            entries.push((Redo, "Redo", "⇧Z"));
        }
        if !self.line.range().is_empty() {
            entries.extend([(Cut, "Cut", "X"), (Copy, "Copy", "C")]);
        }
        entries.push((Paste, "Paste", "V"));
        if !self.text().is_empty() && self.line.range() != (0..self.text().len()) {
            entries.push((SelectAll, "Select All", "A"));
        }
        entries
    }

    pub(super) fn menu_navigation(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.menu.is_none() {
            return;
        }
        let last = self.menu_items().len() - 1;
        let menu = self.menu.as_mut().unwrap();
        let backwards = match event.keystroke.key.as_str() {
            "up" => true,
            "down" => false,
            "tab" => event.keystroke.modifiers.shift,
            _ => return,
        };
        menu.cursor = Some(match (menu.cursor, backwards) {
            (Some(n), true) if n > 0 => n - 1,
            (_, true) => last,
            (Some(n), false) if n < last => n + 1,
            _ => 0,
        });
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn menu_key(
        &mut self,
        action: FieldKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if action == FieldKey::ContextMenu {
            if let Some(layout) = &self.layout {
                self.menu = Some(Menu {
                    position: layout.menu_at(self.line.caret),
                    cursor: Some(0),
                });
                cx.notify();
            }
            return true;
        }
        let Some(menu) = self.menu.take() else {
            return false;
        };
        cx.notify();
        if action == FieldKey::Submit {
            if let Some(cursor) = menu.cursor {
                let command = self.menu_items()[cursor].0;
                self.key(&command, window, cx);
            }
            return true;
        }
        action == FieldKey::Cancel
    }

    fn menu_item(
        &self,
        action: FieldKey,
        title: &'static str,
        chord: &'static str,
        active: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let shortcut = if cfg!(target_os = "macos") {
            format!("⌘{chord}")
        } else {
            format!("Ctrl+{}", chord.replace('⇧', "Shift+"))
        };
        row()
            .id(title)
            .debug_selector(move || format!("text-{title}"))
            .role(Role::MenuItem)
            .aria_label(title)
            .h(px(27.))
            .w_full()
            .px(px(9.))
            .rounded(px(4.))
            .cursor_pointer()
            .when(active, |e| e.bg(rgb(0x3b507c)))
            .hover(|e| e.bg(rgb(0x3d4351)))
            .child(label(title, 12.5, TEXT).flex_1())
            .child(label(shortcut, 12., FAINT))
            .on_click(cx.listener(move |s, _, w, cx| {
                cx.stop_propagation();
                s.key(&action, w, cx);
                s.focus.focus(w, cx);
            }))
    }

    pub(super) fn popup(&self, menu: Menu, cx: &Context<Self>) -> impl IntoElement {
        let mut panel = col()
            .id("text-menu")
            .role(Role::Menu)
            .w(px(186.))
            .p(px(5.))
            .bg(rgb(BAR))
            .border_1()
            .border_color(rgb(0x464955))
            .shadow_lg()
            .rounded(px(9.))
            .occlude()
            .on_any_mouse_down(|_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.menu = None;
                cx.stop_propagation();
                cx.notify();
            }));
        let mut previous = None;
        for (n, (action, title, chord)) in self.menu_items().into_iter().enumerate() {
            let group = match action {
                FieldKey::Undo | FieldKey::Redo => 1,
                FieldKey::SelectAll => 3,
                _ => 2,
            };
            if previous.is_some_and(|g| g != group) {
                panel = panel.child(div().bg(rgb(LINE)).my(px(4.)).child(line().bg(rgb(BASE))));
            }
            previous = Some(group);
            panel = panel.child(self.menu_item(action, title, chord, menu.cursor == Some(n), cx));
        }
        deferred(
            anchored()
                .position(menu.position)
                .snap_to_window_with_margin(px(8.))
                .child(panel),
        )
    }
}
