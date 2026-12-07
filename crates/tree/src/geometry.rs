use crate::NodeId;
use guiraffe_geometry::extent::Extents;
use std::{collections::HashMap, ops::Range};

/// Rows the extents cover: far past any tree, still exact in f64.
const OPEN_ENDED: usize = 1 << 40;

/// Row heights by display rank: a base height plus per-node overrides, as a
/// sparse [`Extents`]. Ordinary rows need no storage.
#[derive(Default)]
pub(crate) struct RowGeometry {
    overrides: HashMap<NodeId, f64>,
    extents: Extents,
    /// The base height `extents` was built for; `None` before the first rebuild.
    built_base: Option<f64>,
    /// Reused while rebuilding.
    ranked: Vec<(usize, f32)>,
}

impl RowGeometry {
    pub fn set(&mut self, overrides: impl IntoIterator<Item = (NodeId, f32)>) {
        let mut next = HashMap::new();
        for (id, height) in overrides {
            if height.is_finite() && height > 0. {
                next.entry(id)
                    .or_insert_with(|| f64::from(height.clamp(24., 8_192.)));
            }
        }
        self.overrides = next;
    }

    pub fn remove_override(&mut self, id: NodeId) {
        self.overrides.remove(&id);
    }

    /// The configured height of `id`, if it has an override.
    pub fn override_height(&self, id: NodeId) -> Option<f64> {
        self.overrides.get(&id).copied()
    }

    /// Lays out rows of `base` height, with the overrides of the rows `rank`
    /// places and an open editor's height. The row count is the caller's at
    /// query time (a filter can change it without a rebuild), so the extents
    /// are open-ended.
    pub fn rebuild(
        &mut self,
        base: f64,
        editor: Option<(NodeId, f64)>,
        rank: impl Fn(NodeId) -> Option<usize>,
    ) {
        self.ranked.clear();
        self.ranked
            .extend(self.overrides.iter().filter_map(|(&id, &height)| {
                let height = editor
                    .filter(|(row, _)| *row == id)
                    .map_or(height, |(_, edit)| height.max(edit));
                Some((rank(id)?, height as f32))
            }));
        if let Some((id, height)) = editor
            && !self.overrides.contains_key(&id)
            && let Some(rank) = rank(id)
        {
            self.ranked.push((rank, height.max(base) as f32));
        }
        self.extents = Extents::sparse(OPEN_ENDED, base as f32, self.ranked.iter().copied());
        self.built_base = Some(base);
    }

    /// The extents for rows of `base` height: the built ones, or uniform rows
    /// before a rebuild for that base.
    fn extents(&self, base: f64) -> std::borrow::Cow<'_, Extents> {
        if self.built_base == Some(base) {
            std::borrow::Cow::Borrowed(&self.extents)
        } else {
            std::borrow::Cow::Owned(Extents::uniform(OPEN_ENDED, base as f32))
        }
    }

    /// The top of display row `rank`.
    pub fn top(&self, rank: usize, base: f64) -> f64 {
        self.extents(base).start(rank)
    }

    /// Of `count` rows, the one at content offset `y` (scroll plus the viewport offset),
    /// if any: a pointer hit-test.
    pub fn rank_at(&self, count: usize, y: f64, base: f64) -> Option<usize> {
        self.extents(base).index_at(y).filter(|&rank| rank < count)
    }

    /// Of `count` rows, those overlapping `scroll..scroll + height`.
    pub fn window(&self, count: usize, scroll: f64, height: f64, base: f64) -> Range<usize> {
        if height.is_nan() || height <= 0. {
            return 0..0;
        }
        let range = self.extents(base).range_in(scroll.max(0.), height, 0);
        range.start.min(count)..range.end.min(count)
    }
}

#[cfg(test)]
mod tests {
    #![allow(unsafe_code)]
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    struct CountingAllocator;

    thread_local! {
        static ALLOCATIONS: Cell<Option<usize>> = const { Cell::new(None) };
    }

    // SAFETY: Allocation and deallocation forward the original arguments to
    // System. The const TLS counter never allocates and tolerates TLS teardown.
    unsafe impl GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let _ = ALLOCATIONS.try_with(|count| {
                if let Some(value) = count.get() {
                    count.set(Some(value + 1));
                }
            });
            // SAFETY: The caller supplies a valid GlobalAlloc layout.
            unsafe { System.alloc(layout) }
        }

        unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
            // SAFETY: The caller supplies the original System allocation.
            unsafe { System.dealloc(pointer, layout) };
        }
    }

    #[global_allocator]
    static ALLOCATOR: CountingAllocator = CountingAllocator;

    fn geometry() -> RowGeometry {
        let mut geometry = RowGeometry::default();
        geometry.set([(20, 60.), (30, 44.)]);
        geometry.rebuild(36., None, |id| match id {
            20 => Some(2),
            30 => Some(3),
            _ => None,
        });
        geometry
    }

    #[test]
    fn the_row_under_a_pointer_follows_overrides_and_the_row_count() {
        let geometry = geometry();
        // Rows 0 and 1 are 36 high, row 2 is 60, row 3 is 44, then 36 again.
        assert_eq!(geometry.rank_at(10, 0., 36.), Some(0));
        assert_eq!(geometry.rank_at(10, 71.9, 36.), Some(1));
        assert_eq!(geometry.rank_at(10, 72., 36.), Some(2));
        assert_eq!(geometry.rank_at(10, 131., 36.), Some(2));
        assert_eq!(geometry.rank_at(10, 133., 36.), Some(3));
        assert_eq!(geometry.rank_at(10, 177., 36.), Some(4));
        // Past the last row, above the first, or not a number: no row.
        assert_eq!(geometry.rank_at(4, 177., 36.), None);
        assert_eq!(geometry.rank_at(10, -1., 36.), None);
        assert_eq!(geometry.rank_at(10, f64::NAN, 36.), None);
        assert_eq!(geometry.rank_at(0, 0., 36.), None);
    }

    #[test]
    fn sparse_viewport_has_the_same_rows_and_storage_at_both_scales() {
        for count in [10_000, 10_000_000] {
            let geometry = geometry();
            assert_eq!(geometry.top(3, 36.), 132.);
            assert_eq!(geometry.top(4, 36.), 176.);
            assert_eq!(geometry.window(count, 72., 80., 36.), 2..4);
            assert_eq!(geometry.window(count, 73., 80., 36.), 2..4);
            assert_eq!(geometry.window(count, 1_000., 144., 36.).len(), 5);
            assert_eq!(geometry.window(count, 0., 0., 36.), 0..0);
        }
    }

    #[test]
    fn warm_sparse_viewports_allocate_nothing() {
        for count in [10_000, 10_000_000] {
            let geometry = geometry();
            ALLOCATIONS.with(|allocations| allocations.set(Some(0)));
            for scroll in 0..1000 {
                let range =
                    std::hint::black_box(geometry.window(count, f64::from(scroll), 288., 36.));
                for rank in range {
                    std::hint::black_box(geometry.top(rank, 36.));
                }
            }
            assert_eq!(
                ALLOCATIONS.with(|allocations| allocations.replace(None)),
                Some(0)
            );
        }
    }
}
