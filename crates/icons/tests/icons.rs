#![allow(clippy::unwrap_used)]
#![cfg(not(target_family = "wasm"))]

use guiraffe_gpui::{AssetSource, IntoElement};
use guiraffe_icons::{GuiraffeAssets, IconName};
use std::collections::BTreeSet;

const COMPONENT: GuiraffeAssets = GuiraffeAssets::COMPONENT;

#[test]
fn every_named_icon_is_available_in_the_asset_source() {
    let assets = GuiraffeAssets::default();
    let named: BTreeSet<_> = IconName::ALL.iter().map(|icon| icon.path()).collect();
    let bundled: BTreeSet<_> = assets.list("icons/").unwrap().into_iter().collect();
    assert_eq!(
        named.len(),
        IconName::ALL.len(),
        "each name has a distinct path"
    );
    assert_eq!(named, bundled);
    for path in named {
        let bytes = assets.load(&path).unwrap().unwrap();
        let file = path.trim_start_matches("icons/");
        let expected = ["lucide", "guiraffe", "kit"]
            .into_iter()
            .map(|dir| {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("assets")
                    .join(dir)
                    .join(file)
            })
            .find(|path| path.is_file())
            .unwrap();
        assert_eq!(bytes.as_ref(), std::fs::read(expected).unwrap(), "{path}");
        assert!(
            std::str::from_utf8(&bytes).unwrap().contains("<svg"),
            "{path}"
        );
    }
}

#[test]
fn shared_names_work_without_component() {
    assert_eq!(IconName::Accessibility.path(), "icons/accessibility.svg");
    assert_eq!(IconName::ALargeSmall.path(), "icons/a-large-small.svg");
    let _ = IconName::Search.into_any_element();
    let _: guiraffe_gpui::AnyElement = IconName::Search.into();
}

guiraffe_icons::icon_assets!(SelectedAssets, [Search, Check]);

#[test]
fn selected_assets_only_expose_requested_icons() {
    let assets = SelectedAssets;
    assert_eq!(
        assets.list("icons/").unwrap(),
        vec!["icons/search.svg", "icons/check.svg"]
    );
    assert_eq!(assets.list("icons/se").unwrap(), vec!["icons/search.svg"]);
    for name in [IconName::Search, IconName::Check] {
        let selected = assets.load(&name.path()).unwrap().unwrap();
        assert!(matches!(selected, std::borrow::Cow::Borrowed(_)));
        assert_eq!(Some(selected), COMPONENT.load(&name.path()).unwrap());
    }
    assert!(assets.load("").unwrap().is_none());
    assert!(assets.load("icons/accessibility.svg").unwrap().is_none());
}

guiraffe_icons::icon_assets!(pub EmptyAssets, []);

#[test]
fn empty_selection_is_a_valid_asset_source() {
    assert!(EmptyAssets.list("").unwrap().is_empty());
    assert!(EmptyAssets.load("icons/search.svg").unwrap().is_none());
}

#[test]
fn default_assets_preserve_the_component_bundle_without_all_lucide_icons() {
    let expected: BTreeSet<_> = include_str!("../default-icons.txt")
        .lines()
        .map(guiraffe_gpui::SharedString::from)
        .collect();
    let actual: BTreeSet<_> = COMPONENT.list("icons/").unwrap().into_iter().collect();
    assert_eq!(actual, expected);
    assert_eq!(actual.len(), 106);
    assert_eq!(COMPONENT.list("").unwrap().len(), 106);
    assert!(COMPONENT.load("icons/search.svg").unwrap().is_some());
    assert!(!actual.contains("icons/accessibility.svg"));
    for path in actual {
        let original = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets/kit")
                .join(path.trim_start_matches("icons/")),
        )
        .unwrap();
        assert_eq!(COMPONENT.load(&path).unwrap().unwrap().as_ref(), original);
    }
    assert!(COMPONENT.load("").unwrap().is_none());
    assert!(COMPONENT.load("icons/accessibility.svg").is_err());
    assert!(
        GuiraffeAssets::default()
            .load("icons/accessibility.svg")
            .unwrap()
            .is_some()
    );
}

#[test]
fn similar_numeric_names_keep_distinct_paths() {
    assert_eq!(IconName::ArrowUp01.path(), "icons/arrow-up-0-1.svg");
    assert_eq!(IconName::ArrowUpDigits01.path(), "icons/arrow-up-01.svg");
    assert_eq!(IconName::ArrowDown10.path(), "icons/arrow-down-1-0.svg");
    assert_eq!(
        IconName::ArrowDownDigits10.path(),
        "icons/arrow-down-10.svg"
    );
}

#[test]
fn stroke_cache_keeps_component_and_full_artwork_separate() {
    let path = "icons/check.svg";
    let stroke = guiraffe_icons::IconStroke::grid(3.);
    let compact = COMPONENT.with_stroke(stroke).load(path).unwrap().unwrap();
    let full = GuiraffeAssets::default()
        .with_stroke(stroke)
        .load(path)
        .unwrap()
        .unwrap();
    assert_ne!(compact, full);
    assert_eq!(
        full,
        GuiraffeAssets::default()
            .with_stroke(stroke)
            .load(path)
            .unwrap()
            .unwrap()
    );
}
