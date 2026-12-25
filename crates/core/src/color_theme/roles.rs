//! The colours of each role, picked from a [`GuiraffeTheme`] so that text and controls keep
//! their contrast. Pure, so it is tested without a window.

use crate::{
    color::Rgb,
    palette::ColorName,
    theme::{GuiraffeTheme, Scheme},
    variant::Variant,
};

/// The colours of the accent, the surfaces and the semantic families.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Roles {
    pub primary: Rgb,
    pub primary_hover: Rgb,
    pub primary_active: Rgb,
    pub primary_foreground: Rgb,
    pub selection: Rgb,
    pub background: Rgb,
    pub foreground: Rgb,
    pub border: Rgb,
    pub muted: Rgb,
    pub muted_foreground: Rgb,
    pub popover: Rgb,
    pub accent: Rgb,
    /// The semantic families alerts and badges are painted with. They follow
    /// the same rules as the primary: a contrast-corrected filled background
    /// and a foreground that reads on it.
    pub danger: SemanticColors,
    pub success: SemanticColors,
    pub warning: SemanticColors,
    pub info: SemanticColors,
}

/// One semantic colour family: the colour of the surface, a shade of it
/// that carries white text, its hover and pressed shades, and the text that
/// reads on it.
///
/// One colour per family is painted in several places: the text of an
/// alert on its tint, the fill of a tag, the text of an outlined tag, the
/// fill of a badge and the fill of a button. The colour therefore has to read
/// as text on a light tint *and* carry text on it, so it is a shade of the hue
/// that reaches the text floor against the surface of the app.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SemanticColors {
    /// The colour of the family: the text of an alert on its tint, the fill of
    /// a tag, the text of an outlined tag, the fill of a button.
    pub base: Rgb,
    /// A shade of the family that carries white text: the fill of a badge.
    ///
    /// A colour cannot read on a dark surface and carry white text at the
    /// same time, so the badge takes a shade of its own that is dark in both
    /// schemes.
    pub fill: Rgb,
    /// The hover shade of a fill.
    pub hover: Rgb,
    /// The pressed shade of a fill.
    pub active: Rgb,
    /// The text on a fill.
    pub foreground: Rgb,
}

impl SemanticColors {
    /// The family of a colour, with the same rules as the text of the theme:
    /// the shade of the hue that reads on the surface of the app (see
    /// [`crate::variant::readable_hue`]), and the text that reads on it.
    fn of(t: &GuiraffeTheme, color: ColorName) -> Self {
        let surfaces = t.surfaces();
        let dark = t.scheme == Scheme::Dark;
        let start = t.resolve_ctx().filled_shade();
        // The colour of the family reads on the surface of the app, so it
        // reads on the tint an alert draws over it as well.
        let base = crate::variant::readable_hue(
            color,
            start,
            surfaces.body,
            crate::variant::TEXT_TARGET,
            dark,
        );
        // The hover and pressed shades move away from the surface, so the text
        // on them reads at least as well as on the fill.
        let foreground = crate::variant::filled_foreground(color, base);
        let away = if dark { Rgb::WHITE } else { Rgb::BLACK };
        let hover = crate::variant::mix_toward(base, away, 0.06);
        let active = crate::variant::mix_toward(base, away, 0.12);
        let hover = if foreground.contrast(hover) >= 4.5 {
            hover
        } else {
            base
        };
        let active = if foreground.contrast(active) >= 4.5 {
            active
        } else {
            base
        };
        // The badge carries white text, so it takes a shade that is
        // dark in both schemes.
        let fill = crate::variant::readable_hue(color, start, Rgb::WHITE, 4.5, false);
        Self {
            base,
            fill,
            hover,
            active,
            foreground,
        }
    }
}

impl Roles {
    pub fn from_theme(t: &GuiraffeTheme) -> Self {
        let s = t.surfaces();
        // The contrast-corrected filled background (may be deeper than the raw primary shade).
        let primary = t
            .primary_exact
            .unwrap_or_else(|| t.variant(None, Variant::Filled).background);
        let (primary_hover, primary_active, primary_foreground) = match t.primary_exact {
            // An exact primary: hover and press step away from the surface, and the text
            // on it is whichever of black and white reads better.
            Some(exact) => {
                let away = if t.scheme == Scheme::Dark {
                    Rgb::WHITE
                } else {
                    Rgb::BLACK
                };
                let foreground = if Rgb::WHITE.contrast(exact) >= Rgb::BLACK.contrast(exact) {
                    Rgb::WHITE
                } else {
                    Rgb::BLACK
                };
                (
                    crate::variant::mix_toward(exact, away, 0.06),
                    crate::variant::mix_toward(exact, away, 0.12),
                    foreground,
                )
            }
            None => (
                t.state(crate::StateKind::Hover, Variant::Filled, None)
                    .background,
                t.state(crate::StateKind::Pressed, Variant::Filled, None)
                    .background,
                t.state(crate::StateKind::Rest, Variant::Filled, None)
                    .foreground,
            ),
        };
        Self {
            primary,
            primary_hover,
            primary_active,
            primary_foreground,
            selection: primary.alpha(0.3).over(s.body),
            background: s.body,
            foreground: s.text,
            border: s.border,
            muted: s.hover,
            muted_foreground: s.dimmed,
            popover: s.raised,
            accent: s.hover,
            danger: SemanticColors::of(t, ColorName::Red),
            success: SemanticColors::of(t, ColorName::Green),
            warning: SemanticColors::of(t, ColorName::Yellow),
            info: SemanticColors::of(t, ColorName::Blue),
        }
    }
}

/// The switch thumb to draw on an "on" fill: `thumb` while it clears 3:1 on `fill` (WCAG
/// 1.4.11), else `foreground` (the text that reads on the fill). A white thumb on a white
/// accent would vanish. Pure.
pub(crate) fn readable_thumb(thumb: Rgb, fill: Rgb, foreground: Rgb) -> Rgb {
    if thumb.contrast(fill) >= 3.0 {
        thumb
    } else {
        foreground
    }
}

/// An opaque [`Rgb`] for a GPUI colour (alpha dropped).
pub(crate) fn opaque_rgb(color: guiraffe_gpui::Hsla) -> Rgb {
    let c = color.to_rgb();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgb {
        r: byte(c.r),
        g: byte(c.g),
        b: byte(c.b),
        a: 255,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_family_follows_theme() {
        let t = GuiraffeTheme {
            primary: ColorName::Grape,
            ..Default::default()
        };
        let k = Roles::from_theme(&t);
        // The primary is the contrast-corrected filled background, not the raw shade.
        assert_eq!(k.primary, t.variant(None, Variant::Filled).background);
        assert!(k.primary_foreground.contrast(k.primary) >= 4.5);
        // Pressed is distinct from hover and rest, and keeps the text readable.
        assert_ne!(k.primary_active, k.primary_hover);
        assert_ne!(k.primary_active, k.primary);
        assert!(k.primary_foreground.contrast(k.primary_active) >= 4.5);
        assert_ne!(k.selection, k.primary, "selection is a tint");
    }

    #[test]
    fn semantic_families_read_on_every_surface_they_are_painted_on() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let t = GuiraffeTheme {
                scheme,
                ..Default::default()
            };
            let k = Roles::from_theme(&t);
            for (name, family) in [
                ("danger", k.danger),
                ("success", k.success),
                ("warning", k.warning),
                ("info", k.info),
            ] {
                let body = t.surfaces().body;
                // An alert paints the colour of the family as its text, over a
                // tint of the same colour: four percent of it mixed into
                // the background of the app.
                let tint = family.base.alpha(0.04).over(body);
                assert!(
                    family.base.contrast(tint) >= 4.5,
                    "{scheme:?} {name} alert text"
                );
                // A tag paints the colour of the family as its fill, with the
                // foreground of the family on it.
                assert!(
                    family.foreground.contrast(family.base) >= 4.5,
                    "{scheme:?} {name} tag text"
                );
                // An outlined tag paints the colour of the family as its text
                // on the surface of the app.
                assert!(
                    family.base.contrast(body) >= 4.5,
                    "{scheme:?} {name} outlined tag text"
                );
                // A badge carries white text on the fill of the family.
                assert!(
                    Rgb::WHITE.contrast(family.fill) >= 4.5,
                    "{scheme:?} {name} badge text"
                );
                // A button of a semantic variant carries the foreground of the
                // family on the fill, in every state.
                assert!(
                    family.foreground.contrast(family.hover) >= 4.5,
                    "{scheme:?} {name} hover text"
                );
                assert!(
                    family.foreground.contrast(family.active) >= 4.5,
                    "{scheme:?} {name} pressed text"
                );
                assert_ne!(family.hover, family.base, "{scheme:?} {name} hover");
                assert_ne!(family.active, family.hover, "{scheme:?} {name} pressed");
            }
        }
    }

    #[test]
    fn surfaces_follow_scheme() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let t = GuiraffeTheme {
                scheme,
                ..Default::default()
            };
            let k = Roles::from_theme(&t);
            assert_eq!(k.background, t.surfaces().body);
            assert!(k.foreground.contrast(k.background) >= 7.0);
            assert!(k.selection.contrast(k.foreground) >= 3.0, "{scheme:?}");
        }
    }
}

#[cfg(test)]
mod thumb_tests {
    use super::*;

    #[test]
    fn a_thumb_that_vanishes_on_its_fill_takes_the_fill_foreground() {
        let white = Rgb::WHITE;
        assert_eq!(
            readable_thumb(white, Rgb::hex(0xfefefe), Rgb::BLACK),
            Rgb::BLACK
        );
        assert_eq!(
            readable_thumb(white, Rgb::hex(0x1971c2), Rgb::BLACK),
            white,
            "kept when it reads"
        );
        assert_eq!(opaque_rgb(Rgb::hex(0x336699).to_hsla()), Rgb::hex(0x336699));
    }
}
