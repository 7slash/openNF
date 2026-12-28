//! The handle shared with the virtual list is the source of truth for both
//! keyboard scrolling and the scrollbar. No per-item bookkeeping is required.
use super::*;
use std::ops::Range;

pub(super) struct Drag {
    handle: ScrollHandle,
    anchor: f32,
    start: f32,
    scale: f32,
    max: f32,
}
impl Drag {
    fn scroll(&self, y: Pixels) {
        let distance = (self.start + (f32::from(y) - self.anchor) * self.scale).clamp(0., self.max);
        self.handle.set_offset(point(px(0.), px(-distance)));
    }
}

// The thumb and modal backdrops occlude the browser's hitbox. Track the
// captured gesture across the entire window until the button is released.
pub(super) fn track(cx: &Cx) -> impl IntoElement + use<> {
    let view = cx.weak_entity();
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            let target = view.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let _ = target.update(cx, |s, cx| {
                    if let Some(drag) = &s.drag {
                        if event.dragging() {
                            drag.scroll(event.position.y);
                            cx.notify();
                        } else {
                            s.drag = None;
                        }
                    }
                });
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    let _ = view.update(cx, |s, cx| {
                        if let Some(drag) = s.drag.take() {
                            drag.scroll(event.position.y);
                            cx.notify();
                        }
                    });
                }
            });
        },
    )
    .absolute()
    .size_full()
}

pub(super) struct Bar {
    pub workspace: WeakEntity<Workspace>,
    handle: UniformListScrollHandle,
    id: &'static str,
    inset: Pixels,
}

impl Bar {
    pub(super) fn new(cx: &Cx, handle: &UniformListScrollHandle, id: &'static str) -> Self {
        Self {
            workspace: cx.weak_entity(),
            handle: handle.clone(),
            id,
            inset: px(0.),
        }
    }

    pub(super) fn inset(mut self, inset: Pixels) -> Self {
        self.inset = inset;
        self
    }
}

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
        let view = self.workspace.clone();
        let handle = self.handle.clone();
        let id = self.id;
        div()
            .size_full()
            .child(
                div()
                    .id(id)
                    .debug_selector(move || id.into())
                    .absolute()
                    .right(self.inset)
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
                            handle: handle.0.borrow().base_handle.clone(),
                            anchor,
                            start: grab * scale,
                            scale,
                            max,
                        };
                        let _ = view.update(cx, |s, cx| {
                            s.motion.cancel();
                            drag.scroll(event.position.y);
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
