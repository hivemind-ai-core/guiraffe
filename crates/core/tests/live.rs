//! Live values (#244): what the publisher notifies, from which threads, and
//! when it runs on its own.

use guiraffe_core::live::{LiveCell, LivePublisher, LivePulse, LiveRing, PulseFrame};
use guiraffe_gpui::prelude::*;
use guiraffe_gpui::{
    App, AppContext, Context, Entity, IntoElement, Render, TestAppContext, Window, div,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// A view that counts its renders.
struct Reader {
    renders: Rc<Cell<usize>>,
}

impl Render for Reader {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div()
    }
}

/// An entity and how many times it was notified.
fn reader(cx: &mut TestAppContext) -> (Entity<Reader>, Rc<Cell<usize>>) {
    let notified = Rc::new(Cell::new(0));
    let entity = cx.update(|cx| {
        let entity = cx.new(|_| Reader {
            renders: Rc::new(Cell::new(0)),
        });
        let n = notified.clone();
        cx.observe(&entity, move |_, _| n.set(n.get() + 1)).detach();
        entity
    });
    (entity, notified)
}

fn publish(cx: &mut TestAppContext) -> usize {
    let n = cx.update(LivePublisher::publish);
    cx.run_until_parked();
    n
}

#[guiraffe_gpui::test]
fn publish_notifies_only_the_readers_of_changed_cells(cx: &mut TestAppContext) {
    let (a, a_n) = reader(cx);
    let (b, b_n) = reader(cx);
    let (x, y) = cx.update(|cx| {
        let x = LiveCell::new(0.0f32, cx);
        let y = LiveCell::new(Some(3usize), cx);
        x.watch(a.entity_id(), cx);
        y.watch(b.entity_id(), cx);
        (x, y)
    });
    assert_eq!(publish(cx), 0, "nothing written");

    x.set(0.5);
    assert_eq!(publish(cx), 1);
    assert_eq!((a_n.get(), b_n.get()), (1, 0));

    x.set(0.5);
    y.set(Some(3));
    assert_eq!(publish(cx), 0, "equal values do not dirty");

    y.set(None);
    assert_eq!(publish(cx), 1);
    assert_eq!((a_n.get(), b_n.get()), (1, 1));
    assert_eq!(y.get(), None);

    // Many writes in one frame: one notify.
    for i in 0..100 {
        x.set(i as f32);
    }
    assert_eq!(publish(cx), 1);
    assert_eq!(a_n.get(), 2);
}

#[guiraffe_gpui::test]
fn one_reader_of_many_cells_is_notified_once(cx: &mut TestAppContext) {
    let (owner, n) = reader(cx);
    let cells: Vec<_> = cx.update(|cx| {
        (0..300)
            .map(|_| {
                let c = LiveCell::new(0u32, cx);
                c.watch(owner.entity_id(), cx);
                c
            })
            .collect()
    });
    for c in &cells[..50] {
        c.set(7);
    }
    assert_eq!(publish(cx), 1);
    assert_eq!(n.get(), 1);
}

#[guiraffe_gpui::test]
fn writes_from_another_thread_are_published(cx: &mut TestAppContext) {
    let (view, n) = reader(cx);
    let (cell, ring) = cx.update(|cx| {
        let cell = LiveCell::new(0.0f64, cx);
        let ring = LiveRing::<f32>::new(8, cx);
        cell.watch(view.entity_id(), cx);
        ring.watch(view.entity_id(), cx);
        (cell, ring)
    });
    let (c, r) = (cell.clone(), ring.clone());
    std::thread::spawn(move || {
        c.set(42.0);
        r.push_slice(&[1.0, 2.0, 3.0]);
    })
    .join()
    .expect("writer");
    assert_eq!(publish(cx), 1);
    assert_eq!(n.get(), 1);
    assert_eq!(cell.get(), 42.0);
    let mut out = Vec::new();
    ring.latest_into(2, &mut out);
    assert_eq!(out, vec![2.0, 3.0]);
}

#[guiraffe_gpui::test]
fn a_pulse_inside_one_frame_shows_for_one_frame(cx: &mut TestAppContext) {
    let (view, n) = reader(cx);
    let pulse = cx.update(|cx| {
        let p = LivePulse::new(cx);
        p.watch(view.entity_id(), cx);
        p
    });
    let p = pulse.clone();
    std::thread::spawn(move || {
        p.set_held(true);
        p.set_held(false);
    })
    .join()
    .expect("writer");
    publish(cx);
    assert_eq!(
        pulse.frame(),
        PulseFrame {
            lit: true,
            held: false,
            count: 1
        }
    );
    assert_eq!(n.get(), 1);
    publish(cx);
    assert_eq!(pulse.frame(), PulseFrame::default(), "released next frame");
    assert_eq!(n.get(), 2);
    assert_eq!(publish(cx), 0, "then quiet");
    assert_eq!(n.get(), 2);

    // A held gate stays lit without repainting every frame.
    pulse.set_held(true);
    publish(cx);
    publish(cx);
    assert_eq!(
        pulse.frame(),
        PulseFrame {
            lit: true,
            held: true,
            count: 0
        }
    );
    let before = n.get();
    assert_eq!(publish(cx), 0);
    assert_eq!(n.get(), before);
}

#[guiraffe_gpui::test]
fn a_held_pulse_stays_lit_for_its_hold(cx: &mut TestAppContext) {
    let pulse = cx.update(|cx| LivePulse::new(cx).with_hold(Duration::from_millis(80)));
    pulse.fire();
    publish(cx);
    assert!(pulse.frame().lit);
    cx.executor().advance_clock(Duration::from_millis(40));
    publish(cx);
    assert!(pulse.frame().lit, "inside the hold");
    cx.executor().advance_clock(Duration::from_millis(60));
    publish(cx);
    assert!(!pulse.frame().lit, "after the hold");
}

/// A window whose root shows one reader.
struct Root {
    reader: Entity<Reader>,
    renders: Rc<Cell<usize>>,
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div().child(self.reader.clone())
    }
}

#[guiraffe_gpui::test]
fn an_attached_publisher_runs_each_frame_then_sleeps_then_wakes(cx: &mut TestAppContext) {
    let reader_renders = Rc::new(Cell::new(0));
    let root_renders = Rc::new(Cell::new(0));
    let (rr, ro) = (reader_renders.clone(), root_renders.clone());
    let cell = cx.update(|cx| LiveCell::new(0i64, cx));
    let c = cell.clone();
    let window = cx.add_window(move |window, cx| {
        LivePublisher::attach(window, cx);
        let reader = cx.new(|_| Reader { renders: rr });
        c.watch(reader.entity_id(), cx);
        Root {
            reader,
            renders: ro,
        }
    });
    cx.update(|cx| LivePublisher::set_linger(Duration::from_millis(100), cx));
    let frame = |cx: &mut TestAppContext| {
        window
            .update(cx, |_, window, cx| {
                window.run_frame_observers(cx);
                window.draw(cx).clear(cx);
                window.frames_requested()
            })
            .expect("frame")
    };
    frame(cx);
    let (reader0, root0) = (reader_renders.get(), root_renders.get());

    cell.set(5);
    assert!(frame(cx), "hot while writing");
    assert_eq!(reader_renders.get(), reader0 + 1, "the reader repaints");
    assert_eq!(root_renders.get(), root0, "the root does not");

    // No writes for longer than the linger: the window may sleep.
    cx.executor().advance_clock(Duration::from_millis(150));
    assert!(!frame(cx), "idle after the linger");
    assert!(!cx.update(LivePublisher::is_hot));

    // A write while idle is found by the idle poll.
    cell.set(6);
    cx.executor().advance_clock(Duration::from_millis(60));
    cx.run_until_parked();
    assert!(cx.update(LivePublisher::is_hot), "the idle poll woke it");
    frame(cx);
    assert_eq!(reader_renders.get(), reader0 + 2);
    assert_eq!(root_renders.get(), root0);

    // And a waker wakes it at once (from a non-real-time thread).
    cx.update(|cx| LivePublisher::set_idle_poll(None, cx));
    cx.executor().advance_clock(Duration::from_millis(150));
    frame(cx);
    assert!(!cx.update(LivePublisher::is_hot));
    let waker = cx.update(LivePublisher::waker);
    let c = cell.clone();
    std::thread::spawn(move || {
        c.set(7);
        waker.wake();
    })
    .join()
    .expect("writer");
    cx.run_until_parked();
    assert!(cx.update(LivePublisher::is_hot), "woken");
    frame(cx);
    assert_eq!(reader_renders.get(), reader0 + 3);
    let stats = cx.update(LivePublisher::stats);
    assert!(stats.dirty_frames >= 3, "{stats:?}");
}

#[guiraffe_gpui::test]
fn dropped_cells_are_freed_and_their_ids_reused(cx: &mut TestAppContext) {
    let (view, n) = reader(cx);
    cx.update(|cx: &mut App| {
        for _ in 0..200 {
            let c = LiveCell::new(1u8, cx);
            c.watch(view.entity_id(), cx);
        }
    });
    let cell = cx.update(|cx| LiveCell::new(0u8, cx));
    cell.set(1);
    assert_eq!(publish(cx), 0, "the new cell has no reader");
    assert_eq!(n.get(), 0, "the dropped cells' reader is gone with them");
}
