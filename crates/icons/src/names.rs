use guiraffe_gpui::{
    AnyElement, App, Global, IntoElement, RenderOnce, SharedString, Styled, Window, svg,
};
use std::rc::Rc;

include!(concat!(env!("OUT_DIR"), "/icon_name.rs"));

/// A named icon that resolves to a path in an application's asset source.
/// Implement this for custom icon sets accepted by GPUI Component's `Icon`.
pub trait IconNamed {
    fn path(self) -> SharedString;
}

impl IconNamed for IconName {
    fn path(self) -> SharedString {
        IconName::path(self)
    }
}

// Keep direct `.child(IconName::Search)` usable by every presentation layer.
// Explicit themed sizes and transformations belong to the consumer's Icon.
impl RenderOnce for IconName {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let text_style = window.text_style();
        svg()
            .path(resolve_icon_path(self.path(), cx))
            .flex_shrink_0()
            .size(text_style.font_size.to_pixels(window.rem_size()))
            .text_color(text_style.color)
    }
}

impl From<IconName> for AnyElement {
    fn from(name: IconName) -> Self {
        name.into_any_element()
    }
}
type ResolveIcon = dyn Fn(&str, &App) -> Option<SharedString>;
struct IconResolver(Rc<ResolveIcon>);

impl Global for IconResolver {}

/// Set the hook every `Icon` drawn from an asset path asks for the path to draw,
/// including the icons components draw inside their own controls.
///
/// The resolver receives the icon's path (for example `icons/check.svg`) and returns
/// the path to draw in its place, or `None` to keep it. GPUI caches a rendered SVG by
/// its path, so returning a new path is how an application switches icon styles at
/// runtime; the application's [`guiraffe_gpui::AssetSource`] must load the returned path.
/// Icons created with `Icon::data` are not resolved.
///
/// The resolver runs every time an icon is drawn and should be cheap. Call
/// [`App::refresh_windows`] after changing what it returns.
pub fn set_icon_resolver(
    cx: &mut App,
    resolver: impl Fn(&str, &App) -> Option<SharedString> + 'static,
) {
    cx.set_global(IconResolver(Rc::new(resolver)));
}

/// Return the path to draw for the icon at `path`: the answer of the resolver set with
/// [`set_icon_resolver`], or `path` itself.
pub fn resolve_icon_path(path: SharedString, cx: &App) -> SharedString {
    match cx.try_global::<IconResolver>() {
        Some(resolver) if !path.is_empty() => (resolver.0)(&path, cx).unwrap_or(path),
        _ => path,
    }
}
