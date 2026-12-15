//! Every path `gpui-kit` promises resolves, under every feature set.
//!
//! These are compile-time checks: each `use` or type alias fails to build if
//! a re-export goes missing or moves, which is the regression that matters
//! for an umbrella crate.

#![allow(unused_imports, dead_code)]

/// `use guiraffe_gpui::*;` alone is GPUI, so a file needs nothing else for it.
mod glob_is_gpui {
    use guiraffe_gpui::*;

    type Element = Div;
    type Window_ = Window;
    type App_ = App;
    type Geometry = Size<Pixels>;

    actions!(exports, [Quit]);

    #[derive(Action, Clone, PartialEq)]
    struct DerivedAction;

    #[derive(Render)]
    struct DerivedRender;

    #[derive(IntoElement)]
    struct DerivedElement;

    impl RenderOnce for DerivedElement {
        fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
            div()
        }
    }

    fn build() -> impl IntoElement {
        div().child("hello").bg(red())
    }

    fn startup(cx: &mut App) {
        guiraffe_gpui::init(cx);
        let _ = guiraffe_gpui::application;
    }
}

/// Importing only the macro must not require a transitive crate named `gpui`.
mod selective_actions_import {
    use guiraffe_gpui::actions;

    actions!(exports, [SelectivelyImportedAction]);

    fn assert_action<T: guiraffe_gpui::Action>() {}

    fn action_is_from_the_facade() {
        assert_action::<SelectivelyImportedAction>();
    }
}

/// `guiraffe_gpui::gpui` is hidden but kept, for code that keeps `gpui::…` paths.
mod gpui_by_name {
    use guiraffe_gpui::*;

    type Through = gpui::Window;
    type Spelled = guiraffe_gpui::gpui::Window;
}

/// The layers that are always present.
mod always {
    type Base = guiraffe_gpui::base::Button;
    const _APPLICATION: fn() -> guiraffe_gpui::Application = guiraffe_gpui::application;
    const _PLATFORM_APPLICATION: fn() -> guiraffe_gpui::Application =
        guiraffe_gpui::platform::application;
    const _INIT: fn(&mut guiraffe_gpui::App) = guiraffe_gpui::init;
}

#[cfg(feature = "component")]
mod component {
    use guiraffe_gpui::component::button::*;
    use guiraffe_gpui::component::plot::{IntoPlot, Plot};
    use guiraffe_gpui::component::{ActiveTheme, Root, Size};
    use guiraffe_gpui::*;

    type Sizing = Size;

    #[derive(IntoPlot)]
    struct DerivedPlot;

    impl Plot for DerivedPlot {
        fn paint(&mut self, _: Bounds<Pixels>, _: &mut Window, _: &mut App) {}
    }

    fn theme(cx: &App) -> Hsla {
        cx.theme().background
    }

    fn button() -> Button {
        Button::new("ok").primary()
    }

    const _INIT: fn(&mut App) = guiraffe_gpui::component::init;
}

#[cfg(feature = "assets")]
mod assets {
    type Assets = guiraffe_gpui::assets::Assets;
}

/// The opt-in facade feature enables GPUI's feature-gated profiler API.
#[cfg(feature = "profiler")]
use guiraffe_gpui::profiler::WindowProfiler;
