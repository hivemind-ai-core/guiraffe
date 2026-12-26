//! The highlighter module without tree-sitter: for WASM, or a native build
//! that chose `syntect` or no highlighter at all. Syntax highlighting itself
//! comes from `syntect_backend` when that feature is on; the theme types here
//! are shared either way.
//!
//! Note: diagnostics.rs is available in WASM, only syntax highlighting requires stubs.

use gpui::{HighlightStyle, SharedString};
use guiraffe_core::color_theme::HighlightTheme;
use std::ops::Range;
use std::time::Duration;

/// The syntax tree placeholder of a build without tree-sitter.
pub struct Tree;

// Syntax highlighter stub. With `syntect` it names highlights for the
// presentations that resolve styles themselves, such as a diff.
pub struct SyntaxHighlighter {
    #[allow(dead_code)]
    language: SharedString,
}

impl SyntaxHighlighter {
    pub fn new(language: impl AsRef<str>) -> Self {
        Self {
            language: language.as_ref().to_owned().into(),
        }
    }

    pub fn highlight(&self, _text: &ropey::Rope) -> Vec<(Range<usize>, HighlightStyle)> {
        Vec::new()
    }

    pub fn styles(
        &self,
        range: &Range<usize>,
        _theme: &HighlightTheme,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        // If the matched styles is empty, return a default range.
        vec![(range.clone(), HighlightStyle::default())]
    }

    pub fn update(
        &mut self,
        _edit: Option<crate::input::InputEdit>,
        _text: &ropey::Rope,
        _timeout: Option<Duration>,
    ) -> bool {
        // No-op in WASM
        true
    }

    pub fn edit_tree(&mut self, _edit: Option<crate::input::InputEdit>, _text: &ropey::Rope) {
        // No-op in WASM
    }

    pub fn language(&self) -> &SharedString {
        static EMPTY: SharedString = SharedString::new_static("");
        &EMPTY
    }

    pub fn text(&self) -> &ropey::Rope {
        static EMPTY_ROPE: LazyLock<ropey::Rope> = LazyLock::new(ropey::Rope::new);
        &EMPTY_ROPE
    }

    pub fn tree(&self) -> Option<&Tree> {
        None
    }
}

// Language enum stub
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    Unknown,
}

impl Language {
    pub const fn from_str(_name: &str) -> Self {
        Language::Unknown
    }

    pub fn name(&self) -> &'static str {
        "unknown"
    }

    pub fn config(&self) -> GrammarConfig {
        GrammarConfig {
            name: "unknown".into(),
        }
    }

    pub fn all() -> impl Iterator<Item = Self> {
        std::iter::once(Language::Unknown)
    }
}

// Language config stub (without tree_sitter::Language)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageConfig {
    pub name: SharedString,
}

/// Explicit name for grammar resources; editing rules use `input::language_config::LanguageConfig`.
pub type GrammarConfig = LanguageConfig;

impl LanguageConfig {
    pub fn has_grammar(&self) -> bool {
        false
    }
}

use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

// Language registry stub
pub struct LanguageRegistry {
    languages: Mutex<HashMap<SharedString, GrammarConfig>>,
}

impl LanguageRegistry {
    pub fn singleton() -> &'static LazyLock<LanguageRegistry> {
        static INSTANCE: LazyLock<LanguageRegistry> = LazyLock::new(|| LanguageRegistry {
            languages: Mutex::new(HashMap::new()),
        });
        &INSTANCE
    }

    pub fn register(&self, lang: &str, config: &GrammarConfig) {
        self.languages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(lang.to_string().into(), config.clone());
    }

    #[doc(hidden)]
    pub fn editing_language_name(&self, name: &str) -> SharedString {
        self.languages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_key_value(name)
            .map(|(name, _)| name.clone())
            .unwrap_or_else(|| super::language_name(name))
    }

    pub fn languages(&self) -> Vec<SharedString> {
        self.languages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect()
    }

    pub fn language(&self, name: &str) -> Option<GrammarConfig> {
        self.languages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(name)
            .cloned()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test assertions")]
mod registry_compat_tests {
    use super::*;

    #[test]
    fn registrations_preserve_exact_names_without_alias_fallback() {
        let registry = LanguageRegistry {
            languages: Mutex::new(HashMap::new()),
        };
        registry.register(
            "json",
            &LanguageConfig {
                name: "canonical".into(),
            },
        );
        assert!(registry.language("jsonc").is_none());
        registry.register(
            "jsonc",
            &LanguageConfig {
                name: "custom alias".into(),
            },
        );
        registry.register(
            "JSON",
            &LanguageConfig {
                name: "custom uppercase".into(),
            },
        );
        assert_eq!(registry.language("json").unwrap().name, "canonical");
        assert_eq!(registry.language("jsonc").unwrap().name, "custom alias");
        assert_eq!(registry.language("JSON").unwrap().name, "custom uppercase");
        assert!(registry.language("Json").is_none());
        let mut names = registry.languages();
        names.sort();
        assert_eq!(names, vec!["JSON", "json", "jsonc"]);
        assert_eq!(registry.editing_language_name("jsonc"), "jsonc");
        assert_eq!(registry.editing_language_name("JSON"), "JSON");
        assert_eq!(registry.editing_language_name("pyi"), "python");
    }
}
