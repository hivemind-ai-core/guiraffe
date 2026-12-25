use guiraffe_gpui::{AssetSource, IntoElement, ParentElement};
use guiraffe_icons::IconName;

guiraffe_icons::icon_assets!(AppAssets, [Search, Check]);

#[test]
fn assets_are_usable_through_kit_without_component() {
    let _ = guiraffe_gpui::div()
        .child(IconName::Search)
        .into_any_element();
    assert!(AppAssets.load(&IconName::Search.path()).unwrap().is_some());
    assert!(
        AppAssets
            .load(&IconName::Accessibility.path())
            .unwrap()
            .is_none()
    );
}

#[test]
fn component_uses_the_shared_names_for_elements_and_views() {
    use guiraffe_components::icon::IconName as ComponentIconName;
    use guiraffe_components::{icon::Icon, icon::IconNameExt};
    let _: fn(ComponentIconName, &mut guiraffe_gpui::App) -> guiraffe_gpui::Entity<Icon> =
        ComponentIconName::view;
    assert_eq!(ComponentIconName::Search.path(), "icons/search.svg");
    let _: guiraffe_gpui::AnyElement = ComponentIconName::Search.into();
    let shared: IconName = ComponentIconName::Search;
    assert_eq!(shared, IconName::Search);
    let _ = Icon::new(shared);
    let _ = Icon::new(IconName::Accessibility);
    let _ = Icon::new(ComponentIconName::Search);
    let _: fn(IconName, &mut guiraffe_gpui::App) -> guiraffe_gpui::Entity<Icon> = IconNameExt::view;
}
