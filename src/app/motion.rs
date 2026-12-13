//! Only discrete wheel notches need interpolation. GPUI handles trackpad and
//! touch deltas, including platform momentum, directly on the same handle.
use gpui::{
    AnyElement, App, Bounds, DispatchPhase, Div, Element, ElementId, EntityId, GlobalElementId,
    Hitbox, HitboxBehavior, InspectorElementId, IntoElement, LayoutId, Pixels, ScrollDelta,
    ScrollEvent, ScrollHandle, ScrollSource, SpringConfig, SpringState, Stateful,
    StatefulInteractiveElement, UniformList, UniformListScrollHandle, Window, px,
};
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

struct Animation {
    surface: Surface,
    shown: Pixels,
    travel: Travel,
}

#[derive(Default)]
struct State {
    disabled: bool,
    frame_pending: bool,
    active: Option<Animation>,
    chooser: UniformListScrollHandle,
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
        }
    }

    pub(super) fn cancel(&self) {
        self.0.borrow_mut().active = None;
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

    pub(super) fn secondary(&self, list: UniformList, id: i64) -> AnyElement {
        let mut state = self.0.borrow_mut();
        if state.secondary.0 != id {
            state.secondary = (id, UniformListScrollHandle::new());
        }
        self.list(Pane::Secondary(id), list, &state.secondary.1)
    }

    pub(super) fn chooser(&self, list: UniformList) -> AnyElement {
        // The folder column under this overlay keeps its own scroll position.
        self.list(Pane::Chooser, list, &self.0.borrow().chooser)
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

    fn push(&self, surface: &Surface, delta: Pixels, now: Instant) -> bool {
        let mut state = self.0.borrow_mut();
        if state.disabled {
            return false;
        }
        let shown = surface.offset();
        let max = surface.max();
        let mut animation = state
            .active
            .take()
            .filter(|a| a.surface.pane == surface.pane && a.shown == shown)
            .unwrap_or_else(|| Animation {
                surface: surface.clone(),
                shown,
                travel: Travel::new(shown, now),
            });
        animation.travel.push(shown, delta, max, now);
        if animation.travel.target == shown {
            // A wheel event at a boundary can still reach an outer scroller.
            return false;
        }
        state.active = Some(animation);
        true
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
            a.travel.advance(cx.background_executor().now());
            let max = a.surface.max();
            let next = a.travel.position().clamp(-max, px(0.));
            let finished = next == a.travel.target.clamp(-max, px(0.));
            let redraw = (offset != next).then_some(a.surface.view);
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
            if phase == DispatchPhase::Capture {
                if event.delta.precise() {
                    motion.cancel();
                }
                return;
            }
            if !hitbox.should_handle_scroll(window) {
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
                if !event.delta.precise()
                    && event.source == ScrollSource::Pointer
                    && !cx.reduce_motion()
                    && motion.push(&surface, delta, cx.background_executor().now())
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
            if event.source != ScrollSource::Pointer
                || event.modifiers.modified()
                || lines.y == 0.
                || !lines.y.is_finite()
                || cx.reduce_motion()
            {
                motion.cancel();
                return;
            }
            if motion.push(&surface, line * lines.y, cx.background_executor().now()) {
                cx.stop_propagation();
                motion.schedule(window);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn wheel_travel_is_independent_of_display_rate() {
        let start = Instant::now();
        let at = |hz: u32| {
            let mut travel = Travel::new(px(0.), start);
            travel.push(px(0.), px(-80.), px(1_000.), start);
            let mut previous = px(0.);
            for frame in 1..=hz / 12 {
                travel.advance(start + Duration::from_secs_f64(frame as f64 / hz as f64));
                assert!(travel.position() < previous && travel.position() > px(-80.));
                previous = travel.position();
            }
            travel.advance(start + Duration::from_millis(250));
            assert_eq!(travel.position(), px(-80.));
            previous
        };
        assert!((at(60) - at(144)).abs() < px(0.001));
    }

    #[test]
    fn same_direction_accumulates_and_reversal_discards_unseen_distance() {
        let start = Instant::now();
        let mut travel = Travel::new(px(-20.), start);
        travel.push(px(-20.), px(-40.), px(100.), start);
        travel.push(px(-20.), px(-50.), px(100.), start);
        assert_eq!(travel.target, px(-100.));
        let tick = start + Duration::from_millis(10);
        travel.advance(tick);
        let shown = travel.position();
        assert!(shown < px(-20.) && shown > px(-60.));
        travel.push(shown, px(12.), px(100.), tick);
        assert_eq!(travel.target, shown + px(12.));
        travel.advance(tick + Duration::from_millis(7));
        assert!(travel.position() > shown);
        travel.push(
            travel.position(),
            px(200.),
            px(100.),
            tick + Duration::from_millis(7),
        );
        travel.advance(start + Duration::from_secs(1));
        assert_eq!(travel.position(), px(0.));
    }

    #[cfg(feature = "visual-test")]
    #[gpui::test]
    fn native_pixels_and_disabled_wheels_bypass_easing(cx: &mut gpui::TestAppContext) {
        use gpui::{Context, ParentElement, Render, Styled, div, point, size, uniform_list};

        struct PaneTest(Motion, UniformListScrollHandle);
        impl Render for PaneTest {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let list = uniform_list("rows", 100, |range, _, _| {
                    range.map(|_| div().h(px(20.))).collect::<Vec<_>>()
                })
                .size_full();
                div()
                    .size_full()
                    .line_height(px(20.))
                    .child(self.0.primary(list, &self.1))
            }
        }

        let motion = Motion::default();
        let scroll = UniformListScrollHandle::new();
        let (_, cx) = cx.add_window_view(|_, _| PaneTest(motion.clone(), scroll.clone()));
        cx.simulate_resize(size(px(400.), px(300.)));
        cx.run_until_parked();
        let offset = || scroll.0.borrow().base_handle.offset().y;
        let wheel = ScrollEvent {
            position: point(px(80.), px(80.)),
            delta: ScrollDelta::Lines(point(0., -1.)),
            ..Default::default()
        };
        cx.simulate_event(wheel.clone());
        cx.simulate_event(wheel.clone());
        assert_eq!(offset(), px(0.));
        cx.executor().advance_clock(Duration::from_millis(16));
        assert_eq!(cx.update(|w, cx| w.simulate_next_frame(cx)), 1);
        let eased = offset();
        assert!(px(-40.) < eased && eased < px(0.));

        cx.simulate_event(ScrollEvent {
            delta: ScrollDelta::Pixels(point(px(0.), px(-3.25))),
            ..wheel.clone()
        });
        assert_eq!(offset(), eased - px(3.25));
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.update(|w, cx| w.simulate_next_frame(cx));
        assert_eq!(offset(), eased - px(3.25));

        cx.simulate_event(wheel.clone());
        motion.set_enabled(false);
        cx.executor().advance_clock(Duration::from_millis(200));
        cx.update(|w, cx| w.simulate_next_frame(cx));
        let before = offset();
        assert_eq!(before, eased - px(3.25));
        cx.simulate_event(wheel);
        assert_eq!(offset(), before - px(20.));
        assert!(motion.0.borrow().active.is_none());
    }
}
