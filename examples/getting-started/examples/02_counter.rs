//! Step 2: state, events and the `ui!` macro.
//!
//! `cargo run -p getting-started-examples --example 02_counter`

use guiraffe_components::button::Button;
use guiraffe_components::kit::Disableable;
use guiraffe_components::kit::Sizable;
use guiraffe_components::{Card, Text, Title};
use guiraffe_gpui::{
    App, AppContext, Context, IntoElement, Render, SharedString, Window, WindowOptions, div,
    prelude::*,
};
use guiraffe_ui::{component, ui};

/// A stateless component: props in, elements out. `#[component]` generates
/// `Stat::new(label, value)` plus a builder method for each optional prop.
#[component]
fn Stat(
    label: &'static str,
    value: SharedString,
    #[prop(default)] hint: Option<&'static str>,
) -> impl IntoElement {
    ui! {
        div {
            flex flex_col items_center gap_1
            Text(label) { dimmed: true }
            Title(value) { order: 1 }
            if let Some(hint) = hint { Text(hint) { dimmed: true } }
        }
    }
}

/// The view owns its state. Rendering reads it; listeners mutate it.
#[derive(Default)]
struct Counter {
    count: i64,
}

impl Counter {
    fn change(&mut self, delta: i64, cx: &mut Context<Self>) {
        self.count = self.count.saturating_add(delta);
        // Ask GPUI to render this view again on the next frame.
        cx.notify();
    }
}

impl Render for Counter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.count;
        ui! {
            div {
                size_full flex items_center justify_center
                Card {
                    div {
                        flex flex_col items_center gap_4 p_4
                        Stat("Count", format!("{count}").into()) {
                            hint: (count == 0).then_some("Press +1 to start")
                        }
                        div {
                            flex gap_2
                            Button("decrement") {
                                .with_size(guiraffe_components::kit::Size::Medium)
                                label: "−1"
                                disabled: count == 0
                                on_click: cx.listener(|this, _, _, cx| this.change(-1, cx))
                            }
                            Button("increment") {
                                .with_size(guiraffe_components::kit::Size::Medium)
                                label: "+1";
                                .variant(guiraffe_components::button::Variant::Filled)
                                on_click: cx.listener(|this, _, _, cx| this.change(1, cx))
                            }
                            Button("reset") {
                                .with_size(guiraffe_components::kit::Size::Medium)
                                label: "Reset";
                                .variant(guiraffe_components::button::Variant::Subtle)
                                on_click: cx.listener(|this, _, _, cx| {
                                    this.count = 0;
                                    cx.notify();
                                })
                            }
                        }
                    }
                }
            }
        }
    }
}

fn main() {
    guiraffe_gpui::application()
        .with_assets(guiraffe_icons::GuiraffeAssets::default())
        .run(|cx: &mut App| {
            guiraffe_components::init(cx);
            let opened = cx.open_window(WindowOptions::default(), |window, cx| {
                let counter = cx.new(|_| Counter::default());
                cx.new(|cx| guiraffe_components::kit::Root::new(counter, window, cx))
            });
            if let Err(error) = opened {
                eprintln!("could not open the counter window: {error}");
                cx.quit();
            }
        });
}
