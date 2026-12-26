//! Key-context helpers shared by the timeline views.

use guiraffe_gpui::{App, KeyBinding, Unbind};

/// A key-context identifier: inside an element that carries it, Tab and Shift-Tab are not
/// taken by the window root's focus traversal. They reach the bindings and key-down
/// listeners of the view and its host instead (`set_tab_navigation(false)` on
/// [`crate::DopeSheet`], [`crate::DopeCurves`] and [`crate::CurveView`]).
pub const KEEPS_TAB: &str = "GrKeepsTab";

/// The root's focus-traversal actions (`guiraffe_core::root::Root`), by name.
const ROOT_TAB: &str = "root::Tab";
const ROOT_TAB_PREV: &str = "root::TabPrev";

/// Unbind the root's Tab and Shift-Tab inside [`KEEPS_TAB`]. Only the root's bindings are
/// removed: a host's own Tab binding in a context around the view still applies.
pub(crate) fn init(cx: &mut App) {
    let context = Some(KEEPS_TAB);
    let os = cx.platform_info().os;
    cx.bind_default_keys([
        KeyBinding::new("tab", Unbind(ROOT_TAB.into()), context, os),
        KeyBinding::new("shift-tab", Unbind(ROOT_TAB_PREV.into()), context, os),
    ]);
}
