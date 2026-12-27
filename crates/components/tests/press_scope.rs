//! Local pointer changes must leave unrelated cached content alone.
use guiraffe_components::{
    button::Button,
    hover_card::HoverCard,
    select::{Select, SelectState},
};
use guiraffe_gpui::test::TestWindowExt;
use guiraffe_gpui::{
    Context, Entity, MouseButton, StyleRefinement, TestAppContext, Window, div, point, prelude::*,
    px,
};
use std::{cell::Cell, rc::Rc};

struct Count(Rc<Cell<usize>>);
impl Render for Count {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.set(self.0.get() + 1);
        div().size_full().child("Unrelated")
    }
}
struct Controls(Entity<SelectState>, Rc<Cell<usize>>);
impl Render for Controls {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let clicks = self.1.clone();
        let details = clicks.clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div().h(px(64.)).child(
                    Button::new("save")
                        .label("Save")
                        .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
                ),
            )
            .child(
                div().h(px(64.)).child(
                    HoverCard::new("details")
                        .trigger(
                            div()
                                .id("help")
                                .w(px(100.))
                                .h(px(36.))
                                .on_click(move |_, _, _| details.set(details.get() + 1))
                                .child("Details"),
                        )
                        .content(|_, _, _| div().child("More")),
                ),
            )
            .child(div().h(px(48.)).child(Select::new(&self.0).w(px(150.))))
    }
}
struct Page(Entity<Controls>, Entity<Count>);
impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let style = StyleRefinement::default().w(px(180.)).h(px(240.));
        div()
            .size_full()
            .flex()
            .child(self.0.clone().cached(style.clone()))
            .child(self.1.clone().cached(style))
    }
}
#[guiraffe_gpui::test]
fn controls_leave_the_cached_sibling_alone(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let counts = Rc::new(Cell::new(0));
    let clicks = Rc::new(Cell::new(0));
    let (page, cx) = cx.add_window_view(|w, cx| {
        let select = SelectState::builder().options(["One", "Two"]).build(w, cx);
        Page(
            cx.new(|_| Controls(select, clicks.clone())),
            cx.new(|_| Count(counts.clone())),
        )
    });
    cx.simulate_mouse_move(point(px(300.), px(300.)), None, Default::default());
    let start = counts.get();
    let select = cx.update(|w, _| w.find("input").bounds().center());
    assert!(start > 0);
    for (name, at, expected) in [
        ("button", point(px(20.), px(12.)), 1),
        ("hover card", point(px(20.), px(76.)), 2),
        ("select", select, 2),
    ] {
        cx.simulate_mouse_move(at, None, Default::default());
        assert_eq!(counts.get(), start, "hovering {name}");
        cx.simulate_mouse_down(at, MouseButton::Left, Default::default());
        assert_eq!(counts.get(), start, "pressing {name}");
        cx.simulate_mouse_up(at, MouseButton::Left, Default::default());
        assert_eq!(counts.get(), start, "releasing {name}");
        assert_eq!(clicks.get(), expected, "click handler for {name}");
    }
    assert!(cx.update(|_, cx| page.read(cx).0.read(cx).0.read(cx).is_open()));
}

#[guiraffe_gpui::test]
fn unchanged_fields_leave_retained_readers_alone(cx: &mut TestAppContext) {
    use guiraffe_components::SegmentedControl;
    struct Reader(
        Entity<SelectState>,
        Entity<SegmentedControl>,
        Rc<Cell<usize>>,
    );
    impl Render for Reader {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.2.set(self.2.get() + 1);
            let open = self.0.read(cx).is_open();
            let index = self.1.read(cx).selected_index(cx);
            div().child(format!("{open} {index:?}"))
        }
    }
    struct Fields(Entity<Reader>);
    impl Render for Fields {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let reader = self.0.read(cx);
            div()
                .size_full()
                .child(div().h(px(48.)).child(Select::new(&reader.0).w(px(150.))))
                .child(reader.1.clone())
                .child(self.0.clone())
        }
    }
    cx.update(guiraffe_components::init);
    let renders = Rc::new(Cell::new(0));
    let (fields, cx) = cx.add_window_view(|w, cx| {
        let select = SelectState::builder().options(["One", "Two"]).build(w, cx);
        let segments = SegmentedControl::new(["A", "B"], cx);
        Fields(cx.new(|_| Reader(select, segments, renders.clone())))
    });
    let redraw = |cx: &mut guiraffe_gpui::VisualTestContext| {
        fields.update(cx, |_, cx| cx.notify());
        cx.update(|w, cx| w.draw(cx).clear(cx));
        cx.run_until_parked();
    };
    for _ in 0..3 {
        redraw(cx);
    }
    let before = renders.get();
    assert!(before > 0);
    for _ in 0..3 {
        redraw(cx);
    }
    assert_eq!(renders.get(), before);
}
