//! Section label styling for popup and dropdown menus.
//!
//! A section label renders as a shaded band with centred monospace text. The
//! style resolves, field by field, from: the menu's own style
//! ([`super::PopupMenu::section_style`]), the style context's scoped style
//! ([`guiraffe_core::menu_section`]), the per-theme global ([`MenuSectionStyles`]),
//! and finally theme-derived defaults.
use crate::kit::{ActiveTheme, Colorize as _};
use gpui::{App, Hsla, Pixels, SharedString, px};
use guiraffe_core::{MenuHighlight, MenuSectionAlign, MenuSectionStyle, MenuSectionStyles};

/// A fully resolved section style.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct ResolvedMenuSection {
    pub(super) background: Hsla,
    pub(super) color: Hsla,
    pub(super) font_family: SharedString,
    pub(super) align: MenuSectionAlign,
    pub(super) padding_y: Pixels,
}

/// The active-item highlight in effect: the [`MenuHighlight`] global, else Kit's accent.
pub(crate) fn menu_highlight(cx: &App) -> MenuHighlight {
    cx.try_global::<MenuHighlight>()
        .copied()
        .unwrap_or_else(|| MenuHighlight {
            background: cx.theme().tokens.accent.into(),
            foreground: cx.theme().accent_foreground,
        })
}

/// Resolve the section style for a menu whose own override is `own`.
pub(super) fn resolve_menu_section(
    own: Option<&MenuSectionStyle>,
    cx: &App,
) -> ResolvedMenuSection {
    let theme = cx.theme();
    let dark = theme.is_dark();
    let global = cx.try_global::<MenuSectionStyles>().map(|s| {
        if dark {
            s.dark.clone()
        } else {
            s.light.clone()
        }
    });
    let mut style = own.cloned().unwrap_or_default();
    if let Some(scoped) = guiraffe_core::menu_section::scoped_style() {
        style = style.or(&scoped);
    }
    if let Some(global) = global {
        style = style.or(&global);
    }
    let band = if dark {
        theme.popover.lighten(0.3)
    } else {
        theme.popover.darken(0.05)
    };
    ResolvedMenuSection {
        background: style.background.unwrap_or(band),
        color: style.color.unwrap_or(theme.muted_foreground),
        font_family: style
            .font_family
            .unwrap_or_else(|| theme.mono_font_family.clone()),
        align: style.align.unwrap_or_default(),
        padding_y: style.padding_y.unwrap_or(px(2.)),
    }
}
