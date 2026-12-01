//! Gates for the spatial index and viewport blocks (#239, #245): queries over 100k items take
//! microseconds and allocate nothing; moving one item allocates nothing once warm; viewport
//! changes allocate nothing.

use std::{hint::black_box, time::Instant};

use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_geometry::{
    Modifiers, Point, PxRect, WorldPoint, WorldRect,
    axis::{Axis, Viewport, WheelZoom},
    spatial::{GRAB_HANDLE, IntervalIndex, RectIndex, Span, pick_nearest},
};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const N: u32 = 100_000;

/// The per-query budget: the spec's 2 us optimised; unoptimised test builds get 10x.
fn budget_ns() -> u128 {
    if cfg!(debug_assertions) {
        20_000
    } else {
        2_000
    }
}

/// 100k notes over 128 pitch lanes, a sixteenth to two bars long, ticks at 960 per beat.
fn notes() -> impl Iterator<Item = (u32, u32, Span)> {
    (0..N).map(|i| {
        let lane = (i * 37) % 128;
        let start = f64::from(i) * 120.0;
        let len = 240.0 + f64::from((i * 7919) % 7_680);
        (i, lane, Span::new(start, start + len))
    })
}

#[test]
fn interval_queries_on_100k_notes_are_fast_and_allocation_free() -> anyhow::Result<()> {
    let mut index = IntervalIndex::with_capacity(N as usize);
    let start = Instant::now();
    index.rebuild(notes());
    let rebuild = start.elapsed();
    assert_eq!(index.len(), N as usize);
    let limit_ms = if cfg!(debug_assertions) { 2_000 } else { 20 };
    assert!(
        rebuild.as_millis() < limit_ms,
        "rebuild of 100k took {rebuild:?}"
    );

    let queries: Vec<(u32, f64)> = (0..2_000u32)
        .map(|i| ((i * 37) % 128, f64::from(i) * 6_000.0 + 333.0))
        .collect();
    let mut found = 0usize;
    let start = Instant::now();
    let (_, counts) = count_allocations(|| {
        for &(lane, t) in &queries {
            found += index.at(lane, t).count();
            found += usize::from(index.topmost_at(lane, t).is_some());
            found += usize::from(index.edge_near(lane, t, 40.0).is_some());
        }
    })?;
    let per = start.elapsed().as_nanos() / (queries.len() as u128 * 3);
    assert_eq!(counts.allocations, 0, "point queries allocate nothing");
    assert!(found > 0, "the queries hit notes");
    assert!(per < budget_ns(), "{per} ns per point query");

    // Box select: four lanes by one bar.
    let start = Instant::now();
    let (_, counts) = count_allocations(|| {
        for &(lane, t) in &queries {
            let lanes = lane..lane + 4;
            found += black_box(index.overlapping(lanes, Span::new(t, t + 3_840.0)).count());
        }
    })?;
    let per = start.elapsed().as_nanos() / queries.len() as u128;
    assert_eq!(counts.allocations, 0, "range queries allocate nothing");
    assert!(per < budget_ns() * 4, "{per} ns per box query");

    // Moving one note back and forth among 100k: no allocation once warm.
    for i in 0..4 {
        index.set(
            500,
            60,
            Span::new(f64::from(i) * 100.0, f64::from(i) * 100.0 + 50.0),
        );
    }
    let (_, counts) = count_allocations(|| {
        for i in 0..1_000 {
            let t = f64::from(i % 50) * 9_600.0;
            index.set(500, 60 + (i % 2), Span::new(t, t + 480.0));
        }
    })?;
    assert_eq!(
        counts.allocations, 0,
        "moving a note allocates nothing once warm"
    );
    Ok(())
}

#[test]
fn a_single_lane_of_100k_stays_fast() -> anyhow::Result<()> {
    // One track with 100k clips (the worst case for one lane), one long clip at the start.
    let mut index = IntervalIndex::new();
    index.rebuild(
        (0..N)
            .map(|i| {
                (
                    i,
                    0,
                    Span::new(f64::from(i) * 2.0, f64::from(i) * 2.0 + 1.0),
                )
            })
            .chain([(N, 0, Span::new(0.0, 50.0))]),
    );
    let start = Instant::now();
    let (hits, counts) = count_allocations(|| {
        (0..2_000u32)
            .map(|i| index.at(0, f64::from(i) * 98.0 + 0.5).count())
            .sum::<usize>()
    })?;
    let per = start.elapsed().as_nanos() / 2_000;
    assert_eq!(counts.allocations, 0);
    assert!(hits >= 2_000);
    assert!(per < budget_ns(), "{per} ns per query in one dense lane");
    Ok(())
}

#[test]
fn rect_queries_on_100k_rects_are_fast_and_allocation_free() -> anyhow::Result<()> {
    // A 400 x 250 grid of 8 x 8 cards on a 10-unit pitch.
    let mut index = RectIndex::new((40.0, 40.0));
    index.rebuild((0..N).map(|i| {
        let (x, y) = (f64::from(i % 400) * 10.0, f64::from(i / 400) * 10.0);
        (i, WorldRect::new(WorldPoint::new(x, y), (8.0, 8.0)))
    }));
    let probes: Vec<WorldPoint> = (0..2_000u32)
        .map(|i| {
            WorldPoint::new(
                f64::from((i * 131) % 4_000) + 0.5,
                f64::from((i * 71) % 2_500) + 0.5,
            )
        })
        .collect();
    let mut found = 0usize;
    let start = Instant::now();
    let (_, counts) = count_allocations(|| {
        for p in &probes {
            found += index.at(*p).count();
            found += usize::from(index.topmost(*p).is_some());
            found += usize::from(index.nearest(*p, 30.0).is_some());
            found += usize::from(index.nearest_toward(*p, (1.0, 0.0), None).is_some());
        }
    })?;
    let per = start.elapsed().as_nanos() / (probes.len() as u128 * 4);
    assert_eq!(counts.allocations, 0, "point queries allocate nothing");
    assert!(found > 0);
    assert!(per < budget_ns(), "{per} ns per rect query");

    let start = Instant::now();
    let (_, counts) = count_allocations(|| {
        for p in &probes {
            let r = WorldRect::new(*p, (60.0, 60.0));
            found += black_box(index.intersecting(r).count() + index.contained(r).count());
        }
    })?;
    let per = start.elapsed().as_nanos() / probes.len() as u128;
    assert_eq!(counts.allocations, 0, "box queries allocate nothing");
    assert!(per < budget_ns() * 4, "{per} ns per box query");

    // Moving one card back and forth: no allocation once its cells exist (warm up first:
    // the destination cell's list grows once).
    for x in [3.0, 1_203.0] {
        index.set(7, WorldRect::new(WorldPoint::new(x, 3.0), (8.0, 8.0)));
    }
    let (_, counts) = count_allocations(|| {
        for i in 0..1_000 {
            let x = if i % 2 == 0 { 3.0 } else { 1_203.0 };
            index.set(7, WorldRect::new(WorldPoint::new(x, 3.0), (8.0, 8.0)));
        }
    })?;
    assert_eq!(counts.allocations, 0, "moving a card allocates nothing");
    Ok(())
}

#[test]
fn picking_and_viewport_changes_allocate_nothing() -> anyhow::Result<()> {
    let grips: Vec<(usize, Point)> = (0..64)
        .map(|i| (i, Point::new(i as f32 * 9.0, (i % 5) as f32 * 4.0)))
        .collect();
    let mut view = Viewport::new(
        Axis::new(0.0, 3_840.0, 1_200.0),
        Axis::new(0.0, 128.0, 640.0),
    )
    .flipped(true)
    .bounded(Some(WorldRect::new(
        WorldPoint::new(0.0, 0.0),
        (1e6, 128.0),
    )));
    let wheel = WheelZoom::default();
    let ctrl = Modifiers {
        control: true,
        ..Modifiers::NONE
    };
    let (picked, counts) = count_allocations(|| {
        let mut picked = 0usize;
        for i in 0..1_000 {
            let f = f64::from(i);
            picked += pick_nearest(
                grips.iter().copied(),
                Point::new(f as f32 % 500.0, 3.0),
                GRAB_HANDLE,
            )
            .unwrap_or(0);
            view.zoom_at((f % 1_200.0, 320.0), 1.01, 1.0);
            view.pan_px(3.0, -1.0);
            wheel.apply(&mut view, (600.0, 300.0), (0.0, 4.0), ctrl);
            view.zoom_to_box(PxRect {
                x: 100.0,
                y: 100.0,
                w: 900.0,
                h: 400.0,
            });
            view.fit(
                WorldRect::new(WorldPoint::new(f, 40.0), (960.0, 24.0)),
                12.0,
            );
            view.reveal(
                WorldRect::new(WorldPoint::new(f * 3.0, 60.0), (10.0, 1.0)),
                8.0,
            );
            black_box(view.transform().to_local((f, 64.0)));
        }
        picked
    })?;
    assert_eq!(
        counts.allocations, 0,
        "picking and viewport changes allocate nothing"
    );
    assert!(picked > 0);
    Ok(())
}
