//! Keep finger tracking direct. For momentum, redistribute only the distance
//! actually delivered by the OS over a short window of display ticks.
use super::Pane;
use gpui::{OngoingScroll, Pixels, Point, TouchPhase, px};
use std::time::{Duration, Instant};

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

// Keep about two 60 Hz samples in reserve so a late pair can arrive
// without stopping the view. Only OS-supplied distance can be displayed.
const RESERVE: f64 = 0.035;
// Near rest a quantized one-pixel step can arrive three source intervals
// after its predecessor. Keep the estimate until that gap has passed.
const QUIET: Duration = Duration::from_millis(60);

pub(super) struct Coast {
    target: f64,
    position: f64,
    pending: f64,
    speed: Option<f64>,
    last_batch: Instant,
    tick: Instant,
}

impl Coast {
    pub(super) fn new(shown: Pixels, now: Instant) -> Self {
        Self {
            target: shown.to_f64(),
            position: shown.to_f64(),
            pending: 0.,
            speed: None,
            last_batch: now,
            tick: now,
        }
    }

    pub(super) fn push(&mut self, delta: Pixels, max: Pixels) {
        let next = (self.target + delta.to_f64()).clamp(-max.to_f64(), 0.);
        self.pending += next - self.target;
        self.target = next;
    }

    pub(super) fn sample(&mut self, now: Instant) -> (Pixels, bool) {
        let frame = now.saturating_duration_since(self.tick);
        self.tick = now;
        let since_batch = now.saturating_duration_since(self.last_batch);
        if frame >= BREAK {
            return (Pixels::from(self.target), true);
        }
        let dt = frame.as_secs_f64();
        let remaining = self.target - self.position;
        if self.pending != 0. {
            let elapsed = since_batch.as_secs_f64();
            self.speed = Some(match self.speed {
                // Lift and the first packet can arrive together just before
                // a tick. Until we have two batches, allow for a 60 Hz source
                // without inflating the actual time used to move the view.
                None => 0.60 * self.pending.abs() / elapsed.max(1. / 60.),
                Some(_) if elapsed == 0. => return (Pixels::from(self.position), false),
                Some(speed) => {
                    let rate = self.pending.abs() / elapsed;
                    // Measure incoming speed across *all* ticks since the last
                    // delivery. Correct the reserve over time, never in one
                    // frame. Both gains are per second, independent of refresh.
                    let error = remaining.abs() - rate * (RESERVE + dt);
                    let desired = rate + 16. * error;
                    speed + (desired - speed) * (1. - (-40. * elapsed).exp())
                }
            });
            self.last_batch = now;
            self.pending = 0.;
        }
        // Between batches, keep moving at the last measured speed. Hitting
        // the target briefly needn't reset the velocity for the next packet.
        let step = self.speed.unwrap_or(0.).max(0.) * dt;
        if step >= remaining.abs() {
            self.position = self.target;
        } else {
            self.position += remaining.signum() * step;
        }
        let done =
            self.position == self.target && now.saturating_duration_since(self.last_batch) >= QUIET;
        (Pixels::from(self.position), done)
    }
}
