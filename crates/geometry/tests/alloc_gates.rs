//! Allocation and speed gates for the selection and snap blocks: per-pointer-move work
//! allocates nothing once buffers are warm, and a 10k range op stays in microseconds.

use std::time::Instant;

use guiraffe_geometry::select::{BoxSelect, IndexOrder, SelectMode, SelectOp, Selection};
use guiraffe_geometry::snap::{BarSpan, Grid, MeterMap, Snap, SnapTargets};
use guiraffe_geometry::{Modifiers, WorldPoint, WorldRect};
use guiraffe_test::alloc::{CountingAllocator, count_allocations};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[test]
fn selection_and_snap_gates() {
    box_select_over_10k_allocates_nothing_after_the_first_frame();
    range_ops_on_10k_stay_in_microseconds();
    snapping_with_a_meter_map_and_targets_allocates_nothing();
}

fn box_select_over_10k_allocates_nothing_after_the_first_frame() {
    let n = 10_000u32;
    let query = |r: WorldRect, out: &mut dyn FnMut(u32)| {
        let (a, b) = (
            r.origin.x.max(0.0) as u32,
            r.max().x.min(f64::from(n)) as u32,
        );
        (a..b).for_each(out)
    };
    let mut sel = Selection::new();
    let mut boxing = BoxSelect::new();
    boxing.begin(&sel);
    let rect = |w: f64| WorldRect::from_corners(WorldPoint::new(0.0, 0.0), WorldPoint::new(w, 1.0));
    // Warm the buffers to the largest box.
    boxing.update(&mut sel, rect(f64::from(n)), &query, SelectMode::Replace);
    for mode in [SelectMode::Add, SelectMode::Toggle, SelectMode::Replace] {
        boxing.update(&mut sel, rect(f64::from(n)), &query, mode);
        boxing.update(&mut sel, rect(1.0), &query, mode);
    }
    let ((), counts) = count_allocations(|| {
        for frame in 0..120u32 {
            let w = f64::from(n) * f64::from(frame % 60 + 1) / 60.0;
            let mode = if frame % 2 == 0 {
                SelectMode::Add
            } else {
                SelectMode::Toggle
            };
            boxing.update(&mut sel, rect(w), &query, mode);
        }
    });
    assert_eq!(counts.allocations, 0, "box select moves allocate nothing");
    boxing.end();
}

fn range_ops_on_10k_stay_in_microseconds() {
    let order = IndexOrder { len: 10_000 };
    let mut sel: Selection<usize> = Selection::new();
    // Warm both set buffers (a replacing op swaps them).
    sel.apply(SelectOp::All, &order);
    sel.apply(SelectOp::All, &order);
    sel.apply(SelectOp::None, &order);
    sel.apply(
        SelectOp::Click {
            key: 0,
            mode: SelectMode::Replace,
        },
        &order,
    );
    let start = Instant::now();
    let rounds = 20;
    let ((), counts) = count_allocations(|| {
        for i in 0..rounds {
            let key = if i % 2 == 0 { 9_999 } else { 5_000 };
            assert!(sel.apply(
                SelectOp::Click {
                    key,
                    mode: SelectMode::Range,
                },
                &order,
            ));
        }
    });
    let per_op = start.elapsed() / rounds;
    assert_eq!(counts.allocations, 0, "range ops reuse buffers");
    assert_eq!(sel.len(), 5_001);
    // Release builds take tens of microseconds; leave room for debug builds and loaded CI.
    let limit = if cfg!(debug_assertions) {
        20_000
    } else {
        2_000
    };
    assert!(per_op.as_micros() < limit, "a 10k range op took {per_op:?}");
}

// A map with 100 meter changes: alternating 4/4 and 7/8 blocks of one bar each.
struct Changes {
    starts: Vec<f64>,
}

impl MeterMap for Changes {
    fn bar_at(&self, t: f64) -> BarSpan {
        let i = self.starts.partition_point(|&s| s <= t).saturating_sub(1);
        let start = self.starts[i];
        let len = if i % 2 == 0 { 1920.0 } else { 1680.0 };
        if i + 1 == self.starts.len() {
            let bars = ((t - start) / len).floor().max(0.0);
            return BarSpan {
                start: start + bars * len,
                len,
                quarter: 480.0,
            };
        }
        BarSpan {
            start,
            len,
            quarter: 480.0,
        }
    }
}

fn snapping_with_a_meter_map_and_targets_allocates_nothing() {
    let mut starts = vec![0.0];
    for i in 0..100 {
        let last = *starts.last().unwrap_or(&0.0);
        starts.push(last + if i % 2 == 0 { 1920.0 } else { 1680.0 });
    }
    let meter = Changes { starts };
    let mut targets = SnapTargets::new();
    for i in (0..1000).rev() {
        targets.push(f64::from(i) * 173.0);
    }
    targets.sort();
    let snap = Snap {
        targets: true,
        ..Snap::grid(Grid::Note {
            division: 16,
            feel: Default::default(),
        })
    };
    let mut lines = Vec::with_capacity(20_000);
    let mut sum = 0.0;
    let ((), counts) = count_allocations(|| {
        for i in 0..10_000 {
            let t = f64::from(i) * 17.3;
            sum += snap.snap(t, &meter, &targets, 0.05, &Modifiers::NONE).value;
        }
        snap.lines_into(0.0..100_000.0, &meter, &mut lines);
    });
    assert_eq!(counts.allocations, 0, "snapping allocates nothing");
    assert!(sum.is_finite() && !lines.is_empty());
}
