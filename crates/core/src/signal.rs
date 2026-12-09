//! Signal models (#283): ballistics, peak hold and a clip latch for anything that shows a
//! live value (a meter, a gain-reduction bar, a modulation ring, a scope's peak line).
//!
//! Pure: no GPUI, no allocation, `Copy` state. Every model is anchored at the time of its
//! last input and evaluated from it, so what it shows at time `now` (seconds, any epoch)
//! depends only on the inputs and `now`, never on how often it was sampled: the display is
//! the same at 30, 60 or 240 frames per second. Each model says when it has *settled* (it
//! would not move without new input), so a live painter asks for frames only until then.
//!
//! Units are whatever the value is in (dB for a meter, a unit fraction for a knob); rates
//! are in those units per second.
//!
//! ```
//! use guiraffe_core::signal::{Ballistics, ClipLatch, Envelope, Held, PeakHold};
//! let b = Ballistics::times(0.01, 1.0, 20.0); // 20 dB up in 10 ms, down in 1 s
//! let hold = PeakHold::new(1.5, 12.0);
//! let (mut env, mut peak, mut clip) = (Envelope::default(), Held::default(), ClipLatch::new(0.0));
//! // each frame, with the newest input (or none):
//! let (input, now, floor) = (-6.0, 0.0, -60.0);
//! env = env.feed(input, now, floor, &b);
//! peak = peak.feed(input, now, &hold);
//! let lit_now = clip.feed(input);
//! let (bar, tick) = (env.value(now, &b), peak.value(now, &hold).max(env.value(now, &b)));
//! let animate = !env.settled(now, floor, &b) || !peak.settled(now, floor, &hold);
//! # let _ = (bar, tick, animate, lit_now);
//! ```

/// How a displayed value follows its input: it rises to a larger input at the attack rate
/// and falls at the release rate. Infinite (or non-positive) rates are instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ballistics {
    /// Units per second the display rises at.
    pub attack_per_s: f32,
    /// Units per second the display falls at.
    pub release_per_s: f32,
}

impl Ballistics {
    /// Rises at once, falls at `release_per_s`.
    pub const fn release(release_per_s: f32) -> Self {
        Self {
            attack_per_s: f32::INFINITY,
            release_per_s,
        }
    }

    /// Attack and release as times: the seconds the display takes to rise, and to fall,
    /// `span` units. A time of zero or less is instant.
    pub fn times(attack_s: f32, release_s: f32, span: f32) -> Self {
        Self {
            attack_per_s: rate(span, attack_s),
            release_per_s: rate(span, release_s),
        }
    }

    fn instant(per_s: f32) -> bool {
        per_s.is_nan() || per_s <= 0.0 || per_s.is_infinite()
    }
}

/// `span / seconds`, infinite for a time of zero or less.
fn rate(span: f32, seconds: f32) -> f32 {
    if seconds > 0.0 {
        span / seconds
    } else {
        f32::INFINITY
    }
}

/// A value under [`Ballistics`]: rising to the last larger input, then falling.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Envelope {
    /// The level it rises to, then falls from.
    target: f32,
    /// Where the rise to `target` started.
    from: f32,
    /// When the rise started.
    at: f64,
}

impl Default for Envelope {
    fn default() -> Self {
        Self {
            target: f32::NEG_INFINITY,
            from: f32::NEG_INFINITY,
            at: 0.0,
        }
    }
}

impl Envelope {
    /// Seconds the rise to `target` takes.
    fn rise_s(&self, b: &Ballistics) -> f32 {
        if Ballistics::instant(b.attack_per_s) || self.from >= self.target {
            0.0
        } else {
            (self.target - self.from) / b.attack_per_s
        }
    }

    /// The displayed value at `now`.
    pub fn value(&self, now: f64, b: &Ballistics) -> f32 {
        let dt = (now - self.at).max(0.0) as f32;
        let rise = self.rise_s(b);
        if dt < rise {
            return self.from + b.attack_per_s * dt;
        }
        let fall = dt - rise;
        if fall <= 0.0 {
            self.target
        } else if Ballistics::instant(b.release_per_s) {
            f32::NEG_INFINITY
        } else {
            self.target - b.release_per_s * fall
        }
    }

    /// Takes `input` at `now`: an input at or above the display starts a rise from where the
    /// display is (never below `floor`, the rest level); a smaller one leaves it falling. NaN
    /// is no input.
    #[must_use]
    pub fn feed(self, input: f32, now: f64, floor: f32, b: &Ballistics) -> Self {
        let shown = self.value(now, b);
        if input.is_nan() || input < shown {
            return self;
        }
        Self {
            target: input,
            from: shown.max(floor).min(input),
            at: now,
        }
    }

    /// Whether it still rises at `now`.
    pub fn rising(&self, now: f64, b: &Ballistics) -> bool {
        ((now - self.at).max(0.0) as f32) < self.rise_s(b)
    }

    /// Whether it would not move without new input: at or under `floor` and not rising.
    pub fn settled(&self, now: f64, floor: f32, b: &Ballistics) -> bool {
        !self.rising(now, b) && self.value(now, b) <= floor
    }
}

/// How a peak is held: it stays `hold_s` seconds, then decays at `decay_per_s`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PeakHold {
    pub hold_s: f32,
    pub decay_per_s: f32,
}

impl PeakHold {
    pub const fn new(hold_s: f32, decay_per_s: f32) -> Self {
        Self {
            hold_s,
            decay_per_s,
        }
    }
}

/// A held peak under [`PeakHold`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Held {
    peak: f32,
    at: f64,
}

impl Default for Held {
    fn default() -> Self {
        Self {
            peak: f32::NEG_INFINITY,
            at: 0.0,
        }
    }
}

impl Held {
    /// The held value at `now`.
    pub fn value(&self, now: f64, h: &PeakHold) -> f32 {
        let released = self.at + f64::from(h.hold_s.max(0.0));
        let dt = (now - released).max(0.0) as f32;
        if dt <= 0.0 {
            self.peak
        } else if Ballistics::instant(h.decay_per_s) {
            f32::NEG_INFINITY
        } else {
            self.peak - h.decay_per_s * dt
        }
    }

    /// Takes `input` at `now`: at or above the held value, it is the new peak, held anew.
    #[must_use]
    pub fn feed(self, input: f32, now: f64, h: &PeakHold) -> Self {
        if input.is_nan() || input < self.value(now, h) {
            self
        } else {
            Self {
                peak: input,
                at: now,
            }
        }
    }

    /// Whether it would not move without new input: at or under `floor`.
    pub fn settled(&self, now: f64, floor: f32, h: &PeakHold) -> bool {
        self.value(now, h) <= floor
    }
}

/// A light that latches when a value reaches a threshold and stays lit until reset (a clip
/// indicator, an over).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipLatch {
    pub threshold: f32,
    lit: bool,
}

impl ClipLatch {
    pub const fn new(threshold: f32) -> Self {
        Self {
            threshold,
            lit: false,
        }
    }

    /// Takes a value; true when this value lit the latch (it was dark).
    pub fn feed(&mut self, value: f32) -> bool {
        let lights = !self.lit && value >= self.threshold;
        self.lit |= lights;
        lights
    }

    /// Darkens it; true when it was lit.
    pub fn reset(&mut self) -> bool {
        std::mem::replace(&mut self.lit, false)
    }

    pub fn is_lit(&self) -> bool {
        self.lit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_envelope_rises_at_its_attack_then_releases_and_settles() {
        let b = Ballistics::times(0.1, 1.0, 20.0);
        let e = Envelope::default().feed(-20.0, 0.0, -60.0, &b);
        assert_eq!(e.value(0.0, &b), -60.0, "a rise starts at the floor");
        assert!((e.value(0.1, &b) + 40.0).abs() < 1e-4);
        assert!((e.value(0.2, &b) + 20.0).abs() < 1e-4);
        assert!(e.rising(0.15, &b) && !e.rising(0.25, &b));
        assert!((e.value(0.7, &b) + 30.0).abs() < 1e-4, "then 20/s down");
        assert!(!e.settled(2.1, -60.0, &b));
        assert!(e.settled(2.21, -60.0, &b), "at the floor: settled");
        // A smaller input doesn't pull it down; a larger one rises from where it is.
        let e2 = e.feed(-50.0, 0.2, -60.0, &b);
        assert_eq!(e2, e);
        let e3 = e.feed(-6.0, 0.7, -60.0, &b);
        assert!((e3.value(0.7, &b) + 30.0).abs() < 1e-4);
        // Instant both ways.
        let i = Ballistics::times(0.0, 0.0, 20.0);
        let e = Envelope::default().feed(-6.0, 1.0, -60.0, &i);
        assert_eq!(e.value(1.0, &i), -6.0);
        assert_eq!(e.value(1.001, &i), f32::NEG_INFINITY);
        assert!(e.settled(1.001, -60.0, &i));
    }

    #[test]
    fn the_envelope_is_frame_rate_independent() {
        let b = Ballistics::times(0.3, 1.5, 20.0);
        let run = |hz: f64| {
            let input = |t: f64| if t < 0.5 { -12.0 } else { f32::NEG_INFINITY };
            let (mut e, mut t, mut out) = (Envelope::default(), 0.0, Vec::new());
            for probe in [0.1, 0.3, 0.45, 1.0, 2.0] {
                while t <= probe {
                    e = e.feed(input(t), t, -60.0, &b);
                    t += 1.0 / hz;
                }
                out.push(e.value(probe, &b));
            }
            out
        };
        let reference = run(240.0);
        for hz in [30.0, 60.0, 144.0] {
            for (p, r) in run(hz).iter().zip(&reference) {
                assert!((p - r).abs() < 0.6, "{hz} Hz: {p} vs {r}");
            }
        }
    }

    #[test]
    fn a_held_peak_holds_then_decays_and_settles() {
        let h = PeakHold::new(1.5, 12.0);
        let p = Held::default().feed(-6.0, 0.0, &h);
        assert_eq!(p.value(1.0, &h), -6.0);
        assert_eq!(p.value(2.5, &h), -18.0);
        assert_eq!(p.feed(-30.0, 2.0, &h), p, "a lower input doesn't reset it");
        assert!(!p.settled(5.9, -60.0, &h));
        assert!(p.settled(6.01, -60.0, &h));
    }

    #[test]
    fn the_clip_latch_lights_once_and_holds_until_reset() {
        let mut c = ClipLatch::new(0.0);
        assert!(!c.feed(-1.0));
        assert!(c.feed(0.5), "lights");
        assert!(!c.feed(2.0), "already lit: no second event");
        assert!(!c.feed(-40.0) && c.is_lit(), "latched");
        assert!(c.reset());
        assert!(!c.reset() && !c.is_lit());
    }
}
