//! GPUI tests for `AnimatedOffset`: a keyed child slides to a host-computed offset, paint
//! only, and jumps under reduced motion.

use std::{cell::Cell, rc::Rc, time::Duration};

use guiraffe_gpui::{
    Context, Entity, IntoElement, ParentElement, Render, Styled, TestAppContext, VisualTestContext,
    Window, canvas, div, point, px,
};

use crate::*;

/// A row of two columns; the first slides by `shift` and records where it is painted, and
/// the second records where it is laid out.
struct Host {
    shift: f32,
    moved: Rc<Cell<f32>>,
    neighbour: Rc<Cell<f32>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (moved, neighbour) = (self.moved.clone(), self.neighbour.clone());
        div()
            .flex()
            .child(animated_offset(
                "column-a",
                point(px(self.shift), px(0.)),
                canvas(
                    move |b, _, _| moved.set(f32::from(b.origin.x)),
                    |_, _, _, _| {},
                )
                .w(px(50.))
                .h(px(20.)),
            ))
            .child(
                canvas(
                    move |b, _, _| neighbour.set(f32::from(b.origin.x)),
                    |_, _, _, _| {},
                )
                .w(px(50.))
                .h(px(20.)),
            )
    }
}

/// The host, its moved and neighbour probes, and its window.
type Opened<'a> = (
    Entity<Host>,
    Rc<Cell<f32>>,
    Rc<Cell<f32>>,
    &'a mut VisualTestContext,
);

fn open(cx: &mut TestAppContext, reduced: bool) -> Opened<'_> {
    cx.update(|cx| {
        init(cx);
        MotionPrefs::set(
            MotionPrefs {
                reduced,
                ..Default::default()
            },
            cx,
        );
    });
    let moved = Rc::new(Cell::new(-1.));
    let neighbour = Rc::new(Cell::new(-1.));
    let (m, n) = (moved.clone(), neighbour.clone());
    let (host, vcx) = cx.add_window_view(move |_, _| Host {
        shift: 0.,
        moved: m,
        neighbour: n,
    });
    vcx.run_until_parked();
    (host, moved, neighbour, vcx)
}

fn frame(vcx: &mut VisualTestContext, ms: u64) -> usize {
    vcx.executor().advance_clock(Duration::from_millis(ms));
    let n = vcx.update(|window, cx| window.simulate_next_frame(cx));
    vcx.run_until_parked();
    n
}

fn shift(host: &Entity<Host>, vcx: &mut VisualTestContext, to: f32) {
    vcx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.shift = to;
            cx.notify();
        })
    });
    vcx.run_until_parked();
}

#[guiraffe_gpui::test]
fn a_column_slides_to_its_offset_and_its_neighbour_stays(cx: &mut TestAppContext) {
    let (host, moved, neighbour, vcx) = open(cx, false);
    assert_eq!(moved.get(), 0.);
    let laid_out = neighbour.get();
    shift(&host, vcx, 30.);
    // The first frame after the change still shows it near where it was.
    assert!(
        moved.get() < 15.,
        "starts from its old place: {}",
        moved.get()
    );
    frame(vcx, 60);
    let mid = moved.get();
    assert!(mid > 0. && mid < 30., "mid-slide: {mid}");
    for _ in 0..20 {
        if frame(vcx, 20) == 0 {
            break;
        }
    }
    assert_eq!(moved.get(), 30.);
    assert_eq!(
        neighbour.get(),
        laid_out,
        "paint only: the neighbour keeps its place"
    );

    // Back to zero, from wherever it is.
    shift(&host, vcx, 0.);
    for _ in 0..20 {
        if frame(vcx, 20) == 0 {
            break;
        }
    }
    assert_eq!(moved.get(), 0.);
}

#[guiraffe_gpui::test]
fn reduced_motion_jumps(cx: &mut TestAppContext) {
    let (host, moved, _, vcx) = open(cx, true);
    shift(&host, vcx, 30.);
    assert_eq!(moved.get(), 30.);
}
