//! Semantic interaction-state tokens (API conventions §12.1).
//!
//! Widgets ask the theme for the colors of a state (`theme.state(kind, variant, color)`) and
//! never apply raw opacity or fixed shades for hover, pressed, selected, disabled, dimmed or
//! focus. Everything resolves from scheme, primary color and [`Contrast`], so contrast floors
//! can be tested for every combination.

use crate::{
    color::Rgb,
    palette::ColorName,
    theme::{GuiraffeTheme, Scheme},
    variant::Variant,
};

/// Theme contrast setting. `High` also follows an OS high-contrast preference when the
/// platform exposes one (gpui-kit 0.9.1 does not).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Contrast {
    #[default]
    Standard,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StateKind {
    Rest,
    Hover,
    Pressed,
    Selected,
    Disabled,
    /// Secondary text on the body background.
    Dimmed,
    /// Focus-visible indicator; `border` is the ring color.
    FocusRing,
}

impl StateKind {
    pub const ALL: [StateKind; 7] = [
        StateKind::Rest,
        StateKind::Hover,
        StateKind::Pressed,
        StateKind::Selected,
        StateKind::Disabled,
        StateKind::Dimmed,
        StateKind::FocusRing,
    ];
}

/// Resolved colors of one state. `background` is what the control paints (already composited
/// over the body, so contrast can be measured directly).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateColors {
    pub foreground: Rgb,
    pub background: Rgb,
    pub border: Rgb,
}

/// Colors of a drag preview (the "ghost" that follows the pointer). Unlike [`StateColors`],
/// `background` is **translucent**: the content under the pointer shows through so the user
/// keeps their bearings. Measure contrast with `background.over(underlying)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DragPreviewColors {
    pub foreground: Rgb,
    pub background: Rgb,
    /// Outline marking the ghost as "being moved" (primary hue, >= 3:1 on every surface), so
    /// the preview is not distinguished by translucency alone.
    pub border: Rgb,
}

/// What a drag preview may float over: every surface, plus body text (darkest content in
/// light, lightest in dark) as the worst case for the composited background.
fn drag_underlays(s: &crate::theme::Surfaces) -> [(&'static str, Rgb); 5] {
    [
        ("body", s.body),
        ("surface", s.surface),
        ("raised", s.raised),
        ("track", s.track),
        ("text", s.text),
    ]
}

/// `b + (b - a)` per channel, clamped: one more step in the direction a -> b.
fn extrapolate(a: Rgb, b: Rgb) -> Rgb {
    let e = |x: u8, y: u8| (2 * i16::from(y) - i16::from(x)).clamp(0, 255) as u8;
    Rgb {
        r: e(a.r, b.r),
        g: e(a.g, b.g),
        b: e(a.b, b.b),
        a: 255,
    }
}

/// Every surface a focus ring can be drawn over (it sits outside the control's box).
fn ring_surfaces(s: &crate::theme::Surfaces) -> [Rgb; 4] {
    [s.body, s.surface, s.raised, s.track]
}

/// A focus ring that cannot clear 3:1 on every ring surface, from
/// [`GuiraffeTheme::focus_ring_check`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusRingShortfall {
    /// The colour drawn anyway: the exact override, else the body text colour.
    pub fallback: Rgb,
    /// The ring surface where `fallback` does worst.
    pub surface: Rgb,
    /// `fallback`'s contrast on `surface` (below [`NON_TEXT_MIN`]).
    pub ratio: f32,
}

impl std::fmt::Display for FocusRingShortfall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "no focus ring colour clears {NON_TEXT_MIN}:1 on every ring surface; \
             {:?} reaches only {:.2}:1 on {:?}",
            self.fallback, self.ratio, self.surface
        )
    }
}

impl std::error::Error for FocusRingShortfall {}

/// The theme's resolved focus ring, kept beside the theme so controls do not redo the
/// contrast walk on every render. It is keyed by a fingerprint of the ring's inputs, so a
/// theme whose fields change (or a copy made with `..Default::default()`) recomputes rather
/// than reuse a stale colour. Leave it at its default.
#[derive(Default)]
pub struct RingCache(std::sync::atomic::AtomicU64);

impl RingCache {
    pub const fn new() -> Self {
        RingCache(std::sync::atomic::AtomicU64::new(0))
    }

    // Packed as key (high 32 bits) | valid flag (bit 24) | rgb (low 24 bits).
    fn get(&self, key: u64) -> Option<Rgb> {
        let v = self.0.load(std::sync::atomic::Ordering::Relaxed);
        let ok = v & (1 << 24) != 0 && v >> 32 == key >> 32;
        ok.then(|| Rgb::hex((v & 0xff_ffff) as u32))
    }

    fn set(&self, key: u64, c: Rgb) {
        let rgb = (u64::from(c.r) << 16) | (u64::from(c.g) << 8) | u64::from(c.b);
        let v = (key >> 32 << 32) | (1 << 24) | rgb;
        self.0.store(v, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Clone for RingCache {
    fn clone(&self) -> Self {
        RingCache(std::sync::atomic::AtomicU64::new(
            self.0.load(std::sync::atomic::Ordering::Relaxed),
        ))
    }
}

impl PartialEq for RingCache {
    /// A cache never makes two themes differ.
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl std::fmt::Debug for RingCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RingCache")
    }
}

/// WCAG floors from §12.1.
pub const TEXT_MIN: f32 = 4.5;
pub const NON_TEXT_MIN: f32 = 3.0;
pub const DISABLED_MIN: f32 = 3.0;

impl GuiraffeTheme {
    /// Every surface a focus ring can sit on in the current scheme: GUIraffe's body,
    /// surface, raised and track, then the app's
    /// [`ring_surfaces_light`](Self::ring_surfaces_light) / `_dark`.
    pub fn ring_surfaces(&self) -> impl Iterator<Item = Rgb> + '_ {
        let extra = match self.scheme {
            Scheme::Light => &self.ring_surfaces_light,
            Scheme::Dark => &self.ring_surfaces_dark,
        };
        ring_surfaces(&self.surfaces())
            .into_iter()
            .chain(extra.iter().copied())
    }

    /// The focus ring colour: the one colour component rings and app-drawn rings share.
    /// Same as `state(FocusRing, _, None).border`. Never fails; use
    /// [`focus_ring_check`](Self::focus_ring_check) to learn whether it clears 3:1.
    pub fn focus_ring(&self) -> Rgb {
        self.ring_for(None).unwrap_or_else(|f| f.fallback)
    }

    /// The focus ring colour, or why no colour clears 3:1 on every
    /// [ring surface](Self::ring_surfaces) (run it in a test or at startup).
    pub fn focus_ring_check(&self) -> Result<Rgb, FocusRingShortfall> {
        self.ring_for(None)
    }

    /// The ring for `color`. Which colour wins:
    /// - [`focus_ring_exact`](Self::focus_ring_exact), when set, for every ring of the
    ///   theme's own hue: `None` or `Some(primary)`;
    /// - a different family (a deliberate semantic ring, such as Red for an error) keeps
    ///   its own hue, stepped to clear 3:1 on every ring surface.
    ///
    /// The theme ring is cached (see [`RingCache`]), so controls pay for it once per theme.
    fn ring_for(&self, color: Option<ColorName>) -> Result<Rgb, FocusRingShortfall> {
        let family = color.unwrap_or(self.primary);
        if family != self.primary {
            return self.resolve_ring(family);
        }
        let key = self.ring_key();
        if let Some(hit) = self.ring_cache.get(key) {
            return Ok(hit);
        }
        let ring = self.resolve_ring(family);
        // The slot keeps 24-bit RGB: a translucent exact ring is recomputed (cheaply).
        if let Ok(c) = ring
            && c.a == 255
        {
            self.ring_cache.set(key, c);
        }
        ring
    }

    /// A fingerprint of everything the theme ring depends on.
    fn ring_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let s = self.surfaces();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.scheme == Scheme::Dark).hash(&mut h);
        self.primary.hash(&mut h);
        self.primary_shade_light.hash(&mut h);
        self.primary_shade_dark.hash(&mut h);
        self.focus_ring_exact.hash(&mut h);
        s.text.hash(&mut h);
        for b in self.ring_surfaces() {
            b.hash(&mut h);
        }
        h.finish()
    }

    fn resolve_ring(&self, family: ColorName) -> Result<Rgb, FocusRingShortfall> {
        let s = self.surfaces();
        let judge = |c: Rgb| {
            // Fast path: stop at the first surface that fails.
            if self.ring_surfaces().all(|b| c.contrast(b) >= NON_TEXT_MIN) {
                return Ok(c);
            }
            let (surface, ratio) = self.ring_surfaces().map(|b| (b, c.contrast(b))).fold(
                (s.body, f32::INFINITY),
                |w, x| if x.1 < w.1 { x } else { w },
            );
            Err(FocusRingShortfall {
                fallback: c,
                surface,
                ratio,
            })
        };
        if let (true, Some(exact)) = (family == self.primary, self.focus_ring_exact) {
            return judge(exact);
        }
        let base = match self.scheme {
            Scheme::Light => self.primary_shade_light,
            Scheme::Dark => self.primary_shade_dark,
        };
        // The ring sits outside the control, over whatever surface holds it (body, card,
        // track, raised segment, app levels), so it must clear the floor on all of them.
        // Keep the hue: step away from the background (darker in light, lighter in dark)
        // to the nearest shade that passes, and only then fall back to text.
        let steps: [u8; 10] = match self.scheme {
            Scheme::Light => [0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
            Scheme::Dark => [9, 8, 7, 6, 5, 4, 3, 2, 1, 0],
        };
        steps
            .iter()
            .skip_while(|shade| **shade != base.min(9))
            .map(|shade| family.shade(*shade))
            .find_map(|c| judge(c).ok())
            .map_or_else(|| judge(s.text), Ok)
    }

    /// Colors for `kind` on a control of `variant` in `color` (primary when `None`).
    pub fn state(
        &self,
        kind: StateKind,
        variant: Variant,
        color: Option<ColorName>,
    ) -> StateColors {
        let s = self.surfaces();
        let high = self.contrast == Contrast::High;
        let v = self.variant(color, variant);
        // A transparent-ish variant background reads as the body.
        let rest_bg = v.background.over(s.body);
        let hover_bg = v.hover.over(s.body);
        let boundary = if high { s.dimmed } else { s.border };
        let border = |b: Rgb| {
            if b == v.background {
                b
            } else if high {
                s.dimmed
            } else {
                b
            }
        };
        match kind {
            StateKind::Rest => StateColors {
                foreground: v.foreground,
                background: rest_bg,
                border: border(v.border.over(s.body)),
            },
            StateKind::Hover => StateColors {
                foreground: v.foreground,
                background: hover_bg,
                border: border(v.border.over(s.body)),
            },
            StateKind::Pressed => StateColors {
                foreground: v.foreground,
                // Pressed continues the hover's direction (rest -> hover -> pressed), so it
                // never drifts toward the text and cannot lose contrast the hover kept.
                background: extrapolate(rest_bg, hover_bg),
                border: border(v.border.over(s.body)),
            },
            StateKind::Selected => {
                let f = self.variant(color, Variant::Filled);
                if high && f.background.contrast(s.body) < NON_TEXT_MIN {
                    // High contrast: the selected fill is a state indicator and must stand
                    // out from the body (3:1). Step the hue away from the body until it does.
                    let family = color.unwrap_or(self.primary);
                    // Text on it: whichever of black or white reads better (a luminance
                    // cut-off picks the weaker one on mid-tone fills).
                    let best = |bg: Rgb| {
                        if Rgb::BLACK.contrast(bg) >= Rgb::WHITE.contrast(bg) {
                            Rgb::BLACK
                        } else {
                            Rgb::WHITE
                        }
                    };
                    let shades: &[u8] = match self.scheme {
                        Scheme::Light => &[7, 8, 9],
                        Scheme::Dark => &[5, 4, 3, 2, 1, 0],
                    };
                    let (bg, fg) = shades
                        .iter()
                        .map(|shade| family.shade(*shade))
                        .map(|bg| (bg, best(bg)))
                        .find(|(bg, fg)| {
                            bg.contrast(s.body) >= NON_TEXT_MIN && fg.contrast(*bg) >= TEXT_MIN
                        })
                        .unwrap_or((s.text, s.body));
                    return StateColors {
                        foreground: fg,
                        background: bg,
                        border: bg,
                    };
                }
                StateColors {
                    foreground: f.foreground,
                    background: f.background,
                    border: f.background,
                }
            }
            StateKind::Disabled => StateColors {
                foreground: if high { s.text } else { s.dimmed },
                background: s.track,
                border: boundary,
            },
            StateKind::Dimmed => StateColors {
                foreground: if high { s.text } else { s.dimmed },
                background: s.body,
                border: boundary,
            },
            StateKind::FocusRing => StateColors {
                foreground: s.text,
                background: s.body,
                border: self.ring_for(color).unwrap_or_else(|f| f.fallback),
            },
        }
    }

    /// Loading veil: fades content toward the body (keeps the page recognisable, signals
    /// "busy") rather than darkening it like a modal scrim.
    pub fn veil(&self) -> Rgb {
        self.surfaces().body.alpha(0.55)
    }

    /// Overlay scrim: scheme-aware, composited over the body.
    pub fn scrim(&self) -> Rgb {
        match self.scheme {
            // Cool near-black rather than pure black (Refactoring UI: greys carry a tint).
            Scheme::Light => crate::ColorName::Gray.shade(9).alpha(0.35),
            Scheme::Dark => Rgb::BLACK.alpha(0.6),
        }
    }
}

impl GuiraffeTheme {
    /// Drag preview token: a translucent surface, scheme-aware like [`scrim`](Self::scrim).
    /// High contrast makes it nearly opaque so text never competes with what is beneath.
    pub fn drag_preview(&self) -> DragPreviewColors {
        let s = self.surfaces();
        let alpha = match (self.contrast, self.scheme) {
            (Contrast::High, _) => 0.94,
            (Contrast::Standard, Scheme::Light) => 0.8,
            // Dark surfaces sit closer to the body, so a little more opacity keeps the edge.
            (Contrast::Standard, Scheme::Dark) => 0.85,
        };
        DragPreviewColors {
            foreground: s.text,
            background: s.surface.alpha(alpha),
            border: self
                .state(StateKind::FocusRing, Variant::Default, None)
                .border,
        }
    }
}

/// One contrast check: label, measured ratio, required floor.
#[derive(Debug, Clone, PartialEq)]
pub struct ContrastCheck {
    pub label: String,
    pub ratio: f32,
    pub floor: f32,
}

impl ContrastCheck {
    pub fn passes(&self) -> bool {
        self.ratio >= self.floor
    }
}

/// Every §12.1 floor for one theme: text in each state, disabled legibility, dimmed text,
/// focus ring and control boundaries (Default and Outline variants) against the body.
pub fn contrast_checks(t: &GuiraffeTheme) -> Vec<ContrastCheck> {
    let s = t.surfaces();
    let mut out = Vec::new();
    let mut push = |label: String, a: Rgb, b: Rgb, floor: f32| {
        out.push(ContrastCheck {
            label,
            ratio: a.contrast(b),
            floor,
        })
    };
    for variant in [
        Variant::Filled,
        Variant::Light,
        Variant::Outline,
        Variant::Subtle,
        Variant::Default,
    ] {
        for kind in [
            StateKind::Rest,
            StateKind::Hover,
            StateKind::Pressed,
            StateKind::Selected,
        ] {
            let c = t.state(kind, variant, None);
            push(
                format!("{variant:?}/{kind:?} text"),
                c.foreground,
                c.background,
                TEXT_MIN,
            );
        }
        let d = t.state(StateKind::Disabled, variant, None);
        push(
            format!("{variant:?}/Disabled text"),
            d.foreground,
            d.background,
            DISABLED_MIN,
        );
    }
    for variant in [Variant::Outline, Variant::Default] {
        let c = t.state(StateKind::Rest, variant, None);
        push(
            format!("{variant:?} boundary"),
            c.border,
            s.body,
            NON_TEXT_MIN,
        );
    }
    let d = t.state(StateKind::Dimmed, Variant::Default, None);
    push("Dimmed text".into(), d.foreground, d.background, TEXT_MIN);
    // Menus, dropdowns and select lists: the hovered or keyboard-highlighted item.
    let (highlight, highlight_text) = t.menu_highlight();
    push("Menu highlight".into(), highlight, s.raised, NON_TEXT_MIN);
    push(
        "Menu highlight text".into(),
        highlight_text,
        highlight,
        TEXT_MIN,
    );
    // The selection token, when the app sets one: the fill stands out from every surface a
    // selection sits on and its text reads.
    // An exact fill (`selected_exact`) is reported too, though it is used as is.
    if t.has_selected() {
        let sel = t.selected_colors(None);
        for (name, ground) in t.selected_grounds() {
            push(
                format!("Selected token on {name}"),
                sel.fill,
                ground,
                NON_TEXT_MIN,
            );
        }
        push(
            "Selected token text".into(),
            sel.foreground,
            sel.fill,
            TEXT_MIN,
        );
    }
    let ring = t.focus_ring();
    for (i, surface) in t.ring_surfaces().enumerate() {
        push(
            format!("Focus ring on ring surface {i}"),
            ring,
            surface,
            NON_TEXT_MIN,
        );
    }
    // The semantic colours follow the same rules as the primary: the
    // text reads on the surface it is painted on, in every state.
    let roles = crate::color_theme::roles::Roles::from_theme(t);
    for (name, family) in [
        ("danger", roles.danger),
        ("success", roles.success),
        ("warning", roles.warning),
        ("info", roles.info),
    ] {
        // An alert paints the colour of the family as its text, over a tint of
        // the same colour on the surface of the app: four percent of the
        // colour mixed into the background.
        let tint = family.base.alpha(0.04).over(s.body);
        push(format!("{name} alert text"), family.base, tint, TEXT_MIN);
        // A tag paints the colour of the family as its fill, with the
        // foreground of the family on it.
        push(
            format!("{name} tag text"),
            family.foreground,
            family.base,
            TEXT_MIN,
        );
        // An outlined tag paints the colour of the family as its text on the
        // surface of the app.
        push(
            format!("{name} outlined tag text"),
            family.base,
            s.body,
            TEXT_MIN,
        );
        // A badge of Kit carries white text on the fill of the family.
        push(
            format!("{name} badge text"),
            Rgb::WHITE,
            family.fill,
            TEXT_MIN,
        );
        // A button of a semantic variant carries the foreground of the family
        // on the fill, in every state.
        push(
            format!("{name} button text"),
            family.foreground,
            family.base,
            TEXT_MIN,
        );
        push(
            format!("{name} button hover text"),
            family.foreground,
            family.hover,
            TEXT_MIN,
        );
        push(
            format!("{name} button pressed text"),
            family.foreground,
            family.active,
            TEXT_MIN,
        );
    }
    // Approved surface/state pairings: controls are not only placed on the body. Translucent
    // (tinted) variants composite over the surface they sit on, so their text is measured on
    // each one; neutral (Gray) and destructive (Red) emphasis are checked next to the
    // primary. The focus ring and secondary text must read on every surface too.
    let surfaces = [
        ("body", s.body),
        ("surface", s.surface),
        ("raised", s.raised),
        ("track", s.track),
    ];
    let ring = t.state(StateKind::FocusRing, Variant::Default, None).border;
    let dimmed = t
        .state(StateKind::Dimmed, Variant::Default, None)
        .foreground;
    for (surface, bg) in surfaces {
        for (emphasis, color) in [
            ("primary", None),
            ("neutral", Some(crate::ColorName::Gray)),
            ("destructive", Some(crate::ColorName::Red)),
        ] {
            for variant in [Variant::Light, Variant::Subtle, Variant::Outline] {
                let v = t.variant(color, variant);
                push(
                    format!("{emphasis} {variant:?} text on {surface}"),
                    v.foreground,
                    v.background.over(bg),
                    TEXT_MIN,
                );
                push(
                    format!("{emphasis} {variant:?} hover text on {surface}"),
                    v.foreground,
                    v.hover.over(bg),
                    TEXT_MIN,
                );
            }
        }
        push(format!("Dimmed text on {surface}"), dimmed, bg, TEXT_MIN);
        push(format!("Focus ring on {surface}"), ring, bg, NON_TEXT_MIN);
    }
    // Drag preview: translucent, so text and outline are measured on the composite over
    // everything it can float over.
    let ghost = t.drag_preview();
    for (under, bg) in drag_underlays(&s) {
        let composite = ghost.background.over(bg);
        push(
            format!("Drag preview text over {under}"),
            ghost.foreground,
            composite,
            TEXT_MIN,
        );
        // The outline's neighbours are the ghost's interior and the surface around it. Text
        // beneath only shows through in thin glyph strokes, so it is a text-legibility
        // worst case, not an outline neighbour.
        if under != "text" {
            push(
                format!("Drag preview outline inside, over {under}"),
                ghost.border,
                composite,
                NON_TEXT_MIN,
            );
            push(
                format!("Drag preview outline against {under}"),
                ghost.border,
                bg,
                NON_TEXT_MIN,
            );
        }
    }
    // Focus on a selected item: the ring is offset outside the control, so it is read
    // against the surface around the selected fill (covered above), never against the fill
    // itself. The selected fill must itself stand out from the body as a state indicator.
    let selected = t.state(StateKind::Selected, Variant::Default, None);
    push(
        "Selected fill vs body".into(),
        selected.background,
        s.body,
        NON_TEXT_MIN,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRIMARIES: [ColorName; 12] = [
        ColorName::Red,
        ColorName::Pink,
        ColorName::Grape,
        ColorName::Violet,
        ColorName::Indigo,
        ColorName::Blue,
        ColorName::Cyan,
        ColorName::Teal,
        ColorName::Green,
        ColorName::Lime,
        ColorName::Yellow,
        ColorName::Orange,
    ];

    fn failures(contrast: Contrast) -> Vec<String> {
        let mut out = Vec::new();
        for scheme in [Scheme::Light, Scheme::Dark] {
            for primary in PRIMARIES {
                let t = GuiraffeTheme {
                    scheme,
                    primary,
                    contrast,
                    ..Default::default()
                };
                for c in contrast_checks(&t).into_iter().filter(|c| !c.passes()) {
                    out.push(format!(
                        "{scheme:?}/{primary:?}/{contrast:?}: {} {:.2} < {}",
                        c.label, c.ratio, c.floor
                    ));
                }
            }
        }
        out
    }

    /// Documented exemption: in Standard contrast the Default variant keeps the subtle grey
    /// control border (≈1.5:1, Mantine/Refactoring UI style). High contrast meets 3:1. See
    /// the contrast report for the rationale; everything else must pass.
    ///
    /// Second exemption, Standard only: the selected fill is the Filled shade (Mantine), and
    /// for light hues (cyan, teal, green, lime, yellow, orange in light; pink…indigo, cyan in
    /// dark) it reaches only 1.9–2.8:1 against the body. Its text still meets 4.5:1. Changing
    /// it would recolour every filled control, so it is a palette decision; High
    /// contrast meets 3:1.
    fn exempt(contrast: Contrast, failure: &str) -> bool {
        contrast == Contrast::Standard
            && failure.ends_with("< 3")
            && (failure.contains("Default boundary") || failure.contains("Selected fill vs body"))
    }

    /// The §12.1 contrast report: every state, both schemes, every primary, both contrast
    /// levels meet the WCAG floors (one documented exemption).
    #[test]
    fn contrast_report_every_state_scheme_and_primary() {
        let mut bad = Vec::new();
        for contrast in [Contrast::Standard, Contrast::High] {
            bad.extend(
                failures(contrast)
                    .into_iter()
                    .filter(|f| !exempt(contrast, f)),
            );
        }
        assert!(
            bad.is_empty(),
            "{} contrast failures:\n{}",
            bad.len(),
            bad.join("\n")
        );
    }

    /// The selection token passes 3:1 (fill on every surface it sits on) and 4.5:1 (its
    /// text) for every family, scheme and contrast level, with no exemption.
    #[test]
    fn selected_token_meets_the_floors_for_every_family() {
        let mut bad = Vec::new();
        for contrast in [Contrast::Standard, Contrast::High] {
            for scheme in [Scheme::Light, Scheme::Dark] {
                for selected in ColorName::ALL {
                    let t = GuiraffeTheme {
                        scheme,
                        contrast,
                        selected: Some(selected),
                        ..Default::default()
                    };
                    let checks = contrast_checks(&t);
                    assert_eq!(
                        checks
                            .iter()
                            .filter(|c| c.label.starts_with("Selected token"))
                            .count(),
                        4
                    );
                    bad.extend(
                        checks
                            .into_iter()
                            .filter(|c| c.label.starts_with("Selected token") && !c.passes())
                            .map(|c| format!("{scheme:?}/{selected:?}/{contrast:?}: {}", c.label)),
                    );
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    #[test]
    fn selected_token_unset_is_the_primary_selection() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let t = GuiraffeTheme {
                scheme,
                ..Default::default()
            };
            let sel = t.selected_colors(None);
            let old = t.state(StateKind::Selected, Variant::Filled, None);
            assert_eq!((sel.fill, sel.foreground), (old.background, old.foreground));
            assert!(
                !contrast_checks(&t)
                    .iter()
                    .any(|c| c.label.starts_with("Selected token"))
            );
        }
    }

    #[test]
    fn selected_token_keeps_its_hue_and_an_override_wins() {
        let orange = GuiraffeTheme {
            selected: Some(ColorName::Orange),
            ..Default::default()
        };
        // Orange 6 fails 3:1 on white; the walk keeps orange and goes darker.
        let sel = orange.selected_colors(None);
        assert!(ColorName::Orange.shades().contains(&sel.fill));
        assert_ne!(sel.fill, orange.primary_color());
        // A per-instance colour beats the token.
        let teal = orange.selected_colors(Some(ColorName::Teal));
        assert!(ColorName::Teal.shades().contains(&teal.fill));
        // And works without a token.
        let plain = GuiraffeTheme::default().selected_colors(Some(ColorName::Teal));
        assert_eq!(plain, teal);
        // Dark: lighter shades, still the family.
        let dark = GuiraffeTheme {
            scheme: Scheme::Dark,
            ..orange
        };
        assert!(
            ColorName::Orange
                .shades()
                .contains(&dark.selected_colors(None).fill)
        );
    }

    /// A light ramp like Passage's (#201): orange 9 clears 3:1 on body, surface and chrome
    /// but only 2.96:1 on the track, which is not a ground, so the token keeps its hue.
    fn passage_like_light() -> GuiraffeTheme {
        let h = Rgb::hex;
        GuiraffeTheme {
            selected: Some(ColorName::Orange),
            surfaces_light: crate::SurfaceShades {
                body: h(0xdde3ea),
                surface: h(0xeaeef3),
                raised: h(0xf7f9fb),
                sunken: h(0xcfd7e1),
                chrome: h(0xd2dae4),
                border: h(0xa9b5c3),
                outline: h(0x7e8ea2),
                hover: h(0xdfe4ea),
                track: h(0xcfd7e1),
                text: h(0x111821),
                dimmed: h(0x4f5b69),
            },
            ..Default::default()
        }
    }

    #[test]
    fn selected_token_keeps_orange_when_only_the_track_misses() {
        let t = passage_like_light();
        let s = t.surfaces();
        let o9 = ColorName::Orange.shade(9);
        assert!(o9.contrast(s.track) < NON_TEXT_MIN, "the track misses");
        let sel = t.selected_colors(None);
        assert_eq!(sel.fill, o9);
        assert!(sel.foreground.contrast(sel.fill) >= TEXT_MIN);
        let checks = contrast_checks(&t);
        let token: Vec<_> = checks
            .iter()
            .filter(|c| c.label.starts_with("Selected token"))
            .collect();
        assert_eq!(token.len(), 4);
        assert!(token.iter().all(|c| c.passes()), "{token:?}");
        assert!(!token.iter().any(|c| c.label.contains("track")));
    }

    #[test]
    fn selected_exact_is_used_as_is_with_a_readable_foreground() {
        // Orange 5 on a light ramp would fail 3:1 everywhere; exact skips the walk.
        for fill in [
            ColorName::Orange.shade(5),
            ColorName::Orange.shade(9),
            Rgb::hex(0x1a1a1a),
        ] {
            for scheme in [Scheme::Light, Scheme::Dark] {
                let t = GuiraffeTheme {
                    scheme,
                    selected: Some(ColorName::Teal),
                    selected_exact: Some(fill),
                    ..Default::default()
                };
                assert!(t.has_selected());
                let sel = t.selected_colors(None);
                assert_eq!(sel.fill, fill, "exact beats the family token");
                assert!(sel.foreground.contrast(fill) >= TEXT_MIN);
                // A per-instance colour still beats it.
                assert!(
                    ColorName::Teal
                        .shades()
                        .contains(&t.selected_colors(Some(ColorName::Teal)).fill)
                );
                // The pressable selected state takes it too.
                let c = t.press_colors(Variant::Filled, None);
                assert_eq!(c.selected.background, fill);
            }
        }
    }

    /// #265: an app surface the built-in ring misses makes the ring step further; every
    /// registered surface then clears 3:1, and component rings share the colour.
    #[test]
    fn app_ring_surfaces_push_the_ring_until_it_clears() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let base = GuiraffeTheme {
                scheme,
                ..Default::default()
            };
            let ring = base.focus_ring();
            // An app level just under 3:1 against the default ring: a lighter or darker
            // neutral the ring nearly matches.
            let near = [Rgb::hex(0x2a2c34), Rgb::hex(0xe9ecef)]
                .into_iter()
                .chain(
                    (0..=255u8)
                        .step_by(3)
                        .map(|v| Rgb::hex(u32::from(v) * 0x010101)),
                )
                // On the side the ring steps away from (lighter than it in light, darker in
                // dark), so a further shade can clear it.
                .filter(|c| match scheme {
                    Scheme::Light => c.luminance() > ring.luminance(),
                    Scheme::Dark => c.luminance() < ring.luminance(),
                })
                .find(|c| ring.contrast(*c) < NON_TEXT_MIN && ring.contrast(*c) > 2.0);
            let Some(level) = near else {
                panic!("{scheme:?}: no app level just under 3:1 against {ring:?}")
            };
            let t = GuiraffeTheme {
                scheme,
                ring_surfaces_light: vec![level],
                ring_surfaces_dark: vec![level],
                ..Default::default()
            };
            match t.focus_ring_check() {
                Ok(c) => {
                    assert_ne!(c, ring, "{scheme:?}");
                    assert!(t.ring_surfaces().all(|b| c.contrast(b) >= NON_TEXT_MIN));
                    assert_eq!(
                        t.state(StateKind::FocusRing, Variant::Filled, None).border,
                        c
                    );
                    assert!(
                        contrast_checks(&t)
                            .iter()
                            .all(|c| !c.label.starts_with("Focus ring") || c.passes())
                    );
                }
                Err(f) => panic!("{scheme:?}: a further shade should clear {level:?}: {f}"),
            }
        }
    }

    /// #265: no shade can clear both a white and a black surface, and the check says so
    /// instead of failing silently.
    #[test]
    fn impossible_ring_surfaces_are_reported() {
        let t = GuiraffeTheme {
            ring_surfaces_light: vec![Rgb::hex(0x000000), Rgb::hex(0x7a7a7a)],
            ..Default::default()
        };
        let f = t.focus_ring_check().err();
        let Some(f) = f else {
            panic!("mid grey beside white must be impossible")
        };
        assert!(f.ratio < NON_TEXT_MIN);
        assert_eq!(t.focus_ring(), f.fallback);
        assert!(f.to_string().contains("ring surface"));
        assert!(
            contrast_checks(&t)
                .iter()
                .any(|c| c.label.starts_with("Focus ring") && !c.passes())
        );
    }

    /// #265: an exact ring colour is shared by component and app rings, kept per-instance
    /// families aside, and still checked.
    #[test]
    fn exact_ring_colour_is_shared_and_checked() {
        let exact = Rgb::hex(0x1040c0);
        let t = GuiraffeTheme {
            focus_ring_exact: Some(exact),
            ..Default::default()
        };
        assert_eq!(t.focus_ring(), exact);
        assert_eq!(
            t.state(StateKind::FocusRing, Variant::Outline, None).border,
            exact
        );
        assert_ne!(
            t.state(StateKind::FocusRing, Variant::Outline, Some(ColorName::Red))
                .border,
            exact
        );
        assert_eq!(t.focus_ring_check(), Ok(exact));
        let pale = GuiraffeTheme {
            focus_ring_exact: Some(Rgb::hex(0xeeeeff)),
            ..Default::default()
        };
        assert!(pale.focus_ring_check().is_err());
        assert_eq!(pale.focus_ring(), Rgb::hex(0xeeeeff));
    }

    /// #265 rule: the exact ring wins for every ring of the theme's hue, including callers
    /// that name the primary explicitly; other families are semantic and keep their hue.
    #[test]
    fn exact_ring_wins_for_the_primary_hue_only() {
        let exact = Rgb::hex(0x1040c0);
        let t = GuiraffeTheme {
            focus_ring_exact: Some(exact),
            ..Default::default()
        };
        let ring = |c| t.state(StateKind::FocusRing, Variant::Filled, c).border;
        assert_eq!(ring(None), exact);
        assert_eq!(ring(Some(t.primary)), exact);
        let red = ring(Some(ColorName::Red));
        assert_ne!(red, exact);
        let plain = GuiraffeTheme::default();
        assert_eq!(
            red,
            plain
                .state(StateKind::FocusRing, Variant::Filled, Some(ColorName::Red))
                .border
        );
    }

    /// The cached ring follows every input: a copy made with `..` from a theme that already
    /// cached its ring, or a field changed in place, recomputes rather than reuse it.
    #[test]
    fn cached_ring_never_goes_stale() {
        let fresh = |t: &GuiraffeTheme| t.resolve_ring(t.primary).unwrap_or(Rgb::BLACK);
        let mut t = GuiraffeTheme::default();
        let blue = t.focus_ring();
        assert_eq!(t.focus_ring(), blue, "a cache hit returns the same colour");
        // A copy of a theme that already cached its ring, with an input that changes it.
        let grape = GuiraffeTheme {
            primary: ColorName::Grape,
            ..t.clone()
        };
        assert_eq!(grape.focus_ring(), fresh(&grape));
        assert_ne!(grape.focus_ring(), blue);
        t.focus_ring_exact = Some(Rgb::hex(0x102030));
        assert_eq!(t.focus_ring(), Rgb::hex(0x102030));
        t.focus_ring_exact = None;
        t.ring_surfaces_light.push(Rgb::hex(0xa0a0ff));
        assert_eq!(t.focus_ring(), fresh(&t));
        t.scheme = Scheme::Dark;
        assert_eq!(t.focus_ring(), fresh(&t));
    }

    #[test]
    fn dimmed_and_focus_never_regress_in_high_contrast() {
        for scheme in [Scheme::Light, Scheme::Dark] {
            let t = GuiraffeTheme {
                scheme,
                contrast: Contrast::High,
                ..Default::default()
            };
            for c in contrast_checks(&t) {
                if c.label == "Dimmed text" || c.label.starts_with("Focus ring") {
                    assert!(c.passes(), "{scheme:?} {} {:.2}", c.label, c.ratio);
                }
            }
        }
    }

    /// The drag preview is translucent (content shows through), scheme-aware, and its text
    /// and outline meet the floors over every surface and over body text, for every primary
    /// in both contrast levels.
    #[test]
    fn drag_preview_is_translucent_scheme_aware_and_legible() {
        let mut bad = Vec::new();
        for contrast in [Contrast::Standard, Contrast::High] {
            for scheme in [Scheme::Light, Scheme::Dark] {
                for primary in PRIMARIES {
                    let t = GuiraffeTheme {
                        scheme,
                        primary,
                        contrast,
                        ..Default::default()
                    };
                    let ghost = t.drag_preview();
                    assert!(
                        ghost.background.a > 0 && ghost.background.a < 255,
                        "{scheme:?}/{contrast:?}: drag preview must be translucent"
                    );
                    for c in contrast_checks(&t)
                        .into_iter()
                        .filter(|c| c.label.starts_with("Drag preview") && !c.passes())
                    {
                        bad.push(format!(
                            "{scheme:?}/{primary:?}/{contrast:?}: {} {:.2} < {}",
                            c.label, c.ratio, c.floor
                        ));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
        let l = GuiraffeTheme::default();
        let d = GuiraffeTheme {
            scheme: Scheme::Dark,
            ..Default::default()
        };
        assert_ne!(l.drag_preview(), d.drag_preview());
    }

    #[test]
    fn scrim_is_scheme_aware() {
        let l = GuiraffeTheme::default();
        let d = GuiraffeTheme {
            scheme: Scheme::Dark,
            ..Default::default()
        };
        assert_ne!(l.scrim(), d.scrim());
    }
}
