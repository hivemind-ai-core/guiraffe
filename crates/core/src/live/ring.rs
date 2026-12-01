//! A single-producer ring of one-word live values.

use super::value::LiveValue;
use std::sync::atomic::{AtomicU64, Ordering, fence};

pub(crate) struct Ring {
    head: AtomicU64,
    /// The first position still held: [`Ring::clear`] and [`Ring::replace`]
    /// move it to drop what came before.
    base: AtomicU64,
    /// Where the producer will have written up to once its current push ends:
    /// slots below `claimed - capacity` may be torn for a reader.
    claimed: AtomicU64,
    slots: Box<[AtomicU64]>,
}

impl Ring {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            head: AtomicU64::new(0),
            base: AtomicU64::new(0),
            claimed: AtomicU64::new(0),
            slots: (0..capacity.max(1)).map(|_| AtomicU64::new(0)).collect(),
        }
    }

    pub(crate) fn capacity(&self) -> usize {
        self.slots.len()
    }

    pub(crate) fn written(&self) -> u64 {
        self.head.load(Ordering::Acquire)
    }

    /// Values held: those pushed since the last clear, at most the capacity.
    pub(crate) fn len(&self) -> usize {
        let head = self.head.load(Ordering::Acquire);
        let base = self.base.load(Ordering::Acquire);
        (head.saturating_sub(base) as usize).min(self.slots.len())
    }

    /// Drops every value held (the producer).
    pub(crate) fn clear(&self) {
        let head = self.head.load(Ordering::Relaxed);
        self.base.store(head, Ordering::Release);
    }

    /// Replaces the contents with `values` (the producer): pushes them, then
    /// drops what came before. A reader racing the write may see the old
    /// values before the new ones for that one read.
    pub(crate) fn replace<T: LiveValue>(&self, values: &[T]) {
        self.push(values);
        let head = self.head.load(Ordering::Relaxed);
        let kept = (values.len() as u64).min(self.slots.len() as u64);
        self.base.store(head - kept, Ordering::Release);
    }

    /// Appends `values` (one producer). Wait-free; overwrites the oldest.
    pub(crate) fn push<T: LiveValue>(&self, values: &[T]) {
        let cap = self.slots.len();
        let start = self.head.load(Ordering::Relaxed);
        let skip = values.len().saturating_sub(cap);
        self.claimed
            .store(start + values.len() as u64, Ordering::Relaxed);
        // Skipped values count as written (and overwritten).
        let mut head = start + skip as u64;
        fence(Ordering::Release);
        for v in &values[skip..] {
            let mut w = [0u64; 1];
            v.encode(&mut w);
            if let Some(slot) = self.slots.get((head % cap as u64) as usize) {
                slot.store(w[0], Ordering::Relaxed);
            }
            head += 1;
        }
        self.head.store(head, Ordering::Release);
    }

    /// Copies up to `n` most recent values, oldest first, into `out`; values
    /// the producer overwrote during the copy are dropped.
    pub(crate) fn latest_into<T: LiveValue>(&self, n: usize, out: &mut Vec<T>) {
        out.clear();
        let cap = self.slots.len() as u64;
        let head = self.head.load(Ordering::Acquire);
        let base = self.base.load(Ordering::Acquire);
        let count = (n as u64).min(cap).min(head.saturating_sub(base));
        let start = head - count;
        for i in start..head {
            let w = self
                .slots
                .get((i % cap) as usize)
                .map_or(0, |s| s.load(Ordering::Relaxed));
            out.push(T::decode(&[w]));
        }
        fence(Ordering::Acquire);
        let now = self.claimed.load(Ordering::Relaxed);
        // Positions below `now - cap` may have been overwritten while we read.
        let valid_from = now.saturating_sub(cap);
        if valid_from > start {
            let drop = ((valid_from - start) as usize).min(out.len());
            out.drain(..drop);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_latest() {
        let ring = Ring::new(4);
        ring.push(&[1.0f32, 2.0, 3.0]);
        let mut out = Vec::new();
        ring.latest_into::<f32>(8, &mut out);
        assert_eq!(out, vec![1.0, 2.0, 3.0]);
        ring.push(&[4.0f32, 5.0, 6.0, 7.0, 8.0, 9.0]);
        ring.latest_into::<f32>(2, &mut out);
        assert_eq!(out, vec![8.0, 9.0]);
        ring.latest_into::<f32>(8, &mut out);
        assert_eq!(out, vec![6.0, 7.0, 8.0, 9.0]);
        assert_eq!(ring.written(), 9);
    }

    #[test]
    fn clear_and_replace_drop_what_came_before() {
        let ring = Ring::new(4);
        ring.push(&[1.0f32, 2.0, 3.0]);
        assert_eq!(ring.len(), 3);
        ring.clear();
        assert_eq!(ring.len(), 0);
        let mut out = vec![9.0];
        ring.latest_into::<f32>(8, &mut out);
        assert!(out.is_empty());
        ring.replace(&[5.0f32, 6.0]);
        assert_eq!(ring.len(), 2);
        ring.latest_into::<f32>(8, &mut out);
        assert_eq!(out, vec![5.0, 6.0]);
        ring.replace(&[1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0]);
        ring.latest_into::<f32>(8, &mut out);
        assert_eq!(
            out,
            vec![3.0, 4.0, 5.0, 6.0],
            "longer than the ring: the newest"
        );
        ring.replace::<f32>(&[]);
        assert_eq!(ring.len(), 0, "replacing with nothing empties it");
    }

    #[test]
    fn concurrent_reads_are_in_order() {
        let ring = std::sync::Arc::new(Ring::new(64));
        let w = {
            let ring = ring.clone();
            std::thread::spawn(move || {
                for i in 0..50_000u64 {
                    ring.push(&[i]);
                }
            })
        };
        let mut out = Vec::with_capacity(64);
        for _ in 0..5_000 {
            ring.latest_into::<u64>(64, &mut out);
            assert!(out.windows(2).all(|p| p[1] == p[0] + 1), "{out:?}");
        }
        assert!(w.join().is_ok());
    }
}
