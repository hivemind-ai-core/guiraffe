//! `Layers` (#225): notifying one layer re-renders it alone, and the active
//! layer alone takes pointer and keyboard input.

use std::cell::Cell;
use std::rc::Rc;

use guiraffe_gpui::prelude::*;
use guiraffe_gpui::{
    Context, Entity, FocusHandle, Hsla, InputEvent as _, KeyDownEvent, Keystroke, Modifiers,
    MouseButton, MouseDownEvent, Render, TestAppContext, VisualTestContext, Window, div, point, px,
};
use guiraffe_layout::{LayerSlot, Layers, LayersState, layer_view};
use guiraffe_test::render::RenderCounter;

/// A layer: a full-size box that counts its renders, presses and keys.
struct Layer {
    renders: RenderCounter,
    presses: Rc<Cell<usize>>,
    keys: Rc<Cell<usize>>,
    focus: FocusHandle,
    tint: f32,
}

impl Render for Layer {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        let (presses, keys) = (self.presses.clone(), self.keys.clone());
        div()
            .id("layer")
            .track_focus(&self.focus)
            .size_full()
            .on_mouse_down(MouseButton::Left, move |_, _, _| {
                presses.set(presses.get() + 1)
            })
            .on_key_down(move |_, _, _| keys.set(keys.get() + 1))
            .child(div().w(px(20.)).h(px(20.)).bg(Hsla::red().alpha(self.tint)))
    }
}

struct Host {
    renders: RenderCounter,
    state: Entity<LayersState>,
    layers: [Entity<Layer>; 3],
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        let [underlay, content, overlay] = &self.layers;
        div().size_full().child(
            Layers::new(&self.state)
                .w(px(200.))
                .h(px(100.))
                .underlay(layer_view(underlay))
                .content(layer_view(content))
                .overlay(layer_view(overlay)),
        )
    }
}

struct Fixture {
    cx: VisualTestContext,
    state: Entity<LayersState>,
    layers: [Entity<Layer>; 3],
    renders: [RenderCounter; 3],
    presses: [Rc<Cell<usize>>; 3],
    keys: [Rc<Cell<usize>>; 3],
    host: RenderCounter,
}

fn fixture(cx: &mut TestAppContext) -> Fixture {
    cx.update(guiraffe_components::kit::init);
    cx.update(guiraffe_layout::init);
    let renders: [RenderCounter; 3] = Default::default();
    let presses: [Rc<Cell<usize>>; 3] = Default::default();
    let keys: [Rc<Cell<usize>>; 3] = Default::default();
    let layers = [0, 1, 2].map(|i| {
        let (renders, presses, keys) = (renders[i].clone(), presses[i].clone(), keys[i].clone());
        cx.new(|cx| Layer {
            renders,
            presses,
            keys,
            focus: cx.focus_handle(),
            tint: 0.5,
        })
    });
    let state = cx.update(LayersState::new);
    for (slot, layer) in LayerSlot::ALL.into_iter().zip(&layers) {
        let handle = cx.read(|cx| layer.read(cx).focus.clone());
        cx.update(|cx| state.update(cx, |state, _| state.set_layer_focus(slot, handle)));
    }
    let host = RenderCounter::new();
    let (_, vcx) = cx.add_window_view(|_, _| Host {
        renders: host.clone(),
        state: state.clone(),
        layers: layers.clone(),
    });
    let mut cx = vcx.clone();
    draw(&mut cx);
    draw(&mut cx);
    Fixture {
        cx,
        state,
        layers,
        renders,
        presses,
        keys,
        host,
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn press(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: point(px(50.), px(50.)),
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
    });
}

fn key(cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        window.dispatch_event(
            KeyDownEvent {
                keystroke: Keystroke::parse("x").unwrap_or_else(|_| unreachable!()),
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
    });
}

fn activate(f: &mut Fixture, slot: LayerSlot) {
    let state = f.state.clone();
    f.cx.update(|window, cx| {
        state.update(cx, |state, cx| state.set_active_layer(slot, window, cx))
    });
    draw(&mut f.cx);
}

fn counts(cells: &[Rc<Cell<usize>>; 3]) -> [usize; 3] {
    [cells[0].get(), cells[1].get(), cells[2].get()]
}

/// Notifying any one layer re-renders it alone: not the other two, not the
/// host, and the frame is spliced (one view built), drawing what a full
/// redraw draws. Covers every pair of layers.
#[guiraffe_gpui::test]
fn notifying_one_layer_re_renders_it_alone(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    for active in [LayerSlot::Content, LayerSlot::Overlay] {
        activate(&mut f, active);
        draw(&mut f.cx);
        for (index, layer) in f.layers.clone().iter().enumerate() {
            let before = f.renders.clone().map(|c| c.get());
            let host = f.host.get();
            let built = f.cx.update(|window, cx| {
                layer.update(cx, |layer, cx| {
                    layer.tint = 0.1 * index as f32 + 0.2;
                    cx.notify();
                });
                window.reset_layout_stats();
                window.draw(cx).clear(cx);
                window.layout_stats().views_built
            });
            for (other, counter) in f.renders.iter().enumerate() {
                assert_eq!(
                    counter.get(),
                    before[other] + usize::from(other == index),
                    "layer {other} after notifying layer {index} ({active:?} active)"
                );
            }
            assert_eq!(f.host.get(), host, "the host re-rendered");
            assert_eq!(built, 1, "only the notified layer is built");
            let spliced =
                f.cx.update(|window, _| format!("{:?}", window.painted_quads()));
            let full = f.cx.update(|window, cx| {
                window.set_view_retention(false);
                window.draw(cx).clear(cx);
                let quads = format!("{:?}", window.painted_quads());
                window.set_view_retention(true);
                window.draw(cx).clear(cx);
                quads
            });
            assert_eq!(spliced, full, "the splice draws what a full redraw draws");
        }
    }
}

/// Informational mode: the content takes the press under the overlay; in
/// editing mode the overlay does and the content does not. The underlay
/// takes none either way.
#[guiraffe_gpui::test]
fn the_active_layer_alone_takes_the_pointer(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    press(&mut f.cx);
    assert_eq!(counts(&f.presses), [0, 1, 0], "content active");

    activate(&mut f, LayerSlot::Overlay);
    press(&mut f.cx);
    assert_eq!(counts(&f.presses), [0, 1, 1], "overlay active");

    activate(&mut f, LayerSlot::Underlay);
    press(&mut f.cx);
    assert_eq!(counts(&f.presses), [1, 1, 1], "underlay active");

    activate(&mut f, LayerSlot::Content);
    press(&mut f.cx);
    assert_eq!(counts(&f.presses), [1, 2, 1], "content active again");
}

/// A passive layer may take the pointer too, without the focus.
#[guiraffe_gpui::test]
fn a_passive_layer_can_be_let_take_the_pointer(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    let state = f.state.clone();
    f.cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            state.set_receives_input(LayerSlot::Overlay, true, cx)
        })
    });
    draw(&mut f.cx);
    press(&mut f.cx);
    assert_eq!(counts(&f.presses), [0, 1, 1]);
}

/// Focus follows the active layer, so keys reach it alone; an inactive
/// layer's focus handle is no tab stop.
#[guiraffe_gpui::test]
fn focus_and_keys_follow_the_active_layer(cx: &mut TestAppContext) {
    let mut f = fixture(cx);
    activate(&mut f, LayerSlot::Content);
    activate(&mut f, LayerSlot::Overlay);
    let overlay_focus = f.cx.read(|cx| f.layers[2].read(cx).focus.clone());
    assert!(f.cx.update(|window, _| overlay_focus.is_focused(window)));
    key(&mut f.cx);
    assert_eq!(counts(&f.keys), [0, 0, 1], "overlay active");

    activate(&mut f, LayerSlot::Content);
    key(&mut f.cx);
    assert_eq!(counts(&f.keys), [0, 1, 1], "content active");

    // Tab from the content stays in it: the other layers are no tab stops.
    f.cx.update(|window, cx| {
        window.focus_next(cx);
        window.draw(cx).clear(cx);
    });
    let content_focus = f.cx.read(|cx| f.layers[1].read(cx).focus.clone());
    assert!(f.cx.update(|window, _| content_focus.is_focused(window)));
}
