//! Quad batch allocation gates (#277): a piano roll of about 10,000 overlapping quads
//! painted as one `RetainedQuads` batch allocates per frame what an empty frame does,
//! whether the batch is copied (nothing changed) or built again (a click, a zoom, a
//! marquee): its buffer from the build before is refilled in place. The batch is one
//! scene entry, however many quads it draws.

use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_bench::quad_batch::{Fixture, Mode, QUADS, Step};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

// Measured 2026-12-08 (debug, headless): 8 allocations for every step, batched: a steady
// frame, a click, a zoom and a marquee alike, the same as painting the quads one by one.
// The ceiling sits a little above.
/// Any batched step's frame: GPUI's own frame, independent of the 10,000 quads.
const FRAME: u64 = 12;

fn median(mut counts: Vec<u64>) -> u64 {
    counts.sort_unstable();
    counts[counts.len() / 2]
}

/// The median allocations of `step`'s frame over 11 frames, after 4 to warm up.
fn allocations(fixture: &mut Fixture, step: Step) -> u64 {
    let mut counts = Vec::new();
    for i in 0..15 {
        let (result, counts_now) = count_allocations(|| fixture.step(step)).expect("scope");
        result.expect("step");
        if i >= 4 {
            counts.push(counts_now.allocations);
        }
    }
    median(counts)
}

#[test]
fn a_batched_roll_allocates_nothing_per_quad_whatever_changes() {
    let mut fixture = Fixture::new(Mode::Batched).expect("fixture");
    for step in [Step::Steady, Step::Click, Step::Zoom, Step::Marquee] {
        let count = allocations(&mut fixture, step);
        assert!(
            count <= FRAME,
            "{step:?}: {count} allocations, ceiling {FRAME}"
        );
    }
    assert!(fixture.painted_quads().expect("quads") <= QUADS);
}

#[test]
fn a_batch_is_one_scene_entry() {
    let mut batched = Fixture::new(Mode::Batched).expect("fixture");
    let mut one_by_one = Fixture::new(Mode::OneByOne).expect("fixture");
    for fixture in [&mut batched, &mut one_by_one] {
        fixture.step(Step::Zoom).expect("step");
    }
    // Zoomed in, some notes lie outside the window: both leave them out.
    let drawn = one_by_one.painted_quads().expect("quads");
    assert!(drawn > QUADS * 9 / 10 && drawn < QUADS);
    assert_eq!(batched.painted_quads().expect("quads"), drawn);
    let entries = batched.scene_entries().expect("entries");
    assert!(entries < 8, "the batch and the window's own: {entries}");
    assert!(one_by_one.scene_entries().expect("entries") >= drawn);
}
