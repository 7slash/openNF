//! Keep finger tracking direct. For momentum, redistribute only the distance
//! actually delivered by the OS over a short window of display ticks.
use super::Pane;
use gpui::{OngoingScroll, Pixels, Point, TouchPhase, px};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const BREAK: Duration = Duration::from_millis(80);

pub(super) struct Gesture {
    pane: Pane,
    last: Instant,
    axis: OngoingScroll,
    contact: bool,
    packets: u8,
    direction: f32,
}

impl Gesture {
    pub(super) fn sample(
        stream: &mut Option<Self>,
        pane: Pane,
        mut pair: Point<Pixels>,
        phase: TouchPhase,
        now: Instant,
    ) -> (Pixels, bool) {
        if phase == TouchPhase::Started
            || stream.as_ref().is_none_or(|g| {
                g.pane != pane || (!g.contact && now.saturating_duration_since(g.last) > BREAK)
            })
        {
            *stream = Some(Self {
                pane,
                last: now,
                axis: OngoingScroll::default(),
                contact: phase == TouchPhase::Started,
                packets: 0,
                direction: 0.,
            });
        }
        let g = stream.as_mut().unwrap();
        g.last = now;
        // Vertical lists must never translate residual sideways movement into
        // a vertical step when the Y component reaches zero.
        let delta = if pane == Pane::Filmstrip {
            g.axis.filter(&mut pair, phase);
            if pair.x.abs() > pair.y.abs() {
                pair.x
            } else {
                pair.y
            }
        } else {
            pair.y
        };
        // GPUI maps AppKit's phase, not momentumPhase. Ended marks the
        // finger lift. Native momentum then arrives as Moved packets.
        if phase == TouchPhase::Ended {
            g.contact = false;
            g.packets = 2;
            return (delta, false);
        }
        let reversed = g.direction * f32::from(delta) < 0.;
        if delta != px(0.) {
            if reversed {
                g.packets = 0;
            }
            g.direction = f32::from(delta);
            g.packets = g.packets.saturating_add(1);
        }
        // Drivers without phase markers keep isolated inputs immediate.
        (delta, !g.contact && g.packets > 2)
    }
}

// A 60 Hz stream can arrive in pairs or leave two or more refreshes
// between packets on a fast display. Integrate a box filter over two source
// intervals. Store at most one entry per display tick, never per input.
const WINDOW: f64 = 1. / 30.;

pub(super) struct Coast {
    target: f64,
    pending: f64,
    began: Instant,
    tick: Instant,
    recent: VecDeque<(Instant, f64, f64)>,
}

impl Coast {
    pub(super) fn new(shown: Pixels, now: Instant) -> Self {
        Self {
            target: shown.to_f64(),
            pending: 0.,
            began: now,
            tick: now,
            recent: VecDeque::with_capacity(6),
        }
    }

    pub(super) fn push(&mut self, delta: Pixels, max: Pixels) {
        let next = (self.target + delta.to_f64()).clamp(-max.to_f64(), 0.);
        self.pending += next - self.target;
        self.target = next;
    }

    pub(super) fn sample(&mut self, now: Instant) -> (Pixels, bool) {
        let dt = now.saturating_duration_since(self.tick).as_secs_f64();
        self.tick = now;
        if self.pending != 0. {
            // Ease into the filter at finger lift to avoid a sudden pause.
            // Center each batch in its display interval.
            let age = now.saturating_duration_since(self.began).as_secs_f64();
            let weight = (0.25 + age / 0.080).min(1.);
            self.recent
                .push_back((now, (dt / 2.).min(WINDOW), self.pending * weight));
            self.pending = 0.;
        }
        let mut remaining = 0.;
        self.recent.retain(|&(time, lead, distance)| {
            let elapsed = now.saturating_duration_since(time).as_secs_f64() + lead;
            let fraction = (1. - elapsed / WINDOW).max(0.);
            remaining += fraction * distance;
            fraction > 0.
        });
        (
            Pixels::from(self.target - remaining),
            self.recent.is_empty(),
        )
    }
}
