mod language_name;
pub use crate::input::{
    Diagnostic, DiagnosticEntry, DiagnosticRelatedInformation, DiagnosticSet, DiagnosticSeverity,
    DiagnosticSummary, DiagnosticTag, RelatedInformation,
};
pub use guiraffe_core::color_theme::{
    FontStyle, FontWeightContent, HighlightTheme, HighlightThemeStyle, StatusColors, SyntaxColors,
    ThemeStyle,
};
#[doc(hidden)]
pub use language_name::language_name;
#[cfg(feature = "tree-sitter")]
#[doc(hidden)]
pub use {tree_sitter, tree_sitter_json};

mod diagnostic_styles;
#[doc(hidden)]
pub use diagnostic_styles::*;

#[cfg(feature = "tree-sitter")]
mod input_adapter;
#[cfg(feature = "tree-sitter")]
#[doc(hidden)]
pub use input_adapter::input_highlighter_factory;

// The lighter highlighter, used when tree-sitter is not enabled.
#[cfg(all(feature = "syntect", not(feature = "tree-sitter")))]
mod syntect_backend;
#[cfg(all(feature = "syntect", not(feature = "tree-sitter")))]
#[doc(hidden)]
pub use syntect_backend::{highlight_code, input_highlighter_factory};

#[cfg(not(any(feature = "tree-sitter", feature = "syntect")))]
#[doc(hidden)]
pub fn input_highlighter_factory() -> crate::input::InputHighlighterFactory {
    std::rc::Rc::new(|_| None)
}

// Native implementation with full tree-sitter support
#[cfg(feature = "tree-sitter")]
mod languages;
#[cfg(feature = "tree-sitter")]
#[path = "highlighter.rs"]
mod parser;
#[cfg(feature = "tree-sitter")]
mod registry;

#[cfg(feature = "tree-sitter")]
pub use languages::*;
#[cfg(feature = "tree-sitter")]
#[doc(hidden)]
pub use parser::parse_input_bytes;
#[cfg(feature = "tree-sitter")]
pub use parser::*;
#[cfg(feature = "tree-sitter")]
pub use registry::*;

// WASM stub implementation (no tree-sitter support or disabled)
#[cfg(not(feature = "tree-sitter"))]
mod wasm_stub;
#[cfg(not(feature = "tree-sitter"))]
pub use wasm_stub::*;
