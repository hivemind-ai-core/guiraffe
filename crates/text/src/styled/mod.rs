//! The styled rich text element: [`TextView`] with its [`TextViewStyle`],
//! code block highlighting with the syntax highlighter, and the front matter
//! plugin. Moved from Kit (#299).

#![allow(clippy::style, clippy::complexity, clippy::perf, clippy::unwrap_used)]

mod compat;
mod frontmatter;
mod style;

pub use compat::{
    Text, TextView, TextViewLayoutState, TextViewPlugin, TextViewPrepaintState, html, markdown,
    refine_text_view_style,
};
pub use frontmatter::FrontmatterPlugin;
pub use style::TextViewStyle;

pub use crate::text::{
    InlineElement, InlineRenderContext, MarkdownBlockParserFn, MarkdownBlockRenderFn,
    MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin, RangeHighlight,
    RangeHighlightError, RenderedText, SelectionFormat, TableData, TaskToggleEvent, TextViewMotion,
    TextViewState, markdown_ast,
};

#[cfg(any(feature = "tree-sitter", feature = "syntect"))]
use std::cell::RefCell;
#[cfg(feature = "tree-sitter")]
use std::collections::VecDeque;

#[cfg(feature = "tree-sitter")]
use crate::input::{InputEdit, Point, RopeExt as _};
#[cfg(feature = "tree-sitter")]
use ropey::Rope;

#[cfg(feature = "tree-sitter")]
use crate::highlighter::{LanguageRegistry, SyntaxHighlighter};

#[cfg(feature = "tree-sitter")]
pub fn component_code_block_highlighter(
    highlight_theme: std::sync::Arc<crate::highlighter::HighlightTheme>,
) -> impl Fn(&crate::text::CodeBlock) -> Vec<(std::ops::Range<usize>, gpui::HighlightStyle)>
+ Send
+ Sync
+ 'static {
    move |block| {
        thread_local! {
            static HIGHLIGHTERS: RefCell<(u64, VecDeque<(gpui::SharedString, SyntaxHighlighter)>)> =
                const { RefCell::new((0, VecDeque::new())) };
        }

        let Some(lang) = block.lang() else {
            return Vec::new();
        };
        let code = block.code();
        HIGHLIGHTERS.with(|cache| {
            let mut state = cache.borrow_mut();
            let (cached_generation, cache) = &mut *state;
            let registry = LanguageRegistry::singleton();
            let generation = registry.generation();
            if *cached_generation != generation {
                cache.clear();
                *cached_generation = generation;
            }
            let Some(config) = registry.language(lang.as_ref()) else {
                return Vec::new();
            };
            let cached = cache
                .iter()
                .position(|(name, _)| name == &config.name)
                .and_then(|index| cache.remove(index));
            let (_, mut highlighter) = cached
                .unwrap_or_else(|| (config.name.clone(), SyntaxHighlighter::new(lang.as_ref())));

            let old_end_byte = highlighter.text().len();
            let old_end_position = highlighter.text().offset_to_point(old_end_byte);
            let code_rope = Rope::from_str(code.as_ref());
            let edit = InputEdit {
                start_byte: 0,
                old_end_byte,
                new_end_byte: code.len(),
                start_position: Point::new(0, 0),
                old_end_position,
                new_end_position: code_rope.offset_to_point(code.len()),
            };
            highlighter.update_input(Some(edit), &code_rope, None);
            let styles = highlighter.styles(&(0..code.len()), highlight_theme.as_ref());
            if code.len() <= 64 * 1024 {
                cache.push_front((config.name, highlighter));
                cache.truncate(8);
            }
            styles
        })
    }
}

/// The syntect counterpart: syntect keeps no state between calls, and the
/// highlights of an unchanged block are cached by the text view itself.
#[cfg(all(feature = "syntect", not(feature = "tree-sitter")))]
pub fn component_code_block_highlighter(
    highlight_theme: std::sync::Arc<crate::highlighter::HighlightTheme>,
) -> impl Fn(&crate::text::CodeBlock) -> Vec<(std::ops::Range<usize>, gpui::HighlightStyle)>
+ Send
+ Sync
+ 'static {
    move |block| match block.lang() {
        Some(lang) => crate::highlighter::highlight_code(
            lang.as_ref(),
            block.code().as_ref(),
            highlight_theme.as_ref(),
        ),
        None => Vec::new(),
    }
}

/// The type [`shared_code_block_highlighter`] returns.
#[cfg(any(feature = "tree-sitter", feature = "syntect"))]
pub(crate) type SharedCodeBlockHighlighter = dyn Fn(&crate::text::CodeBlock) -> Vec<(std::ops::Range<usize>, gpui::HighlightStyle)>
    + Send
    + Sync;

/// The [`component_code_block_highlighter`] for `highlight_theme`, built once
/// and handed out again for the same theme.
///
/// A code block reuses its highlights only while the highlighter is the same
/// `Arc`, and a text view with a custom theme is laid out every frame, so a
/// fresh highlighter per frame reparsed every code block with tree-sitter on
/// every frame. Each entry keeps its theme alive, so only the most recent few
/// themes are kept.
///
/// Entries are also keyed on the [`LanguageRegistry`] generation: registering
/// a language drops them, so the next frame gets a new highlighter and code
/// blocks painted before the language existed are highlighted again.
#[cfg(any(feature = "tree-sitter", feature = "syntect"))]
pub fn shared_code_block_highlighter(
    highlight_theme: &std::sync::Arc<crate::highlighter::HighlightTheme>,
) -> std::sync::Arc<SharedCodeBlockHighlighter> {
    // Syntect's languages are fixed at build time, so its entries never go stale.
    #[cfg(feature = "tree-sitter")]
    let generation = LanguageRegistry::singleton().generation();
    #[cfg(not(feature = "tree-sitter"))]
    let generation = 0;
    shared_code_block_highlighter_at(highlight_theme, generation)
}

/// [`shared_code_block_highlighter`] at an explicit registry `generation`.
#[cfg(any(feature = "tree-sitter", feature = "syntect"))]
fn shared_code_block_highlighter_at(
    highlight_theme: &std::sync::Arc<crate::highlighter::HighlightTheme>,
    generation: u64,
) -> std::sync::Arc<SharedCodeBlockHighlighter> {
    use std::sync::Arc;

    use crate::highlighter::HighlightTheme;

    /// The registry generation the entries were built at, and the entries.
    type SharedHighlighters = (
        u64,
        Vec<(Arc<HighlightTheme>, Arc<SharedCodeBlockHighlighter>)>,
    );

    const CAPACITY: usize = 4;
    thread_local! {
        static SHARED: RefCell<SharedHighlighters> = const { RefCell::new((0, Vec::new())) };
    }

    SHARED.with(|cache| {
        let (cached_generation, shared) = &mut *cache.borrow_mut();
        if *cached_generation != generation {
            *cached_generation = generation;
            shared.clear();
        }
        if let Some((_, highlighter)) = shared
            .iter()
            .find(|(theme, _)| Arc::ptr_eq(theme, highlight_theme))
        {
            return highlighter.clone();
        }

        let highlighter: Arc<SharedCodeBlockHighlighter> =
            Arc::new(component_code_block_highlighter(highlight_theme.clone()));
        if shared.len() == CAPACITY {
            shared.remove(0);
        }
        shared.push((highlight_theme.clone(), highlighter.clone()));
        highlighter
    })
}

#[cfg(test)]
mod tests {
    /// The component highlighter is the only place that still knows about
    /// `LanguageRegistry` and `HighlightTheme`, so these two cases follow it
    /// here from the code block it used to live in.
    /// A Markdown code fence in a language tree-sitter is not built with —
    /// TOML here — is highlighted by syntect in a build that chose it.
    #[cfg(all(feature = "syntect", not(feature = "tree-sitter")))]
    #[test]
    fn syntect_highlights_a_code_fence() {
        use crate::text::CodeBlock;

        use crate::highlighter::HighlightTheme;

        let code = "[package]\nname = \"demo\"\n";
        let highlighter = super::component_code_block_highlighter(HighlightTheme::default_light());
        let styles = highlighter(&CodeBlock::from_code(code, Some("toml")));
        let string = code.find("\"demo\"").unwrap();
        assert!(
            styles
                .iter()
                .any(|(range, style)| range.contains(&string) && style.color.is_some()),
            "the string must be colored: {styles:?}"
        );
        assert_eq!(
            styles.last().map(|(range, _)| range.end),
            Some(code.len()),
            "the runs cover the whole block"
        );
        assert!(highlighter(&CodeBlock::from_code(code, Some("no-such-language"))).is_empty());
    }

    #[cfg(feature = "tree-sitter")]
    mod code_block_highlighter {
        use std::ops::Range;

        use crate::text::CodeBlock;
        use gpui::{HighlightStyle, Hsla, SharedString};

        use crate::highlighter::{HighlightTheme, LanguageConfig, LanguageRegistry};

        fn register_json(lang: &SharedString) {
            LanguageRegistry::singleton().register(
                lang.as_ref(),
                &LanguageConfig::new(
                    lang.clone(),
                    tree_sitter_json::LANGUAGE.into(),
                    vec![],
                    "(number) @number",
                    "",
                    "",
                ),
            );
        }

        fn color_at(
            styles: &[(Range<usize>, HighlightStyle)],
            range: Range<usize>,
        ) -> Option<Hsla> {
            styles
                .iter()
                .find(|(span, _)| span.start <= range.start && span.end >= range.end)
                .and_then(|(_, style)| style.color)
        }

        #[test]
        fn registering_a_language_refreshes_the_cached_highlighter() {
            let lang = SharedString::from("json-cache-test");
            let code = SharedString::from(r#"{"value": 42}"#);
            let number = code.find("42").unwrap()..code.find("42").unwrap() + 2;
            let highlighter =
                super::super::component_code_block_highlighter(HighlightTheme::default_light());

            // The first call caches a plain-text highlighter for the unknown
            // language; the cache must not outlive the registration.
            let block = CodeBlock::from_code(code.clone(), Some(lang.clone()));
            assert_eq!(color_at(&highlighter(&block), number.clone()), None);

            register_json(&lang);

            let block = CodeBlock::from_code(code, Some(lang));
            assert!(
                color_at(&highlighter(&block), number).is_some(),
                "a newly registered language must reach the cached highlighter"
            );
        }

        #[test]
        fn styles_follow_the_highlight_theme_they_were_built_with() {
            let lang = SharedString::from("json-theme-test");
            register_json(&lang);
            let code = SharedString::from(r#"{"value": 42}"#);
            let number = code.find("42").unwrap()..code.find("42").unwrap() + 2;

            let light = HighlightTheme::default_light();
            let dark = HighlightTheme::default_dark();
            let light_number = light.style("number").and_then(|style| style.color);
            let dark_number = dark.style("number").and_then(|style| style.color);
            assert_ne!(
                light_number, dark_number,
                "the default themes must use different number colors"
            );

            let block = CodeBlock::from_code(code, Some(lang));
            let light_styles = super::super::component_code_block_highlighter(light)(&block);
            let dark_styles = super::super::component_code_block_highlighter(dark)(&block);

            assert_eq!(color_at(&light_styles, number.clone()), light_number);
            assert_eq!(
                color_at(&dark_styles, number),
                dark_number,
                "a theme change must not reuse syntax styles from the previous theme"
            );
        }

        #[test]
        fn shared_highlighter_is_reused_for_the_same_theme() {
            // An explicit generation, so registrations by tests running in
            // parallel cannot drop the entries between calls.
            const GENERATION: u64 = u64::MAX;
            let light = HighlightTheme::default_light();
            let dark = HighlightTheme::default_dark();

            let first = super::super::shared_code_block_highlighter_at(&light, GENERATION);
            let again = super::super::shared_code_block_highlighter_at(&light, GENERATION);
            let other = super::super::shared_code_block_highlighter_at(&dark, GENERATION);

            // Code blocks keep their highlights only while the highlighter is
            // the same `Arc`.
            assert!(std::sync::Arc::ptr_eq(&first, &again));
            assert!(!std::sync::Arc::ptr_eq(&first, &other));
        }

        #[test]
        fn registering_a_language_replaces_the_shared_highlighter() {
            let light = HighlightTheme::default_light();

            let before = super::super::shared_code_block_highlighter_at(&light, u64::MAX - 1);
            let after = super::super::shared_code_block_highlighter_at(&light, u64::MAX - 2);

            // A new `Arc` makes code blocks painted before the registration
            // highlight again.
            assert!(!std::sync::Arc::ptr_eq(&before, &after));
        }
    }
}
