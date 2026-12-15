//! GUIraffe's GPUI facade: one dependency for GPUI, its platform backends and the
//! Kit base and component layers, all forked into the GUIraffe workspace.
//! Forked from GPUI Kit's `gpui-kit` 0.9.1 umbrella (Apache-2.0, Longbridge).
//! `use guiraffe_gpui::*;` is GPUI, and each layer is reachable by name:
//!
//! | Path              | Crate                     | Feature          |
//! | ----------------- | ------------------------- | ---------------- |
//! | `guiraffe_gpui::*`| `guiraffe-gpui-core`      | always           |
//! | `platform`        | `guiraffe-gpui-platform`  | desktop / web    |
//! | [`base`]          | `guiraffe-gpui-base`      | always           |
//! | [`component`]     | `guiraffe-gpui-component` | `component` (on) |
//! | [`assets`]        | `guiraffe-gpui-assets`    | `assets` (on)    |
//!
//! On desktop and web, `application` opens the platform. Mobile applications
//! supply their backend to `Application::with_platform`. [`init`] initializes the enabled
//! layers:
//!
//! ```no_run
//! use guiraffe_gpui::*;
//!
//! actions!(hello, [Quit]);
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
//!         guiraffe_gpui::init(cx);
//!         guiraffe_gpui::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Hello))
//!             .expect("failed to open window");
//!     });
//! }
//! ```
//!
//! See [`component`] for the same program with the styled component library.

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

pub use ::gpui_base as base;
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub use ::gpui_platform as platform;
#[cfg(target_family = "wasm")]
pub use ::gpui_web as web;
pub use gpui_base::is_mobile;

/// The styled component library.
///
/// ```no_run
/// use guiraffe_gpui::component::button::*;
/// use guiraffe_gpui::*;
///
/// struct Hello;
///
/// impl Render for Hello {
///     fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
///         div().child(Button::new("ok").primary().label("Let's Go!"))
///     }
/// }
///
/// fn main() {
///     guiraffe_gpui::application().run(|cx| {
///         guiraffe_gpui::init(cx);
///         guiraffe_gpui::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Hello))
///             .expect("failed to open window");
///     });
/// }
/// ```
#[cfg(feature = "component")]
pub use ::gpui_component as component;

#[cfg(feature = "assets")]
pub use ::guiraffe_gpui_assets as assets;

/// Open a window with a Base Root and return the window and application content.
/// Applications own quit/close actions and confirmation flows.
/// Call [`init`] before opening application windows.
/// The builder returns application content, not another Root.
///
/// In an async context, call this inside `cx.update`.
pub fn open_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> Result<(AnyWindowHandle, Entity<V>)> {
    let mut built = None;
    let window = cx.open_window(options, |window, cx| {
        let view = build(window, cx);
        built = Some(view.clone());
        cx.new(|cx| base::Root::new(view, window, cx))
    })?;
    Ok((
        window.into(),
        built.expect("open_window ran its build closure"),
    ))
}

// Mobile applications provide their platform with `Application::with_platform`.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub use platform::application;

/// Initializes every enabled layer. Call it once, before using anything else.
///
/// With the `component` feature (on by default) this is
/// `gpui_component::init`, which also initializes `gpui-base`; otherwise it
/// is `gpui_base::init`.
pub fn init(cx: &mut App) {
    #[cfg(feature = "component")]
    gpui_component::init(cx);
    #[cfg(not(feature = "component"))]
    gpui_base::init(cx);
}

/// Fluent UI test observation, inert unless `test-support` is enabled.
pub use gpui_base::TestSupportExt;
