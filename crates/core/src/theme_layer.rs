//! Theme layers: themes a crate above core derives from [`GuiraffeTheme`].
//!
//! Core owns the one theme. A crate that keeps a theme of its own derived from it (the Kit
//! colour table, until #299 folds it into core) registers a [`ThemeLayer`] from its `init`:
//! [`crate::apply`] writes the layer for the new theme, a [`crate::theme_scope`] adds the
//! layer's globals to every scope it resolves, and the layer's globals bump the scope
//! generation when they change, as the core theme's do.
use crate::{GuiraffeTheme, ThemePatch};
use guiraffe_gpui::{App, Global, GlobalScope};
use std::{cell::Cell, rc::Rc};

/// A theme derived from [`GuiraffeTheme`] by a crate above core.
#[derive(Clone, Copy)]
pub struct ThemeLayer {
    /// Writes the layer's globals for `theme`. Called by [`crate::apply`].
    pub apply: fn(&GuiraffeTheme, &mut App),
    /// Adds the layer's globals, derived for the scope's resolved `theme` and `patch`, to
    /// `scope`.
    pub scope: fn(&GuiraffeTheme, &ThemePatch, GlobalScope, &App) -> GlobalScope,
    /// Bumps `generation` when the layer's globals change (see [`bump_on`]).
    pub watch: fn(&Rc<Cell<u64>>, &mut App),
    /// Reads the layer's globals, so a view drawing a scope is built again when they change.
    pub read: fn(&App),
}

/// The registered layers, in registration order.
#[derive(Default, Clone)]
pub(crate) struct ThemeLayers(pub(crate) Vec<ThemeLayer>);

impl Global for ThemeLayers {}

/// Registers `layer` and writes it for the current theme, if one is installed. Register a
/// layer once, from the owning crate's `init`.
pub fn register_theme_layer(layer: ThemeLayer, cx: &mut App) {
    let mut layers = cx.try_global::<ThemeLayers>().cloned().unwrap_or_default();
    layers.0.push(layer);
    cx.set_global(layers);
    crate::theme_scope::watch_layer(&layer, cx);
    if let Some(theme) = cx.try_global::<GuiraffeTheme>().cloned() {
        (layer.apply)(&theme, cx);
    }
}

/// The registered layers.
pub(crate) fn layers(cx: &App) -> Vec<ThemeLayer> {
    cx.try_global::<ThemeLayers>()
        .map(|l| l.0.clone())
        .unwrap_or_default()
}

/// Bumps `generation` whenever the global `G` is set or edited. For [`ThemeLayer::watch`].
pub fn bump_on<G: Global>(generation: &Rc<Cell<u64>>, cx: &mut App) {
    let generation = generation.clone();
    cx.observe_global::<G>(move |_| generation.set(generation.get() + 1))
        .detach();
}
