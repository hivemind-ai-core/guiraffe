use gpui::SharedString;
use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use anyhow::Result;

use crate::highlighter::languages;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageConfig {
    pub name: SharedString,
    pub language: Option<tree_sitter::Language>,
    pub injection_languages: Vec<SharedString>,
    pub highlights: SharedString,
    pub injections: SharedString,
    pub locals: SharedString,
}

/// Explicit name for grammar resources; editing rules use `input::language_config::LanguageConfig`.
pub type GrammarConfig = LanguageConfig;

impl LanguageConfig {
    pub fn new(
        name: impl Into<SharedString>,
        language: tree_sitter::Language,
        injection_languages: Vec<SharedString>,
        highlights: &str,
        injections: &str,
        locals: &str,
    ) -> Self {
        Self {
            name: name.into(),
            language: Some(language),
            injection_languages,
            highlights: SharedString::from(highlights.to_string()),
            injections: SharedString::from(injections.to_string()),
            locals: SharedString::from(locals.to_string()),
        }
    }

    /// A plain text language without a grammar, it will never be parsed.
    pub fn plain(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            language: None,
            injection_languages: vec![],
            highlights: SharedString::default(),
            injections: SharedString::default(),
            locals: SharedString::default(),
        }
    }

    /// Whether this language has a grammar to parse with.
    pub fn has_grammar(&self) -> bool {
        self.language.is_some()
    }
}

/// A factory that produces a fresh Tree-sitter parser and grammar for a language.
///
/// Dynamic grammars (for example WASM-compiled parsers loaded at runtime) register
/// a factory here; when the highlighter needs to parse a buffer it prefers the
/// factory over the statically linked grammar.
pub type LanguageParserFactory =
    Arc<dyn Fn() -> Result<(tree_sitter::Parser, tree_sitter::Language)> + Send + Sync>;

/// Registry for code highlighter languages.
pub struct LanguageRegistry {
    languages: Mutex<HashMap<SharedString, GrammarConfig>>,
    parser_factories: Mutex<HashMap<SharedString, LanguageParserFactory>>,
    /// Bumped by every registration; see [`Self::generation`].
    generation: AtomicU64,
}

impl LanguageRegistry {
    /// Returns the singleton instance of the `LanguageRegistry` with default languages and themes.
    pub fn singleton() -> &'static LazyLock<LanguageRegistry> {
        static INSTANCE: LazyLock<LanguageRegistry> = LazyLock::new(|| LanguageRegistry {
            languages: Mutex::new(
                languages::Language::all()
                    .map(|language| (language.name().into(), language.config()))
                    .collect(),
            ),
            parser_factories: Mutex::new(HashMap::new()),
            generation: AtomicU64::new(0),
        });
        &INSTANCE
    }

    /// Registers a new language configuration to the registry.
    pub fn register(&self, lang: &str, config: &GrammarConfig) {
        self.languages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(lang.to_string().into(), config.clone());
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// Registers a parser factory for a dynamically loaded language.
    ///
    /// The factory takes precedence over the language's statically linked grammar
    /// whenever a buffer in that language is parsed.
    pub fn register_parser_factory(&self, lang: &str, factory: LanguageParserFactory) {
        self.parser_factories
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(lang.to_string().into(), factory);
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// A counter that changes whenever a language or parser factory is
    /// registered, so caches of highlighted output can tell when a language
    /// they could not resolve before may now resolve.
    #[doc(hidden)]
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// Returns a fresh parser and grammar for `name`, preferring a registered
    /// parser factory over the statically linked grammar.
    #[doc(hidden)]
    pub fn parser(&self, name: &str) -> Result<(tree_sitter::Parser, tree_sitter::Language)> {
        let config = self
            .language(name)
            .ok_or_else(|| anyhow::anyhow!("language {name:?} is not registered"))?;
        // Bind the clone in its own statement so the guard is dropped before
        // calling the factory. Otherwise a factory that re-enters the registry
        // self-deadlocks on the non-reentrant mutex, every call is serialized
        // behind the factory, and a panicking factory poisons the singleton.
        let factory = self
            .parser_factories
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&config.name)
            .cloned();
        if let Some(factory) = factory {
            return factory();
        }

        let language = config
            .language
            .ok_or_else(|| anyhow::anyhow!("language {name:?} has no grammar"))?;
        Ok((tree_sitter::Parser::new(), language))
    }

    /// Returns whether `name` can produce a parser, either through a registered
    /// parser factory or a statically linked grammar.
    #[doc(hidden)]
    pub fn has_parser(&self, name: &str) -> bool {
        let Some(config) = self.language(name) else {
            return false;
        };

        config.language.is_some()
            || self
                .parser_factories
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains_key(&config.name)
    }

    /// Returns the grammar for `name`, preferring a registered parser factory.
    #[doc(hidden)]
    pub fn grammar(&self, name: &str) -> Result<tree_sitter::Language> {
        Ok(self.parser(name)?.1)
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

    /// Returns a list of all registered language names.
    pub fn languages(&self) -> Vec<SharedString> {
        self.languages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .cloned()
            .collect()
    }

    /// Returns the language configuration for the given language name.
    pub fn language(&self, name: &str) -> Option<GrammarConfig> {
        let languages = self
            .languages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        languages.get(name).cloned().or_else(|| {
            languages::Language::from_name(name)
                .and_then(|language| languages.get(language.name()).cloned())
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test assertions")]
mod tests {
    use crate::highlighter::GrammarConfig;

    #[test]
    fn registry_recovers_after_a_writer_panics() {
        let registry = super::LanguageRegistry {
            languages: Default::default(),
            parser_factories: Default::default(),
            generation: Default::default(),
        };
        registry.register("before", &GrammarConfig::plain("before"));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = registry.languages.lock().unwrap();
            panic!("simulated registry writer failure");
        }));
        assert!(result.is_err());
        registry.register("after", &GrammarConfig::plain("after"));
        assert!(registry.language("before").is_some());
        assert!(registry.language("after").is_some());
    }

    #[test]
    fn registrations_preserve_exact_names_before_alias_fallback() {
        let registry = super::LanguageRegistry {
            languages: std::sync::Mutex::new(std::collections::HashMap::new()),
            parser_factories: std::sync::Mutex::new(std::collections::HashMap::new()),
            generation: std::sync::atomic::AtomicU64::new(0),
        };
        registry.register("json", &GrammarConfig::plain("canonical"));
        assert_eq!(registry.language("jsonc").unwrap().name, "canonical");
        registry.register("jsonc", &GrammarConfig::plain("custom alias"));
        registry.register("JSON", &GrammarConfig::plain("custom uppercase"));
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

    #[cfg(not(feature = "tree-sitter-typescript"))]
    #[test]
    fn custom_canonical_registration_does_not_enable_disabled_aliases() {
        let registry = super::LanguageRegistry {
            languages: std::sync::Mutex::new(std::collections::HashMap::new()),
            parser_factories: std::sync::Mutex::new(std::collections::HashMap::new()),
            generation: std::sync::atomic::AtomicU64::new(0),
        };
        registry.register("typescript", &GrammarConfig::plain("typescript"));
        assert!(registry.language("ts").is_none());
        registry.register("ts", &GrammarConfig::plain("custom"));
        assert_eq!(registry.language("ts").unwrap().name, "custom");
    }

    #[test]
    fn public_language_lookup_retains_case_sensitive_aliases() {
        use super::languages::Language;
        assert_eq!(Language::from_str("jsonc"), Language::Json);
        assert_eq!(Language::from_str("JSON"), Language::Plain);
        assert_eq!(Language::from_str("pyi"), Language::Plain);
        #[cfg(feature = "tree-sitter-typescript")]
        {
            assert_eq!(Language::from_str("typescript"), Language::TypeScript);
            assert_eq!(Language::from_str("ts"), Language::TypeScript);
        }
    }

    #[test]
    fn test_registry() {
        use super::LanguageRegistry;
        let registry = LanguageRegistry::singleton();
        registry.register(
            "foo",
            &GrammarConfig::new("foo", tree_sitter_json::LANGUAGE.into(), vec![], "", "", ""),
        );

        assert!(registry.language("foo").is_some());
        assert!(registry.language("json").is_some());
        assert!(registry.language("text").is_some());
        assert!(registry.language("unknown").is_none());

        #[cfg(feature = "tree-sitter-rust")]
        {
            assert!(registry.language("rust").is_some());
            assert!(registry.language("rs").is_some());
        }
        #[cfg(not(feature = "tree-sitter-rust"))]
        {
            assert!(registry.language("rust").is_none());
            assert!(registry.language("rs").is_none());
        }

        #[cfg(feature = "tree-sitter-javascript")]
        {
            assert!(registry.language("javascript").is_some());
            assert!(registry.language("js").is_some());
        }
        #[cfg(not(feature = "tree-sitter-javascript"))]
        {
            assert!(registry.language("javascript").is_none());
            assert!(registry.language("js").is_none());
        }
    }

    #[test]
    fn dynamic_language_uses_registered_parser_factory() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        use super::LanguageRegistry;

        let registry = LanguageRegistry::singleton();
        let called = Arc::new(AtomicBool::new(false));
        registry.register(
            "__dynamic_json__",
            &GrammarConfig::new(
                "__dynamic_json__",
                tree_sitter_json::LANGUAGE.into(),
                vec![],
                "",
                "",
                "",
            ),
        );
        registry.register_parser_factory("__dynamic_json__", {
            let called = called.clone();
            Arc::new(move || {
                called.store(true, Ordering::Relaxed);
                Ok((
                    tree_sitter::Parser::new(),
                    tree_sitter_json::LANGUAGE.into(),
                ))
            })
        });

        let (_, language) = registry.parser("__dynamic_json__").unwrap();

        assert!(called.load(Ordering::Relaxed));
        assert_eq!(language, tree_sitter_json::LANGUAGE.into());
    }

    #[test]
    fn factory_only_language_highlights_without_static_grammar() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };

        use super::LanguageRegistry;
        use crate::highlighter::SyntaxHighlighter;

        let registry = LanguageRegistry::singleton();
        let called = Arc::new(AtomicBool::new(false));
        // No statically linked grammar: `language` is `None`, so the grammar can
        // only come from the registered factory.
        registry.register(
            "__dynamic_factory_only__",
            &GrammarConfig::plain("__dynamic_factory_only__"),
        );
        assert!(
            !registry
                .language("__dynamic_factory_only__")
                .unwrap()
                .has_grammar()
        );
        registry.register_parser_factory("__dynamic_factory_only__", {
            let called = called.clone();
            Arc::new(move || {
                called.store(true, Ordering::Relaxed);
                Ok((
                    tree_sitter::Parser::new(),
                    tree_sitter_json::LANGUAGE.into(),
                ))
            })
        });

        let highlighter = SyntaxHighlighter::new("__dynamic_factory_only__");

        assert!(called.load(Ordering::Relaxed));
        assert_eq!(highlighter.language().as_ref(), "__dynamic_factory_only__");
    }
}
