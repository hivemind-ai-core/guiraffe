//! The rich text view, from `guiraffe_text::styled`.

pub use crate::kit::base::text::{
    InlineElement, InlineRenderContext, MarkdownBlockParserFn, MarkdownBlockRenderFn,
    MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin, RangeHighlight,
    RangeHighlightError, RenderedText, SelectionFormat, TableData, TaskToggleEvent, TextViewMotion,
    TextViewState, markdown_ast,
};
pub use guiraffe_text::styled::{
    FrontmatterPlugin, Text, TextView, TextViewLayoutState, TextViewPlugin, TextViewPrepaintState,
    TextViewStyle, html, markdown,
};

#[cfg(test)]
mod window_selection;

#[cfg(test)]
mod tests {
    #[cfg(guiraffe_tree_sitter)]
    #[gpui::test]
    fn component_initialization_installs_default_code_highlighting(cx: &mut gpui::TestAppContext) {
        cx.update(crate::kit::init);

        cx.update(|cx| {
            assert!(crate::kit::base::TextViewDefaults::global(cx).has_code_block_highlighter());
        });
    }

    #[test]
    fn test_text_view_builder() {
        let mut style = super::TextViewStyle::default();
        style.highlight_theme = crate::kit::highlighter::HighlightTheme::default_dark();

        let _: super::TextView = super::markdown("# compatible")
            .style(style)
            .selectable(true)
            .scrollable(true)
            .image_source(|uri| gpui::ImageSource::from(std::path::PathBuf::from(uri.as_ref())))
            .on_task_toggle(|_event, _, _| {});
    }

    #[test]
    fn legacy_text_view_keeps_element_associated_types() {
        fn assert_element_types<T>()
        where
            T: gpui::Element<
                    RequestLayoutState = super::TextViewLayoutState,
                    PrepaintState = super::TextViewPrepaintState,
                >,
        {
        }

        assert_element_types::<super::TextView>();
    }
}
