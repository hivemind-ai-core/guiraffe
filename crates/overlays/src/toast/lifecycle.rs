//! The mounted toasts and their enter and exit phases. [`ToastQueue`](super::ToastQueue)
//! decides which toasts are shown and for how long.
use std::{collections::VecDeque, time::Duration};
use web_time::Instant;

pub(super) const ENTER_DURATION: Duration = Duration::from_millis(400);
pub(super) const EXIT_DURATION: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Phase {
    #[default]
    Entering,
    Present,
    /// Still mounted, until its exit transition ends.
    Exiting,
}

#[derive(Debug)]
struct Mounted<I, T> {
    id: I,
    value: T,
    phase: Phase,
    elapsed: Duration,
    last_advance: Instant,
}

/// What [`Mounts::advance`] changed.
#[derive(Debug)]
pub(super) struct Advance<I> {
    pub presented: Vec<I>,
    /// Whether a toast finished its exit.
    pub removed: bool,
}

/// Toasts in display order, oldest first.
#[derive(Debug)]
pub(super) struct Mounts<I, T>(VecDeque<Mounted<I, T>>);

impl<I, T> Default for Mounts<I, T> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<I: Clone + Eq, T> Mounts<I, T> {
    pub fn iter(&self) -> impl Iterator<Item = (&I, &T, Phase)> {
        self.0.iter().map(|m| (&m.id, &m.value, m.phase))
    }

    pub fn get(&self, id: &I) -> Option<&T> {
        self.0.iter().find(|m| m.id == *id).map(|m| &m.value)
    }

    /// Whether a toast is entering or exiting.
    pub fn in_transition(&self) -> bool {
        self.0.iter().any(|m| m.phase != Phase::Present)
    }

    /// Add a newest toast, replacing a mounted one with the same id.
    pub fn push(&mut self, id: I, value: T, now: Instant) {
        self.0.retain(|m| m.id != id);
        self.0.push_back(Mounted {
            id,
            value,
            phase: Phase::Entering,
            elapsed: Duration::ZERO,
            last_advance: now,
        });
    }

    /// Begin a toast's exit; returns whether it was not exiting already.
    pub fn dismiss(&mut self, id: &I, now: Instant) -> bool {
        let Some(m) = self
            .0
            .iter_mut()
            .find(|m| m.id == *id && m.phase != Phase::Exiting)
        else {
            return false;
        };
        m.phase = Phase::Exiting;
        m.elapsed = Duration::ZERO;
        m.last_advance = now;
        true
    }

    pub fn advance(&mut self, now: Instant) -> Advance<I> {
        let mut presented = Vec::new();
        for m in &mut self.0 {
            m.elapsed += now.saturating_duration_since(m.last_advance);
            m.last_advance = now;
            if m.phase == Phase::Entering && m.elapsed >= ENTER_DURATION {
                m.phase = Phase::Present;
                presented.push(m.id.clone());
            }
        }
        let before = self.0.len();
        self.0
            .retain(|m| m.phase != Phase::Exiting || m.elapsed < EXIT_DURATION);
        Advance {
            presented,
            removed: self.0.len() != before,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phase(mounts: &Mounts<&str, i32>, id: &str) -> Option<Phase> {
        mounts.iter().find(|m| *m.0 == id).map(|m| m.2)
    }

    #[test]
    fn a_toast_stays_mounted_through_its_exit() {
        let start = Instant::now();
        let mut mounts = Mounts::default();
        mounts.push("a", 1, start);
        assert_eq!(mounts.advance(start + ENTER_DURATION).presented, ["a"]);
        assert!(!mounts.in_transition());
        let closed = start + Duration::from_secs(9);
        assert!(mounts.dismiss(&"a", closed));
        assert!(!mounts.dismiss(&"a", closed), "it is exiting already");
        let almost = closed + EXIT_DURATION - Duration::from_millis(1);
        assert!(!mounts.advance(almost).removed);
        assert!(mounts.advance(closed + EXIT_DURATION).removed);
        assert!(mounts.get(&"a").is_none());
    }

    #[test]
    fn a_repeated_id_replaces_the_toast_as_the_newest() {
        let now = Instant::now();
        let mut mounts = Mounts::default();
        for (id, value) in [("a", 1), ("b", 2), ("a", 3)] {
            mounts.push(id, value, now);
        }
        let shown: Vec<_> = mounts.iter().map(|(id, value, _)| (*id, *value)).collect();
        assert_eq!(shown, [("b", 2), ("a", 3)]);
    }

    #[test]
    fn a_later_toast_starts_its_own_clock() {
        let start = Instant::now();
        let mut mounts = Mounts::default();
        mounts.push("old", 1, start);
        let later = start + Duration::from_secs(60);
        mounts.push("new", 2, later);
        mounts.advance(later + Duration::from_millis(50));
        assert_eq!(phase(&mounts, "old"), Some(Phase::Present));
        assert_eq!(phase(&mounts, "new"), Some(Phase::Entering));
    }
}
