//! The theme's `selected` token (#194): the segmented control's selection, the Tabs
//! indicator (underline, vertical and pill) and the "on" state of latched buttons and toggle
//! chips take it, a Tabs row can override it, and a theme without it paints as before.
//! Accept intentional golden changes with
//! `GUIRAFFE_UPDATE_SNAPSHOTS=1 cargo test -p guiraffe-components --test selected_token`.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    AnyView, AppContext, Context, IntoElement, ParentElement, Render, Styled, TestAppContext,
    Window, div, px, size,
};
use guiraffe_components::SegmentedControl;
use guiraffe_components::controls::{
    ButtonControl, ButtonVariant, ToggleChipControl, selected_variant, takes_selected_color,
};
use guiraffe_components::segmented::segment_selection;
use guiraffe_components::tabs::{
    SetSelected, TabId, TabItem, Tabs, TabsDoc, TabsEvent, TabsOptions, TabsVariant, tab_selection,
    tabs_store,
};
use guiraffe_core::{ColorName, GuiraffeTheme, Scheme, Variant, apply};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

fn doc() -> TabsDoc {
    TabsDoc::new(vec![
        TabItem::new(1, "Mixer"),
        TabItem::new(2, "Piano roll"),
        TabItem::new(3, "Browser").badge("3"),
    ])
}

fn orange(scheme: Scheme) -> GuiraffeTheme {
    GuiraffeTheme {
        scheme,
        selected: Some(ColorName::Orange),
        ..Default::default()
    }
}

#[test]
fn an_unset_token_paints_as_before() {
    for scheme in [Scheme::Light, Scheme::Dark] {
        let t = GuiraffeTheme {
            scheme,
            ..Default::default()
        };
        let s = t.surfaces();
        let tabs = tab_selection(&t, None);
        assert_eq!(
            tabs.indicator,
            t.variant(None, Variant::Filled).background,
            "primary underline"
        );
        assert_eq!(
            (tabs.chip, tabs.chip_label),
            (s.raised, s.text),
            "neutral pill"
        );
        assert_eq!(segment_selection(&t), (s.raised, s.text), "neutral segment");
    }
}

#[test]
fn the_token_colours_every_selection_and_an_instance_overrides_tabs() {
    for scheme in [Scheme::Light, Scheme::Dark] {
        let t = orange(scheme);
        let sel = t.selected_colors(None);
        assert!(ColorName::Orange.shades().contains(&sel.fill));
        let tabs = tab_selection(&t, None);
        assert_eq!(
            (tabs.indicator, tabs.chip, tabs.chip_label),
            (sel.fill, sel.fill, sel.foreground)
        );
        assert_eq!(segment_selection(&t), (sel.fill, sel.foreground));
        // Primary stays blue: focus rings and filled buttons are untouched.
        assert_eq!(
            t.variant(None, Variant::Filled),
            GuiraffeTheme {
                scheme,
                ..Default::default()
            }
            .variant(None, Variant::Filled)
        );
        // A per-instance colour wins over the token, and works without one.
        let teal = tab_selection(&t, Some(ColorName::Teal));
        assert!(ColorName::Teal.shades().contains(&teal.indicator));
        let plain = GuiraffeTheme {
            scheme,
            ..Default::default()
        };
        assert_eq!(tab_selection(&plain, Some(ColorName::Teal)), teal);
    }
}

/// #201: an exact fill reaches every selection as is, with no token family set.
#[test]
fn an_exact_fill_colours_every_selection_as_is() {
    let fill = ColorName::Orange.shade(5);
    for scheme in [Scheme::Light, Scheme::Dark] {
        let t = GuiraffeTheme {
            scheme,
            selected_exact: Some(fill),
            ..Default::default()
        };
        let sel = t.selected_colors(None);
        assert_eq!(sel.fill, fill);
        let tabs = tab_selection(&t, None);
        assert_eq!(
            (tabs.indicator, tabs.chip, tabs.chip_label),
            (fill, fill, sel.foreground)
        );
        assert_eq!(segment_selection(&t), (fill, sel.foreground));
        // A per-instance colour on a row still wins.
        let teal = tab_selection(&t, Some(ColorName::Teal));
        assert!(ColorName::Teal.shades().contains(&teal.indicator));
    }
}

#[test]
fn semantic_button_variants_keep_their_colour() {
    for v in [
        ButtonVariant::Default,
        ButtonVariant::Ghost,
        ButtonVariant::Primary,
        ButtonVariant::Secondary,
    ] {
        assert!(takes_selected_color(v), "{v:?}");
    }
    for v in [
        ButtonVariant::Danger,
        ButtonVariant::Warning,
        ButtonVariant::Success,
        ButtonVariant::Info,
        ButtonVariant::Link,
        ButtonVariant::Text,
    ] {
        assert!(!takes_selected_color(v), "{v:?}");
    }
}

#[gpui_kit::test]
fn selected_variant_follows_the_installed_theme(cx: &mut TestAppContext) {
    cx.update(|cx| {
        guiraffe_components::init(cx);
        assert_eq!(
            selected_variant(ButtonVariant::Ghost, cx),
            ButtonVariant::Ghost,
            "no token: unchanged"
        );
        apply(orange(Scheme::Light), cx);
        assert!(matches!(
            selected_variant(ButtonVariant::Ghost, cx),
            ButtonVariant::Custom(_)
        ));
        assert!(matches!(
            selected_variant(ButtonVariant::Primary, cx),
            ButtonVariant::Custom(_)
        ));
        assert_eq!(
            selected_variant(ButtonVariant::Danger, cx),
            ButtonVariant::Danger
        );
    });
}

#[gpui_kit::test]
fn the_tabs_colour_setter_is_window_free_and_notifies_only_on_change(cx: &mut TestAppContext) {
    let notified = Rc::new(Cell::new(0));
    let events = Rc::new(Cell::new(0));
    let tabs = cx.update(|cx| {
        guiraffe_components::init(cx);
        let tabs = Tabs::new(tabs_store(doc(), cx), TabsOptions::default(), cx);
        let count = notified.clone();
        cx.observe(&tabs, move |_, _| count.set(count.get() + 1))
            .detach();
        let ev = events.clone();
        cx.subscribe(&tabs, move |_, _: &TabsEvent, _| ev.set(ev.get() + 1))
            .detach();
        tabs
    });
    cx.update(|cx| {
        assert_eq!(tabs.read(cx).selected_color(), None);
        tabs.update(cx, |t, cx| t.set_selected_color(None, cx));
    });
    assert_eq!(notified.get(), 0, "unchanged: no notify");
    cx.update(|cx| {
        tabs.update(cx, |t, cx| {
            t.set_selected_color(Some(ColorName::Teal), cx);
            t.set_selected_color(Some(ColorName::Teal), cx);
        })
    });
    assert_eq!(notified.get(), 1);
    assert_eq!(
        cx.update(|cx| tabs.read(cx).selected_color()),
        Some(ColorName::Teal)
    );
    let built = cx.update(|cx| {
        Tabs::new(
            tabs_store(doc(), cx),
            TabsOptions::default().selected_color(ColorName::Lime),
            cx,
        )
    });
    assert_eq!(
        cx.update(|cx| built.read(cx).selected_color()),
        Some(ColorName::Lime)
    );
    assert_eq!(events.get(), 0, "host writes never echo");
}

struct Gallery {
    rows: Vec<AnyView>,
    strip: AnyView,
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .text_color(s.text.to_hsla())
            .p(px(12.))
            .flex()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(10.))
                    .children(self.rows.clone()),
            )
            .child(div().h(px(120.)).child(self.strip.clone()))
    }
}

/// Orange selection on a blue primary: underline, pill, a teal per-instance row, a vertical
/// strip, a segmented control, latched buttons and chips (the red Record keeps its red).
#[test]
fn selected_token_light_and_dark() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    for scheme in [Scheme::Light, Scheme::Dark] {
        let mut snap = Snapshotter::new().unwrap().with_setup(move |cx| {
            guiraffe_components::init(cx);
            apply(orange(scheme), cx);
        });
        let img = snap
            .render(size(px(520.), px(300.)), |window, cx| {
                let tabs = |options: TabsOptions, cx: &mut gpui_kit::App| {
                    let store = tabs_store(doc(), cx);
                    store.dispatch_now(SetSelected(TabId(2)), cx);
                    AnyView::from(Tabs::new(store, options, cx))
                };
                let segmented = SegmentedControl::new(["Bars", "Beats", "Time"], cx);
                segmented.update(cx, |c, cx| c.set_selected(1, cx));
                let buttons: Vec<AnyView> = vec![
                    ButtonControl::new()
                        .label("Loop")
                        .small()
                        .toggled(true)
                        .build(window, cx)
                        .into(),
                    ButtonControl::new()
                        .label("Snap")
                        .variant(ButtonVariant::Ghost)
                        .small()
                        .toggled(true)
                        .build(window, cx)
                        .into(),
                    ButtonControl::new()
                        .label("Rec")
                        .variant(ButtonVariant::Danger)
                        .small()
                        .toggled(true)
                        .build(window, cx)
                        .into(),
                    ToggleChipControl::new()
                        .label("S")
                        .checked(true)
                        .build(window, cx)
                        .into(),
                    ToggleChipControl::new()
                        .label("M")
                        .checked(false)
                        .build(window, cx)
                        .into(),
                ];
                let row: AnyView = cx.new(|_| Row(buttons)).into();
                let rows = vec![
                    tabs(TabsOptions::default(), cx),
                    tabs(TabsOptions::default().variant(TabsVariant::Pill), cx),
                    tabs(TabsOptions::default().selected_color(ColorName::Teal), cx),
                    segmented.into(),
                    row,
                ];
                let strip = tabs(TabsOptions::default().vertical().strip_width(80.), cx);
                cx.new(|_| Gallery { rows, strip })
            })
            .unwrap_or_else(|e| panic!("{e:#}"));
        let name = if scheme == Scheme::Light {
            "selected-token-light"
        } else {
            "selected-token-dark"
        };
        assert_snapshot(name, &img, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
    }
}

struct Row(Vec<AnyView>);
impl Render for Row {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().flex().gap(px(4.)).children(self.0.clone())
    }
}
