//! A control's bus paths belong to it: a card rebuilt with an XY pad and a knob at the same
//! paths registers them again without a panic or manual cleanup, the bus resolves to the
//! new controls, a dropped pad releases its axis paths, and `ActionBus::release` ends them
//! while the host keeps the entity.
use guiraffe_components::controls::*;
use guiraffe_core::protocol::{ActionBus, ActionError, ControlId, Observe};
use guiraffe_gpui::{
    App, Context, Entity, IntoElement, ParentElement, Render, TestAppContext, Window, div,
};

/// A card holding the controls it built last.
struct Card {
    pad: Entity<XyPadControl>,
    knob: Entity<ValueControl>,
}

impl Card {
    fn build(round: u32, window: &mut Window, cx: &mut App) -> Self {
        let v = f64::from(round % 10) / 10.0;
        Self {
            pad: XyPadControl::new()
                .value(v, v)
                .path("card/pad")
                .build(window, cx),
            knob: ValueControl::new()
                .value(v)
                .path("card/knob")
                .build(window, cx),
        }
    }
}

impl Render for Card {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(self.pad.clone()).child(self.knob.clone())
    }
}

fn value_at(path: &str, window: &Window, cx: &App) -> Result<Option<String>, ActionError> {
    let id = ControlId::lookup(path, cx).ok_or(ActionError::UnknownTarget)?;
    ActionBus::query_in(id, window, cx).map(|s| s.value.map(|v| format!("{v:?}")))
}

#[guiraffe_gpui::test]
fn a_rebuilt_card_takes_its_paths_over(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let (card, vcx) = cx.add_window_view(|window, cx| Card::build(0, window, cx));
    for round in 1..50 {
        // The old controls are still alive while the new ones register, as when a host
        // rebuilds a card in render; they go when the update ends.
        let old = vcx.update(|window, cx| {
            let old = card.read(cx).pad.downgrade();
            let next = Card::build(round, window, cx);
            card.update(cx, |card, cx| {
                *card = next;
                cx.notify();
            });
            old
        });
        // The next frame replaces the one holding the old controls; the duplicate check
        // runs after it and finds them gone.
        vcx.run_until_parked();
        vcx.update(|window, cx| window.simulate_next_frame(cx));
        assert!(old.upgrade().is_none(), "the old pad outlived the frame");
        vcx.update(|window, cx| {
            let card = card.read(cx);
            let (pad, knob) = (card.pad.read(cx), card.knob.read(cx));
            assert_eq!(pad.control_id(), ControlId::lookup("card/pad", cx));
            assert_eq!(pad.axis_id(XyAxis::X), ControlId::lookup("card/pad/x", cx));
            assert_eq!(knob.control_id(), ControlId::lookup("card/knob", cx));
            // The bus answers with the new controls' values.
            assert_eq!(
                value_at("card/pad", window, cx),
                Ok(pad.snapshot(cx).value.map(|v| format!("{v:?}")))
            );
            assert_eq!(
                value_at("card/knob", window, cx),
                Ok(knob.snapshot(cx).value.map(|v| format!("{v:?}")))
            );
            assert!(value_at("card/pad/y", window, cx).is_ok());
            assert_eq!(ActionBus::controls_in(window, cx).count(), 4);
        });
    }
}

#[guiraffe_gpui::test]
fn a_dropped_pad_releases_its_axis_paths(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let (_, vcx) = cx.add_window_view(|_, _| guiraffe_gpui::Empty);
    let pad = vcx.update(|window, cx| XyPadControl::new().path("solo/pad").build(window, cx));
    vcx.update(|window, cx| assert_eq!(ActionBus::controls_in(window, cx).count(), 3));
    drop(pad);
    // Entities are released when an update ends.
    vcx.update(|_, _| {});
    vcx.update(|window, cx| {
        assert_eq!(ActionBus::controls_in(window, cx).count(), 0);
        assert_eq!(
            value_at("solo/pad/x", window, cx),
            Err(ActionError::UnknownTarget)
        );
    });
}

#[guiraffe_gpui::test]
fn release_ends_a_kept_pads_paths(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let (_, vcx) = cx.add_window_view(|_, _| guiraffe_gpui::Empty);
    let pad = vcx.update(|window, cx| XyPadControl::new().path("kept/pad").build(window, cx));
    vcx.update(|window, cx| {
        assert_eq!(ActionBus::release(&pad, cx), 3);
        assert_eq!(ActionBus::controls_in(window, cx).count(), 0);
        // The paths are free for another control while the pad lives on.
        let _other = XyPadControl::new().path("kept/pad").build(window, cx);
        assert_eq!(ActionBus::controls_in(window, cx).count(), 3);
    });
    drop(pad);
}

#[guiraffe_gpui::test]
fn a_pad_without_derived_axes_registers_alone(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let (_, vcx) = cx.add_window_view(|_, _| guiraffe_gpui::Empty);
    vcx.update(|window, cx| {
        let pad = XyPadControl::new()
            .path("whole/pad")
            .derived_axes(false)
            .build(window, cx);
        assert_eq!(pad.read(cx).axis_id(XyAxis::X), None);
        assert_eq!(ActionBus::controls_in(window, cx).count(), 1);
        assert_eq!(ControlId::lookup("whole/pad/x", cx), None);
    });
}

#[guiraffe_gpui::test]
#[should_panic(expected = "duplicate control card/knob")]
fn two_live_knobs_on_one_path_are_a_duplicate(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let (_, vcx) = cx.add_window_view(|_, _| guiraffe_gpui::Empty);
    let _kept = vcx.update(|window, cx| {
        let a = ValueControl::new().path("card/knob").build(window, cx);
        let b = ValueControl::new().path("card/knob").build(window, cx);
        (a, b)
    });
    vcx.update(|window, cx| window.simulate_next_frame(cx));
}
