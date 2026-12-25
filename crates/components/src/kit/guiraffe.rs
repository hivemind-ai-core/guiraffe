//! The bridge from GUIraffe's theme to Kit's: Kit's colour table is a theme layer derived
//! from [`GuiraffeTheme`] (see [`guiraffe_core::theme_layer`]), and Kit sizes map from
//! GUIraffe sizes.
use crate::kit::{Theme, ThemeMode};
use gpui::{App, GlobalScope, px};
use guiraffe_core::{
    GuiraffeTheme, Rgb, Scheme, ThemeLayer, ThemePatch, register_theme_layer, theme_layer::bump_on,
};

/// Marks the layer registered, so a second [`crate::kit::init`] does not register it again.
struct Registered;

impl gpui::Global for Registered {}

/// Whether [`crate::kit::init`] has run in this app.
pub(crate) fn initialized(cx: &App) -> bool {
    cx.has_global::<Registered>()
}

/// Registers Kit's colour table as a theme layer of [`GuiraffeTheme`].
pub(crate) fn init(cx: &mut App) {
    if cx.has_global::<Registered>() {
        return;
    }
    cx.set_global(Registered);
    register_theme_layer(
        ThemeLayer {
            apply,
            scope,
            watch: |generation, cx| bump_on::<Theme>(generation, cx),
            read: |cx| {
                let _ = cx.try_global::<Theme>();
            },
        },
        cx,
    );
}

fn mode(scheme: Scheme) -> ThemeMode {
    match scheme {
        Scheme::Light => ThemeMode::Light,
        Scheme::Dark => ThemeMode::Dark,
    }
}

fn apply(theme: &GuiraffeTheme, cx: &mut App) {
    if !cx.has_global::<Theme>() {
        return;
    }
    let mode = mode(theme.scheme);
    if Theme::global(cx).mode != mode {
        Theme::change(mode, None, cx);
    }
    Theme::update(cx, |t| project_kit(theme, t));
}

fn scope(theme: &GuiraffeTheme, patch: &ThemePatch, scope: GlobalScope, cx: &App) -> GlobalScope {
    let Some(kit) = cx.try_global::<Theme>() else {
        return scope;
    };
    let derived = kit.derive(|t| {
        if let Some(scheme) = patch.scheme {
            t.mode = mode(scheme);
        }
        project_kit(theme, t);
    });
    scope
        .with(derived.theme)
        .with(derived.base)
        .with(derived.chrome)
        .with(derived.text_view_defaults)
        .with(derived.color)
        .with(derived.list)
        .with(derived.notification)
        .with(derived.sheet)
}

/// Writes the Kit theme colours `theme` owns into `t`: what [`guiraffe_core::apply`] does to
/// the global Kit theme, and what a [`guiraffe_core::theme_scope`] does to its own copy.
pub fn project_kit(theme: &GuiraffeTheme, t: &mut Theme) {
    let k = guiraffe_core::kit_bridge::KitColors::from_theme(theme);
    // Kit inputs and selects draw the same ring as GUIraffe controls and app rings.
    let ring = theme.focus_ring().to_hsla();
    // A thumb that would vanish on the "on" fill (a white accent) takes the fill's text.
    let thumb = guiraffe_core::kit_bridge::opaque_rgb(t.switch_thumb);
    let readable =
        guiraffe_core::kit_bridge::readable_thumb(thumb, k.primary, k.primary_foreground);
    if readable != thumb {
        t.switch_thumb = readable.to_hsla();
    }
    let (p, ph, pa, pf) = (
        k.primary.to_hsla(),
        k.primary_hover.to_hsla(),
        k.primary_active.to_hsla(),
        k.primary_foreground.to_hsla(),
    );
    t.primary = p;
    t.primary_hover = ph;
    t.primary_active = pa;
    t.primary_foreground = pf;
    t.button_primary = p;
    t.button_primary_hover = ph;
    t.button_primary_active = pa;
    t.button_primary_foreground = pf;
    t.sidebar_primary = p;
    t.sidebar_primary_foreground = pf;
    t.progress_bar = p;
    t.slider_bar = p;
    t.slider_thumb = p;
    t.ring = ring;
    t.caret = p;
    t.link = p;
    t.link_hover = ph;
    t.link_active = ph;
    t.list_active = k.selection.to_hsla();
    t.list_active_border = p;
    t.selection = k.selection.to_hsla();
    t.background = k.background.to_hsla();
    t.foreground = k.foreground.to_hsla();
    t.border = k.border.to_hsla();
    t.input = k.border.to_hsla();
    t.muted = k.muted.to_hsla();
    t.muted_foreground = k.muted_foreground.to_hsla();
    t.popover = k.popover.to_hsla();
    t.popover_foreground = k.foreground.to_hsla();
    t.accent = k.accent.to_hsla();
    t.accent_foreground = k.foreground.to_hsla();
    // Every neutral Kit surface comes from the same ramp as GUIraffe's components,
    // so an app's `surfaces_light`/`surfaces_dark` repaint inputs, lists, tables,
    // tabs, popovers and scrollbars without patching Kit's theme.
    let s = theme.surfaces();
    let h = |c: Rgb| c.to_hsla();
    t.input = h(s.outline);
    t.colors.list = h(s.body);
    t.list_even = h(s.surface);
    t.list_head = h(s.chrome);
    t.list_hover = h(s.hover);
    t.table = h(s.body);
    t.table_even = h(s.surface);
    t.table_head = h(s.chrome);
    t.table_head_foreground = h(s.dimmed);
    t.table_foot = h(s.chrome);
    t.table_foot_foreground = h(s.dimmed);
    t.table_hover = h(s.hover);
    t.table_row_border = h(s.border);
    t.tab_bar = h(s.chrome);
    t.tab_bar_segmented = h(s.track);
    t.tab = h(s.chrome);
    t.tab_active = h(s.body);
    t.tab_foreground = h(s.dimmed);
    t.tab_active_foreground = h(s.text);
    t.title_bar = h(s.chrome);
    t.title_bar_border = h(s.border);
    t.secondary = h(s.surface);
    t.secondary_hover = h(s.hover);
    t.secondary_active = h(s.track);
    t.secondary_foreground = h(s.text);
    t.sidebar = h(s.surface);
    t.sidebar_border = h(s.border);
    t.sidebar_foreground = h(s.text);
    t.sidebar_accent = h(s.hover);
    t.sidebar_accent_foreground = h(s.text);
    t.group_box = h(s.surface);
    t.group_box_foreground = h(s.text);
    t.description_list_label = h(s.surface);
    t.description_list_label_foreground = h(s.dimmed);
    t.scrollbar_thumb = h(s.outline);
    t.scrollbar_thumb_hover = h(s.dimmed);
    t.window_border = h(s.border);
    // The semantic families follow the same rules as the primary. One
    // family paints the text of an alert on its tint, the fill of a
    // tag, the text of an outlined tag, the fill of a button and the
    // fill of a badge.
    let (danger, success, warning, info) = (k.danger, k.success, k.warning, k.info);
    (
        t.danger,
        t.danger_hover,
        t.danger_active,
        t.danger_foreground,
    ) = (
        danger.base.to_hsla(),
        danger.hover.to_hsla(),
        danger.active.to_hsla(),
        danger.foreground.to_hsla(),
    );
    (
        t.success,
        t.success_hover,
        t.success_active,
        t.success_foreground,
    ) = (
        success.base.to_hsla(),
        success.hover.to_hsla(),
        success.active.to_hsla(),
        success.foreground.to_hsla(),
    );
    (
        t.warning,
        t.warning_hover,
        t.warning_active,
        t.warning_foreground,
    ) = (
        warning.base.to_hsla(),
        warning.hover.to_hsla(),
        warning.active.to_hsla(),
        warning.foreground.to_hsla(),
    );
    (t.info, t.info_hover, t.info_active, t.info_foreground) = (
        info.base.to_hsla(),
        info.hover.to_hsla(),
        info.active.to_hsla(),
        info.foreground.to_hsla(),
    );
    // The buttons of the semantic variants take the same family.
    (
        t.button_danger,
        t.button_danger_hover,
        t.button_danger_active,
        t.button_danger_foreground,
    ) = (
        danger.base.to_hsla(),
        danger.hover.to_hsla(),
        danger.active.to_hsla(),
        danger.foreground.to_hsla(),
    );
    (
        t.button_success,
        t.button_success_hover,
        t.button_success_active,
        t.button_success_foreground,
    ) = (
        success.base.to_hsla(),
        success.hover.to_hsla(),
        success.active.to_hsla(),
        success.foreground.to_hsla(),
    );
    (
        t.button_warning,
        t.button_warning_hover,
        t.button_warning_active,
        t.button_warning_foreground,
    ) = (
        warning.base.to_hsla(),
        warning.hover.to_hsla(),
        warning.active.to_hsla(),
        warning.foreground.to_hsla(),
    );
    (
        t.button_info,
        t.button_info_hover,
        t.button_info_active,
        t.button_info_foreground,
    ) = (
        info.base.to_hsla(),
        info.hover.to_hsla(),
        info.active.to_hsla(),
        info.foreground.to_hsla(),
    );
    // The badge of Kit paints itself with the danger colour and
    // carries white text, so it takes the shade of the family that is
    // dark in both schemes.
    t.red = danger.fill.to_hsla();
    [t.chart_1, t.chart_2, t.chart_3, t.chart_4, t.chart_5] = k.charts.map(Rgb::to_hsla);
    t.radius = px(k.radius);
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use guiraffe_core::{ColorName, KitColors, Scheme, Variant, apply, set_scheme};

    #[gpui::test]
    fn init_bridges_primary_into_controls(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::kit::init(cx);
            let t = Theme::global(cx);
            let g = GuiraffeTheme::global(cx);
            assert_eq!(
                t.primary,
                g.variant(None, Variant::Filled).background.to_hsla()
            );
            assert_ne!(
                t.button_primary_active, t.button_primary_hover,
                "pressed differs from hover"
            );
            assert_eq!(GuiraffeTheme::global(cx).primary, ColorName::Blue);
        });
    }

    /// The plain colour table and block settings every block reads match the Kit
    /// theme they were projected from, after `apply`, after a scheme switch and
    /// inside a theme scope.
    #[gpui::test]
    fn project_kit_fills_block_settings_equal_to_kit(cx: &mut TestAppContext) {
        fn assert_projected(kit: &Theme, color: &guiraffe_core::ColorTheme, what: &str) {
            assert_eq!(color.mode, kit.mode, "{what}: mode");
            assert_eq!(color.colors, kit.colors, "{what}: colours");
            assert_eq!(color.tokens, kit.tokens, "{what}: tokens");
            assert_eq!(*color.highlight, *kit.highlight_theme, "{what}: highlight");
        }
        cx.update(|cx| {
            crate::kit::init(cx);
            for scheme in [Scheme::Dark, Scheme::Light] {
                apply(
                    GuiraffeTheme {
                        primary: ColorName::Grape,
                        ..Default::default()
                    },
                    cx,
                );
                set_scheme(scheme, cx);
                let kit = Theme::global(cx).clone();
                assert_projected(&kit, guiraffe_core::ColorTheme::global(cx), "global");
                assert_eq!(crate::kit::base::ListSettings::global(cx), &kit.list);
                assert_eq!(
                    crate::kit::notification::NotificationSettings::global(cx),
                    &kit.notification
                );
                assert_eq!(crate::kit::sheet::SheetSettings::global(cx), &kit.sheet);
                assert_eq!(
                    guiraffe_core::ColorTheme::global(cx).primary,
                    GuiraffeTheme::global(cx)
                        .variant(None, Variant::Filled)
                        .background
                        .to_hsla()
                );

                let derived = kit.derive(|t| {
                    t.mode = ThemeMode::Dark;
                    t.list.active_highlight = !t.list.active_highlight;
                    t.sheet.margin_top += gpui::px(3.);
                });
                assert_projected(&derived.theme, &derived.color, "derived");
                assert_eq!(derived.list, derived.theme.list);
                assert_eq!(derived.notification, derived.theme.notification);
                assert_eq!(derived.sheet, derived.theme.sheet);
            }
        });
    }

    #[gpui::test]
    fn scheme_switch_updates_both(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::kit::init(cx);
            apply(
                GuiraffeTheme {
                    primary: ColorName::Violet,
                    ..Default::default()
                },
                cx,
            );
            set_scheme(Scheme::Dark, cx);
            assert_eq!(Theme::global(cx).mode, ThemeMode::Dark);
            assert_eq!(
                GuiraffeTheme::global(cx).primary,
                ColorName::Violet,
                "set_scheme keeps primary"
            );
            assert_eq!(
                Theme::global(cx).primary,
                ColorName::Violet.shade(8).to_hsla()
            );
        });
    }

    #[gpui::test]
    fn bridge_reaches_derived_kit_fields_in_both_schemes(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::kit::init(cx);
            for scheme in [Scheme::Light, Scheme::Dark] {
                let g = GuiraffeTheme {
                    scheme,
                    primary: ColorName::Teal,
                    ..Default::default()
                };
                apply(g.clone(), cx);
                let k = KitColors::from_theme(&g);
                let t = Theme::global(cx);
                assert_eq!(t.mode.is_dark(), scheme == Scheme::Dark);
                assert_eq!(t.button_primary, k.primary.to_hsla(), "{scheme:?}");
                assert_eq!(t.tokens.button_primary.color, k.primary.to_hsla());
                assert_eq!(t.slider_bar, k.primary.to_hsla());
                assert_eq!(t.progress_bar, k.primary.to_hsla());
                assert_eq!(t.background, g.surfaces().body.to_hsla());
                assert_eq!(t.chart_2, k.primary.to_hsla());
            }
        });
    }
}
