//! Theme layers: values a crate above core derives from the resolved [`Theme`].
//!
//! The scroll and splitter blocks and the text views read finished styles of their own, so
//! they work without the rest of the design system. Their crates register a [`ThemeLayer`]
//! from `init`: [`crate::apply`] writes the layer for the new theme, and a
//! [`crate::theme_scope`] adds the layer, derived from the scope's theme, to the scope.
use crate::Theme;
use guiraffe_gpui::{App, Global, GlobalScope};

/// Values derived from [`Theme`] by a crate above core.
#[derive(Clone, Copy)]
pub struct ThemeLayer {
    /// Sets the layer's globals for a theme. Called by [`crate::apply`].
    pub apply: fn(&Theme, &mut App),
    /// Adds the layer's globals for a scope's theme to `scope`.
    pub scope: fn(&Theme, GlobalScope, &App) -> GlobalScope,
}

/// The registered layers, in registration order.
#[derive(Default, Clone)]
pub(crate) struct ThemeLayers(Vec<ThemeLayer>);

impl Global for ThemeLayers {}

/// Registers `layer` and writes it for the theme in effect. Register a layer once, from the
/// owning crate's `init`.
pub fn register_theme_layer(layer: ThemeLayer, cx: &mut App) {
    let mut layers = cx.try_global::<ThemeLayers>().cloned().unwrap_or_default();
    layers.0.push(layer);
    cx.set_global(layers);
    if let Some(theme) = cx.try_global::<Theme>().cloned() {
        (layer.apply)(&theme, cx);
    }
}

/// The registered layers.
pub(crate) fn layers(cx: &App) -> Vec<ThemeLayer> {
    cx.try_global::<ThemeLayers>()
        .map(|layers| layers.0.clone())
        .unwrap_or_default()
}
