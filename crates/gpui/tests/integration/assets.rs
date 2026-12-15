use guiraffe_gpui::{AssetSource, IntoElement, ParentElement, assets::IconName};

guiraffe_gpui::assets::icon_assets!(AppAssets, [Search, Check]);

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

#[cfg(feature = "component")]
#[test]
fn component_accepts_shared_names_and_preserves_legacy_views() {
    use guiraffe_gpui::component::{Icon, IconNameExt};
    use guiraffe_gpui::component::{IconName as LegacyIconName, IconNamed};
    let _: fn(LegacyIconName, &mut guiraffe_gpui::App) -> guiraffe_gpui::Entity<Icon> =
        LegacyIconName::view;
    assert_eq!(LegacyIconName::Search.path(), "icons/search.svg");
    let _: guiraffe_gpui::AnyElement = LegacyIconName::Search.into();
    let shared: IconName = LegacyIconName::Search.into();
    assert_eq!(shared, IconName::Search);
    let _ = Icon::new(shared);
    let _ = Icon::new(IconName::Accessibility);
    let _ = Icon::new(LegacyIconName::Search);
    let _: fn(IconName, &mut guiraffe_gpui::App) -> guiraffe_gpui::Entity<Icon> = IconNameExt::view;
}
