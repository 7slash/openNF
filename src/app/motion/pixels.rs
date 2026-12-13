//! Redistribute only the distance delivered by the OS. A continuous pixel
//! stream uses one velocity estimate on both sides of the finger lift.
use super::Pane;
use gpui::{OngoingScroll, Pixels, Point, TouchPhase, px};
use std::time::{Duration, Instant};

const BREAK: Duration = Duration::from_millis(80);

pub(super) struct Gesture {
    pane: Pane,
    last: Instant,
    axis: OngoingScroll,
    contact: bool,
    started: Instant,
    packets: u8,
    direction: f32,
    stream: Option<Stream>,
}

impl Gesture {
    pub(super) fn sample(
        stream: &mut Option<Self>,
        pane: Pane,
        mut pair: Point<Pixels>,
        phase: TouchPhase,
        now: Instant,
    ) -> (Pixels, bool, Option<f64>) {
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
                started: now,
                packets: 0,
                direction: 0.,
                stream: None,
            });
        }
        let g = stream.as_mut().unwrap();
        let elapsed = now.saturating_duration_since(g.last);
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
            return (delta, true, None);
        }
        let reversed = g.direction * f32::from(delta) < 0.;
        if delta != px(0.) {
            if reversed {
                g.packets = 0;
                g.started = now;
                g.stream = None;
            }
            g.direction = f32::from(delta);
            g.packets = g.packets.saturating_add(1);
        }
        // Track initial contact and reversals immediately. Once finger
        // movement spans callbacks, resample it too. Otherwise a 60 Hz
        // trackpad on a 120 Hz panel repeats every other position, and
        // building a new velocity estimate at lift creates a speed cliff.
        let smooth = if g.contact {
            now.saturating_duration_since(g.started) >= Duration::from_millis(1)
        } else {
            g.packets > 2
        };
        let speed = if smooth && delta != px(0.) && (g.contact || g.stream.is_some()) {
            g.stream
                .get_or_insert_default()
                .observe(delta.to_f64().abs(), elapsed)
        } else {
            None
        };
        (delta, smooth, speed)
    }
}

// Packet boundaries and display boundaries are independent. Estimate
// the input clock over several deliveries, before packets are batched
// into frames. A packet crossing a frame boundary must not look like a
// sudden doubling of speed. Leave irregular sources on the batch filter.
#[derive(Default)]
struct Stream {
    intervals: [f32; 10],
    count: usize,
    rate: f64,
}

impl Stream {
    fn observe(&mut self, distance: f64, elapsed: Duration) -> Option<f64> {
        if elapsed > QUIET {
            *self = Self::default();
        }
        let n = self.intervals.len();
        self.intervals[self.count % n] = elapsed.as_secs_f32();
        self.count += 1;
        let mean = self.intervals.iter().sum::<f32>() as f64 / self.count.min(n) as f64;
        // These are input frequencies, independent of the display rate.
        let period = [1. / 60., 1. / 120.]
            .into_iter()
            .find(|p| (mean - p).abs() <= p * 0.12);
        let dt = period.unwrap_or_else(|| elapsed.as_secs_f64().max(1. / 144.));
        self.rate += (distance / dt - self.rate) * (1. - (-55. * dt).exp());
        (self.count >= 4 && period.is_some()).then_some(self.rate)
    }
}

// Keep about two 60 Hz samples in reserve so a late pair can arrive
// without stopping the view. Only OS-supplied distance can be displayed.
const BATCH_RESERVE: f64 = 0.035;
const STREAM_RESERVE: f64 = 0.030;
// Near rest a quantized one-pixel step can arrive three source intervals
// after its predecessor. Keep the estimate until that gap has passed.
const QUIET: Duration = Duration::from_millis(60);

pub(super) struct Coast {
    target: f64,
    position: f64,
    pending: f64,
    speed: Option<f64>,
    input_speed: Option<f64>,
    desired: Option<f64>,
    last_batch: Instant,
    tick: Instant,
    received: Option<Instant>,
    cadence: f64,
}

impl Coast {
    pub(super) fn new(shown: Pixels, now: Instant) -> Self {
        Self {
            target: shown.to_f64(),
            position: shown.to_f64(),
            pending: 0.,
            speed: None,
            input_speed: None,
            desired: None,
            last_batch: now,
            tick: now,
            received: None,
            cadence: 1.,
        }
    }

    pub(super) fn input(&mut self, delta: Pixels, max: Pixels, speed: Option<f64>) {
        if delta != px(0.) {
            self.input_speed = speed;
        }
        self.push(delta, max);
    }

    pub(super) fn push(&mut self, delta: Pixels, max: Pixels) {
        let next = (self.target + delta.to_f64()).clamp(-max.to_f64(), 0.);
        self.pending += next - self.target;
        self.target = next;
    }

    // Callback delivery jitters even when presentations land exactly
    // one refresh apart. Keep a separate simulation clock so a late
    // callback and its early successor don't stretch and squash motion.
    pub(super) fn sample_frame(
        &mut self,
        now: Instant,
        refresh: Option<Duration>,
    ) -> (Pixels, bool) {
        let Some(previous) = self.received.replace(now) else {
            return self.sample(now);
        };
        let elapsed = now.saturating_duration_since(previous);
        let mut dt = elapsed;
        // Only lock a stream with a measured packet clock. The batch
        // estimator divides distance by actual delivery time. Substituting
        // the panel's maximum rate there breaks variable-refresh coasts.
        if self.input_speed.is_some()
            && let Some(period) = refresh.filter(|p| !p.is_zero())
            && !elapsed.is_zero()
            && elapsed < BREAK
        {
            // A single long wait for a drawable is often followed by two
            // closely spaced callbacks. Only leave display pacing if the
            // measured cadence changes for several frames.
            let ratio = elapsed.div_duration_f64(period).min(2.);
            self.cadence += (ratio - self.cadence) / 8.;
            dt = if (0.75..1.25).contains(&self.cadence) {
                period
            } else if elapsed > period * 2 {
                elapsed
            } else {
                period.mul_f64(self.cadence)
            };
        }
        self.sample(self.tick + dt)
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
            self.desired = None;
            self.speed = Some(match self.speed {
                // Lift and the first packet can arrive together just before
                // a tick. Until we have two batches, allow for a 60 Hz source
                // without inflating the actual time used to move the view.
                None => 0.60 * self.pending.abs() / elapsed.max(1. / 60.),
                Some(_) if elapsed == 0. => return (Pixels::from(self.position), false),
                Some(speed) if let Some(rate) = self.input_speed => {
                    // Delivery can straddle a frame, or two samples can
                    // arrive together. The measured input rate already
                    // tracks acceleration. Only correct drift aggressively
                    // when more than a full reserve has accumulated.
                    let error = remaining.abs() - rate * (STREAM_RESERVE + dt);
                    let backlog = (error - rate * STREAM_RESERVE).max(0.);
                    self.desired = Some(rate + 2. * error + 14. * backlog);
                    speed
                }
                Some(speed) => {
                    let rate = self.pending.abs() / elapsed;
                    // Measure incoming speed across *all* ticks since the last
                    // delivery. Correct the reserve over time, never in one
                    // frame. Both gains are per second, independent of refresh.
                    let error = remaining.abs() - rate * (BATCH_RESERVE + dt);
                    let desired = rate + 16. * error;
                    speed + (desired - speed) * (1. - (-40. * elapsed).exp())
                }
            });
            self.last_batch = now;
            self.pending = 0.;
        }
        if let (Some(desired), Some(speed)) = (self.desired, &mut self.speed) {
            *speed += (desired - *speed) * (1. - (-90. * dt).exp());
        }
        // Between batches, keep moving at the last measured speed. Hitting
        // the target briefly needn't reset the velocity for the next packet.
        // A sparse final packet must still land exactly, even if the
        // estimated velocity fell to zero during a slow refresh.
        let mut step = self.speed.unwrap_or(0.).max(0.) * dt;
        if now.duration_since(self.last_batch) >= BREAK {
            step = remaining.abs();
        } else if self.desired.is_some() && now > self.last_batch {
            // With no more samples the last rate can exceed the distance
            // left. Ease the final two frames instead of clipping a fast
            // last step at the destination. Always finish fractional travel.
            step = step.min((remaining.abs() * 0.5).max(0.5));
        }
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
