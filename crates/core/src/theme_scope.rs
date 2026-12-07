//! Scoped themes: a subtree drawn with its own palette (an instrument faceplate with red
//! dials on near-black, say) while the rest of the app keeps the global theme.
//!
//! A [`ThemePatch`] names the tokens a scope overrides; every other token comes from the
//! enclosing theme (the global one, or an outer scope's). [`theme_scope`] (or
//! [`ThemeScopeExt::theme_scope`]) wraps a child in a [`ThemeScope`] element, which puts the
//! patched theme in effect while the child lays out, prepaints and paints. Every theme read
//! in that subtree (`GuiraffeTheme::global`, Kit's `cx.theme()`, Base's `Theme::global` and
//! the menu highlight) then answers with the scoped theme. Components need no changes.
//!
//! The patched themes are resolved once, when the enclosing theme or the patch changes, and
//! kept by the app (a [`gpui_kit::GlobalScope`]); scopes with equal patches over the same
//! parent share one. A pass through a scope costs a lookup of its patch and a push and pop
//! of one word, and allocates nothing. Outside any scope a theme read costs one comparison.
//!
//! Views rendered inside the scope read it too, including when one is built again on its
//! own (a notified view, a live marker patched into the last frame): the scope travels with
//! the inherited style context word that gpui-fast keeps for each view.
//!
//! Theme reads must happen while the scope is in effect: in a component's `render`
//! (components render while their parent lays out), in a view rendered inside the scope,
//! or in prepaint and paint. A colour read in the enclosing view's own `render`, before the
//! scope element runs, is the enclosing theme's.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, Global, GlobalElementId, GlobalScope,
    GlobalScopeId, InspectorElementId, IntoElement, LayoutId, Pixels, Window,
};

use crate::{
    color::Rgb,
    palette::ColorName,
    theme::{GuiraffeTheme, Scheme},
};

/// Overrides for the neutral surface ladder ([`crate::SurfaceShades`]) of the scheme in
/// effect. `None` keeps the enclosing theme's shade.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct SurfacePatch {
    pub body: Option<Rgb>,
    pub surface: Option<Rgb>,
    pub raised: Option<Rgb>,
    pub sunken: Option<Rgb>,
    pub chrome: Option<Rgb>,
    pub border: Option<Rgb>,
    pub outline: Option<Rgb>,
    pub hover: Option<Rgb>,
    pub track: Option<Rgb>,
    pub text: Option<Rgb>,
    pub dimmed: Option<Rgb>,
}

impl SurfacePatch {
    fn apply(&self, s: &mut crate::SurfaceShades) {
        let set = |slot: &mut Rgb, value: Option<Rgb>| {
            if let Some(value) = value {
                *slot = value;
            }
        };
        set(&mut s.body, self.body);
        set(&mut s.surface, self.surface);
        set(&mut s.raised, self.raised);
        set(&mut s.sunken, self.sunken);
        set(&mut s.chrome, self.chrome);
        set(&mut s.border, self.border);
        set(&mut s.outline, self.outline);
        set(&mut s.hover, self.hover);
        set(&mut s.track, self.track);
        set(&mut s.text, self.text);
        set(&mut s.dimmed, self.dimmed);
    }
}

/// The tokens a [`theme_scope`] overrides; unset tokens fall back to the enclosing theme.
/// `Copy` and small, so building one in every render is free.
///
/// ```
/// use guiraffe_core::{ColorName, Rgb, ThemePatch};
///
/// // Near-black with red dials and light labels.
/// let faceplate = ThemePatch::new()
///     .background(Rgb::hex(0x141414))
///     .surface(Rgb::hex(0x1e1e1e))
///     .track(Rgb::hex(0x3a3a3a))
///     .primary(ColorName::Red)
///     .text(Rgb::hex(0xeeeeee));
/// assert_ne!(faceplate, ThemePatch::new());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ThemePatch {
    /// The scheme the subtree resolves variants and state colours in. Kit tokens GUIraffe
    /// does not own keep the enclosing theme's values (no theme config is loaded).
    pub scheme: Option<Scheme>,
    /// The surface ladder of the scheme in effect.
    pub surfaces: SurfacePatch,
    /// [`GuiraffeTheme::primary`].
    pub primary: Option<ColorName>,
    /// [`GuiraffeTheme::primary_exact`].
    pub primary_exact: Option<Rgb>,
    /// [`GuiraffeTheme::selected`].
    pub selected: Option<ColorName>,
    /// [`GuiraffeTheme::selected_exact`].
    pub selected_exact: Option<Rgb>,
    /// [`GuiraffeTheme::focus_ring_exact`].
    pub focus_ring: Option<Rgb>,
}

impl ThemePatch {
    /// A patch that overrides nothing.
    pub const fn new() -> Self {
        Self {
            scheme: None,
            surfaces: SurfacePatch {
                body: None,
                surface: None,
                raised: None,
                sunken: None,
                chrome: None,
                border: None,
                outline: None,
                hover: None,
                track: None,
                text: None,
                dimmed: None,
            },
            primary: None,
            primary_exact: None,
            selected: None,
            selected_exact: None,
            focus_ring: None,
        }
    }
    /// The scheme (light or dark) of the subtree.
    pub const fn scheme(mut self, scheme: Scheme) -> Self {
        self.scheme = Some(scheme);
        self
    }
    /// The background behind the subtree (the ladder's body).
    pub const fn background(mut self, c: Rgb) -> Self {
        self.surfaces.body = Some(c);
        self
    }
    /// Panels and cards.
    pub const fn surface(mut self, c: Rgb) -> Self {
        self.surfaces.surface = Some(c);
        self
    }
    /// Popovers, thumbs and the active element on a track.
    pub const fn raised(mut self, c: Rgb) -> Self {
        self.surfaces.raised = Some(c);
        self
    }
    /// Wells, recessed fields and meter tracks.
    pub const fn sunken(mut self, c: Rgb) -> Self {
        self.surfaces.sunken = Some(c);
        self
    }
    /// Header bars and toolbars.
    pub const fn chrome(mut self, c: Rgb) -> Self {
        self.surfaces.chrome = Some(c);
        self
    }
    /// Dividers.
    pub const fn border(mut self, c: Rgb) -> Self {
        self.surfaces.border = Some(c);
        self
    }
    /// The outline of neutral controls (buttons, inputs, selects).
    pub const fn outline(mut self, c: Rgb) -> Self {
        self.surfaces.outline = Some(c);
        self
    }
    /// Hovered rows and neutral controls.
    pub const fn hover(mut self, c: Rgb) -> Self {
        self.surfaces.hover = Some(c);
        self
    }
    /// The control ring: the unfilled rail of knobs and sliders, and the track behind
    /// switches and segmented controls.
    pub const fn track(mut self, c: Rgb) -> Self {
        self.surfaces.track = Some(c);
        self
    }
    /// Label and body text (and the knob pointer).
    pub const fn text(mut self, c: Rgb) -> Self {
        self.surfaces.text = Some(c);
        self
    }
    /// Secondary text (captions).
    pub const fn dimmed(mut self, c: Rgb) -> Self {
        self.surfaces.dimmed = Some(c);
        self
    }
    /// The accent family: filled buttons, rings and, unless [`accent`](Self::accent) is set,
    /// the control fill.
    pub const fn primary(mut self, c: ColorName) -> Self {
        self.primary = Some(c);
        self
    }
    /// An exact control fill: knob arcs, slider fills, switches
    /// ([`GuiraffeTheme::primary_exact`]).
    pub const fn accent(mut self, c: Rgb) -> Self {
        self.primary_exact = Some(c);
        self
    }
    /// The "selected" and "on" family (segmented selection, tab indicators).
    pub const fn selected(mut self, c: ColorName) -> Self {
        self.selected = Some(c);
        self
    }
    /// An exact selection fill.
    pub const fn selected_exact(mut self, c: Rgb) -> Self {
        self.selected_exact = Some(c);
        self
    }
    /// An exact focus ring colour.
    pub const fn focus_ring(mut self, c: Rgb) -> Self {
        self.focus_ring = Some(c);
        self
    }

    /// Writes the overrides into `theme`.
    pub fn apply_to(&self, theme: &mut GuiraffeTheme) {
        if let Some(scheme) = self.scheme {
            theme.scheme = scheme;
        }
        let shades = match theme.scheme {
            Scheme::Light => &mut theme.surfaces_light,
            Scheme::Dark => &mut theme.surfaces_dark,
        };
        self.surfaces.apply(shades);
        if let Some(c) = self.primary {
            theme.primary = c;
        }
        if self.primary_exact.is_some() {
            theme.primary_exact = self.primary_exact;
        }
        if self.selected.is_some() {
            theme.selected = self.selected;
        }
        if self.selected_exact.is_some() {
            theme.selected_exact = self.selected_exact;
        }
        if self.focus_ring.is_some() {
            theme.focus_ring_exact = self.focus_ring;
        }
        theme.ring_cache = crate::state::RingCache::new();
    }

    /// The enclosing theme with these overrides.
    pub fn resolve(&self, parent: &GuiraffeTheme) -> GuiraffeTheme {
        let mut theme = parent.clone();
        self.apply_to(&mut theme);
        theme
    }
}

/// The registry sweeps once it holds this many scopes, and again whenever it has doubled since.
const FIRST_SWEEP: usize = 64;

/// What a resolved scope was resolved from.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    parent: Option<GlobalScopeId>,
    patch: ThemePatch,
    generation: u64,
}

struct Entry {
    id: GlobalScopeId,
    /// Resolved, entered or put back since the last sweep.
    touched: bool,
}

/// The app's resolved scopes. Nothing is evicted while a frame draws: a sweep between frames
/// frees only scopes that no drawn view can be put back in (see [`sweep`]) and that were not
/// used since the previous sweep, so a scope in use is never freed, whatever the count.
struct Registry {
    by_key: HashMap<Key, Entry>,
    keys: HashMap<GlobalScopeId, Key>,
    sweep_at: usize,
    sweep_pending: bool,
}

impl Default for Registry {
    fn default() -> Self {
        Self {
            by_key: HashMap::new(),
            keys: HashMap::new(),
            sweep_at: FIRST_SWEEP,
            sweep_pending: false,
        }
    }
}

/// The app's resolved scopes, and the theme generation (bumped when a global theme changes).
#[derive(Clone)]
struct Scopes {
    registry: Rc<RefCell<Registry>>,
    generation: Rc<Cell<u64>>,
}

impl Global for Scopes {}

thread_local! {
    /// Scopes put back for a view built again on its own since the last resolve: they count
    /// as touched.
    static RESTORED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

/// Notes that `scope` was put back for a view built on its own (see [`RESTORED`]).
pub(crate) fn note_restored(scope: Option<GlobalScopeId>) {
    if let Some(scope) = scope {
        RESTORED.with(|r| {
            let mut r = r.borrow_mut();
            if !r.contains(&scope.to_raw()) {
                r.push(scope.to_raw());
            }
        });
    }
}

/// Installs the app's scope registry. Called by [`crate::init`], so the first scope drawn
/// does not set a global in the middle of a frame (which would rebuild the views around it).
pub fn init(cx: &mut App) {
    scopes(cx);
}

fn scopes(cx: &mut App) -> Scopes {
    if let Some(scopes) = cx.try_global::<Scopes>() {
        return scopes.clone();
    }
    let scopes = Scopes {
        registry: Rc::default(),
        generation: Rc::default(),
    };
    bump_on::<GuiraffeTheme>(&scopes.generation, cx);
    bump_on::<gpui_kit::component::theme::Theme>(&scopes.generation, cx);
    bump_on::<gpui_kit::component::menu::MenuHighlight>(&scopes.generation, cx);
    cx.set_global(scopes.clone());
    scopes
}

/// Bumps `generation` whenever the global `G` is set or edited.
fn bump_on<G: Global>(generation: &Rc<Cell<u64>>, cx: &mut App) {
    let generation = generation.clone();
    cx.observe_global::<G>(move |_| generation.set(generation.get() + 1))
        .detach();
}

/// How many resolved scopes the app keeps now (for tests and diagnostics).
pub fn resolved_scope_count(cx: &App) -> usize {
    cx.try_global::<Scopes>()
        .map_or(0, |s| s.registry.borrow().by_key.len())
}

/// The scope `patch` resolves to over the theme in effect now, resolving it if needed.
pub fn resolve_scope(patch: &ThemePatch, cx: &mut App) -> GlobalScopeId {
    // Read the enclosing themes on every pass, so the view drawing this scope is built again
    // (and its views get the new scope) when a global theme changes, rather than a view
    // inside being built alone in a scope resolved over the old theme.
    let _ = cx.try_global::<GuiraffeTheme>();
    let _ = cx.try_global::<gpui_kit::component::theme::Theme>();
    let _ = cx.try_global::<gpui_kit::component::menu::MenuHighlight>();
    let scopes = scopes(cx);
    let key = Key {
        parent: gpui_kit::active_global_scope(),
        patch: *patch,
        generation: scopes.generation.get(),
    };
    let mut registry = scopes.registry.borrow_mut();
    if let Some(entry) = registry.by_key.get_mut(&key) {
        entry.touched = true;
        return entry.id;
    }

    let theme = patch.resolve(GuiraffeTheme::global(cx));
    let mut scope = GlobalScope::new();
    if let Some(kit) = cx.try_global::<gpui_kit::component::theme::Theme>() {
        let derived = kit.derive(|t| {
            if let Some(scheme) = patch.scheme {
                t.mode = match scheme {
                    Scheme::Light => gpui_kit::component::theme::ThemeMode::Light,
                    Scheme::Dark => gpui_kit::component::theme::ThemeMode::Dark,
                };
            }
            crate::theme::project_kit(&theme, t);
        });
        scope = scope
            .with(derived.theme)
            .with(derived.base)
            .with(derived.text_view_defaults);
    }
    let (fill, text) = theme.menu_highlight();
    let scope = scope
        .with(gpui_kit::component::menu::MenuHighlight {
            background: fill.to_hsla(),
            foreground: text.to_hsla(),
        })
        .with(theme);
    let id = cx.insert_global_scope(scope);
    registry.by_key.insert(key, Entry { id, touched: true });
    registry.keys.insert(id, key);
    if registry.by_key.len() >= registry.sweep_at && !registry.sweep_pending {
        registry.sweep_pending = true;
        cx.defer(sweep);
    }
    id
}

/// Frees the scopes no window can put back and nothing used since the last sweep. Runs
/// between frames ([`App::defer`]).
fn sweep(cx: &mut App) {
    let Some(scopes) = cx.try_global::<Scopes>().cloned() else {
        return;
    };
    let mut live = std::collections::HashSet::new();
    for window in cx.windows() {
        let _ = window.update(cx, |_, window, _| {
            window.retained_inherited_states(|word| {
                live.insert(crate::context::scope_of_word(word));
            });
        });
    }
    let mut registry = scopes.registry.borrow_mut();
    RESTORED.with(|r| {
        for raw in r.borrow_mut().drain(..) {
            let id = GlobalScopeId::from_raw(raw);
            if let Some(key) = id.and_then(|id| registry.keys.get(&id).copied())
                && let Some(entry) = registry.by_key.get_mut(&key)
            {
                entry.touched = true;
            }
        }
    });
    let mut freed = Vec::new();
    registry.by_key.retain(|_, entry| {
        let keep = entry.touched || live.contains(&Some(entry.id));
        entry.touched = false;
        if !keep {
            freed.push(entry.id);
        }
        keep
    });
    for id in &freed {
        registry.keys.remove(id);
        cx.remove_global_scope(*id);
    }
    registry.sweep_at = (registry.by_key.len() * 2).max(FIRST_SWEEP);
    registry.sweep_pending = false;
}

/// Enters a scope for as long as it lives, so a panic in a child never leaves it active.
struct Enter;

impl Enter {
    fn new(id: GlobalScopeId) -> Self {
        gpui_kit::enter_global_scope(Some(id));
        Enter
    }
}

impl Drop for Enter {
    fn drop(&mut self) {
        gpui_kit::leave_global_scope();
    }
}

/// The scope's text colour, for text that inherits the window's (a label with no colour of
/// its own). Read with the scope in effect.
fn text_style(cx: &App) -> Option<gpui_kit::TextStyleRefinement> {
    Some(gpui_kit::TextStyleRefinement {
        color: Some(GuiraffeTheme::global(cx).surface_shades().text.to_hsla()),
        ..Default::default()
    })
}

/// Draws `child` with `patch` over the enclosing theme. See the [module docs](self).
///
/// ```
/// use gpui_kit::{IntoElement, ParentElement, div};
/// use guiraffe_core::{ColorName, ThemePatch, theme_scope};
///
/// fn faceplate(controls: impl IntoElement) -> impl IntoElement {
///     theme_scope(ThemePatch::new().primary(ColorName::Red), div().child(controls))
/// }
/// ```
pub fn theme_scope(patch: ThemePatch, child: impl IntoElement) -> ThemeScope {
    ThemeScope {
        patch,
        id: None,
        child: Some(child.into_any_element()),
    }
}

/// `element.theme_scope(patch)`: the same as [`theme_scope`].
pub trait ThemeScopeExt: IntoElement + Sized {
    /// Draws this element with `patch` over the enclosing theme.
    fn theme_scope(self, patch: ThemePatch) -> ThemeScope {
        theme_scope(patch, self)
    }
}

impl<E: IntoElement> ThemeScopeExt for E {}

/// The element [`theme_scope`] builds.
pub struct ThemeScope {
    patch: ThemePatch,
    id: Option<GlobalScopeId>,
    child: Option<AnyElement>,
}

impl ThemeScope {
    fn id(&mut self, cx: &mut App) -> GlobalScopeId {
        match self.id {
            Some(id) => id,
            None => {
                let id = resolve_scope(&self.patch, cx);
                self.id = Some(id);
                id
            }
        }
    }
}

impl IntoElement for ThemeScope {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for ThemeScope {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        // A view laid out inside must capture the scope, for when it is built on its own.
        crate::context::carry_context();
        let _scope = Enter::new(self.id(cx));
        let mut child = self
            .child
            .take()
            .unwrap_or_else(|| gpui_kit::Empty.into_any_element());
        let layout =
            window.with_text_style(text_style(cx), |window| child.request_layout(window, cx));
        (layout, child)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        let _scope = Enter::new(self.id(cx));
        window.with_text_style(text_style(cx), |window| child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let _scope = Enter::new(self.id(cx));
        window.with_text_style(text_style(cx), |window| child.paint(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patches_fall_back_to_the_parent_and_nest() {
        let parent = GuiraffeTheme::default();
        let outer = ThemePatch::new()
            .background(Rgb::hex(0x101010))
            .primary(ColorName::Red);
        let inner = ThemePatch::new().accent(Rgb::WHITE);
        let t = inner.resolve(&outer.resolve(&parent));
        assert_eq!(t.surface_shades().body, Rgb::hex(0x101010), "outer token");
        assert_eq!(t.primary, ColorName::Red, "outer token");
        assert_eq!(t.primary_color(), Rgb::WHITE, "inner token");
        assert_eq!(
            t.surface_shades().text,
            parent.surface_shades().text,
            "unset falls back"
        );
        assert_eq!(ThemePatch::new().resolve(&parent), parent, "empty patch");
    }

    #[test]
    fn surface_overrides_land_in_the_scheme_in_effect() {
        let parent = GuiraffeTheme::default();
        let t = ThemePatch::new()
            .scheme(Scheme::Dark)
            .track(Rgb::hex(0x333333))
            .resolve(&parent);
        assert_eq!(t.scheme, Scheme::Dark);
        assert_eq!(t.surfaces_dark.track, Rgb::hex(0x333333));
        assert_eq!(t.surfaces_light, parent.surfaces_light);
    }
}
