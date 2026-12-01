//! Pulse semantics: discrete events that latch until a frame has shown them.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

/// One frame's view of a [`LivePulse`](super::LivePulse).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PulseFrame {
    /// Draw it lit: held, or an event since the last frame, or inside the hold.
    pub lit: bool,
    /// The gate is on now.
    pub held: bool,
    /// Events since the previous frame ("activity since last frame").
    pub count: u32,
}

impl PulseFrame {
    fn pack(self) -> u64 {
        u64::from(self.count) | u64::from(self.lit) << 32 | u64::from(self.held) << 33
    }

    fn unpack(w: u64) -> Self {
        Self {
            count: w as u32,
            lit: w & (1 << 32) != 0,
            held: w & (1 << 33) != 0,
        }
    }
}

/// What writers touch, plus the frame snapshot the publisher writes.
#[derive(Default)]
pub(crate) struct PulseShared {
    events: AtomicU32,
    held: AtomicBool,
    snapshot: AtomicU64,
}

impl PulseShared {
    /// Counts one event.
    pub(crate) fn fire(&self) {
        self.events.fetch_add(1, Ordering::Release);
    }

    /// Sets the gate; turning it on counts an event. Returns whether it changed.
    pub(crate) fn set_held(&self, held: bool) -> bool {
        let was = self.held.swap(held, Ordering::AcqRel);
        if held && !was {
            self.fire();
        }
        was != held
    }

    /// Takes the events since the last call, and the gate.
    pub(crate) fn take(&self) -> (u32, bool) {
        (
            self.events.swap(0, Ordering::AcqRel),
            self.held.load(Ordering::Acquire),
        )
    }

    pub(crate) fn frame(&self) -> PulseFrame {
        PulseFrame::unpack(self.snapshot.load(Ordering::Acquire))
    }

    pub(crate) fn set_frame(&self, frame: PulseFrame) {
        self.snapshot.store(frame.pack(), Ordering::Release);
    }
}

/// The UI side of a pulse: its hold and when the hold ends. Pure.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PulseClock {
    pub(crate) hold: Duration,
    lit_until: Option<Duration>,
}

impl PulseClock {
    #[cfg(test)]
    pub(crate) fn new(hold: Duration) -> Self {
        Self {
            hold,
            lit_until: None,
        }
    }

    /// This frame's state from the events since the last frame, the gate and the
    /// time now (any monotonic origin), and whether the pulse needs another
    /// frame to change again without a new event.
    pub(crate) fn advance(&mut self, events: u32, held: bool, now: Duration) -> (PulseFrame, bool) {
        if events > 0 {
            self.lit_until = Some(now + self.hold);
        }
        let in_hold = self.lit_until.is_some_and(|until| now < until);
        if !in_hold {
            self.lit_until = None;
        }
        let frame = PulseFrame {
            lit: held || events > 0 || in_hold,
            held,
            count: events,
        };
        let again = events > 0 || (frame.lit && !held);
        (frame, again)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: Duration = Duration::from_millis(16);

    #[test]
    fn on_and_off_inside_one_frame_lights_one_frame() {
        let shared = PulseShared::default();
        let mut clock = PulseClock::new(Duration::ZERO);
        shared.set_held(true);
        shared.set_held(false);
        let (events, held) = shared.take();
        let (frame, again) = clock.advance(events, held, F);
        assert_eq!(
            frame,
            PulseFrame {
                lit: true,
                held: false,
                count: 1
            }
        );
        assert!(again);
        let (events, held) = shared.take();
        let (frame, again) = clock.advance(events, held, F * 2);
        assert_eq!(frame, PulseFrame::default());
        assert!(!again);
    }

    #[test]
    fn a_held_gate_stays_lit_and_counts_only_new_events() {
        let shared = PulseShared::default();
        let mut clock = PulseClock::new(Duration::ZERO);
        shared.set_held(true);
        let (e, h) = shared.take();
        assert_eq!(
            clock.advance(e, h, F).0,
            PulseFrame {
                lit: true,
                held: true,
                count: 1
            }
        );
        let (e, h) = shared.take();
        let (frame, again) = clock.advance(e, h, F * 2);
        assert_eq!(
            frame,
            PulseFrame {
                lit: true,
                held: true,
                count: 0
            }
        );
        assert!(!again, "a held gate waits for its release");
    }

    #[test]
    fn a_hold_keeps_a_pulse_lit() {
        let mut clock = PulseClock::new(Duration::from_millis(80));
        assert!(clock.advance(3, false, F).0.lit);
        assert!(clock.advance(0, false, F * 3).0.lit);
        let (frame, again) = clock.advance(0, false, F * 7);
        assert!(!frame.lit && !again);
    }

    #[test]
    fn frames_pack() {
        let f = PulseFrame {
            lit: true,
            held: false,
            count: 77,
        };
        assert_eq!(PulseFrame::unpack(f.pack()), f);
    }
}
