//! Byte offsets belong to the text, including explicit newlines. Soft wraps
//! only affect display, keyboard navigation and pointer hit testing.
use super::*;
use gpui::{IndentAdjustment, LineFragment, ScrollEvent};

const ROW: Pixels = px(22.);

struct Row {
    start: usize,
    line: ShapedLine,
}

impl Row {
    fn x(&self, byte: usize) -> Pixels {
        self.line.x_for_index(byte.saturating_sub(self.start))
    }

    fn hit(&self, x: Pixels) -> usize {
        if x <= px(0.) {
            return self.start;
        }
        let text = self.line.text.as_ref();
        let Some(index) = self.line.index_for_x(x) else {
            return self.start + text.len();
        };
        let Some((start, cluster)) = text
            .grapheme_indices(true)
            .find(|(i, g)| i + g.len() > index)
        else {
            return self.start + text.len();
        };
        let end = start + cluster.len();
        let midpoint = (self.line.x_for_index(start) + self.line.x_for_index(end)) / 2.;
        self.start + if x < midpoint { start } else { end }
    }
}

pub(super) struct Layout {
    rows: Vec<Row>,
    origin: Point<Pixels>,
    max_scroll: Pixels,
}

impl Layout {
    fn row(&self, byte: usize) -> usize {
        self.rows
            .partition_point(|r| r.start <= byte)
            .saturating_sub(1)
    }

    fn position(&self, byte: usize) -> Point<Pixels> {
        let n = self.row(byte);
        self.origin + point(self.rows[n].x(byte), ROW * n as f32)
    }

    pub(super) fn menu_at(&self, byte: usize) -> Point<Pixels> {
        self.position(byte) + point(px(0.), ROW)
    }

    pub(super) fn bounds(&self, range: Range<usize>, bounds: Bounds<Pixels>) -> Bounds<Pixels> {
        let start = self.position(range.start);
        let end = self.position(range.end);
        let x = |value: Pixels| value.clamp(bounds.left(), bounds.right());
        let y = start
            .y
            .clamp(bounds.top(), (bounds.bottom() - ROW).max(bounds.top()));
        let right = if start.y == end.y {
            x(end.x)
        } else {
            bounds.right()
        };
        Bounds::from_corners(
            point(x(start.x).min(right), y),
            point(right.max(x(start.x)), y + ROW),
        )
    }
}

impl TextField {
    pub(crate) fn height(&self) -> Pixels {
        ROW * if self.multiline { 3. } else { 1. }
    }

    pub(super) fn index_at(&self, position: Point<Pixels>) -> usize {
        let Some(layout) = &self.layout else { return 0 };
        if self.text().is_empty() {
            return 0;
        }
        let local = position - layout.origin;
        let n = ((local.y / ROW) as usize).min(layout.rows.len() - 1);
        layout.rows[n].hit(local.x)
    }

    pub(super) fn navigation(
        &mut self,
        e: &gpui::KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.menu.is_some() {
            self.menu_navigation(e, w, cx);
            return;
        }
        let key = &e.keystroke;
        let m = key.modifiers;
        if !self.multiline
            || self.text().is_empty()
            || m.platform
            || m.control
            || m.alt
            || self.marked.is_some()
        {
            return;
        }
        let Some(layout) = &self.layout else { return };
        let current = layout.row(self.line.caret);
        let target = match key.key.as_str() {
            "up" => current.checked_sub(1),
            "down" => (current + 1 < layout.rows.len()).then_some(current + 1),
            _ => return,
        };
        let x = self
            .preferred_x
            .unwrap_or_else(|| layout.rows[current].x(self.line.caret));
        let caret = if let Some(n) = target {
            let row = &layout.rows[n];
            let index = row.hit(x);
            // If the next row is a soft wrap, the shared offset belongs
            // to that next row. Stay on the row we just moved to.
            if index > row.start && layout.row(index) > n {
                self.text()[row.start..index]
                    .grapheme_indices(true)
                    .next_back()
                    .map_or(row.start, |(i, _)| row.start + i)
            } else {
                index
            }
        } else if key.key == "up" {
            0
        } else {
            self.text().len()
        };
        self.select(if m.shift { self.line.anchor } else { caret }, caret, w, cx);
        self.preferred_x = Some(x);
        cx.stop_propagation();
    }

    pub(super) fn scroll_notes(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(layout) = &self.layout
            && layout.max_scroll > px(0.)
        {
            self.scroll =
                (self.scroll - event.delta.pixel_delta(ROW).y).clamp(px(0.), layout.max_scroll);
            self.reveal = false;
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn shape(&self, width: Pixels, w: &Window) -> Vec<Row> {
        let empty = self.text().is_empty();
        let text = if empty { self.placeholder } else { self.text() };
        let font = w.text_style().font();
        let shape_row = |start: usize, text: &str| {
            let run = TextRun {
                len: text.len(),
                font: font.clone(),
                color: rgb(if empty { 0x8a8f99 } else { 0xe4e6ea }).into(),
                ..Default::default()
            };
            Row {
                start,
                line: w
                    .text_system()
                    .shape_line(text.to_owned().into(), px(13.), &[run], None),
            }
        };
        if !self.multiline {
            return vec![shape_row(0, text)];
        }
        let mut rows = Vec::new();
        let mut wrapper = w.text_system().line_wrapper(font.clone(), px(13.));
        let mut offset = 0;
        for paragraph in text.split('\n') {
            let mut start = 0;
            let fragments = [LineFragment::text(paragraph)];
            for boundary in wrapper.wrap_line(&fragments, width, IndentAdjustment::NoIndent) {
                rows.push(shape_row(offset + start, &paragraph[start..boundary.ix]));
                start = boundary.ix;
            }
            rows.push(shape_row(offset + start, &paragraph[start..]));
            offset += paragraph.len() + 1;
        }
        rows
    }

    pub(super) fn paint(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focused = self.focus.is_focused(window);
        window.handle_input(
            &self.focus,
            ElementInputHandler::new(bounds, cx.entity()),
            cx,
        );
        let width = (bounds.size.width - px(if self.multiline { 7. } else { 2. })).max(px(1.));
        let rows = self.shape(width, window);
        let height = ROW * rows.len() as f32;
        let mut layout = Layout {
            rows,
            origin: bounds.origin,
            max_scroll: (height - bounds.size.height).max(px(0.)),
        };
        let cursor = layout.position(self.line.caret) - bounds.origin;
        if self.multiline {
            if self.reveal && focused {
                self.scroll = self
                    .scroll
                    .min(cursor.y)
                    .max(cursor.y + ROW - bounds.size.height);
                self.reveal = false;
            }
            self.scroll = self.scroll.clamp(px(0.), layout.max_scroll);
            layout.origin.y -= self.scroll;
        } else {
            self.scroll = if focused && !self.text().is_empty() {
                self.scroll
                    .min(layout.rows[0].line.width() - width)
                    .min(cursor.x)
                    .max(cursor.x - width)
                    .max(px(0.))
            } else {
                px(0.)
            };
            layout.origin.x -= self.scroll;
        }
        let caret_row = layout.row(self.line.caret);
        for (n, row) in layout.rows.iter().enumerate() {
            let origin = layout.origin + point(px(0.), ROW * n as f32);
            if origin.y >= bounds.bottom() {
                break;
            }
            if origin.y + ROW <= bounds.top() {
                continue;
            }
            let end = row.start + row.line.text.len();
            let highlight = |range: Range<usize>, top, h| {
                if range.end <= row.start || range.start > end {
                    return None;
                }
                let a = row.x(range.start.max(row.start));
                let b = row.x(range.end.min(end)) + if range.end > end { px(3.) } else { px(0.) };
                Some(Bounds::new(
                    origin + point(a.min(b), px(top)),
                    size((b - a).abs().max(px(1.)), px(h)),
                ))
            };
            if focused
                && self.line.caret != self.line.anchor
                && let Some(rect) = highlight(self.line.range(), 2., 18.)
            {
                window.paint_quad(fill(rect, rgb(0x36567c)));
            }
            let _ = row
                .line
                .paint(origin, ROW, TextAlign::Left, None, window, cx);
            if focused {
                if let Some(marked) = &self.marked
                    && let Some(rect) = highlight(marked.clone(), 19., 1.)
                {
                    window.paint_quad(fill(rect, rgb(0xa8cfff)));
                }
                if n == caret_row && self.show_caret && self.line.caret == self.line.anchor {
                    let rect = Bounds::new(origin + point(cursor.x, px(3.)), size(px(1.), px(16.)));
                    window.paint_quad(fill(rect, rgb(0xe4e6ea)));
                }
            }
        }
        if self.multiline && layout.max_scroll > px(0.) {
            let thumb = (bounds.size.height * (bounds.size.height / height)).max(px(9.));
            let y = (bounds.size.height - thumb) * (self.scroll / layout.max_scroll);
            let rect = Bounds::new(
                point(bounds.right() - px(3.), bounds.top() + y),
                size(px(3.), thumb),
            );
            window.paint_quad(fill(rect, rgb(0x606475)));
        }
        self.layout = Some(layout);
    }
}

#[cfg(all(test, feature = "visual-test"))]
mod tests {
    use super::*;

    #[gpui::test]
    fn soft_wrapping_preserves_text_and_points_snap_to_graphemes(cx: &mut gpui::TestAppContext) {
        cx.update(bind);
        let (field, cx) = cx.add_window_view(|w, cx| {
            let mut field = TextField::new("Note", cx);
            field.set_multiline(true);
            field.focus.focus(w, cx);
            field
        });
        let text = "📷 Contact sheets for review · café · 👩‍🚀\n\nKeep the originals.";
        field.update_in(cx, |input, w, cx| {
            input.set_text(text.into(), cx);
            let rows = input.shape(px(98.), w);
            let valid: Vec<usize> = text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .chain([text.len()])
                .collect();
            assert!(rows.len() > 3);
            assert!(rows.iter().any(|row| row.line.text.is_empty()));
            for row in &rows {
                let end = row.start + row.line.text.len();
                assert_eq!(&text[row.start..end], row.line.text.as_ref());
                assert!(valid.contains(&row.start));
                assert_eq!(row.hit(px(-10.)), row.start);
                assert_eq!(row.hit(px(200.)), end);
                for x in 0..=98 {
                    assert!(valid.contains(&row.hit(px(x as f32))));
                }
            }
            assert_eq!(input.text(), text);
        });
    }
}
