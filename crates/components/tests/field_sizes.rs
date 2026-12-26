//! Text fields are as tall as a button of the same size, set or inherited.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_components::button::Button;
use guiraffe_components::color_picker::{ColorPicker, ColorPickerState};
use guiraffe_components::input::{Input, InputGroup, InputState};
use guiraffe_components::select::{Select, SelectState};
use guiraffe_core::props::{Sizable as _, Size as CompactSize};
use guiraffe_core::{Size, StylePatch, provide};
use guiraffe_gpui::{
    AnyElement, Context, Entity, IntoElement, Render, TestAppContext, Window, div, prelude::*, px,
};

const FIELDS: [&str; 5] = ["button", "input", "select", "group", "color"];

struct Fields {
    input: Entity<InputState>,
    grouped: Entity<InputState>,
    select: Entity<SelectState>,
    color: Entity<ColorPickerState>,
    size: Size,
    /// Set the size on each field instead of around them.
    explicit: bool,
}

impl Render for Fields {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let size = self.explicit.then_some(self.size);
        let fields: [AnyElement; 5] = [
            Button::new("button")
                .label("Save")
                .when_some(size, |el, size| el.size(size))
                .into_any_element(),
            Input::new(&self.input)
                .when_some(size, |el, size| el.size(size))
                .into_any_element(),
            Select::new(&self.select)
                .when_some(size, |el, size| el.size(size))
                .into_any_element(),
            InputGroup::new("group")
                .input(Input::new(&self.grouped))
                .when_some(size, |el, size| el.size(size))
                .into_any_element(),
            ColorPicker::field(&self.color)
                .when_some(size, |el, size| el.size(size))
                .into_any_element(),
        ];
        let row = div()
            .flex()
            .items_start()
            .children(FIELDS.into_iter().zip(fields).map(|(name, field)| {
                div()
                    .w(px(150.))
                    .debug_selector(|| name.into())
                    .child(field)
            }));
        if self.explicit {
            row.into_any_element()
        } else {
            provide(StylePatch::new().control_size(self.size), row).into_any_element()
        }
    }
}

#[guiraffe_gpui::test]
fn fields_are_as_tall_as_buttons(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let (view, cx) = cx.add_window_view(|window, cx| Fields {
        input: cx.new(|cx| InputState::new(window, cx)),
        grouped: cx.new(|cx| InputState::new(window, cx)),
        select: SelectState::builder().options(["a", "b"]).build(window, cx),
        color: cx.new(|cx| ColorPickerState::new(window, cx)),
        size: Size::Sm,
        explicit: false,
    });
    for size in Size::ALL {
        for explicit in [false, true] {
            view.update(cx, |view, cx| {
                (view.size, view.explicit) = (size, explicit);
                cx.notify();
            });
            cx.run_until_parked();
            for name in FIELDS {
                let height: f32 = cx.debug_bounds(name).unwrap().size.height.into();
                assert_eq!(
                    height,
                    size.control_height(),
                    "{name} at {size:?}, explicit: {explicit}"
                );
            }
        }
    }
}

struct Compact(Entity<InputState>, CompactSize);

impl Render for Compact {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().items_start().child(
            div()
                .debug_selector(|| "field".into())
                .child(Input::new(&self.0).with_size(self.1)),
        )
    }
}

#[guiraffe_gpui::test]
fn compact_sizes_stay_compact(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let (view, cx) = cx.add_window_view(|window, cx| {
        Compact(cx.new(|cx| InputState::new(window, cx)), CompactSize::Small)
    });
    for (size, expected) in [
        (CompactSize::XSmall, 20.),
        (CompactSize::Small, 24.),
        (CompactSize::Medium, 32.),
        (CompactSize::Large, 44.),
    ] {
        view.update(cx, |view, cx| {
            view.1 = size;
            cx.notify();
        });
        cx.run_until_parked();
        let height: f32 = cx.debug_bounds("field").unwrap().size.height.into();
        assert_eq!(height, expected, "{size:?}");
    }
}
