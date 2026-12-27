use crate::style::{hsla, radius, variant};
use gpui::{ParentElement as _, div, px};
use guiraffe_core::{ColorName, Size as ControlSize, Variant};
use std::sync::Arc;

/// Optional tile around a glyph. Without a tile the SVG inherits text metrics.
#[derive(Clone, Debug, Default)]
pub struct IconProps {
    pub variant: Option<Variant>,
    pub color: Option<ColorName>,
    pub size: Option<ControlSize>,
    pub radius: Option<ControlSize>,
}

use gpui::{
    AnyElement, App, AppContext, Context, Entity, Hsla, IntoElement, Pixels, Radians, Render,
    RenderOnce, SharedString, StyleRefinement, Styled, Svg, Transformation, Window,
    prelude::FluentBuilder as _, svg,
};
use guiraffe_core::ActiveTheme;
use guiraffe_core::props::{Sizable, Size};
pub use guiraffe_icons::{IconName, IconNamed, resolve_icon_path, set_icon_resolver};

impl<T: IconNamed> From<T> for Icon {
    fn from(value: T) -> Self {
        Icon::build(value)
    }
}

/// Component view construction for the shared `guiraffe_icons::IconName`.
pub trait IconNameExt {
    fn view(self, cx: &mut App) -> Entity<Icon>;
}

impl IconNameExt for IconName {
    fn view(self, cx: &mut App) -> Entity<Icon> {
        Icon::build(self).view(cx)
    }
}

#[derive(Clone, PartialEq)]
pub(crate) enum IconSource {
    Path(SharedString),
    Data(Arc<[u8]>),
}

#[derive(Clone, IntoElement)]
pub struct Icon {
    style: StyleRefinement,
    source: IconSource,
    props: IconProps,
    literal_path: bool,
    spinning: bool,
    text_color: Option<Hsla>,
    size: Option<Size>,
    transformation: Option<Transformation>,
}

impl Default for Icon {
    fn default() -> Self {
        Self {
            style: StyleRefinement::default(),
            source: IconSource::Path("".into()),
            props: IconProps::default(),
            literal_path: false,
            spinning: false,
            text_color: None,
            size: None,
            transformation: None,
        }
    }
}

impl Icon {
    pub(crate) fn same_appearance(&self, other: &Self) -> bool {
        self.style == other.style
            && self.source == other.source
            && self.literal_path == other.literal_path
            && self.spinning == other.spinning
            && self.text_color == other.text_color
            && self.size == other.size
            && self.transformation == other.transformation
            && self.props.variant == other.props.variant
            && self.props.color == other.props.color
            && self.props.size == other.props.size
            && self.props.radius == other.props.radius
    }

    pub fn new(icon: impl Into<Icon>) -> Self {
        icon.into()
    }

    /// Draw a named glyph on a filled tile.
    pub fn themed(name: IconName) -> Self {
        Self::new(name).variant(Variant::Filled)
    }

    /// Use a literal application asset path on a tile, bypassing name resolution.
    pub fn from_asset(path: impl Into<SharedString>) -> Self {
        Self {
            source: IconSource::Path(path.into()),
            literal_path: true,
            ..Self::default()
        }
        .variant(Variant::Filled)
    }

    pub fn props(mut self, props: IconProps) -> Self {
        self.props = props;
        self
    }
    pub fn variant(mut self, variant: Variant) -> Self {
        self.props.variant = Some(variant);
        self
    }
    pub fn color(mut self, color: ColorName) -> Self {
        self.props.color = Some(color);
        self
    }
    pub fn tile_size(mut self, size: ControlSize) -> Self {
        self.props.size = Some(size);
        self
    }
    pub fn radius(mut self, radius: ControlSize) -> Self {
        self.props.radius = Some(radius);
        self
    }

    fn build(name: impl IconNamed) -> Self {
        Self::default().path(name.path())
    }

    /// Set the icon path of the Assets bundle
    ///
    /// For example: `icons/foo.svg`
    /// Replaces any previously set path or SVG data.
    pub fn path(mut self, path: impl Into<SharedString>) -> Self {
        self.literal_path = false;
        self.source = IconSource::Path(path.into());
        self
    }

    /// Set raw SVG bytes without registering an asset path.
    ///
    /// Copies the bytes into shared storage; the input need not be static.
    /// Cloning the icon shares those bytes. Replaces any previously set path or data.
    /// Parsing and rendering follow GPUI's SVG behavior.
    ///
    /// ```
    /// use guiraffe_components::icon::Icon;
    ///
    /// let bytes = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
    ///     <path d="M4 12h16" stroke="currentColor"/>
    /// </svg>"#;
    /// let icon = Icon::default().data(bytes);
    /// ```
    pub fn data(mut self, data: &[u8]) -> Self {
        self.source = IconSource::Data(Arc::from(data));
        self
    }

    #[cfg(any(target_os = "macos", target_os = "windows", test))]
    pub(crate) fn source_ref(&self) -> &IconSource {
        &self.source
    }

    /// Create a new view for the icon
    pub fn view(self, cx: &mut App) -> Entity<Icon> {
        cx.new(|_| self)
    }

    /// Set the SVG transformation, replacing any previous transformation or rotation.
    pub fn transform(mut self, transformation: gpui::Transformation) -> Self {
        self.transformation = Some(transformation);
        self
    }

    pub fn empty() -> Self {
        Self::default()
    }

    /// Rotate the icon by the given angle
    ///
    /// Replaces any previous transformation or rotation.
    pub fn rotate(mut self, radians: impl Into<Radians>) -> Self {
        self.transformation = Some(Transformation::rotate(radians));
        self
    }

    fn resolved(mut self, cx: &App) -> Self {
        if !self.literal_path
            && let IconSource::Path(path) = self.source
        {
            self.source = IconSource::Path(resolve_icon_path(path, cx));
        }
        self
    }

    pub(crate) fn spinning(mut self) -> Self {
        self.spinning = true;
        self
    }

    pub(crate) fn is_spinner(&self) -> bool {
        self.spinning
    }

    fn draw(mut self, window: &Window, cx: &App, fallback: Hsla) -> AnyElement {
        if std::mem::take(&mut self.spinning) {
            use gpui::{Animation, AnimationExt as _, ease_in_out, percentage};
            return div()
                .child(
                    self.with_animation(
                        "circle",
                        Animation::new(std::time::Duration::from_millis(800))
                            .repeat()
                            .with_easing(ease_in_out),
                        |this, delta| this.rotate(percentage(delta)),
                    ),
                )
                .into_any_element();
        }
        let Some(kind) = self.props.variant else {
            let text_size = window.text_style().font_size.to_pixels(window.rem_size());
            return self
                .resolved(cx)
                .into_svg(text_size, fallback)
                .into_any_element();
        };
        let size = self
            .props
            .size
            .unwrap_or(guiraffe_core::StyleContext::current().control_size);
        let v = variant(cx, self.props.color, kind);
        let style = std::mem::take(&mut self.style);
        let glyph = px(size.icon_size());
        let foreground = hsla(v.foreground);
        let tile = div()
            .size(px(crate::icons::icon_box(size)))
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius(self.props.radius, cx))
            .bg(hsla(v.background))
            .border_1()
            .border_color(hsla(v.border))
            .text_color(foreground)
            .text_size(glyph)
            .child(self.resolved(cx).into_svg(glyph, foreground));
        crate::style::refine(tile, &style).into_any_element()
    }

    fn into_svg(self, text_size: Pixels, fallback_color: Hsla) -> Svg {
        let text_color = self.text_color.unwrap_or(fallback_color);
        let has_base_size = self.style.size.width.is_some() || self.style.size.height.is_some();

        svg()
            .map(|mut this| {
                *this.style() = self.style;
                this
            })
            .flex_shrink_0()
            .text_color(text_color)
            .when(!has_base_size, |this| this.size(text_size))
            .when_some(self.size, |this, size| match size {
                Size::Size(px) => this.size(px),
                Size::XSmall => this.size_3(),
                Size::Small => this.size_3p5(),
                Size::Medium => this.size_4(),
                Size::Large => this.size_6(),
                Size::XLarge => this.size_8(),
            })
            .map(|this| match self.source {
                IconSource::Path(path) => this.path(path),
                IconSource::Data(data) => this.data(&data),
            })
            .when_some(self.transformation, |this, transformation| {
                this.with_transformation(transformation)
            })
    }
}

impl Styled for Icon {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }

    fn text_color(mut self, color: impl Into<Hsla>) -> Self {
        self.text_color = Some(color.into());
        self
    }
}

impl Sizable for Icon {
    fn with_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.draw(window, cx, window.text_style().color)
    }
}

impl From<Icon> for AnyElement {
    fn from(val: Icon) -> Self {
        val.into_any_element()
    }
}

impl Render for Icon {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.clone().draw(window, cx, cx.theme().foreground)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{px, size};
    use std::rc::Rc;

    const SVG: &[u8] = include_bytes!("../../icons/assets/kit/arrow-up.svg");

    #[test]
    fn test_icon_builder_preserves_owned_data_and_transform_on_clone() {
        let transformation = Transformation::scale(size(0.5, 0.5))
            .with_rotation(gpui::radians(std::f32::consts::FRAC_PI_2));
        let icon = {
            let bytes = SVG.to_vec();
            Icon::default()
                .data(&bytes)
                .large()
                .text_color(gpui::red())
                .transform(transformation)
        };
        let cloned = icon.clone();
        let (IconSource::Data(original), IconSource::Data(copy)) = (&icon.source, &cloned.source)
        else {
            panic!("cloning must preserve the data source");
        };
        assert_eq!(copy.as_ref(), SVG);
        assert!(Arc::ptr_eq(original, copy));
        assert_eq!(cloned.transformation, Some(transformation));
        assert_eq!(cloned.size, icon.size);
        assert_eq!(cloned.text_color, icon.text_color);

        let mut svg = cloned.into_svg(px(12.), gpui::blue());
        assert_eq!(svg.style().text.color, Some(gpui::red()));
        assert_eq!(svg.style().size.width, Some(gpui::rems(1.5).into()));

        let rotated = icon.rotate(gpui::radians(std::f32::consts::PI)).clone();
        assert_eq!(
            rotated.transformation,
            Some(Transformation::rotate(gpui::radians(std::f32::consts::PI)))
        );
    }

    #[test]
    fn test_icon_source_builders_replace_previous_source() {
        let icon = Icon::new(IconName::Search).data(SVG);
        assert!(matches!(icon.source_ref(), IconSource::Data(bytes) if bytes.as_ref() == SVG));

        let icon = icon.path("icons/replacement.svg");
        assert!(
            matches!(icon.source_ref(), IconSource::Path(path) if path == "icons/replacement.svg")
        );

        let icon = icon.data(SVG).data(b"replacement");
        assert!(
            matches!(icon.source_ref(), IconSource::Data(bytes) if bytes.as_ref() == b"replacement")
        );

        let icon = icon.path("");
        assert!(matches!(icon.source_ref(), IconSource::Path(path) if path.is_empty()));
    }

    #[gpui::test]
    fn test_icon_resolver_replaces_the_path_to_draw(cx: &mut gpui::TestAppContext) {
        fn drawn_path(icon: Icon, cx: &App) -> SharedString {
            match icon.resolved(cx).source {
                IconSource::Path(path) => path,
                IconSource::Data(_) => panic!("resolving must keep the source type"),
            }
        }

        cx.update(|cx| {
            let search = IconName::Search.path();
            assert_eq!(drawn_path(Icon::new(IconName::Search), cx), search);

            let asked = Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
            set_icon_resolver(cx, {
                let asked = asked.clone();
                let search = search.clone();
                move |path, _| {
                    asked.borrow_mut().push(path.to_string());
                    (path == search.as_ref()).then(|| "icons/alt/search.svg".into())
                }
            });

            assert_eq!(
                drawn_path(Icon::new(IconName::Search), cx),
                "icons/alt/search.svg"
            );
            assert_eq!(
                drawn_path(Icon::new(IconName::Check), cx),
                IconName::Check.path()
            );
            assert_eq!(drawn_path(Icon::empty(), cx), "");
            assert!(matches!(
                Icon::default().data(SVG).resolved(cx).source,
                IconSource::Data(_)
            ));
            assert_eq!(
                *asked.borrow(),
                [search.to_string(), IconName::Check.path().to_string()]
            );
        });
    }
}
