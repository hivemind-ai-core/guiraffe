//! `PaintContext`: what a painter paints through it is what the window's own calls paint, and it
//! hands on the bounds, theme and time a painter needs.
use guiraffe_core::{GuiraffeTheme, PaintContext, apply};
use guiraffe_gpui::{
    App, Bounds, ContentMask, Context, IntoElement, Pixels, Render, Styled, TestAppContext, Window,
    canvas, div, fill, point, prelude::*, px, red, size,
};

type Paint = fn(Bounds<Pixels>, &mut Window, &mut App);

struct Host(Paint);
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let paint = self.0;
        div().p(px(10.)).child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| paint(bounds, window, cx),
            )
            .w(px(100.))
            .h(px(60.)),
        )
    }
}

fn painted(cx: &mut TestAppContext, paint: Paint) -> Vec<String> {
    cx.update(|cx| apply(GuiraffeTheme::default(), cx));
    let (_, vcx) = cx.add_window_view(|_, _| Host(paint));
    vcx.run_until_parked();
    vcx.update(|window, _| window.painted_primitives())
}

fn part(b: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::new(b.origin + point(px(5.), px(5.)), size(px(200.), px(20.)))
}

#[guiraffe_gpui::test]
fn painting_through_the_context_is_painting_in_the_window(cx: &mut TestAppContext) {
    let direct = painted(cx, |bounds, window, _| {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.paint_quad(fill(part(bounds), red()));
        });
        window.paint_layer(bounds, |window| window.paint_quad(fill(bounds, red())));
    });
    let through = painted(cx, |bounds, window, cx| {
        let mut p = PaintContext::new(bounds, window, cx);
        p.with_content_mask(Some(ContentMask { bounds }), |p| {
            p.paint_quad(fill(part(p.bounds()), red()));
        });
        p.paint_layer(bounds, |p| p.paint_quad(fill(p.bounds(), red())));
    });
    assert!(!direct.is_empty());
    assert_eq!(direct, through);
}

#[guiraffe_gpui::test]
fn a_part_of_a_painter_has_its_own_bounds_and_theme(cx: &mut TestAppContext) {
    painted(cx, |bounds, window, cx| {
        let mut p = PaintContext::new(bounds, window, cx);
        let mut theme = p.theme().clone();
        assert_ne!(theme.scale, 3.);
        theme.scale = 3.;
        {
            let mut inner = p.at(part(bounds));
            assert_eq!(inner.bounds(), part(bounds));
            assert_eq!(inner.themed(&theme).theme().scale, 3.);
        }
        assert_eq!(p.bounds(), bounds);
        let scale = p.scale_factor();
        assert!(scale > 0.);
    });
}
