//! GUIraffe core: theme tokens (Mantine-style palette, sizes, variants), color math,
//! and the theme layers crates above core derive from the theme.
//!
//! Apply a style context to a Rust `ui!` subtree with `provide`.
//!
//! ```ignore
//! ui! {
//!     provide(StylePatch::new().density(Density::Compact),
//!         ui! { div { "Compact content" } })
//! }
//! ```

/// GPUI under the name its macros expand to.
pub(crate) use guiraffe_gpui as gpui;
#[doc(hidden)]
pub use guiraffe_gpui as __gpui;

pub mod actions;
pub mod check_state;
pub mod color;
pub mod color_theme;
pub mod context;
pub mod control;
pub mod crash;
pub mod cursor;
pub mod fill_paint;
pub mod focus_policy;
pub mod index_path;
pub mod menu_section;
pub mod modifiers;
pub mod orientation;
pub mod paint;
pub mod palette;
pub mod root;
pub mod severity;
pub mod signal;
pub mod theme;
pub mod theme_layer;
pub mod theme_scope;
pub mod tokens;
pub mod variant;

pub mod live;
pub mod state;
pub mod state_style;
pub use check_state::CheckState;
pub use color::Rgb;
pub use color_theme::{ActiveTheme, Colorize, Fonts, HighlightTheme, Theme, ThemeColors, oklch};
pub use context::{
    Density, Emphasis, Provide, StyleContext, StylePatch, SurfaceKind, focus_scope, provide,
    tab_stop,
};
pub use control::{
    A11yDisabled, A11yDisabledExt, Press, PressColors, PressableExt, RING_OFFSET, RING_WIDTH,
    focus_ring, keyed_focus, release_focus_within, ring_visible,
};
pub use fill_paint::FillPaint;
pub use focus_policy::{
    FocusIndicator, FocusOpt, FocusPolicy, ResolvedFocus, app_focus_policy, set_app_focus_policy,
};
/// The drag axis lock, shared with GPUI-free crates (see `guiraffe-geometry`).
pub use guiraffe_geometry::{AxisLock, Modifier, Modifiers, apply as apply_axis_lock};
pub use index_path::IndexPath;
pub use menu_section::{
    MenuHighlight, MenuSectionAlign, MenuSectionId, MenuSectionStyle, MenuSectionStyles,
    RegisterMenuSection, set_menu_section_styles,
};
pub use modifiers::ModifiersExt;
pub use orientation::Orientation;
pub use paint::PaintContext;
pub use palette::{ColorName, Shade};
pub use root::{
    DeferredPopover, FocusTrapElement, GlobalState, OverlayNode, OverlaySurface, POPUP_PRIORITY,
    Popup, Positioner, ResolvedPosition, Root, RootPlugin, open_window,
};
pub use severity::Severity;
pub use state::{
    Contrast, DragPreviewColors, FocusRingShortfall, StateColors, StateKind, contrast_checks,
};
pub use state_style::StateStyle;
pub use theme::{
    CONTRAST_MARGIN, GuiraffeTheme, Recipes, SURFACE_STEP, Scheme, SelectedColors, SurfaceShades,
    Surfaces, apply, readable_shade, set_scheme,
};
pub use theme_layer::{ThemeLayer, register_theme_layer};
pub use theme_scope::{SurfacePatch, ThemePatch, ThemeScope, ThemeScopeExt, theme_scope};
pub use tokens::{ShadowLayer, Size, shadow};
pub use variant::{Variant, VariantColors};

/// Install the default GUIraffe theme, the theme scope registry and the window root's keys.
/// Crates that derive a theme layer from it register the layer from their own `init`.
pub fn init(cx: &mut guiraffe_gpui::App) {
    apply(GuiraffeTheme::default(), cx);
    theme_scope::init(cx);
    root::init(cx);
}

#[cfg(test)]
mod gpui_tests;
pub mod keys;

pub mod props;
pub mod protocol;
pub mod widget_catalog;
#[doc(hidden)]
pub use guiraffe_widget_specs as widget_specs;
pub use guiraffe_widget_specs::{widget_schema, widget_spec};
pub mod widget_value;
