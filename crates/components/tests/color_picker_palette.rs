//! A palette-only colour picker (issue 202) offers its featured colours alone: no extra
//! palettes, no HSLA tab and no hex input, so a fixed-palette host gets only its swatches.
use guiraffe_components::kit::color_picker::{ColorPicker, ColorPickerState};
use guiraffe_gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, TestAppContext, Window, div,
    hsla,
};

struct Host {
    state: Entity<ColorPickerState>,
    palette_only: bool,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let colors = (0..3).map(|i| hsla(i as f32 / 3., 0.7, 0.5, 1.)).collect();
        div().child(
            ColorPicker::new(&self.state)
                .featured_colors(colors)
                .palette_only(self.palette_only),
        )
    }
}

/// The open picker's focus stops: the trigger and everything in its popover.
fn stops(cx: &mut TestAppContext, palette_only: bool) -> usize {
    cx.update(guiraffe_components::init);
    let (host, vcx) = cx.add_window_view(|window, cx| Host {
        state: cx.new(|cx| ColorPickerState::new(window, cx)),
        palette_only,
    });
    vcx.update(|window, cx| {
        let state = host.read(cx).state.clone();
        state.update(cx, |s, cx| s.set_open(true, cx));
        window.draw(cx).clear(cx);
        let mut seen = Vec::new();
        for _ in 0..200 {
            window.focus_next(cx);
            let Some(handle) = window.focused(cx) else {
                break;
            };
            if seen.contains(&handle) {
                break;
            }
            seen.push(handle);
        }
        seen.len()
    })
}

#[guiraffe_gpui::test]
fn palette_only_offers_the_featured_colours_alone(cx: &mut TestAppContext) {
    let only = stops(cx, true);
    // The trigger and three swatches: no tabs, palette rows or hex input.
    assert_eq!(only, 4, "palette-only picker focus stops");
}

#[guiraffe_gpui::test]
fn the_full_picker_still_offers_its_palettes(cx: &mut TestAppContext) {
    let full = stops(cx, false);
    assert!(
        full > 4 + 20,
        "the full picker keeps its palettes: {full} stops"
    );
}
