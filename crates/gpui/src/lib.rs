//! GUIraffe's GPUI facade: one dependency for GPUI and its platform backends, forked into
//! the GUIraffe workspace, plus the element extensions and UI test observation every layer
//! above shares. Forked from GPUI Kit's `gpui-kit` 0.9.1 umbrella (Apache-2.0, Longbridge).
//! `use guiraffe_gpui::*;` is GPUI; `platform` is `guiraffe-gpui-platform` on desktop.
//!
//! On desktop, `application` opens the platform. Mobile applications supply their backend
//! to `Application::with_platform`. Windows with a Root, and the controls, come from the
//! crates above (`guiraffe_components::kit::init` and `guiraffe_components::kit::open_window`):
//!
//! ```no_run
//! use guiraffe_gpui::*;
//!
//! struct Hello;
//!
//! impl Render for Hello {
//!     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
//!         div().child("Hello, World!")
//!     }
//! }
//!
//! fn main() {
//!     guiraffe_gpui::application().run(|cx| {
//!         cx.open_window(WindowOptions::default(), |_, cx| cx.new(|_| Hello))
//!             .expect("failed to open window");
//!     });
//! }
//! ```

/// Defines unit actions without requiring consumers to depend on GPUI under the
/// crate name `gpui`.
///
/// GPUI's original macro spells its derive as `gpui::Action`, which does not
/// resolve when GPUI is consumed solely through this facade.
#[macro_export]
macro_rules! actions {
    ($namespace:path, [ $( $(#[$attr:meta])* $name:ident),* $(,)? ]) => {
        $(
            #[derive(
                ::std::clone::Clone,
                ::std::cmp::PartialEq,
                ::std::default::Default,
                ::std::fmt::Debug,
                $crate::Action
            )]
            #[action(namespace = $namespace)]
            $(#[$attr])*
            pub struct $name;
        )*
    };
    ([ $( $(#[$attr:meta])* $name:ident),* $(,)? ]) => {
        $(
            #[derive(
                ::std::clone::Clone,
                ::std::cmp::PartialEq,
                ::std::default::Default,
                ::std::fmt::Debug,
                $crate::Action
            )]
            $(#[$attr])*
            pub struct $name;
        )*
    };
}

// Public facade decision — 2026-09-08:
// GPUI Kit is the application-facing entry point. Users should depend on and
// import gpui-kit without needing to know which GPUI crates implement it.
// Keep GPUI APIs available through the Kit root and preserve the published
// #[guiraffe_gpui::test] macro. Do not replace it with Rust's built-in #[test].
// A future switch to official GPUI crates is an internal dependency migration,
// not a reason to steer Kit users toward gpui:: paths or require import changes.
// Keep the existing gpui namespace re-export hidden for source compatibility;
// it is not the recommended application API. It names this crate rather than
// the GPUI crate: `guiraffe_gpui::gpui::Window` is still GPUI's `Window` through the
// glob below, and applications can alias the Kit as `gpui`
// (`extern crate guiraffe_gpui as gpui;`) so GPUI macro output resolves through the
// Kit whichever GPUI it is built on. Pointing this at the GPUI crate would make
// that alias ambiguous (E0659) wherever `guiraffe_gpui::*` is glob-imported.
//
// With test-support, the glob below includes GPUI's test macro. Test modules
// should import their Kit types explicitly to avoid shadowing Rust's #[test].
pub use ::gpui::*;

// Re-export the macros so their `gpui::` paths resolve through this facade.
#[cfg(any(feature = "inspector", debug_assertions))]
pub use gpui_macros::derive_inspector_reflection;
pub use gpui_macros::{
    Action, AppContext, IntoElement, Render, VisualContext, bench, border_style_methods,
    box_shadow_style_methods, cursor_style_methods, margin_style_methods, overflow_style_methods,
    padding_style_methods, position_style_methods, property_test, register_action, style_helpers,
    test, visibility_style_methods,
};

#[doc(hidden)]
pub use crate as gpui;

/// UI integration testing: render real components in headless windows, dispatch
/// pointer and keyboard events, and assert state, focus, layout and callbacks.
/// Run tests with `#[guiraffe_gpui::test]`; use this module to interact with their UI.
#[cfg(feature = "test-support")]
pub mod test;

#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub use ::gpui_platform as platform;

mod ext;
mod observe;
/// Headless observation behind [`TestSupportExt`]: frame records, element snapshots and text
/// queries. Present with `test-support`.
#[doc(hidden)]
#[cfg(feature = "test-support")]
pub mod test_support;

/// Kit's per-side values with serde support; GPUI's own [`Edges`] keeps the name here.
#[doc(hidden)]
pub use ext::geometry::Edges as KitEdges;
#[doc(hidden)]
pub use ext::measure::measurement_enabled;
#[cfg(any(feature = "inspector", debug_assertions))]
pub use ext::styled::styled_ext_reflection_methods;
pub use ext::{
    element_ext::ElementExt,
    event::{InteractiveElementExt, OngoingScrollExt},
    geometry::{AxisExt, LengthExt, Placement, Side},
    measure::{Measure, measure, measure_if},
    styled::{RoleOverride, StyledExt, box_shadow, h_flex, v_flex},
};
/// Fluent UI test observation, inert unless `test-support` is enabled.
pub use observe::{ObservedElement, ObservedTextElement, TestSupportExt, TestTextExt};

/// Returns whether the application is compiled for iOS or Android.
///
/// This is a compile-time platform check, not a screen-size or input-device check.
#[inline]
pub const fn is_mobile() -> bool {
    cfg!(any(target_os = "ios", target_os = "android"))
}

// Mobile applications provide their platform with `Application::with_platform`.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub use platform::application;
