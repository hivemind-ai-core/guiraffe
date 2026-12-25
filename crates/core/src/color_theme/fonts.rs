//! The theme's fonts, kept on families the machine has.
//!
//! GPUI panics on the first line it lays out in a family it cannot find, so the default
//! monospace family is swapped for an installed one before any text is laid out. The system
//! UI font does resolve, but through a fallback paid for on every text run, so the family it
//! lands on is named instead. A family the app chose is used as it is: it may be embedded
//! with `add_fonts`, or listed under a localised name.

use guiraffe_gpui::{App, Pixels, SharedString, font, px};
use std::sync::OnceLock;

/// The families and base sizes text is drawn with.
#[derive(Debug, Clone, PartialEq)]
pub struct Fonts {
    /// Interface text. The default is the platform's UI font.
    pub ui: SharedString,
    /// The base size: one rem.
    pub ui_size: Pixels,
    /// Code. The default is Menlo, Consolas or DejaVu Sans Mono, or an installed stand-in.
    pub mono: SharedString,
    pub mono_size: Pixels,
}

impl Default for Fonts {
    fn default() -> Self {
        Self {
            ui: SYSTEM_UI_FONT.into(),
            ui_size: px(16.),
            mono: default_mono_family(),
            mono_size: px(13.),
        }
    }
}

impl Fonts {
    /// These fonts with each default family replaced by the installed one that draws it.
    pub(crate) fn installed(&self, cx: &App) -> Self {
        Self {
            ui: installed_ui_family(&self.ui, cx),
            mono: if self.mono == default_mono_family() {
                installed_default_mono_font_family(cx)
            } else {
                self.mono.clone()
            },
            ..self.clone()
        }
    }
}

/// Monospace families tried, in order, when the platform default is missing.
const MONO_FONT_ALTERNATES: &[&str] = if cfg!(target_os = "macos") {
    &["Monaco", "Courier New"]
} else if cfg!(target_os = "windows") {
    &["Cascadia Mono", "Courier New"]
} else {
    &["Noto Sans Mono", "Liberation Mono", "Ubuntu Mono"]
};

/// The virtual family GPUI resolves on every platform; the last resort when
/// neither the default nor an alternate is installed.
const SYSTEM_UI_FONT: &str = ".SystemUIFont";

/// The platform's usual monospace family.
fn default_mono_family() -> SharedString {
    if cfg!(target_os = "macos") {
        "Menlo".into()
    } else if cfg!(target_os = "windows") {
        "Consolas".into()
    } else {
        "DejaVu Sans Mono".into()
    }
}

/// The installed stand-in for the platform default, resolved once per process.
fn installed_default_mono_font_family(cx: &App) -> SharedString {
    static RESOLVED: OnceLock<SharedString> = OnceLock::new();
    RESOLVED
        .get_or_init(|| {
            let default = default_mono_family();
            let family = first_installed(&default, MONO_FONT_ALTERNATES, installed_font_names(cx));
            if family != default {
                tracing::warn!(
                    "Monospace font {default:?} is not installed, using {family:?} instead."
                );
            }
            family
        })
        .clone()
}

/// The families installed on the machine, listed once per process.
///
/// Enumerating fonts costs around a hundred milliseconds on macOS, and the
/// answer only depends on the system fonts, which do not change while the
/// process runs.
fn installed_font_names(cx: &App) -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| cx.text_system().all_font_names())
}

/// `default` when it is installed, else the first installed alternate, else
/// `.SystemUIFont`.
fn first_installed(default: &str, alternates: &[&str], installed: &[String]) -> SharedString {
    std::iter::once(default)
        .chain(alternates.iter().copied())
        .find(|candidate| installed.iter().any(|name| name == candidate))
        .unwrap_or(SYSTEM_UI_FONT)
        .to_string()
        .into()
}

/// `family`, or the installed family GPUI resolves the system font to when that differs.
fn installed_ui_family(family: &SharedString, cx: &App) -> SharedString {
    if family != SYSTEM_UI_FONT {
        return family.clone();
    }
    let installed = installed_font_names(cx);
    if installed.is_empty() {
        return family.clone();
    }
    let text_system = cx.text_system();
    let resolved = text_system
        .get_font_for_id(text_system.resolve_font(&font(SYSTEM_UI_FONT)))
        .map(|font| font.family);
    substitute(SYSTEM_UI_FONT, resolved.as_deref(), installed).unwrap_or_else(|| family.clone())
}

/// The family to name instead of `requested`: the one GPUI resolved it to,
/// when that is a different, installed family.
fn substitute(
    requested: &str,
    resolved: Option<&str>,
    installed: &[String],
) -> Option<SharedString> {
    let resolved = resolved.filter(|resolved| *resolved != requested)?;
    installed
        .iter()
        .any(|name| name == resolved)
        .then(|| resolved.to_string().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn keeps_the_default_when_it_is_installed() {
        let installed = names(&["Monaco", "Menlo", ".SystemUIFont"]);
        assert_eq!(
            first_installed("Menlo", &["Monaco"], &installed),
            SharedString::from("Menlo")
        );
    }

    #[test]
    fn falls_through_the_alternates_in_order() {
        let installed = names(&["Courier New", "Monaco", ".SystemUIFont"]);
        assert_eq!(
            first_installed("Menlo", &["Monaco", "Courier New"], &installed),
            SharedString::from("Monaco")
        );
    }

    #[test]
    fn falls_back_to_the_system_font_when_nothing_is_installed() {
        let installed = names(&["Helvetica", ".SystemUIFont"]);
        assert_eq!(
            first_installed("Menlo", &["Monaco"], &installed),
            SharedString::from(".SystemUIFont")
        );
    }
    #[test]
    fn keeps_the_system_font_when_it_resolves_to_itself() {
        let installed = names(&["Noto Sans", ".SystemUIFont"]);
        assert_eq!(
            substitute(".SystemUIFont", Some(".SystemUIFont"), &installed),
            None
        );
    }

    #[test]
    fn names_the_installed_family_the_system_font_fell_back_to() {
        let installed = names(&["Noto Sans", "DejaVu Sans"]);
        assert_eq!(
            substitute(".SystemUIFont", Some("Noto Sans"), &installed),
            Some(SharedString::from("Noto Sans"))
        );
    }

    #[test]
    fn keeps_the_system_font_when_the_resolved_family_is_not_installed() {
        let installed = Vec::new();
        assert_eq!(
            substitute(".SystemUIFont", Some("Noto Sans"), &installed),
            None
        );
        assert_eq!(substitute(".SystemUIFont", None, &installed), None);
    }
}
