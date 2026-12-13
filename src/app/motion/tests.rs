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

#[test]
fn wheel_lands_without_a_pause_or_reversal_at_any_input_phase() {
    let start = Instant::now();
    for hz in [60., 120., 144.] {
        for scale in [1., 2.] {
            let snap = |p: Pixels| {
                let x = f32::from(p) * scale;
                px((x.abs() - 0.5).ceil().copysign(x) / scale)
            };
            for lines in [-6., -3., -1., 1., 3., 6.] {
                for phase in 0..100 {
                    let mut shown = px(-512.25);
                    let mut travel = Travel::new(shown, start);
                    travel.push(shown, px(lines * 17.), px(1000.), start);
                    let mut moved = false;
                    for frame in 0..50 {
                        let t = (frame as f64 + phase as f64 / 100.) / hz;
                        let (next, finished) = travel.sample(
                            start + Duration::from_secs_f64(t),
                            shown,
                            px(1000.),
                            scale,
                            snap,
                        );
                        let advance = (snap(next) - snap(shown)) * lines.signum();
                        assert!(
                            !moved || advance > px(0.),
                            "stalled at {hz} Hz, {scale}x, {phase}, {lines} lines, {frame}: {shown:?} to {next:?}"
                        );
                        moved |= advance > px(0.);
                        shown = next;
                        if finished {
                            break;
                        }
                    }
                    assert_eq!(shown, travel.target);
                }
            }
        }
    }
}

#[test]
fn tiny_coast_samples_survive_rounding_and_stay_in_bounds() {
    // At this depth each packet is smaller than an f32 offset increment.
    let start = Instant::now();
    let mut coast = Coast::new(px(-1_000_000.), start);
    let mut previous = px(-1_000_000.);
    for tick in 1..=144 {
        for _ in 0..4 {
            coast.push(px(-1. / 128.), px(2_000_000.));
        }
        let (shown, _) = coast.sample(start + Duration::from_secs_f64(tick as f64 / 144.));
        assert!(shown <= previous && shown >= px(-1_000_004.5));
        previous = shown;
    }
    assert_eq!(
        coast.sample(start + Duration::from_millis(1040)),
        (px(-1_000_004.5), true)
    );
    let mut coast = Coast::new(px(-450.), start);
    coast.push(px(-200.), px(500.));
    assert_eq!(
        coast.sample(start + Duration::from_millis(100)),
        (px(-500.), true)
    );
}

#[cfg(feature = "visual-test")]
mod input {
    use super::*;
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

    #[gpui::test]
    fn native_pixels_and_disabled_wheels_bypass_easing(cx: &mut gpui::TestAppContext) {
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

    #[gpui::test]
    fn trackpad_contact_is_direct_and_coast_does_not_jump_or_drift(cx: &mut gpui::TestAppContext) {
        let motion = Motion::default();
        let scroll = UniformListScrollHandle::new();
        let (_, cx) = cx.add_window_view(|_, _| PaneTest(motion.clone(), scroll.clone()));
        cx.simulate_resize(size(px(400.), px(300.)));
        cx.run_until_parked();
        let offset = || scroll.0.borrow().base_handle.offset().y;
        let packet = |phase, x, y| ScrollEvent {
            position: point(px(80.), px(80.)),
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            touch_phase: phase,
            ..Default::default()
        };
        let frame = |cx: &mut gpui::VisualTestContext| {
            cx.executor()
                .advance_clock(Duration::from_secs_f64(1. / 60.));
            cx.update(|w, cx| w.simulate_next_frame(cx));
        };
        use TouchPhase::*;
        cx.simulate_event(packet(Started, 0., -4.25));
        for _ in 0..6 {
            cx.simulate_event(packet(Moved, 0., -2.));
        }
        cx.simulate_event(packet(Moved, 1., 0.));
        assert_eq!(offset(), px(-16.25));
        cx.simulate_event(packet(Ended, 0., 0.));
        let mut last = offset();
        for step in 0..12 {
            if step % 2 == 0 {
                cx.simulate_event(packet(Moved, 0., -5.25));
                cx.simulate_event(packet(Moved, 0., -4.75));
            }
            frame(cx);
            assert!(offset() < last);
            last = offset();
        }
        for _ in 0..4 {
            frame(cx);
        }
        assert_eq!(offset(), px(-76.25));
        assert!(motion.0.borrow().active.is_none());
        assert!(!motion.0.borrow().frame_pending);
        // A new contact must stop still-pending system momentum immediately.
        cx.simulate_event(packet(Moved, 0., -8.));
        frame(cx);
        let before = offset();
        cx.simulate_event(packet(Started, 0., 2.));
        frame(cx);
        assert_eq!(offset(), before + px(2.));
        cx.simulate_event(packet(Ended, 0., 0.));
        cx.simulate_event(packet(Moved, 0., 4.));
        frame(cx);
        scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(-400.)));
        frame(cx);
        assert_eq!(offset(), px(-400.));
        cx.update(|_, cx| cx.set_reduce_motion(true));
        for _ in 0..5 {
            cx.simulate_event(packet(Moved, 0., -2.));
        }
        frame(cx);
        assert_eq!(offset(), px(-410.));
    }

    #[gpui::test]
    fn unphased_stream_reverses_immediately_and_cancels_pending_frames(
        cx: &mut gpui::TestAppContext,
    ) {
        let motion = Motion::default();
        let scroll = UniformListScrollHandle::new();
        let (_, cx) = cx.add_window_view(|_, _| PaneTest(motion.clone(), scroll.clone()));
        cx.simulate_resize(size(px(400.), px(300.)));
        cx.run_until_parked();
        let offset = || scroll.0.borrow().base_handle.offset().y;
        let packet = |delta| ScrollEvent {
            position: point(px(100.), px(100.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        };
        for _ in 0..4 {
            cx.simulate_event(packet(-10.));
        }
        cx.executor().advance_clock(Duration::from_millis(16));
        cx.update(|w, cx| w.simulate_next_frame(cx));
        let shown = offset();
        assert!(shown > px(-40.) && shown < px(-20.));
        cx.simulate_event(packet(1.5));
        assert_eq!(offset(), shown + px(1.5));
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.update(|w, cx| w.simulate_next_frame(cx));
        assert_eq!(offset(), shown + px(1.5));
        assert!(!motion.0.borrow().frame_pending);
    }
}
