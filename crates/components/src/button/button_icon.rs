use crate::{
    Loader,
    icon::Icon,
    kit::{Sizable, Size},
};
use gpui::{App, IntoElement, RenderOnce, Window};

/// Button icon which can be an Icon or Spinner, used for `icon` method of Button.
#[doc(hidden)]
#[derive(IntoElement)]
pub struct ButtonIcon {
    icon: Icon,
    loading_icon: Option<Icon>,
    loading: bool,
    size: Size,
}

impl<T> From<T> for ButtonIcon
where
    T: Into<Icon>,
{
    fn from(icon: T) -> Self {
        ButtonIcon::new(icon)
    }
}

impl ButtonIcon {
    /// Creates a new ButtonIcon with the given icon.
    pub fn new(icon: impl Into<Icon>) -> Self {
        Self {
            icon: icon.into(),
            loading_icon: None,
            loading: false,
            size: Size::Medium,
        }
    }

    pub(crate) fn loading_icon(mut self, icon: Option<Icon>) -> Self {
        self.loading_icon = icon;
        self
    }

    pub(crate) fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }
}

impl Sizable for ButtonIcon {
    fn with_size(mut self, size: impl Into<crate::kit::Size>) -> Self {
        self.size = size.into();
        self
    }
}

impl RenderOnce for ButtonIcon {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        if self.loading {
            if self.icon.is_spinner() {
                self.icon.with_size(self.size).into_any_element()
            } else {
                self.loading_icon
                    .map_or_else(Loader::spinner, Icon::spinning)
                    .with_size(self.size)
                    .into_any_element()
            }
        } else {
            self.icon.with_size(self.size).into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icon::IconName;

    #[gpui::test]
    fn test_button_icon_builder(_cx: &mut gpui::TestAppContext) {
        let custom_icon = Icon::new(IconName::Loader);
        let icon = ButtonIcon::new(IconName::Plus)
            .loading(true)
            .loading_icon(Some(custom_icon))
            .large();

        assert!(icon.loading);
        assert!(icon.loading_icon.is_some());
        assert_eq!(icon.size, Size::Large);
    }

    #[gpui::test]
    fn test_button_icon_variant_types(_cx: &mut gpui::TestAppContext) {
        // Test Icon variant
        let icon_variant = Icon::new(IconName::Plus);
        assert!(!icon_variant.is_spinner());

        // Test Spinner variant
        let spinner_variant = Loader::spinner();
        assert!(spinner_variant.is_spinner());
    }

    #[test]
    fn test_custom_data_icon_converts_through_component_slots() {
        use crate::{icon::IconSource, kit::menu::PopupMenuItem};

        struct Search;
        impl From<Search> for Icon {
            fn from(_: Search) -> Self {
                Icon::default().data(include_bytes!("../../../icons/assets/kit/search.svg"))
            }
        }

        let button = ButtonIcon::from(Search)
            .loading(true)
            .loading_icon(Some(Search.into()));
        let icon = button.icon;
        assert!(matches!(icon.source_ref(), IconSource::Data(_)));
        assert!(button.loading);
        assert!(matches!(
            button
                .loading_icon
                .unwrap_or_else(|| panic!("missing loading icon"))
                .source_ref(),
            IconSource::Data(_)
        ));

        let menu = PopupMenuItem::new("Search").icon(Search);
        let PopupMenuItem::Item {
            icon: Some(icon), ..
        } = menu
        else {
            panic!("custom data icons must be accepted by menu slots");
        };
        assert!(matches!(icon.source_ref(), IconSource::Data(_)));
    }
}
