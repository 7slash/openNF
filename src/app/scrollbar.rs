//! The handle shared with the virtual list is the source of truth for both
//! keyboard scrolling and the scrollbar. No per-item bookkeeping is required.
use super::*;
use std::ops::Range;

pub(super) struct Drag {
    anchor: f32,
    start: f32,
    scale: f32,
    max: f32,
}
impl Drag {
    pub(super) fn scroll(&self, y: Pixels, handle: &UniformListScrollHandle) {
        let distance = (self.start + (f32::from(y) - self.anchor) * self.scale).clamp(0., self.max);
        handle
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(-distance)));
    }
}

pub(super) struct Bar(pub WeakEntity<Workspace>);

impl UniformListDecoration for Bar {
    fn compute(
        &self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        offset: Point<Pixels>,
        item_height: Pixels,
        count: usize,
        _: &mut Window,
        _: &mut App,
    ) -> AnyElement {
        let height = f32::from(bounds.size.height);
        let total = f32::from(item_height) * count as f32;
        if total <= height || height < 40. {
            return div().into_any_element();
        }
        let max = total - height;
        let thumb = (height * height / total).max(30.);
        let scale = max / (height - thumb);
        let pos = (-f32::from(offset.y) / scale).clamp(0., height - thumb);
        let top = f32::from(bounds.origin.y - offset.y);
        let view = self.0.clone();
        div()
            .size_full()
            .child(
                div()
                    .id("scrollbar")
                    .debug_selector(|| "scrollbar".into())
                    .absolute()
                    .right_0()
                    .top(-offset.y)
                    .h(bounds.size.height)
                    .w(px(11.))
                    .block_mouse_except_scroll()
                    .cursor_default()
                    .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                        let anchor = f32::from(event.position.y);
                        let local = anchor - top;
                        let grab = if (pos..=pos + thumb).contains(&local) {
                            pos
                        } else {
                            local - thumb / 2.
                        };
                        let drag = Drag {
                            anchor,
                            start: grab * scale,
                            scale,
                            max,
                        };
                        let _ = view.update(cx, |s, cx| {
                            s.motion.cancel();
                            drag.scroll(event.position.y, &s.scroll);
                            s.drag = Some(drag);
                            cx.notify();
                        });
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .absolute()
                            .right(px(2.))
                            .top(px(pos + 2.))
                            .h(px(thumb - 4.))
                            .w(px(6.))
                            .rounded_full()
                            .bg(rgba(0x9699a377)),
                    ),
            )
            .into_any_element()
    }
}
