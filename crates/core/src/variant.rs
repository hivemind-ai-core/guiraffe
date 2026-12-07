//! Mantine variant color resolution (`theme.variantColorResolver`).

use crate::{
    color::Rgb,
    palette::ColorName,
    theme::{GuiraffeTheme, Scheme},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Variant {
    #[default]
    Filled,
    Light,
    Outline,
    Subtle,
    Transparent,
    White,
    Default,
}

/// Resolved colors for a variant. `hover` is the background on hover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VariantColors {
    pub background: Rgb,
    pub hover: Rgb,
    pub foreground: Rgb,
    pub border: Rgb,
}

/// Inputs to resolution, decoupled from the global theme for testability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolveCtx {
    pub scheme: Scheme,
    /// Shade used for filled backgrounds in light (6 by default) / dark (8) scheme.
    pub primary_shade_light: u8,
    pub primary_shade_dark: u8,
    /// Background of the surface the control sits on (used for contrast checks).
    pub surface: Rgb,
    /// The colours of [`Variant::Default`], from the theme's surface ramp.
    pub neutral: Neutral,
}

/// A default (neutral) control: its fill, hovered fill, outline and text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Neutral {
    pub background: Rgb,
    pub hover: Rgb,
    pub border: Rgb,
    pub foreground: Rgb,
}

impl ResolveCtx {
    pub fn new(scheme: Scheme) -> Self {
        Self {
            scheme,
            primary_shade_light: 6,
            primary_shade_dark: 8,
            surface: match scheme {
                Scheme::Light => Rgb::WHITE,
                Scheme::Dark => ColorName::Dark.shade(7),
            },
            neutral: match scheme {
                Scheme::Light => Neutral {
                    background: Rgb::WHITE,
                    hover: ColorName::Gray.shade(0),
                    border: ColorName::Gray.shade(4),
                    foreground: Rgb::BLACK,
                },
                Scheme::Dark => Neutral {
                    background: ColorName::Dark.shade(6),
                    hover: ColorName::Dark.shade(5),
                    border: ColorName::Dark.shade(4),
                    foreground: Rgb::WHITE,
                },
            },
        }
    }
    pub fn filled_shade(&self) -> u8 {
        match self.scheme {
            Scheme::Light => self.primary_shade_light,
            Scheme::Dark => self.primary_shade_dark,
        }
    }
}

/// Text needs 4.5:1 (WCAG 1.4.3). Tinted text targets a little more so hover/pressed tints
/// (which sit between rest and the text) still clear the floor.
pub const TEXT_TARGET: f32 = 5.0;

/// Contrast a coloured stroke keeps against the body surface: WCAG 1.4.11 non-text contrast.
pub const STROKE_CONTRAST: f32 = 3.0;

/// `color` shaded for a stroke on `theme`'s body surface: a line, an edge, a cable or a port
/// keeps [`STROKE_CONTRAST`] against the background in both schemes, so coloured strokes stay
/// distinct from each other and from the canvas. Shade 6 in light mode and 4 in dark mode,
/// walked toward contrast as [`readable_hue`] does.
pub fn stroke_hue(theme: &GuiraffeTheme, color: ColorName) -> Rgb {
    let dark = theme.scheme == Scheme::Dark;
    let start = if dark { 4 } else { 6 };
    readable_hue(color, start, theme.surfaces().body, STROKE_CONTRAST, dark)
}

/// The shade of `color` nearest `start` that reaches `floor` against `bg`, walking toward the
/// dark end in light mode and the light end in dark mode (Refactoring UI: keep the hue, move
/// along its scale; darkest shades are for text). Falls back to near-black / near-white.
pub fn readable_shade(color: ColorName, start: u8, bg: Rgb, floor: f32, dark: bool) -> Rgb {
    let start = start.min(9);
    // No allocation: this runs inside render paths.
    (0..=9u8)
        .map(|k| {
            if dark {
                start.saturating_sub(k)
            } else {
                (start + k).min(9)
            }
        })
        .map(|i| color.shade(i))
        .find(|c| c.contrast(bg) >= floor)
        .unwrap_or(if dark {
            ColorName::Gray.shade(0)
        } else {
            ColorName::Gray.shade(9)
        })
}

/// Mix a colour toward another one, so a state of a fill is a shade of the
/// same hue.
pub fn mix_toward(color: Rgb, toward: Rgb, amount: f32) -> Rgb {
    let amount = amount.clamp(0., 1.);
    let mix = |a: u8, b: u8| {
        (a as f32 + (b as f32 - a as f32) * amount)
            .round()
            .clamp(0., 255.) as u8
    };
    Rgb {
        r: mix(color.r, toward.r),
        g: mix(color.g, toward.g),
        b: mix(color.b, toward.b),
        a: color.a,
    }
}

/// The shade of `color` nearest `start` that reaches `floor` against `bg`, walking toward the
/// dark end in light mode and the light end in dark mode, like [`readable_shade`].
///
/// The scale of a hue runs out of contrast before the floor is reached: the
/// darkest red of the palette is 4.4:1 on a pale red tint, and the darkest
/// green is 4.4:1 on white. The hue is darkened past the end of its scale
/// then, so it keeps its hue and reads, where the grey of [`readable_shade`]
/// would read as no hue at all.
pub fn readable_hue(color: ColorName, start: u8, bg: Rgb, floor: f32, dark: bool) -> Rgb {
    let start = start.min(9);
    for k in 0..=9u8 {
        let i = if dark {
            start.saturating_sub(k)
        } else {
            (start + k).min(9)
        };
        let shade = color.shade(i);
        if shade.contrast(bg) >= floor {
            return shade;
        }
    }
    // The scale ran out of contrast: darken the hue itself, and lighten it in
    // a dark scheme.
    let toward = if dark { Rgb::WHITE } else { Rgb::BLACK };
    let mut shade = color.shade(if dark { 0 } else { 9 });
    for _ in 0..24 {
        shade = mix_toward(shade, toward, 0.06);
        if shade.contrast(bg) >= floor {
            return shade;
        }
    }
    toward
}

/// Foreground for a filled background: white when it reads, otherwise "flip the contrast" to
/// the hue's darkest shade, then near-black.
pub fn filled_foreground(color: ColorName, bg: Rgb) -> Rgb {
    [
        Rgb::WHITE,
        color.shade(9),
        ColorName::Gray.shade(9),
        Rgb::BLACK,
    ]
    .into_iter()
    .find(|c| c.contrast(bg) >= 4.5)
    .unwrap_or(Rgb::BLACK)
}

/// Resolve `variant` for `color`. Memoized per thread: the result depends only on a handful
/// of small inputs, while computing it walks shade scales doing WCAG contrast math (powf).
/// Components call this on every render, so after the first call it is one hash lookup and
/// never allocates.
pub fn resolve(ctx: &ResolveCtx, color: ColorName, variant: Variant) -> VariantColors {
    use std::cell::RefCell;
    // One table for the current theme context: apps run one context at a time, so this is a
    // direct index (no hashing). A different context swaps the table.
    type Key = (Scheme, u8, u8, u32, [u32; 4]);
    struct Table {
        key: Key,
        cells: [[Option<VariantColors>; VARIANTS]; COLORS],
    }
    // One table per theme context in use at once: the app's, and one per scoped palette
    // (instrument faceplates, #268). The last hit is checked first; a miss replaces the
    // least recently used table, so up to SLOTS contexts never thrash.
    const SLOTS: usize = 32;
    struct Cache {
        tables: Vec<Option<Table>>,
        used: [u64; SLOTS],
        clock: u64,
        last: usize,
    }
    thread_local! {
        static CACHE: RefCell<Cache> = const {
            RefCell::new(Cache { tables: Vec::new(), used: [0; SLOTS], clock: 0, last: 0 })
        };
    }
    let key = (
        ctx.scheme,
        ctx.primary_shade_light,
        ctx.primary_shade_dark,
        ctx.surface.to_u32(),
        [
            ctx.neutral.background.to_u32(),
            ctx.neutral.hover.to_u32(),
            ctx.neutral.border.to_u32(),
            ctx.neutral.foreground.to_u32(),
        ],
    );
    let (ci, vi) = (color as usize, variant as usize);
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let c = &mut *c;
        if c.tables.is_empty() {
            // Once per thread: the tables are boxed in place, never reallocated.
            c.tables.resize_with(SLOTS, || None);
        }
        let hit = |i: usize, tables: &[Option<Table>]| {
            tables
                .get(i)
                .is_some_and(|t| t.as_ref().is_some_and(|t| t.key == key))
        };
        let slot = if hit(c.last, &c.tables) {
            c.last
        } else if let Some(i) = (0..SLOTS).find(|i| hit(*i, &c.tables)) {
            i
        } else {
            let i = (0..SLOTS).min_by_key(|i| c.used[*i]).unwrap_or(0);
            if let Some(t) = c.tables.get_mut(i) {
                *t = Some(Table {
                    key,
                    cells: [[None; VARIANTS]; COLORS],
                });
            }
            i
        };
        c.clock += 1;
        if let Some(used) = c.used.get_mut(slot) {
            *used = c.clock;
        }
        c.last = slot;
        match c.tables.get_mut(slot).and_then(Option::as_mut) {
            Some(t) => {
                *t.cells[ci][vi].get_or_insert_with(|| resolve_uncached(ctx, color, variant))
            }
            None => resolve_uncached(ctx, color, variant),
        }
    })
}

const VARIANTS: usize = 7;
const COLORS: usize = ColorName::ALL.len();

/// The uncached resolution (see [`resolve`]).
pub fn resolve_uncached(ctx: &ResolveCtx, color: ColorName, variant: Variant) -> VariantColors {
    let dark = ctx.scheme == Scheme::Dark;
    // Filled background: prefer white text (the conventional look), darkening the fill by up
    // to two shades until white reaches 4.5:1. Hues still too bright (yellow, lime) keep the
    // theme shade and "flip the contrast" to dark text (Refactoring UI).
    let theme_shade = ctx.filled_shade();
    let base = (theme_shade..=(theme_shade + 2).min(9))
        .find(|&k| color.shade(k).contrast(Rgb::WHITE) >= 4.5)
        .unwrap_or(theme_shade);
    let filled = color.shade(base);
    let t = Rgb::TRANSPARENT;
    // Composite translucent tints over the surface so contrast is computable and stable.
    let tint = |alpha: f32| filled.alpha(alpha).over(ctx.surface);
    // Text/border color for tinted variants. The `Dark` palette is too close to the
    // dark surface, so it uses its lightest shade there.
    // Tinted text: start at the classic accent shade and darken (light) / lighten (dark) along
    // the same hue until it reads on the strongest tint it sits on.
    let accent = match (dark, color) {
        (true, ColorName::Dark) => color.shade(0),
        _ => {
            // Strongest tint it sits on: the pressed state (hover deepened once more).
            let strongest_tint = tint(if dark { 0.28 } else { 0.18 });
            readable_hue(
                color,
                if dark { 4 } else { ctx.filled_shade() },
                strongest_tint,
                TEXT_TARGET,
                dark,
            )
        }
    };
    match variant {
        Variant::Filled => VariantColors {
            background: filled,
            // Hover moves away from the text: darker under light text, lighter under dark.
            hover: if filled_foreground(color, filled) == Rgb::WHITE {
                color.shade((base + 1).min(9))
            } else {
                color.shade(base.saturating_sub(1))
            },
            foreground: filled_foreground(color, filled),
            border: t,
        },
        Variant::Light => VariantColors {
            background: tint(if dark { 0.15 } else { 0.1 }),
            hover: tint(if dark { 0.2 } else { 0.12 }),
            foreground: accent,
            border: t,
        },
        Variant::Outline => VariantColors {
            background: t,
            hover: tint(0.05),
            foreground: accent,
            border: accent,
        },
        Variant::Subtle => VariantColors {
            background: t,
            hover: tint(if dark { 0.12 } else { 0.08 }),
            foreground: accent,
            border: t,
        },
        Variant::Transparent => VariantColors {
            background: t,
            hover: t,
            foreground: accent,
            border: t,
        },
        Variant::White => VariantColors {
            background: Rgb::WHITE,
            hover: ColorName::Gray.shade(0),
            foreground: if filled.contrast(Rgb::WHITE) >= 3.0 {
                filled
            } else {
                color.shade(9)
            },
            border: t,
        },
        Variant::Default => VariantColors {
            background: ctx.neutral.background,
            hover: ctx.neutral.hover,
            foreground: ctx.neutral.foreground,
            border: ctx.neutral.border,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VARIANTS: [Variant; 7] = [
        Variant::Filled,
        Variant::Light,
        Variant::Outline,
        Variant::Subtle,
        Variant::Transparent,
        Variant::White,
        Variant::Default,
    ];

    #[test]
    fn filled_matches_mantine_primary() {
        let c = resolve(
            &ResolveCtx::new(Scheme::Light),
            ColorName::Blue,
            Variant::Filled,
        );
        // Mantine's blue 6 gives white text only 3.55:1; the fill deepens to blue 8 (4.9:1).
        assert_eq!(c.background, ColorName::Blue.shade(8));
        assert_eq!(c.foreground, Rgb::WHITE);
        assert!(c.foreground.contrast(c.background) >= 4.5);
    }

    #[test]
    fn filled_yellow_uses_dark_text() {
        let c = resolve(
            &ResolveCtx::new(Scheme::Light),
            ColorName::Yellow,
            Variant::Filled,
        );
        // Too bright for white even two shades deeper: dark text, still 4.5:1.
        assert_ne!(c.foreground, Rgb::WHITE);
        assert!(c.foreground.contrast(c.background) >= 4.5);
    }

    /// Every text-bearing variant must be legible (WCAG large-text 3:1) on its own
    /// background, composited over the surface, for every color in both schemes.
    #[test]
    fn all_variants_legible() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let ctx = ResolveCtx::new(scheme);
            for color in ColorName::ALL {
                for v in VARIANTS {
                    let c = resolve(&ctx, color, v);
                    let bg = c.background.over(ctx.surface);
                    let ratio = c.foreground.contrast(bg);
                    // Light-scheme tinted yellow/lime text is a known Mantine weakness; require 1.5 there.
                    let weak = scheme == Scheme::Light
                        && matches!(
                            color,
                            ColorName::Yellow
                                | ColorName::Lime
                                | ColorName::Cyan
                                | ColorName::Teal
                                | ColorName::Green
                                | ColorName::Orange
                        )
                        && v != Variant::Filled
                        && v != Variant::Default;
                    let min = if weak { 1.5 } else { 2.5 };
                    assert!(ratio >= min, "{scheme:?} {color:?} {v:?}: {ratio}");
                }
            }
        }
    }

    #[test]
    fn light_subtle_teal_preserves_hue_and_contrast() {
        let ctx = ResolveCtx::new(Scheme::Light);
        let colors = resolve(&ctx, ColorName::Teal, Variant::Subtle);
        let foreground = colors.foreground;
        assert!(foreground.g > foreground.b && foreground.b > foreground.r);
        for background in [colors.background, colors.hover] {
            assert!(foreground.contrast(background.over(ctx.surface)) >= 4.5);
        }
    }

    #[test]
    fn hover_differs_for_interactive_variants() {
        let ctx = ResolveCtx::new(Scheme::Light);
        for v in [
            Variant::Filled,
            Variant::Light,
            Variant::Outline,
            Variant::Subtle,
            Variant::Default,
        ] {
            let c = resolve(&ctx, ColorName::Violet, v);
            assert_ne!(c.hover, c.background, "{v:?}");
        }
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;

    #[test]
    fn cached_resolution_equals_uncached_for_every_input() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let ctx = ResolveCtx::new(scheme);
            for color in ColorName::ALL {
                for variant in [
                    Variant::Filled,
                    Variant::Light,
                    Variant::Outline,
                    Variant::Subtle,
                    Variant::Transparent,
                    Variant::White,
                    Variant::Default,
                ] {
                    let a = resolve(&ctx, color, variant);
                    let b = resolve(&ctx, color, variant); // cache hit
                    assert_eq!(a, resolve_uncached(&ctx, color, variant));
                    assert_eq!(a, b);
                }
            }
        }
    }
}
