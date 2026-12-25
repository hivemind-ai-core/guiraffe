mod clear_button;
mod content_type;
mod field;
pub(crate) mod input_menu;
mod token;
pub(crate) mod touch_selection;
pub use crate::kit::base::input::{
    ActivateToken, InlineToken, InlineTokenClickEvent, InlineTokenContext, InlineTokenError,
    InlineTokenHoverEvent, InlineTokenSpan, InputContent,
};
pub use token::InputToken;
pub mod language_config;
mod overlay;
pub(crate) mod popovers;
mod search;
mod syntax_context;

pub use crate::kit::base::input::CursorBlink;
/// The shared editing engine. Internal to the framework: components reach it
/// through the concrete state of their control, never across the public API.
pub(crate) use crate::kit::base::input::InputBaseState;
pub use crate::kit::base::input::{
    Backspace, BufferPoint, CodeActionItem, CodeActionProvider, CompletionHighlighter,
    CompletionMenuOptions, CompletionProvider, Copy, Cut, DefinitionProvider, Delete,
    DeleteToBeginningOfLine, DeleteToEndOfLine, DeleteToNextWordEnd, DeleteToPreviousWordStart,
    DisplayMap, DisplayPoint, DocumentColorProvider, DocumentRangeSemanticTokensProvider,
    EditorState, Enter, Escape, FoldRange, GoToDefinition, GutterDecoration,
    GutterDecorationCollection, HighlightStyleResolver, HoverPopoverState, HoverProvider, Indent,
    IndentInline, InputAction, InputBuilder, InputEdit, InputEditsEvent, InputEvent,
    InputHighlighter, InputHighlighterFactory, InputState, Lsp, MaskPattern, MoveDown, MoveEnd,
    MoveHome, MoveLeft, MovePageDown, MovePageUp, MoveRight, MoveToEnd, MoveToEndOfLine,
    MoveToNextWord, MoveToPreviousWord, MoveToStart, MoveToStartOfLine, MoveUp, Outdent,
    OutdentInline, OverviewRulerDecoration, OverviewRulerDecorationCollection, OverviewRulerLane,
    Paste, Point, PrepaintCaretGeometry, RangeDecoration, RangeDecorationCollection,
    RangeDecorationStyle, Redo, Replace, Rope, RopeExt, RopeLines, Search, SelectAll, SelectToEnd,
    SelectToEndOfLine, SelectToNextWordEnd, SelectToPreviousWordStart, SelectToStart,
    SelectToStartOfLine, Selection, ShowCharacterPalette, ShowCompletions, ShowDocumentHandler,
    TabSize, TextDecoration, TextDecorationCollection, TextareaState, ToggleCodeActions, Undo,
    WrappingIndent, highlight_characters, highlight_contains, highlight_prefix,
};
pub use crate::kit::base::input::{EditorMode, InputMode, InputModeKind, TextareaMode};
#[cfg(not(guiraffe_tree_sitter))]
pub use crate::kit::highlighter::Tree;
#[doc(hidden)]
pub use clear_button::clear_button;
pub use content_type::*;
#[doc(hidden)]
mod editor;
mod group;
mod state;
mod textarea;
mod window_ext;
pub use crate::kit::base::input::{
    AutoClosingPair, BracketPair, IndentationRules, LanguageProvider, SyntaxContext,
    SyntaxContextProvider, set_language_config, set_language_provider,
};
pub use editor::Editor;
pub use field::*;
pub use group::*;
pub use lsp_types::Position;
pub use state::AnyInputState;
pub use textarea::Textarea;
pub use window_ext::InputWindowExt;
#[doc(hidden)]
pub use window_ext::forget_focused_input;

pub(crate) fn init(cx: &mut gpui::App) {
    language_config::init(cx);
}

type ContextMenuBuilder = std::rc::Rc<
    dyn Fn(input_menu::InputMenu, &mut gpui::Window, &mut gpui::App) -> input_menu::InputMenu,
>;

type PasteHandler =
    std::rc::Rc<dyn Fn(&gpui::ClipboardItem, &mut gpui::Window, &mut gpui::App) -> bool>;

/// A single line of search status or completion detail.
fn plain_caption(
    text: impl Into<gpui::SharedString>,
    cx: &gpui::App,
) -> impl gpui::IntoElement + gpui::Styled {
    use crate::kit::{ActiveTheme as _, base::TestSupportExt as _};
    use gpui::{ParentElement as _, Styled as _};
    let text = text.into();
    gpui::div()
        .line_height(gpui::rems(1.25))
        .text_color(cx.theme().foreground)
        .child(gpui::StyledText::new(&text))
        .test_text(text)
}
