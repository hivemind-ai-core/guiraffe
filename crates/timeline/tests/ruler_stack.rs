//! A stack of ruler rows on one time viewport (sections, loop and time selection, bars with
//! the playhead): each row's gestures follow its layers, and playhead moves render no row.
use guiraffe_core::live::{LiveCell, LivePublisher};
use guiraffe_geometry::axis::{Axis, TimeFormat};
use guiraffe_gpui::{
    Context, Entity, IntoElement, MouseButton, ParentElement, Render, Styled, TestAppContext,
    VisualTestContext, Window, div, point, px,
};
use guiraffe_state::Store;
use guiraffe_timeline::ruler_model::*;
use guiraffe_timeline::*;
use std::{cell::Cell, rc::Rc};

struct Stack(Vec<Entity<TimeRuler>>);
impl Render for Stack {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(800.))
            .flex()
            .flex_col()
            .children(self.0.iter().cloned())
    }
}

const STYLES: [RulerStyle; 3] = [RulerStyle::SECTIONS, RulerStyle::LOOP, RulerStyle::BARS];

/// The rows, their store, the shared playhead and the window.
fn mount(
    cx: &mut TestAppContext,
) -> (
    Vec<Entity<TimeRuler>>,
    Store<RulerModel>,
    LiveCell<f64>,
    &mut VisualTestContext,
) {
    cx.update(|cx| {
        guiraffe_components::init(cx);
        guiraffe_core::apply(Default::default(), cx);
    });
    let store = cx.update(|cx| {
        let mut model = RulerModel::new(0.0..16., TimeFormat::Seconds);
        for (id, name, time) in [(1, "Intro", 0.), (2, "Verse", 4.), (3, "Chorus", 8.)] {
            model.apply(RulerAction::AddLocator {
                id: LocatorId(id),
                name: SharedString::from(name),
                time,
            });
        }
        ruler_store(model, 8, cx)
    });
    let playhead = cx.update(|cx| LiveCell::new(0.0, cx));
    let mut rows = Vec::new();
    let (_, vcx) = cx.add_window_view(|window, cx| {
        LivePublisher::attach(window, cx);
        // One viewport: every row takes the same transform.
        let t = Axis::new(0., 16., 800.).transform();
        for style in STYLES {
            let row = TimeRuler::new(store.clone(), Axis::new(0., 1., 800.), cx);
            row.update(cx, |r, cx| {
                r.set_style(style, cx);
                r.set_transform(t, cx);
                r.set_playhead_cell(playhead.clone(), cx);
            });
            rows.push(row);
        }
        Stack(rows.clone())
    });
    vcx.run_until_parked();
    (rows, store, playhead, vcx)
}

use guiraffe_gpui::SharedString;

/// Row tops: sections at 0, loop at 20, bars at 40.
fn at(row: usize, x: f32, dy: f32) -> guiraffe_gpui::Point<guiraffe_gpui::Pixels> {
    let top: f32 = STYLES[..row].iter().map(|s| s.height).sum();
    point(px(x), px(top + dy))
}

fn drag(
    vcx: &mut VisualTestContext,
    a: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
    b: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
) {
    vcx.simulate_mouse_move(a, None, Default::default());
    vcx.simulate_mouse_down(a, MouseButton::Left, Default::default());
    vcx.simulate_mouse_move(b, Some(MouseButton::Left), Default::default());
    vcx.simulate_mouse_up(b, MouseButton::Left, Default::default());
    vcx.run_until_parked();
}

#[guiraffe_gpui::test]
fn each_row_edits_only_its_own_layers(cx: &mut TestAppContext) {
    let (rows, store, _, vcx) = mount(cx);
    let selections = Rc::new(std::cell::RefCell::new(Vec::new()));
    let log = selections.clone();
    let _sub = vcx.update(|_, cx| {
        cx.subscribe(&rows[1], move |_, e: &TimeSelectionEvent, _| {
            log.borrow_mut().push(e.range.clone())
        })
    });

    // Sections: dragging the Verse block (4 s .. 8 s) moves its locator by 1 s (50 px).
    drag(vcx, at(0, 250., 10.), at(0, 300., 10.));
    vcx.update(|_, cx| {
        let m = store.state(cx);
        assert_eq!(m.locators[&LocatorId(2)].time, 5.);
        assert_eq!(m.loop_range, None, "the sections row makes no loop");
    });

    // Loop row, top half: a drag makes a loop.
    drag(vcx, at(1, 100., 4.), at(1, 200., 4.));
    vcx.update(|_, cx| assert_eq!(store.state(cx).loop_range, Some(2.0..4.0)));
    assert!(selections.borrow().is_empty());

    // Loop row, bottom half: a drag makes a time selection, reported as an event.
    drag(vcx, at(1, 400., 15.), at(1, 500., 15.));
    vcx.update(|_, cx| {
        assert_eq!(store.state(cx).loop_range, Some(2.0..4.0), "the loop stays");
        assert_eq!(rows[1].read(cx).selection(), Some(&(8.0..10.0)));
    });
    assert_eq!(selections.borrow().as_slice(), [Some(8.0..10.0)]);
    // Its right edge resizes it.
    drag(vcx, at(1, 500., 15.), at(1, 600., 15.));
    vcx.update(|_, cx| assert_eq!(rows[1].read(cx).selection(), Some(&(8.0..12.0))));
    // A click in the selection lane clears it; the loop row does not seek.
    vcx.simulate_click(at(1, 700., 15.), Default::default());
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert_eq!(rows[1].read(cx).selection(), None);
        assert_eq!(store.state(cx).playhead(), 0.);
    });

    // Bars: a drag makes no loop and moves no locator; a click seeks.
    drag(vcx, at(2, 600., 12.), at(2, 700., 12.));
    vcx.update(|_, cx| assert_eq!(store.state(cx).loop_range, Some(2.0..4.0)));
    vcx.simulate_click(at(2, 300., 12.), Default::default());
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert_eq!(store.state(cx).playhead(), 6.);
        assert_eq!(
            rows[2].read(cx).playhead_cell().get(),
            6.,
            "the seek reaches the live playhead"
        );
    });

    // A section click jumps to the section's start.
    vcx.simulate_click(at(0, 500., 10.), Default::default());
    vcx.run_until_parked();
    vcx.update(|_, cx| assert_eq!(store.state(cx).playhead(), 8.));
}

#[guiraffe_gpui::test]
fn playhead_moves_render_no_ruler_row(cx: &mut TestAppContext) {
    let (rows, _, playhead, vcx) = mount(cx);
    let notified = Rc::new(Cell::new(0));
    let _subs: Vec<_> = vcx.update(|_, cx| {
        rows.iter()
            .map(|row| {
                let n = notified.clone();
                cx.observe(row, move |_, _| n.set(n.get() + 1))
            })
            .collect()
    });
    for k in 1..=30 {
        playhead.set(f64::from(k) * 0.25);
        vcx.update(|window, cx| {
            LivePublisher::publish(cx);
            window.draw(cx).clear(cx);
        });
    }
    vcx.run_until_parked();
    assert_eq!(
        notified.get(),
        0,
        "no ruler row was notified by the playhead"
    );
    vcx.update(|_, cx| {
        for row in &rows {
            assert_eq!(row.read(cx).playhead_cell().get(), 7.5);
        }
    });
}

#[guiraffe_gpui::test]
fn a_seek_back_to_the_last_seek_moves_the_shared_playhead_once(cx: &mut TestAppContext) {
    use guiraffe_core::protocol::{ActionBus, Source};
    let (rows, store, playhead, vcx) = mount(cx);
    let bars = rows[2].clone();
    let id = vcx.update(|window, cx| TimeRuler::register(&bars, "bars", window, cx));
    vcx.run_until_parked();
    type Seek<'a> = Box<dyn Fn(&mut VisualTestContext) + 'a>;
    let seeks: [(&str, Seek); 3] = [
        (
            "store",
            Box::new(|vcx| vcx.update(|_, cx| store.dispatch(SetRuler(RulerAction::Seek(2.)), cx))),
        ),
        (
            "bus",
            Box::new(|vcx| {
                vcx.update(|window, cx| {
                    let seek = RulerAction::Seek(2.).to_action();
                    ActionBus::dispatch_in(id, &seek, Source::Script, window, cx).expect("sought")
                });
            }),
        ),
        (
            "pointer",
            Box::new(|vcx| vcx.simulate_click(at(2, 100., 12.), Default::default())),
        ),
    ];
    let undo = vcx.update(|_, cx| store.can_undo(cx));
    for (path, seek) in seeks {
        playhead.set(0.5);
        seek(vcx);
        vcx.run_until_parked();
        assert_eq!(playhead.get(), 2., "{path}");
        playhead.set(5.);
        let version = playhead.version();
        seek(vcx);
        vcx.run_until_parked();
        assert_eq!(playhead.get(), 2., "{path}: back to the last seek");
        assert_eq!(
            playhead.version(),
            version + 1,
            "{path}: three rows, one write"
        );
    }
    assert_eq!(vcx.update(|_, cx| store.can_undo(cx)), undo, "no undo step");

    // Rows that render, other edits and their undo leave playback alone.
    playhead.set(5.);
    let version = playhead.version();
    vcx.update(|_, cx| {
        store.dispatch(SetRuler(RulerAction::SetRange { range: 1.0..3. }), cx);
        store.dispatch(guiraffe_state::UndoEvent, cx);
        for row in &rows {
            row.update(cx, |_, cx| cx.notify());
        }
    });
    vcx.run_until_parked();
    assert_eq!(playhead.version(), version);

    // New bounds clamp a resting playhead with the store's, not a playing one.
    let bounds = |vcx: &mut VisualTestContext, end: f64| {
        vcx.update(|_, cx| {
            store.dispatch(SetRuler(RulerAction::SetBounds { range: 0.0..end }), cx)
        });
        vcx.run_until_parked();
    };
    bounds(vcx, 1.5);
    assert_eq!(playhead.get(), 5., "playing on");
    bounds(vcx, 16.);
    vcx.update(|_, cx| store.dispatch(SetRuler(RulerAction::Seek(9.)), cx));
    bounds(vcx, 8.);
    assert_eq!(playhead.get(), 8., "at rest, clamped");
}
