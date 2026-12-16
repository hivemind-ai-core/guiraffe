use gpui::IntoElement;

use crate::TextSelectionScopeId;

/// Marks an element subtree as belonging to a text-selection scope.
pub trait TextSelectionScopeExt: IntoElement + Sized {
    /// Marks this element subtree as belonging to a text-selection scope.
    fn text_selection_scope(self, scope: TextSelectionScopeId) -> impl IntoElement {
        crate::text_selection::text_selection_scope(scope, self)
    }
}

impl<T: IntoElement> TextSelectionScopeExt for T {}
