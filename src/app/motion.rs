//! Frame-paced wheel and momentum scrolling on the same GPUI scroll handles
//! used by direct gestures, keyboard navigation and scrollbar drags.
mod pixels;
use gpui::{
    AnyElement, App, Bounds, DispatchPhase, Div, Element, ElementId, EntityId, GlobalElementId,
    Hitbox, HitboxBehavior, InspectorElementId, IntoElement, LayoutId, Pixels, ScrollDelta,
    ScrollEvent, ScrollHandle, ScrollSource, SpringConfig, SpringState, Stateful,
    StatefulInteractiveElement, TouchPhase, UniformList, UniformListScrollHandle, Window, px,
};
use pixels::{Coast, Gesture};
use std::{cell::RefCell, rc::Rc, time::Instant};

// Critical damping. A single notch travels 95% of the way in about 74 ms.
const SPRING: SpringConfig = SpringConfig::new(4096., 128., 1.);

struct Travel {
    target: Pixels,
    // Integrate the distance to the target, keeping precision deep in a catalog.
    remaining: SpringState,
    sampled_at: Instant,
}

impl Travel {
    fn new(at: Pixels, now: Instant) -> Self {
        Self {
            target: at,
            remaining: SpringState::default(),
            sampled_at: now,
        }
    }

    fn advance(&mut self, now: Instant) {
        let dt = now.saturating_duration_since(self.sampled_at).as_secs_f32();
        self.sampled_at = now;
        self.remaining = SPRING.step(self.remaining, 0., dt);
        if SPRING.is_settled(self.remaining, 0., 0.2) {
            self.remaining = SpringState::default();
        }
    }

    fn push(&mut self, shown: Pixels, delta: Pixels, max: Pixels, now: Instant) {
        // On reversal, start at the last displayed position without carrying
        // over velocity or unseen travel from previous notches.
        if (self.target - shown) * f32::from(delta) < px(0.) {
            *self = Self::new(shown, now);
        } else {
            self.advance(now);
        }
        let next = (self.target + delta).clamp(-max, px(0.));
        self.remaining.position += f32::from(self.target - next);
        self.target = next;
    }

    fn position(&self) -> Pixels {
        self.target + px(self.remaining.position)
    }

    fn sample(
        &mut self,
        now: Instant,
        shown: Pixels,
        max: Pixels,
        scale: f32,
        snap: impl Fn(Pixels) -> Pixels,
    ) -> (Pixels, bool) {
        self.advance(now);
        let target = self.target.clamp(-max, px(0.));
        let next = wheel_position(
            shown,
            self.position().clamp(-max, px(0.)),
            target,
            px(1. / scale),
            snap,
        );
        // A new notch arriving during the last few pixels must continue
        // from the position we actually displayed.
        if next != self.position() {
            self.remaining.position = f32::from(next - self.target);
        }
        (next, next == target)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pane {
    Primary,
    Filmstrip,
    Sidebar,
    Chooser,
    Secondary(i64),
    Inspector(i64),
}

#[derive(Clone)]
struct Surface {
    pane: Pane,
    handle: ScrollHandle,
    view: EntityId,
}

impl Surface {
    fn value(&self, point: gpui::Point<Pixels>) -> Pixels {
        if self.pane == Pane::Filmstrip {
            point.x
        } else {
            point.y
        }
    }

    fn offset(&self) -> Pixels {
        self.value(self.handle.offset())
    }

    fn max(&self) -> Pixels {
        self.value(self.handle.max_offset())
    }

    fn set_offset(&self, value: Pixels) {
        let mut offset = self.handle.offset();
        if self.pane == Pane::Filmstrip {
            offset.x = value;
        } else {
            offset.y = value;
        }
        self.handle.set_offset(offset);
    }
}

enum Movement {
    Wheel(Travel),
    Momentum(Coast),
}

struct Animation {
    surface: Surface,
    shown: Pixels,
    movement: Movement,
}

impl Animation {
    fn matches(&self, surface: &Surface) -> bool {
        self.surface.pane == surface.pane && self.shown == surface.offset()
    }
}

// The spring converges asymptotically. Finish its last few physical pixels
// without an intermediate stationary frame followed by a one-pixel jump.
fn wheel_position(
    shown: Pixels,
    next: Pixels,
    target: Pixels,
    device_pixel: Pixels,
    snap: impl Fn(Pixels) -> Pixels,
) -> Pixels {
    let remaining = snap(target) - snap(shown);
    if remaining == px(0.) || snap(next) == snap(target) {
        return target;
    }
    let direction = f32::from(remaining).signum();
    if remaining.abs() <= device_pixel * 4. && (snap(next) - snap(shown)) * direction <= px(0.) {
        let advanced = snap(shown) + device_pixel * direction;
        if snap(advanced) == snap(target) {
            target
        } else {
            advanced
        }
    } else {
        next
    }
}

#[derive(Default)]
struct State {
    disabled: bool,
    frame_pending: bool,
    active: Option<Animation>,
    gesture: Option<Gesture>,
    secondary: (i64, UniformListScrollHandle),
    inspector: (i64, ScrollHandle),
}

#[derive(Clone, Default)]
pub(super) struct Motion(Rc<RefCell<State>>);

impl Motion {
    pub(super) fn set_enabled(&self, enabled: bool) {
        let mut state = self.0.borrow_mut();
        state.disabled = !enabled;
        if !enabled {
            state.active = None;
            state.gesture = None;
        }
    }

    pub(super) fn cancel(&self) {
        let mut state = self.0.borrow_mut();
        state.active = None;
        state.gesture = None;
    }

    pub(super) fn primary(
        &self,
        list: UniformList,
        scroll: &UniformListScrollHandle,
    ) -> AnyElement {
        self.list(Pane::Primary, list, scroll)
    }

    pub(super) fn gallery(&self, panel: Div, strip: &ScrollHandle) -> AnyElement {
        self.wrap(Pane::Filmstrip, strip.clone(), panel)
    }

    pub(super) fn sidebar(
        &self,
        list: UniformList,
        scroll: &UniformListScrollHandle,
    ) -> AnyElement {
        self.list(Pane::Sidebar, list, scroll)
    }

    pub(super) fn secondary(&self, list: UniformList, id: i64, cx: &super::Cx) -> AnyElement {
        let mut state = self.0.borrow_mut();
        if state.secondary.0 != id {
            state.secondary = (id, UniformListScrollHandle::new());
        }
        let handle = &state.secondary.1;
        let list =
            list.with_decoration(super::scrollbar::Bar::new(cx, handle, "children-scrollbar"));
        self.list(Pane::Secondary(id), list, handle)
    }

    pub(super) fn chooser(
        &self,
        list: UniformList,
        scroll: &UniformListScrollHandle,
    ) -> AnyElement {
        // The folder column under this overlay keeps its own scroll position.
        self.list(Pane::Chooser, list, scroll)
    }

    fn list(&self, pane: Pane, list: UniformList, scroll: &UniformListScrollHandle) -> AnyElement {
        let handle = scroll.0.borrow().base_handle.clone();
        self.wrap(pane, handle, list.track_scroll(scroll))
    }

    pub(super) fn inspector(&self, panel: Stateful<Div>, id: i64) -> AnyElement {
        let mut state = self.0.borrow_mut();
        if state.inspector.0 != id {
            state.inspector = (id, ScrollHandle::new());
        }
        let handle = &state.inspector.1;
        self.wrap(
            Pane::Inspector(id),
            handle.clone(),
            panel.track_scroll(handle),
        )
    }

    fn wrap(&self, pane: Pane, handle: ScrollHandle, child: impl IntoElement) -> AnyElement {
        WheelArea {
            motion: self.clone(),
            pane,
            handle,
            child: child.into_any_element(),
        }
        .into_any_element()
    }

    fn wheel(&self, surface: &Surface, delta: Pixels, now: Instant) -> bool {
        let mut state = self.0.borrow_mut();
        state.gesture = None;
        if state.disabled {
            return false;
        }
        let shown = surface.offset();
        let mut travel = match state.active.take().filter(|a| a.matches(surface)) {
            Some(Animation {
                movement: Movement::Wheel(travel),
                ..
            }) => travel,
            _ => Travel::new(shown, now),
        };
        travel.push(shown, delta, surface.max(), now);
        if travel.target == shown {
            return false;
        }
        state.active = Some(Animation {
            surface: surface.clone(),
            shown,
            movement: Movement::Wheel(travel),
        });
        true
    }

    fn pixels(&self, surface: &Surface, event: &ScrollEvent, window: &Window, cx: &mut App) {
        let ScrollDelta::Pixels(pair) = event.delta else {
            return;
        };
        if event.touch_phase == TouchPhase::Cancelled {
            self.cancel();
            return;
        }
        let now = cx.background_executor().now();
        let mut state = self.0.borrow_mut();
        let (delta, smooth, speed) = Gesture::sample(
            &mut state.gesture,
            surface.pane,
            pair,
            event.touch_phase,
            now,
        );
        if event.touch_phase == TouchPhase::Started
            || state
                .active
                .as_ref()
                .is_some_and(|a| !a.matches(surface) || matches!(a.movement, Movement::Wheel(_)))
        {
            state.active = None;
        }
        // MayBegin wakes an idle display before the first distance arrives.
        // Keep the same filter through a zero-distance lift.
        let begin = event.touch_phase == TouchPhase::Started && delta == px(0.);
        if (delta == px(0.) && !begin && event.touch_phase != TouchPhase::Ended)
            || !f32::from(delta).is_finite()
        {
            return;
        }
        let shown = surface.offset();
        if (begin || smooth)
            && event.source == ScrollSource::Pointer
            && !state.disabled
            && !cx.reduce_motion()
        {
            let mut filter = match state.active.take() {
                Some(Animation {
                    movement: Movement::Momentum(filter),
                    ..
                }) => filter,
                _ => Coast::new(shown, now),
            };
            filter.input(delta, surface.max(), speed);
            state.active = Some(Animation {
                surface: surface.clone(),
                shown,
                movement: Movement::Momentum(filter),
            });
            drop(state);
            self.schedule(window);
        } else {
            state.active = None;
            drop(state);
            let next = (shown + delta).clamp(-surface.max(), px(0.));
            if shown != next {
                surface.set_offset(next);
                cx.notify(surface.view);
            }
        }
    }

    fn schedule(&self, window: &Window) {
        if std::mem::replace(&mut self.0.borrow_mut().frame_pending, true) {
            return;
        }
        let motion = self.clone();
        window.on_next_frame(move |window, cx| {
            let mut state = motion.0.borrow_mut();
            state.frame_pending = false;
            let Some(a) = state.active.as_mut() else {
                return;
            };
            let offset = a.surface.offset();
            // Never overwrite an external scroll or jump to a newly selected row.
            if offset != a.shown || cx.reduce_motion() {
                state.active = None;
                return;
            }
            let now = cx.background_executor().now();
            let max = a.surface.max();
            let (next, finished) = match &mut a.movement {
                Movement::Wheel(travel) => {
                    travel.sample(now, offset, max, window.scale_factor(), |p| {
                        window.pixel_snap(p)
                    })
                }
                Movement::Momentum(filter) => {
                    let (value, done) = filter.sample_frame(now, window.refresh_interval(cx));
                    let next = value.clamp(-max, px(0.));
                    (next, done || next != value)
                }
            };
            let redraw = (offset != next || !finished).then_some(a.surface.view);
            if redraw.is_some() {
                a.surface.set_offset(next);
                a.shown = next;
            }
            if finished {
                state.active = None;
            }
            drop(state);
            if let Some(view) = redraw {
                cx.notify(view);
            }
            if !finished {
                motion.schedule(window);
            }
        });
    }
}

// GPUI bubbles mouse events in reverse paint order. Register after the child
// so the native scroll listener never applies the same wheel notch twice.
// Delegate the layout ID directly to preserve the child's existing flex sizing.
struct WheelArea {
    motion: Motion,
    pane: Pane,
    handle: ScrollHandle,
    child: AnyElement,
}

impl Element for WheelArea {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        self.child.prepaint(window, cx);
        hitbox
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
        let motion = self.motion.clone();
        let surface = Surface {
            pane: self.pane,
            handle: self.handle.clone(),
            view: window.current_view(),
        };
        let hitbox = hitbox.clone();
        let line = window.line_height();
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble || !hitbox.should_handle_scroll(window) {
                return;
            }
            if event.delta.precise() {
                motion.pixels(&surface, event, window, cx);
                cx.stop_propagation();
                return;
            }
            // Both a horizontal swipe and a vertical wheel browse the strip.
            // Use the dominant axis so a diagonal swipe is counted only once.
            if surface.pane == Pane::Filmstrip {
                let pair = event.delta.pixel_delta(line);
                let delta = if pair.x.abs() > pair.y.abs() {
                    pair.x
                } else {
                    pair.y
                };
                if delta == px(0.) || !f32::from(delta).is_finite() {
                    return;
                }
                if event.source == ScrollSource::Pointer
                    && !cx.reduce_motion()
                    && motion.wheel(&surface, delta, cx.background_executor().now())
                {
                    motion.schedule(window);
                } else {
                    motion.cancel();
                    let shown = surface.offset();
                    let next = (shown + delta).clamp(-surface.max(), px(0.));
                    if shown != next {
                        surface.set_offset(next);
                        cx.notify(surface.view);
                    }
                }
                cx.stop_propagation();
                return;
            }
            let ScrollDelta::Lines(lines) = event.delta else {
                return;
            };
            if lines.y == 0. || !lines.y.is_finite() {
                cx.stop_propagation();
                return;
            }
            if event.source != ScrollSource::Pointer
                || event.modifiers.modified()
                || cx.reduce_motion()
            {
                motion.cancel();
                return;
            }
            if motion.wheel(&surface, line * lines.y, cx.background_executor().now()) {
                cx.stop_propagation();
                motion.schedule(window);
            }
        });
    }
}

#[cfg(test)]
mod tests;
