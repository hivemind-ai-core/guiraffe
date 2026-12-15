//! Goldens of turned text, in light and dark: a quarter turn each way, whole and truncated
//! with an ellipsis, each on a sunken strip as tall as its box, plus a dimmed small title
//! as on a device card.
//! Accept intentional changes with
//! `GUIRAFFE_UPDATE_SNAPSHOTS=1 cargo test -p guiraffe-components --test turned_text_visual`.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_components::{QuarterTurn, Text};
use guiraffe_core::{GuiraffeTheme, Scheme, Size, SurfaceKind, apply};
use guiraffe_gpui::{
    AppContext, Context, IntoElement, ParentElement, Render, Styled, Window, div, px, size,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

struct Panel;

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        let strip = |text: Text| {
            div()
                .bg(s.of(SurfaceKind::Sunken).to_hsla())
                .p(px(4.))
                .flex()
                .flex_col()
                .child(text)
        };
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(16.))
            .flex()
            .items_start()
            .gap(px(16.))
            .child(strip(Text::new("Reverb").rotate(QuarterTurn::Ccw)))
            .child(strip(Text::new("Delay Line").rotate(QuarterTurn::Cw)))
            .child(strip(
                Text::new("Multiband Compressor")
                    .rotate(QuarterTurn::Ccw)
                    .truncate(true)
                    .h(px(90.)),
            ))
            .child(strip(
                Text::new("Multiband Compressor")
                    .rotate(QuarterTurn::Cw)
                    .truncate(true)
                    .h(px(90.)),
            ))
            .child(strip(
                Text::new("Granular Synth")
                    .size(Size::Sm)
                    .dimmed(true)
                    .rotate(QuarterTurn::Ccw)
                    .truncate(true)
                    .h(px(120.)),
            ))
    }
}

fn render(scheme: Scheme) -> image::RgbaImage {
    let mut snap = Snapshotter::new().unwrap().with_setup(move |cx| {
        guiraffe_components::init(cx);
        apply(
            GuiraffeTheme {
                scheme,
                ..Default::default()
            },
            cx,
        );
    });
    snap.render(size(px(260.), px(190.)), |_, cx| cx.new(|_| Panel))
        .unwrap()
}

#[test]
fn turned_text_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for (scheme, name) in [
        (Scheme::Light, "turned-text-light"),
        (Scheme::Dark, "turned-text-dark"),
    ] {
        let image = render(scheme);
        assert_snapshot(name, &image, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}

/// A view drawing whatever its closure builds on the body colour.
struct Probe(Box<dyn Fn() -> guiraffe_gpui::AnyElement>);

impl Render for Probe {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(16.))
            .flex()
            .items_start()
            .child((self.0)())
    }
}

/// The rows and columns (in image pixels) that differ from the background, as
/// (left, top, right, bottom), or `None` when nothing is drawn.
fn ink(build: impl Fn() -> guiraffe_gpui::AnyElement + 'static) -> Option<(u32, u32, u32, u32)> {
    let mut snap = Snapshotter::new().unwrap().with_setup(|cx| {
        guiraffe_components::init(cx);
        apply(GuiraffeTheme::default(), cx);
    });
    let build = std::rc::Rc::new(build);
    let image = snap
        .render(size(px(120.), px(200.)), move |_, cx| {
            let build = build.clone();
            cx.new(move |_| Probe(Box::new(move || build())))
        })
        .unwrap();
    let bg = *image.get_pixel(1, 1);
    let mut found: Option<(u32, u32, u32, u32)> = None;
    for (x, y, p) in image.enumerate_pixels() {
        let diff: i32 = (0..3)
            .map(|c| (i32::from(p[c]) - i32::from(bg[c])).abs())
            .sum();
        if diff > 60 {
            found = Some(match found {
                None => (x, y, x, y),
                Some((l, t, r, b)) => (l.min(x), t.min(y), r.max(x), b.max(y)),
            });
        }
    }
    found
}

/// Paints a long line a quarter turn counterclockwise in a 24 x 140 box, with
/// a mask over the first half of the unturned line when `masked`.
fn turned_canvas(masked: bool) -> guiraffe_gpui::AnyElement {
    use guiraffe_gpui::{Bounds, ContentMask, SharedString, TextAlign, canvas};
    div()
        .w(px(24.))
        .h(px(140.))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    window.with_quarter_turn(QuarterTurn::Ccw, bounds, |window, unturned| {
                        let style = window.text_style();
                        let font_size = style.font_size.to_pixels(window.rem_size());
                        let text = "MMMMMMMMMMMMMMMMMMMM";
                        let run = style.to_run(text.len());
                        let line = window.text_system().shape_line(
                            SharedString::new_static(text),
                            font_size,
                            std::slice::from_ref(&run),
                            None,
                        );
                        let half = Bounds::new(
                            unturned.origin,
                            size(unturned.size.width / 2., unturned.size.height),
                        );
                        window.with_content_mask(
                            masked.then_some(ContentMask { bounds: half }),
                            |window| {
                                let _ = line.paint(
                                    unturned.origin,
                                    px(24.),
                                    TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                );
                            },
                        );
                    });
                },
            )
            .size_full(),
        )
        .into_any_element()
}

#[test]
fn a_mask_pushed_inside_a_turn_clips_the_turned_glyphs() {
    // Twenty M's overrun the 140 px box, so unmasked the ink fills it
    // along the turned axis and its middle is the box's middle.
    let (_, top_whole, _, bottom_whole) = ink(|| turned_canvas(false)).unwrap();
    let (_, top_masked, _, bottom_masked) = ink(|| turned_canvas(true)).unwrap();
    let middle = (top_whole + bottom_whole) / 2;
    // Ccw: the line starts at the bottom, so its first half is the bottom half.
    assert!(
        bottom_masked.abs_diff(bottom_whole) <= 1,
        "the line starts in the same place"
    );
    assert!(
        top_masked + 2 >= middle,
        "masked to its first half, nothing is drawn above the box's middle: \
         top {top_masked}, middle {middle} (unmasked top {top_whole})"
    );
    assert!(
        top_masked > top_whole + 10,
        "the mask removed the second half"
    );
}

#[test]
fn a_truncated_line_ends_in_an_ellipsis_past_the_cut() {
    let label = |text: &'static str, truncate: bool| {
        move || {
            Text::new(text)
                .rotate(QuarterTurn::Ccw)
                .truncate(truncate)
                .h(px(90.))
                .into_any_element()
        }
    };
    let (_, top_cut, _, bottom_cut) = ink(label("Multiband Compressor", true)).unwrap();
    let (_, top_word, _, bottom_word) = ink(label("Multiband", false)).unwrap();
    assert!(
        bottom_cut.abs_diff(bottom_word) <= 1,
        "both start at the bottom of the box: {bottom_cut} vs {bottom_word}"
    );
    assert!(
        top_cut + 4 < top_word,
        "the cut line keeps \"Multiband\" and draws the ellipsis beyond it: \
         top {top_cut} vs {top_word}"
    );
    let scale = f64::from(bottom_word) / (16.0 + 90.0);
    assert!(
        f64::from(top_cut) >= 15.0 * scale,
        "the ellipsis stays in the box: top {top_cut}"
    );
}
