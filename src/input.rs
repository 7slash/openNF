//! A single-line field for search and catalog annotations.
use gpui::{
    Action, App, Bounds, ClipboardItem, ElementInputHandler, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, KeyBinding, MenuItem, MouseButton, MouseDownEvent, MouseMoveEvent,
    OsAction, Pixels, Point, Role, ShapedLine, SharedString, Task, TextAlign, TextRun,
    UTF16Selection, Window, canvas, div, fill, point, prelude::*, px, rgb, size,
};
use std::{collections::VecDeque, ops::Range, time::Duration};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, Copy)]
pub enum Edit {
    Changed,
    Submit,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Destination {
    Left,
    Right,
    PreviousWord,
    NextWord,
    Start,
    End,
}

#[derive(Action, Clone, Copy, Debug, PartialEq)]
#[action(namespace = opennf, no_json)]
enum FieldKey {
    Move(Destination, bool),
    Delete(Destination),
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    Submit,
    Cancel,
}

const CONTEXT: &str = "TextField";

// The focused field gets the first chance to handle these actions. When no
// field has focus the same shortcuts operate on the catalog selection.
gpui::actions!(
    opennf,
    [CopySelection, SelectEverything, UndoEdit, RedoEdit]
);

pub(crate) fn edit_items() -> [MenuItem; 7] {
    [
        MenuItem::os_action("Undo", UndoEdit, OsAction::Undo),
        MenuItem::os_action("Redo", RedoEdit, OsAction::Redo),
        MenuItem::separator(),
        MenuItem::os_action("Cut", FieldKey::Cut, OsAction::Cut),
        MenuItem::os_action("Copy", CopySelection, OsAction::Copy),
        MenuItem::os_action("Paste", FieldKey::Paste, OsAction::Paste),
        MenuItem::os_action("Select All", SelectEverything, OsAction::SelectAll),
    ]
}

pub fn bind(cx: &mut App) {
    use Destination::*;
    use FieldKey::*;
    let mac = cfg!(target_os = "macos");
    let shortcut = |apple, other| if mac { apple } else { other };
    cx.bind_keys([
        KeyBinding::new(shortcut("cmd-a", "ctrl-a"), SelectEverything, None),
        KeyBinding::new(shortcut("cmd-c", "ctrl-c"), CopySelection, None),
        KeyBinding::new(shortcut("cmd-z", "ctrl-z"), UndoEdit, None),
        KeyBinding::new(shortcut("cmd-shift-z", "ctrl-shift-z"), RedoEdit, None),
    ]);
    let mut bindings = vec![
        ("backspace", Delete(Left)),
        ("delete", Delete(Right)),
        ("enter", Submit),
        ("escape", Cancel),
        (shortcut("cmd-x", "ctrl-x"), Cut),
        (shortcut("cmd-v", "ctrl-v"), Paste),
        (
            shortcut("alt-backspace", "ctrl-backspace"),
            Delete(PreviousWord),
        ),
        (shortcut("alt-delete", "ctrl-delete"), Delete(NextWord)),
    ];
    for (key, extend, dest) in [
        ("left", "shift-left", Left),
        ("right", "shift-right", Right),
        ("home", "shift-home", Start),
        ("end", "shift-end", End),
        (
            shortcut("alt-left", "ctrl-left"),
            shortcut("alt-shift-left", "ctrl-shift-left"),
            PreviousWord,
        ),
        (
            shortcut("alt-right", "ctrl-right"),
            shortcut("alt-shift-right", "ctrl-shift-right"),
            NextWord,
        ),
    ] {
        bindings.extend([(key, Move(dest, false)), (extend, Move(dest, true))]);
    }
    if mac {
        bindings.extend([
            ("cmd-left", Move(Start, false)),
            ("cmd-right", Move(End, false)),
            ("cmd-up", Move(Start, false)),
            ("cmd-down", Move(End, false)),
            ("cmd-shift-left", Move(Start, true)),
            ("cmd-shift-right", Move(End, true)),
            ("cmd-shift-up", Move(Start, true)),
            ("cmd-shift-down", Move(End, true)),
            ("cmd-backspace", Delete(Start)),
        ]);
    } else {
        cx.bind_keys([KeyBinding::new("ctrl-y", RedoEdit, None)]);
    }
    cx.bind_keys(
        bindings
            .into_iter()
            .map(|(key, action)| KeyBinding::new(key, action, Some(CONTEXT))),
    );
}

// Internally all offsets are UTF-8 byte positions. Only the platform input
// protocol uses UTF-16. Clamp out-of-bounds requests and never split a scalar.
fn byte_range(text: &str, units: Range<usize>) -> Range<usize> {
    let byte = |offset: usize| {
        let mut n = 0;
        for (i, ch) in text.char_indices() {
            if n >= offset {
                return i;
            }
            n += ch.len_utf16();
        }
        text.len()
    };
    byte(units.start)..byte(units.end.max(units.start))
}

fn single_line(text: &str) -> String {
    text.replace("\r\n", " ")
        .replace(['\n', '\r', '\t', '\u{2028}', '\u{2029}'], " ")
}

#[derive(Clone, Default)]
struct Line {
    text: String,
    anchor: usize,
    caret: usize,
}

impl Line {
    fn range(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn units(&self, bytes: Range<usize>) -> Range<usize> {
        let start = self.text[..bytes.start].encode_utf16().count();
        start..start + self.text[bytes].encode_utf16().count()
    }

    fn destination(&self, dest: Destination) -> usize {
        use Destination::*;
        let (before, after) = self.text.split_at(self.caret);
        match dest {
            Left => before
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(i, _)| i),
            Right => self.caret + after.graphemes(true).next().map_or(0, str::len),
            PreviousWord => before
                .unicode_word_indices()
                .next_back()
                .map_or(0, |(i, _)| i),
            NextWord => after
                .unicode_word_indices()
                .next()
                .map_or(self.text.len(), |(i, word)| self.caret + i + word.len()),
            Start => 0,
            End => self.text.len(),
        }
    }

    fn replace(&mut self, bytes: Range<usize>, insert: &str, selected: Option<Range<usize>>) {
        let relative = selected.map_or(insert.len()..insert.len(), |units| {
            byte_range(insert, units)
        });
        self.anchor = bytes.start + relative.start;
        self.caret = bytes.start + relative.end;
        self.text.replace_range(bytes, insert);
    }
}

pub struct TextField {
    focus: FocusHandle,
    placeholder: &'static str,
    line: Line,
    marked: Option<Range<usize>>,
    undo: VecDeque<Line>,
    redo: Vec<Line>,
    dragging: bool,
    scroll: Pixels,
    layout: Option<(ShapedLine, Point<Pixels>)>,
    blink: Option<Task<()>>,
    show_caret: bool,
}

impl EventEmitter<Edit> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    pub fn new(placeholder: &'static str, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            placeholder,
            line: Line::default(),
            marked: None,
            undo: VecDeque::new(),
            redo: Vec::new(),
            dragging: false,
            scroll: px(0.),
            layout: None,
            blink: None,
            show_caret: true,
        }
    }

    pub fn text(&self) -> &str {
        &self.line.text
    }

    pub fn highlight(&mut self, cx: &mut Context<Self>) {
        self.line.anchor = 0;
        self.line.caret = self.line.text.len();
        cx.notify();
    }

    pub fn set_text(&mut self, text: String, cx: &mut Context<Self>) {
        let text = single_line(&text);
        self.line = Line {
            anchor: text.len(),
            caret: text.len(),
            text,
        };
        self.undo.clear();
        self.redo.clear();
        self.marked = None;
        self.dragging = false;
        self.layout = None;
        self.scroll = px(0.);
        self.blink = None;
        self.show_caret = true;
        cx.notify();
    }

    fn refresh(&mut self, changed: bool, window: &Window, cx: &mut Context<Self>) {
        self.blink = None;
        self.show_caret = true;
        if changed {
            window.notify_text_input_changed(&self.focus);
            cx.emit(Edit::Changed);
        } else {
            window.notify_text_selection_changed(&self.focus);
        }
        cx.notify();
    }

    fn select(&mut self, anchor: usize, caret: usize, window: &Window, cx: &mut Context<Self>) {
        self.line.anchor = anchor;
        self.line.caret = caret;
        self.marked = None;
        self.refresh(false, window, cx);
    }

    fn insert(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        composing: bool,
        selected: Option<Range<usize>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let bytes = range
            .map(|r| byte_range(self.text(), r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.line.range());
        let insert = single_line(text);
        let changed = self.text()[bytes.clone()] != insert;
        if changed {
            self.redo.clear();
            // Keep IME pre-edit updates together as one undo step. Avoid
            // retaining a large clipboard paste for every subsequent edit.
            if self.line.text.len() > 16 * 1024 {
                self.undo.clear();
            } else if self.marked.is_none() {
                if self.undo.len() >= 64 {
                    self.undo.pop_front();
                }
                self.undo.push_back(self.line.clone());
            }
        }
        self.marked =
            (composing && !insert.is_empty()).then_some(bytes.start..bytes.start + insert.len());
        self.line.replace(bytes, &insert, selected);
        self.refresh(changed, window, cx);
    }

    fn key(&mut self, action: &FieldKey, window: &mut Window, cx: &mut Context<Self>) {
        use FieldKey::*;
        let range = self.line.range();
        match *action {
            Move(dest, extend) => {
                let caret = match dest {
                    Destination::Left if !extend && !range.is_empty() => range.start,
                    Destination::Right if !extend && !range.is_empty() => range.end,
                    _ => self.line.destination(dest),
                };
                self.select(
                    if extend { self.line.anchor } else { caret },
                    caret,
                    window,
                    cx,
                );
            }
            Delete(dest) => {
                if range.is_empty() {
                    self.line.anchor = self.line.destination(dest);
                }
                self.replace_text_in_range(None, "", window, cx);
            }
            SelectAll => self.select(0, self.text().len(), window, cx),
            Cut | Copy if !range.is_empty() => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.text()[range].to_owned()));
                if *action == Cut {
                    self.replace_text_in_range(None, "", window, cx);
                }
            }
            Copy | Cut => {}
            Paste => {
                if let Some(item) = cx.read_from_clipboard() {
                    self.paste(item, window, cx);
                }
            }
            Undo | Redo => {
                let undo = *action == Undo;
                if let Some(line) = if undo {
                    self.undo.pop_back()
                } else {
                    self.redo.pop()
                } {
                    let previous = std::mem::replace(&mut self.line, line);
                    let changed = previous.text != self.line.text;
                    if undo {
                        self.redo.push(previous);
                    } else {
                        self.undo.push_back(previous);
                    }
                    self.marked = None;
                    self.refresh(changed, window, cx);
                }
            }
            Submit => cx.emit(Edit::Submit),
            Cancel => cx.emit(Edit::Cancel),
        }
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let Some((line, origin)) = &self.layout else {
            return 0;
        };
        let x = position.x - origin.x;
        if self.text().is_empty() || x <= px(0.) {
            return 0;
        }
        let Some(index) = line.index_for_x(x) else {
            return self.text().len();
        };
        let Some((start, cluster)) = self
            .text()
            .grapheme_indices(true)
            .find(|(i, g)| i + g.len() > index)
        else {
            return self.text().len();
        };
        let end = start + cluster.len();
        if x < (line.x_for_index(start) + line.x_for_index(end)) / 2. {
            start
        } else {
            end
        }
    }

    fn click(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        window.request_virtual_keyboard();
        let index = self.index_at(event.position);
        self.dragging = event.click_count == 1;
        let (anchor, caret) = match event.click_count {
            1 if event.modifiers.shift => (self.line.anchor, index),
            1 => (index, index),
            2 => self
                .text()
                .split_word_bound_indices()
                .find(|(i, word)| i + word.len() > index)
                .map_or((0, self.text().len()), |(i, word)| (i, i + word.len())),
            _ => (0, self.text().len()),
        };
        self.select(anchor, caret, window, cx);
        cx.stop_propagation();
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.focus.is_focused(window);
        window.handle_input(
            &self.focus,
            ElementInputHandler::new(bounds, cx.entity()),
            cx,
        );
        let empty = self.text().is_empty();
        let text: SharedString = if empty {
            self.placeholder.into()
        } else {
            self.line.text.clone().into()
        };
        let run = TextRun {
            len: text.len(),
            font: window.text_style().font(),
            color: rgb(if empty { 0x8a8f99 } else { 0xe4e6ea }).into(),
            ..Default::default()
        };
        let line = window.text_system().shape_line(text, px(13.), &[run], None);
        let x = line.x_for_index(self.line.caret);
        let width = (bounds.size.width - px(2.)).max(px(0.));
        self.scroll = if focused && !empty {
            self.scroll
                .min(line.width() - width)
                .min(x)
                .max(x - width)
                .max(px(0.))
        } else {
            px(0.)
        };
        let origin = bounds.origin - point(self.scroll, px(0.));
        let rect = |range: Range<usize>, top: f32, h: f32| {
            let a = line.x_for_index(range.start);
            let b = line.x_for_index(range.end);
            Bounds::new(
                origin + point(a.min(b), px(top)),
                size((b - a).abs().max(px(1.)), px(h)),
            )
        };
        if focused && self.line.caret != self.line.anchor {
            window.paint_quad(fill(rect(self.line.range(), 2., 18.), rgb(0x36567c)));
        }
        let _ = line.paint(
            origin,
            bounds.size.height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
        if focused {
            if let Some(marked) = &self.marked {
                window.paint_quad(fill(rect(marked.clone(), 19., 1.), rgb(0xa8cfff)));
            }
            if self.show_caret && self.line.caret == self.line.anchor {
                window.paint_quad(fill(rect(self.line.range(), 3., 16.), rgb(0xe4e6ea)));
            }
        }
        self.layout = Some((line, origin));
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus.is_focused(window)
            || !window.is_window_active()
            || self.line.anchor != self.line.caret
        {
            self.blink = None;
            self.show_caret = true;
        } else if self.blink.is_none() {
            // Schedule only one tick. A field removed from the layout won't
            // keep requesting frames while its entity is still alive.
            self.blink = Some(cx.spawn(async |field, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(540))
                    .await;
                let _ = field.update(cx, |field, cx| {
                    field.show_caret = !field.show_caret;
                    field.blink = None;
                    cx.notify();
                });
            }));
        }
        let field = cx.entity();
        div()
            .id("text-field")
            .role(Role::TextInput)
            .aria_label(self.placeholder)
            .aria_value(self.line.text.clone())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .w_full()
            .min_w_0()
            .h(px(22.))
            .overflow_hidden()
            .cursor_text()
            .on_action(cx.listener(Self::key))
            .on_action(cx.listener(|s, _: &CopySelection, w, cx| s.key(&FieldKey::Copy, w, cx)))
            .on_action(
                cx.listener(|s, _: &SelectEverything, w, cx| s.key(&FieldKey::SelectAll, w, cx)),
            )
            .on_action(cx.listener(|s, _: &UndoEdit, w, cx| s.key(&FieldKey::Undo, w, cx)))
            .on_action(cx.listener(|s, _: &RedoEdit, w, cx| s.key(&FieldKey::Redo, w, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::click))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|field, _, _, _| field.dragging = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|field, _, _, _| field.dragging = false),
            )
            .on_mouse_move(cx.listener(|field, event: &MouseMoveEvent, window, cx| {
                if field.dragging && event.dragging() {
                    field.select(
                        field.line.anchor,
                        field.index_at(event.position),
                        window,
                        cx,
                    );
                }
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        field.update(cx, |field, cx| field.paint(bounds, window, cx));
                    },
                )
                .size_full(),
            )
    }
}

impl EntityInputHandler for TextField {
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.line.units(self.line.range()),
            reversed: self.line.caret < self.line.anchor,
        })
    }

    fn set_selected_text_range(
        &mut self,
        units: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = byte_range(self.text(), units);
        self.select(range.start, range.end, window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text().encode_utf16().count())
    }

    fn text_for_range(
        &mut self,
        units: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = byte_range(self.text(), units);
        *actual = Some(self.line.units(bytes.clone()));
        Some(self.text()[bytes].to_string())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone().map(|r| self.line.units(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert(range, text, false, None, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert(range, text, true, selected, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        units: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (line, origin) = self.layout.as_ref()?;
        let range = byte_range(self.text(), units);
        let x = |i| (origin.x + line.x_for_index(i)).clamp(bounds.left(), bounds.right());
        Some(Bounds::from_corners(
            point(x(range.start), bounds.top()),
            point(x(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let byte = self.index_at(position);
        Some(self.text()[..byte].encode_utf16().count())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "visual-test")]
    #[gpui::test]
    fn field_edits_in_a_test_window(cx: &mut gpui::TestAppContext) {
        use std::{cell::RefCell, rc::Rc};
        cx.update(bind);
        let (field, cx) = cx.add_window_view(|window, cx| {
            let input = TextField::new("Search", cx);
            input.focus.focus(window, cx);
            input
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let record = events.clone();
        let _subscription = cx.update(|_, cx| {
            cx.subscribe(&field, move |_, event, _| record.borrow_mut().push(*event))
        });
        field.update(cx, |field, cx| field.set_text("📷!".into(), cx));
        cx.simulate_keystrokes("left shift-left a enter escape");
        field.read_with(cx, |field, _| assert_eq!(field.text(), "a!"));
        assert!(matches!(
            events.borrow().as_slice(),
            [Edit::Changed, Edit::Submit, Edit::Cancel]
        ));
        cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-z cmd-a cmd-c end cmd-v"
        } else {
            "ctrl-z ctrl-a ctrl-c end ctrl-v"
        });
        field.read_with(cx, |field, _| assert_eq!(field.text(), "📷!📷!"));
        cx.dispatch_action(SelectEverything);
        cx.dispatch_action(FieldKey::Cut);
        field.read_with(cx, |field, _| assert!(field.text().is_empty()));
        cx.dispatch_action(FieldKey::Paste);
        cx.dispatch_action(UndoEdit);
        field.read_with(cx, |field, _| assert!(field.text().is_empty()));
        cx.dispatch_action(RedoEdit);
        field.read_with(cx, |field, _| assert_eq!(field.text(), "📷!📷!"));
    }

    #[cfg(feature = "visual-test")]
    #[gpui::test]
    fn native_composition_replaces_the_previous_mark(cx: &mut gpui::TestAppContext) {
        let (field, cx) = cx.add_window_view(|window, cx| {
            let field = TextField::new("Tags", cx);
            field.focus.focus(window, cx);
            field
        });
        field.update_in(cx, |field, window, cx| {
            field.set_text("🌊 sea".into(), cx);
            field.replace_and_mark_text_in_range(Some(3..6), "う", Some(1..1), window, cx);
            field.replace_and_mark_text_in_range(None, "うみ", Some(0..2), window, cx);
            assert_eq!(field.text(), "🌊 うみ");
            assert_eq!(field.marked_text_range(window, cx), Some(3..5));
            assert_eq!(
                field.selected_text_range(false, window, cx).unwrap().range,
                3..5
            );
            field.replace_text_in_range(None, "海", window, cx);
            assert_eq!(field.marked_text_range(window, cx), None);
            assert_eq!(field.text(), "🌊 海");
            field.key(&FieldKey::Undo, window, cx);
            assert_eq!(field.text(), "🌊 sea");
        });
    }

    #[test]
    fn navigation_respects_grapheme_clusters() {
        let mut line = Line {
            text: "e\u{301}👩‍🚀Z".into(),
            ..Line::default()
        };
        line.caret = line.destination(Destination::Right);
        assert_eq!(&line.text[..line.caret], "e\u{301}");
        let start = line.caret;
        line.caret = line.destination(Destination::Right);
        assert_eq!(&line.text[start..line.caret], "👩‍🚀");
        assert_eq!(line.destination(Destination::Left), start);
    }

    #[test]
    fn marked_selection_is_relative_to_inserted_text_in_utf16() {
        let mut line = Line {
            text: "📷 abc!".into(),
            ..Line::default()
        };
        let bytes = byte_range(&line.text, 3..6);
        line.replace(bytes, "𠮷野", Some(2..3));
        assert_eq!(line.text, "📷 𠮷野!");
        assert_eq!(&line.text[line.range()], "野");
        assert_eq!(line.units(line.range()), 5..6);
        assert_eq!(byte_range(&line.text, 3..usize::MAX).end, line.text.len());
    }

    #[test]
    fn paste_stays_on_one_line() {
        assert_eq!(single_line("a\r\nb\nc\td\u{2028}e"), "a b c d e");
    }
}
