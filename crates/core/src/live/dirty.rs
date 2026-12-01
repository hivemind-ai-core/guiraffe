//! Dirty bits: one per live source, set from any thread, taken once per frame.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Sources per page (64 words of 64 bits).
pub(crate) const PAGE: usize = 64 * 64;

/// 4096 dirty bits and a summary word saying which of the 64 words have any.
pub(crate) struct Page {
    summary: AtomicU64,
    words: [AtomicU64; 64],
}

impl Page {
    pub(crate) fn new() -> Self {
        Self {
            summary: AtomicU64::new(0),
            words: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }

    /// Calls `f` with the index (within the page) of every bit that was set,
    /// clearing them. Allocates nothing.
    pub(crate) fn take(&self, mut f: impl FnMut(usize)) {
        let mut summary = self.summary.swap(0, Ordering::AcqRel);
        while summary != 0 {
            let w = summary.trailing_zeros() as usize;
            summary &= summary - 1;
            let Some(word) = self.words.get(w) else {
                continue;
            };
            let mut bits = word.swap(0, Ordering::AcqRel);
            while bits != 0 {
                let b = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                f(w * 64 + b);
            }
        }
    }
}

/// Where one source's dirty bit lives. Marking is three atomic operations.
#[derive(Clone)]
pub(crate) struct Mark {
    page: Arc<Page>,
    index: u32,
    any: Arc<AtomicBool>,
}

impl Mark {
    pub(crate) fn new(page: Arc<Page>, index: usize, any: Arc<AtomicBool>) -> Self {
        Self {
            page,
            index: (index % PAGE) as u32,
            any,
        }
    }

    /// Marks the source dirty. Any thread; wait-free.
    pub(crate) fn mark(&self) {
        let i = self.index as usize;
        if let Some(word) = self.page.words.get(i / 64) {
            word.fetch_or(1 << (i % 64), Ordering::Release);
        }
        self.page.summary.fetch_or(1 << (i / 64), Ordering::Release);
        self.any.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_taken_once() {
        let page = Arc::new(Page::new());
        let any = Arc::new(AtomicBool::new(false));
        for i in [0, 63, 64, 4095, 63] {
            Mark::new(page.clone(), i, any.clone()).mark();
        }
        assert!(any.load(Ordering::Acquire));
        let mut got = Vec::new();
        page.take(|i| got.push(i));
        assert_eq!(got, vec![0, 63, 64, 4095]);
        got.clear();
        page.take(|i| got.push(i));
        assert!(got.is_empty());
    }
}
