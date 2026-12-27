//! `LiveText`: a change of content repaints the text alone, with nothing laid out and no host
//! render, and what it paints is what an ordinary text element in the same style draws.
use std::{cell::Cell, rc::Rc};

use guiraffe_components::LiveText;
use guiraffe_core::live::{LiveCell, LivePublisher};
use guiraffe_gpui::{
    AnyWindowHandle, App, AppContext, Context, HeadlessAppContext, IntoElement, ParentElement,
    Render, Styled, TextAlign, Window, div, px, red, size,
};
use guiraffe_layout::{LiveHandle, live_layer};

enum Shown {
    Live(LiveHandle<LiveText<f64>>),
    Plain(&'static str, TextAlign),
}

struct Host(Shown, Rc<Cell<usize>>);
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.1.set(self.1.get() + 1);
        let place = div().w(px(120.)).h(px(40.));
        // The style is inherited: the text says nothing about it.
        div()
            .p(px(10.))
            .text_size(px(20.))
            .text_color(red())
            .child(match &self.0 {
                Shown::Live(layer) => place.child(layer),
                Shown::Plain(text, align) => {
                    let place = place.flex().items_center();
                    match align {
                        TextAlign::Left => place,
                        TextAlign::Center => place.justify_center(),
                        TextAlign::Right => place.justify_end(),
                    }
                    .child(*text)
                }
            })
    }
}

/// Real fonts: the test platform's text system draws no glyphs.
fn headless() -> HeadlessAppContext {
    HeadlessAppContext::new(guiraffe_gpui::platform::current_platform(true).text_system())
}

fn open(
    cx: &mut HeadlessAppContext,
    build: impl FnOnce(&mut Window, &mut App) -> Host,
) -> AnyWindowHandle {
    let window = cx
        .open_window(size(px(300.), px(100.)), |window, cx| {
            let host = build(window, cx);
            cx.new(|_| host)
        })
        .expect("window");
    cx.run_until_parked();
    window.into()
}

fn painted(cx: &mut HeadlessAppContext, window: AnyWindowHandle) -> Vec<String> {
    cx.update_window(window, |_, window, _| window.painted_primitives())
        .expect("window")
}

fn frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| {
        window.simulate_next_frame(cx);
        LivePublisher::publish(cx);
    })
    .expect("window");
    cx.run_until_parked();
}

fn plain(text: &'static str, align: TextAlign) -> Vec<String> {
    let mut cx = headless();
    let window = open(&mut cx, |_, _| {
        Host(Shown::Plain(text, align), Rc::default())
    });
    painted(&mut cx, window)
}

#[test]
fn a_change_repaints_the_text_alone_as_ordinary_text_would_look() {
    for align in [TextAlign::Left, TextAlign::Center, TextAlign::Right] {
        let (before, after) = (plain("1.50 s", align), plain("12.25 s", align));
        assert_ne!(before, after);

        let (renders, formats) = (Rc::<Cell<usize>>::default(), Rc::<Cell<usize>>::default());
        let (r, n) = (renders.clone(), formats.clone());
        let mut made = None;
        let mut cx = headless();
        let window = open(&mut cx, |window, cx| {
            LivePublisher::attach(window, cx);
            let cell = LiveCell::new(1.5, cx);
            let text = LiveText::new(&cell, move |s| {
                n.set(n.get() + 1);
                format!("{s:.2} s").into()
            })
            .align(align);
            let layer = live_layer(text, cx);
            made = Some((cell, layer.clone()));
            Host(Shown::Live(layer), r)
        });
        frame(&mut cx, window);
        let (cell, layer) = made.expect("made");
        assert_eq!(painted(&mut cx, window), before, "{align:?}");

        let (hosts, written) = (renders.get(), formats.get());
        cx.update_window(window, |_, window, _| window.reset_layout_stats())
            .expect("window");
        cell.set(12.25);
        frame(&mut cx, window);
        let stats = cx
            .update_window(window, |_, window, _| window.layout_stats())
            .expect("window");
        assert_eq!(
            (stats.views_built, stats.nodes_created, stats.style_writes),
            (1, 0, 0),
            "content only: {stats:?}"
        );
        assert_eq!(renders.get(), hosts, "the host never renders");
        assert_eq!(formats.get(), written + 1, "written once per change");
        assert_eq!(
            painted(&mut cx, window),
            after,
            "{align:?}: repainted alone it keeps the inherited style"
        );
        assert_eq!(layer.read(|text| text.text().clone()), "12.25 s");
    }
}
