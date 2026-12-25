//! Text for GUIraffe: the text view (Markdown, HTML, plain), cross-element text
//! selection, the text input engine, and the Base theme and global state they draw and
//! register with. Moved from GPUI Kit Base (#299 WP3); `gpui_base` re-exports it.
// Kit code as it moved (plan #299 R3): its lint debt is allowed here and paid off in Phase 2.
#![allow(clippy::style, clippy::complexity, clippy::perf, clippy::unwrap_used)]

pub use guiraffe_core::actions;
#[doc(hidden)]
pub mod async_util;
pub mod description_list;
mod draw_state;
#[doc(hidden)]
pub use guiraffe_core::root::global_state;
#[doc(hidden)]
pub mod highlighter;
pub mod history;
pub mod input;
#[doc(hidden)]
pub mod number_input;
#[doc(hidden)]
pub use guiraffe_core::root::overlay_stack;
#[doc(hidden)]
pub mod selectable_text;
#[doc(hidden)]
pub use guiraffe_core::state_style;
pub mod styled;
pub mod text;
#[doc(hidden)]
pub mod text_boundary;
#[doc(hidden)]
pub mod text_selection;
#[doc(hidden)]
pub mod theme;
pub mod theme_tokens;
#[doc(hidden)]
pub mod touch_selection;
#[doc(hidden)]
pub mod undo_history;

pub use global_state::{DeferredPopover, GlobalState};
pub use history::History;
pub use input::{Editor, Input, InputBase, InputStyles, Textarea};
pub use number_input::{
    Decrement, Increment, NumberInputEvent, NumberStep, StepAction, step_value,
};
pub use overlay_stack::{OverlayNode, OverlaySurface};
pub use selectable_text::SelectableText;
pub use state_style::StateStyle;
pub use text::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, RangeHighlight, RangeHighlightError, RenderedText, SelectionFormat, TableData,
    TaskToggleEvent, Text, TextView, TextViewDefaults, TextViewMotion, TextViewPlugin,
    TextViewState, TextViewStyle, html, markdown, markdown_ast,
};
pub use text_selection::{
    TextSelection, TextSelectionContentKey, TextSelectionCoverage, TextSelectionEndpoint,
    TextSelectionEvent, TextSelectionHandle, TextSelectionLayer, TextSelectionProjection,
    TextSelectionRegistration, TextSelectionRun, TextSelectionScopeId, TextSelectionSnapshot,
    TextSelectionWindowPoints, TouchHandleLayout,
};
pub use theme::{ResizableTheme, ScrollbarTheme, Theme, ThemeAppearance};
pub use theme_tokens::{
    ColorTokens, RadiusTokens, SemanticThemeTokens, ShadowTokens, SpacingTokens, TextStyleToken,
    TypographyTokens,
};
pub use touch_selection::{SelectionEdge, TouchHandle, TouchSelectionSnapshot};
pub use undo_history::UndoHistory;

// Paths the moved Kit code was written against (some only by its tests).
#[cfg(guiraffe_test_support)]
pub(crate) use guiraffe_gpui::test_support;
#[allow(unused_imports)]
pub(crate) use guiraffe_gpui::{
    AxisExt, ElementExt, InteractiveElementExt, ObservedElement, OngoingScrollExt, RoleOverride,
    StyledExt, TestSupportExt, TestTextExt, h_flex, v_flex,
};
#[allow(unused_imports)]
pub(crate) use guiraffe_layout::scroll::{
    AutoScroll, ScrollBounce, ScrollableMask, Scrollbar, ScrollbarAxis, ScrollbarHandle,
    ScrollbarMode,
};
#[allow(unused_imports)]
pub(crate) use guiraffe_layout::splitter_engine::{h_resizable, resizable_panel};
pub(crate) use guiraffe_motion::kit::motion;

/// Marks an element subtree as belonging to a text-selection scope.
pub trait TextSelectionScopeExt: gpui::IntoElement + Sized {
    /// Marks this element subtree as belonging to a text-selection scope.
    fn text_selection_scope(self, scope: TextSelectionScopeId) -> impl gpui::IntoElement {
        crate::text_selection::text_selection_scope(scope, self)
    }
}

impl<T: gpui::IntoElement> TextSelectionScopeExt for T {}

/// Installs the Base theme, the global state, and the text view and input bindings.
pub fn init(cx: &mut gpui::App) {
    let _ = Theme::global_mut(cx);
    draw_state::init(cx);
    text_selection::install_in_root(cx);
    number_input::init(cx);
    input::init(cx);
    text::init(cx);
}
