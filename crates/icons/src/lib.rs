//! GUIraffe icons: the complete Lucide set (ISC licence, see `assets/LICENSE-lucide`) served
//! as a GPUI asset source.
//!
//! [`GuiraffeAssets`] serves the full catalogue. [`GuiraffeAssets::COMPONENT`]
//! preserves the compact component bundle and its original SVGs.
//! ```ignore
//! guiraffe_gpui::application().with_assets(guiraffe_icons::GuiraffeAssets::default()).run(|cx| { /* … */ });
//! ```
//!
//! # Stroke width
//!
//! Lucide draws a 2 unit stroke on a 24 unit grid, so a 16 px icon shows a 1.33 px line. Set
//! an app-wide stroke with [`GuiraffeAssets::with_stroke`], and override one icon with
//! [`stroked`]. [`IconStroke::rendered`] states the stroke as rendered px at a reference
//! icon size; it scales with the icon (1.5 px at 16 px is 2.25 px at 24 px), so every size
//! keeps Lucide's proportions:
//!
//! ```ignore
//! let stroke = IconStroke::rendered(1.5, 16.);
//! guiraffe_gpui::application().with_assets(GuiraffeAssets::default().with_stroke(stroke));
//! // One icon heavier than the app default:
//! Icon::empty().path(guiraffe_icons::stroked(IconName::Play.path().as_ref(), IconStroke::grid(3.)))
//! ```
//!
//! Strokes cost nothing per frame: the SVG is rewritten once per (icon, stroke) on its first
//! load and kept, and a per-icon stroke has its own asset path, so GPUI's raster cache (keyed
//! by path and size) never mixes two strokes of one icon. Every stroke width in the SVG
//! scales by the same factor, so GUIraffe's interpolation icons keep their thin handles.

use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

use guiraffe_gpui::{AssetSource, Result, SharedString};

mod names;
mod selected;
pub use names::{IconName, IconNamed, resolve_icon_path, set_icon_resolver};
#[doc(hidden)]
pub use selected::__private;
type IconTable = &'static [(&'static str, &'static [u8])];
include!(concat!(env!("OUT_DIR"), "/icons.rs"));

/// GUIraffe's interpolation icons (Lucide has none), in Lucide's style: 24×24, 2px
/// `currentColor` strokes, so they take the theme's ink in toolbars and menus. Use a path
/// with `Icon::empty().path(..)` (or `Interp::icon()` in `guiraffe-timeline`).
pub mod interp {
    pub const HOLD: &str = "icons/interp-hold.svg";
    pub const LINEAR: &str = "icons/interp-linear.svg";
    pub const EASE_IN: &str = "icons/interp-ease-in.svg";
    pub const EASE_OUT: &str = "icons/interp-ease-out.svg";
    pub const EASE_IN_OUT: &str = "icons/interp-ease-in-out.svg";
    pub const BEZIER: &str = "icons/interp-bezier.svg";
    /// Every interpolation icon.
    pub const ALL: [&str; 6] = [HOLD, LINEAR, EASE_IN, EASE_OUT, EASE_IN_OUT, BEZIER];
}

/// An icon stroke width, kept in Lucide grid units (the 24 unit viewBox; Lucide's own
/// stroke is [`LUCIDE`](Self::LUCIDE), 2). Quantised to 1/100 unit so equal strokes share
/// one cached SVG.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IconStroke(u32);

impl IconStroke {
    /// Lucide's own 2 unit stroke.
    pub const LUCIDE: IconStroke = IconStroke(200);

    /// A stroke of `units` on the 24 unit grid (clamped to 0.01..=12).
    pub fn grid(units: f32) -> Self {
        let q = (units * 100.).round();
        let q = if q.is_finite() {
            q.clamp(1., 1200.)
        } else {
            200.
        };
        IconStroke(q as u32)
    }

    /// A stroke that renders `px` wide on an icon drawn `at_size` px square, scaling with
    /// the icon at other sizes: `rendered(1.5, 16.)` is 2.25 grid units.
    pub fn rendered(px: f32, at_size: f32) -> Self {
        if at_size > 0. {
            Self::grid(px * 24. / at_size)
        } else {
            Self::LUCIDE
        }
    }

    /// The width in grid units.
    pub fn units(self) -> f32 {
        self.0 as f32 / 100.
    }

    /// The width in px on an icon drawn `size` px square.
    pub fn px_at(self, size: f32) -> f32 {
        self.units() * size / 24.
    }
}

impl Default for IconStroke {
    fn default() -> Self {
        Self::LUCIDE
    }
}

/// Bundled icons with an app-wide stroke.
#[derive(Clone, Copy, Debug)]
pub struct GuiraffeAssets {
    table: IconTable,
    strict: bool,
    stroke: IconStroke,
}

impl Default for GuiraffeAssets {
    fn default() -> Self {
        Self {
            table: ICONS,
            strict: false,
            stroke: IconStroke::LUCIDE,
        }
    }
}

impl GuiraffeAssets {
    /// Only the SVGs used by the built-in controls.
    pub const COMPONENT: Self = Self {
        table: COMPONENT_ICONS,
        strict: true,
        stroke: IconStroke::LUCIDE,
    };

    /// Serve every GUIraffe and Lucide icon with `stroke` (per-icon [`stroked`] paths still
    /// win). The default is Lucide's own stroke.
    pub fn with_stroke(mut self, stroke: IconStroke) -> Self {
        self.stroke = stroke;
        self
    }

    /// The app-wide icon stroke.
    pub fn stroke(&self) -> IconStroke {
        self.stroke
    }
}

/// Marks a per-icon stroke path: `icons/@stroke-225/play.svg` is `icons/play.svg` at 2.25.
const STROKE_PREFIX: &str = "icons/@stroke-";

/// The asset path of `path` (an icon path such as `icons/play.svg`) drawn with `stroke`,
/// for `Icon::empty().path(..)`. Interned: after the first call for a pair it returns the
/// same shared string without allocating, so it is fine to call while rendering. Paths
/// that are not GUIraffe icons come back unchanged.
pub fn stroked(path: &str, stroke: IconStroke) -> SharedString {
    type Paths = Mutex<HashMap<IconStroke, HashMap<String, SharedString>>>;
    static PATHS: OnceLock<Paths> = OnceLock::new();
    let Some(name) = path.strip_prefix("icons/") else {
        return SharedString::from(path.to_string());
    };
    if icon(path).is_none() {
        return SharedString::from(path.to_string());
    }
    let mut paths = match PATHS.get_or_init(Default::default).lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let by_name = paths.entry(stroke).or_default();
    if let Some(s) = by_name.get(path) {
        return s.clone();
    }
    let s = SharedString::from(format!("{STROKE_PREFIX}{}/{name}", stroke.0));
    by_name.insert(path.to_string(), s.clone());
    s
}

/// Splits a [`stroked`] path into its stroke and plain icon path.
fn parse_stroked(path: &str) -> Option<(IconStroke, String)> {
    let rest = path.strip_prefix(STROKE_PREFIX)?;
    let (q, name) = rest.split_once('/')?;
    let q: u32 = q.parse().ok()?;
    Some((IconStroke(q.clamp(1, 1200)), format!("icons/{name}")))
}

/// `svg` with every stroke width scaled by `stroke / 2` (Lucide's 2 becomes `stroke`):
/// `stroke-width="w"`, `stroke-width='w'` and `stroke-width: w` inside a `style`, with any
/// unit kept (`1.5px` -> `1.125px` at 1.5). When the root `<svg>` names no stroke width, one
/// scaled from SVG's default of 1 is added there. Not handled: widths set from a `<style>`
/// sheet or CSS class, and non-numeric values (`inherit`, `calc(..)`), which stay as they are.
fn restroke(svg: &[u8], stroke: IconStroke) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(svg) else {
        return svg.to_vec();
    };
    let factor = stroke.units() / 2.;
    let fmt = |w: f32| ((w * factor * 1000.).round() / 1000.).to_string();
    let key = "stroke-width";
    let mut out = String::with_capacity(text.len() + 32);
    let mut rest = text;
    while let Some(i) = rest.find(key) {
        let (head, tail) = rest.split_at(i + key.len());
        out.push_str(head);
        // `="w"`, `='w'` (attribute) or `: w` (style declaration), spaces allowed.
        let after = tail.trim_start();
        let sep = &tail[..tail.len() - after.len()];
        let (lead, value) = match after.chars().next() {
            Some('=') => {
                let v = after[1..].trim_start();
                match v.chars().next() {
                    Some(q @ ('"' | '\'')) => (after.len() - v.len() + q.len_utf8(), &v[1..]),
                    _ => (after.len() - v.len(), v),
                }
            }
            Some(':') => {
                let v = after[1..].trim_start();
                (after.len() - v.len(), v)
            }
            _ => {
                rest = tail;
                continue;
            }
        };
        out.push_str(sep);
        out.push_str(&after[..lead]);
        let num_len = value
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
            .unwrap_or(value.len());
        match value[..num_len].parse::<f32>() {
            Ok(w) => out.push_str(&fmt(w)),
            Err(_) => out.push_str(&value[..num_len]),
        }
        rest = &value[num_len..];
    }
    out.push_str(rest);
    // No width on the root: SVG's default is 1, so state the scaled default there (children
    // that set their own width were scaled above).
    if let Some(start) = out.find("<svg")
        && let Some(len) = out[start..].find('>')
        && !out[start..start + len].contains(key)
    {
        out.insert_str(start + 4, &format!(" stroke-width=\"{}\"", fmt(1.)));
    }
    out.into_bytes()
}

/// The SVG of `path` at `stroke`, rewritten once per pair and kept for the process.
fn icon_with_stroke(table: IconTable, path: &str, stroke: IconStroke) -> Option<&'static [u8]> {
    let bytes = lookup(table, path)?;
    if stroke == IconStroke::LUCIDE {
        return Some(bytes);
    }
    // A component and a full-catalogue SVG can share a path but differ in
    // geometry. Static slices identify the artwork without allocating a key.
    type Cache = Mutex<HashMap<(IconStroke, usize, usize), &'static [u8]>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let mut cache = match CACHE.get_or_init(Default::default).lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let entry = cache
        .entry((stroke, bytes.as_ptr() as usize, bytes.len()))
        // Leaked on purpose: one entry per (icon, stroke) the app uses, bounded and live for
        // the whole process like the embedded table it sits beside.
        .or_insert_with(|| Box::leak(restroke(bytes, stroke).into_boxed_slice()));
    Some(*entry)
}

/// The embedded SVG for `path` (e.g. `icons/sparkles.svg`), if it is bundled.
pub fn icon(path: &str) -> Option<&'static [u8]> {
    lookup(ICONS, path)
}

fn lookup(table: IconTable, path: &str) -> Option<&'static [u8]> {
    table
        .binary_search_by(|(p, _)| (*p).cmp(path))
        .ok()
        .map(|i| table[i].1)
}

/// Number of embedded icons.
pub fn count() -> usize {
    ICONS.len()
}

impl AssetSource for GuiraffeAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let found = match parse_stroked(path) {
            Some((stroke, plain)) => icon_with_stroke(self.table, &plain, stroke),
            None => icon_with_stroke(self.table, path, self.stroke),
        };
        if found.is_none() && !path.is_empty() && self.strict {
            anyhow::bail!("could not find asset at path \"{path}\"");
        }
        Ok(found.map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(self
            .table
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolation_icons_are_served_and_themable() {
        for path in interp::ALL {
            let svg = icon(path).unwrap_or_default();
            let svg = std::str::from_utf8(svg).unwrap_or_default();
            assert!(svg.starts_with("<svg"), "{path}");
            assert!(svg.contains("currentColor"), "{path} takes the theme ink");
            assert!(svg.contains("viewBox=\"0 0 24 24\""), "{path}");
        }
    }

    #[test]
    fn full_catalogue_serves_icons_outside_the_component_bundle() {
        assert!(count() > 2000, "{}", count());
        for name in [
            "sparkles",
            "mail",
            "message-square",
            "boxes",
            "git-branch",
            "file-code",
            "binary",
        ] {
            let path = format!("icons/{name}.svg");
            assert!(
                GuiraffeAssets::default()
                    .load(&path)
                    .ok()
                    .flatten()
                    .is_some(),
                "{path}"
            );
        }
        assert!(
            GuiraffeAssets::default()
                .load("icons/heart.svg")
                .ok()
                .flatten()
                .is_some(),
            "still serves bundled icons"
        );
        assert!(
            GuiraffeAssets::default()
                .load("icons/definitely-not-an-icon.svg")
                .ok()
                .flatten()
                .is_none()
        );
    }

    #[test]
    fn named_icons_resolve_across_the_catalogue() {
        // The enum's names are the Lucide set; spot-check across the alphabet.
        use crate::IconName as I;
        for icon in [
            I::Activity,
            I::Bell,
            I::Calendar,
            I::Database,
            I::Frame,
            I::GitBranch,
            I::Map,
            I::Palette,
            I::Sparkles,
            I::Zap,
        ] {
            let path = icon.path();
            assert!(
                GuiraffeAssets::default()
                    .load(&path)
                    .ok()
                    .flatten()
                    .is_some(),
                "{path}"
            );
        }
    }

    fn served(a: GuiraffeAssets, path: &str) -> String {
        let bytes = a.load(path).ok().flatten().unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    #[test]
    fn rendered_stroke_scales_with_icon_size() {
        let s = IconStroke::rendered(1.5, 16.);
        assert_eq!(s, IconStroke::grid(2.25));
        assert!((s.px_at(24.) - 2.25).abs() < 1e-4);
        assert!((s.px_at(16.) - 1.5).abs() < 1e-4);
        assert_eq!(IconStroke::rendered(1., 0.), IconStroke::LUCIDE);
        assert_eq!(IconStroke::grid(f32::NAN), IconStroke::LUCIDE);
    }

    #[test]
    fn app_stroke_rewrites_lucide_and_interpolation_icons() {
        let a = GuiraffeAssets::default().with_stroke(IconStroke::grid(2.25));
        assert!(served(a, "icons/sparkles.svg").contains("stroke-width=\"2.25\""));
        let bez = served(a, interp::BEZIER);
        assert!(bez.contains("stroke-width=\"2.25\""), "{bez}");
        // The thin handles keep their proportion.
        assert!(bez.contains("stroke-width=\"1.125\""), "{bez}");
        assert!(!bez.contains("stroke-width=\"2\""));
        // The default leaves the embedded bytes as they are.
        let plain = GuiraffeAssets::default()
            .load("icons/sparkles.svg")
            .ok()
            .flatten();
        assert!(matches!(plain, Some(Cow::Borrowed(b)) if Some(b) == icon("icons/sparkles.svg")));
    }

    #[test]
    fn per_icon_stroke_has_its_own_path_and_one_cached_svg() {
        let thin = stroked("icons/play.svg", IconStroke::grid(1.));
        let thick = stroked("icons/play.svg", IconStroke::grid(3.));
        assert_ne!(thin, thick, "distinct paths keep GPUI's raster cache apart");
        // Interned: the same string comes back.
        assert_eq!(
            thin.as_ptr(),
            stroked("icons/play.svg", IconStroke::grid(1.)).as_ptr()
        );
        // A per-icon stroke beats the app stroke.
        let a = GuiraffeAssets::default().with_stroke(IconStroke::grid(2.25));
        assert!(served(a, &thick).contains("stroke-width=\"3\""));
        assert!(served(a, &thin).contains("stroke-width=\"1\""));
        // Rewritten once: two loads hand back the same bytes.
        let p1 = a.load(&thick).ok().flatten().map(|b| b.as_ptr());
        let p2 = a.load(&thick).ok().flatten().map(|b| b.as_ptr());
        assert_eq!(p1, p2);
        assert!(p1.is_some());
        // Not an icon: unchanged, and still served by gpui-kit if it has it.
        assert_eq!(
            stroked("images/x.png", IconStroke::grid(1.)).as_ref(),
            "images/x.png"
        );
    }

    #[test]
    fn restroke_handles_quotes_styles_units_and_a_missing_root_width() {
        let s = IconStroke::grid(3.); // factor 1.5
        let out = |svg: &str| String::from_utf8(restroke(svg.as_bytes(), s)).unwrap_or_default();
        assert_eq!(
            out("<svg stroke-width='2'><path stroke-width = \"1\"/></svg>"),
            "<svg stroke-width='3'><path stroke-width = \"1.5\"/></svg>"
        );
        assert_eq!(
            out("<svg style=\"fill:none;stroke-width: 2px\"><path/></svg>"),
            "<svg style=\"fill:none;stroke-width: 3px\"><path/></svg>"
        );
        // No width on the root: SVG's default 1, scaled.
        assert_eq!(
            out("<svg viewBox=\"0 0 24 24\"><path/></svg>"),
            "<svg stroke-width=\"1.5\" viewBox=\"0 0 24 24\"><path/></svg>"
        );
        // Non-numeric values stay.
        assert_eq!(
            out("<svg stroke-width=\"inherit\"/>"),
            "<svg stroke-width=\"inherit\"/>"
        );
    }

    #[test]
    fn table_is_sorted_for_binary_search() {
        assert!(ICONS.windows(2).all(|w| w[0].0 < w[1].0));
    }
}
