//! Plot inks as GPUI colours, for plot-adjacent elements (handles, readout pills) that are
//! drawn as elements rather than plot primitives.

use super::{Ink, Tint};
use guiraffe_gpui::Hsla;
use guiraffe_core::{GuiraffeTheme, SurfaceKind};

impl Ink {
    /// This ink as an [`Hsla`] on `surface` (the plot's [`PlotSurface::surface`](super::PlotSurface::surface)),
    /// resolved as the plot resolves it ([`Ink::resolve`]), at full opacity.
    pub fn resolve_hsla(self, theme: &GuiraffeTheme, surface: SurfaceKind) -> Hsla {
        self.resolve(theme, theme.surfaces().of(surface)).to_hsla()
    }
}

impl Tint {
    /// This tint as an [`Hsla`] on `surface`: the ink resolved as [`Ink::resolve_hsla`],
    /// at the tint's alpha (multiplied with any alpha the ink itself carries).
    pub fn resolve_hsla(self, theme: &GuiraffeTheme, surface: SurfaceKind) -> Hsla {
        let mut c = self.ink.resolve_hsla(theme, surface);
        c.a *= self.alpha;
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guiraffe_core::{ColorName, Rgb, Scheme};

    #[test]
    fn hsla_matches_the_plot_resolution_on_each_surface() {
        let dark = GuiraffeTheme {
            scheme: Scheme::Dark,
            ..Default::default()
        };
        for theme in [GuiraffeTheme::default(), dark] {
            for surface in [SurfaceKind::Body, SurfaceKind::Raised, SurfaceKind::Sunken] {
                for ink in [Ink::Accent, Ink::Color(ColorName::Teal), Ink::Text] {
                    let want = ink.resolve(&theme, theme.surfaces().of(surface)).to_hsla();
                    assert_eq!(ink.resolve_hsla(&theme, surface), want);
                }
            }
        }
    }

    #[test]
    fn tints_carry_their_alpha() {
        let theme = GuiraffeTheme::default();
        let ink = Ink::Rgb(Rgb::hex(0x0a141e));
        let c = ink.alpha(0.25).resolve_hsla(&theme, SurfaceKind::Body);
        assert!((c.a - 0.25).abs() < 1e-6);
        let full = Tint::from(ink).resolve_hsla(&theme, SurfaceKind::Body);
        assert!((full.a - 1.0).abs() < 1e-6);
    }
}
