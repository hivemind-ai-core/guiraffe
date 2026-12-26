//! How big a control is drawn: the one size type behind buttons and text fields.
use guiraffe_core::props::{Size, StyleSized as _};
use guiraffe_core::{GuiraffeTheme, Size as ControlSize, StyleContext};
use guiraffe_gpui::{App, Pixels, Styled, px};

/// The width of the frame a field draws on each side.
const FRAME: f32 = 1.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DrawnSize {
    /// A step of the theme's scale: as tall as [`ControlSize::control_height`]. What a
    /// control's `size` sets and what an unsized control inherits.
    Theme(ControlSize),
    /// The compact geometry of [`with_size`](guiraffe_core::props::Sizable::with_size), for
    /// controls inside another control or a dense toolbar.
    Compact(Size),
}

impl Default for DrawnSize {
    fn default() -> Self {
        Self::inherited()
    }
}

impl DrawnSize {
    /// The size of a control that sets none.
    pub(crate) fn inherited() -> Self {
        Self::Theme(StyleContext::current().control_size)
    }

    /// The compact size of the same name, for parts that only know that scale.
    pub(crate) fn compact(self) -> Size {
        match self {
            Self::Theme(size) => size.into(),
            Self::Compact(size) => size,
        }
    }

    pub(crate) fn icon(self) -> Size {
        match self {
            Self::Theme(size) => Size::Size(px(size.icon_size())),
            Self::Compact(Size::Size(size)) => Size::Size(size * 0.75),
            Self::Compact(size) => size,
        }
    }

    /// The compact size nearest in height, for the search box of a field's menu.
    pub(crate) fn menu(self) -> Size {
        match self {
            Self::Theme(ControlSize::Xs) => Size::Small,
            Self::Theme(ControlSize::Sm | ControlSize::Md) => Size::Medium,
            Self::Theme(ControlSize::Lg | ControlSize::Xl) => Size::Large,
            Self::Compact(size) => size,
        }
    }

    /// The space between a field's frame and its text.
    pub(crate) fn field_px(self) -> Pixels {
        match self {
            Self::Theme(size) => px((size.spacing() * 0.75).round()),
            Self::Compact(size) => size.input_px(),
        }
    }

    /// The space above and below the text of a multi-line field. One line is then as tall as
    /// a single-line field.
    pub(crate) fn field_py(self, cx: &App) -> Pixels {
        match self {
            Self::Theme(size) => {
                let line = theme_line(size, cx);
                px(((size.control_height() - 2. * FRAME - line) / 2.)
                    .round()
                    .max(0.))
            }
            Self::Compact(size) => size.input_py(),
        }
    }

    /// The space between a field's text and what stands beside it.
    pub(crate) fn field_gap(self) -> Pixels {
        match self {
            Self::Theme(size) => px((size.spacing() * 0.5).round()),
            Self::Compact(Size::Small) => px(4.),
            Self::Compact(Size::Large | Size::XLarge) => px(8.),
            Self::Compact(_) => px(6.),
        }
    }
}

fn theme_font(size: ControlSize, cx: &App) -> f32 {
    size.font_size() * GuiraffeTheme::global(cx).scale
}

fn theme_line(size: ControlSize, cx: &App) -> f32 {
    (theme_font(size, cx) * size.line_height()).round()
}

/// The geometry inputs, selects and the other framed fields share.
pub(crate) trait FieldSized: Styled {
    fn field_h(self, size: DrawnSize) -> Self {
        match size {
            DrawnSize::Theme(size) => self.h(px(size.control_height())),
            DrawnSize::Compact(size) => self.input_h(size),
        }
    }

    fn field_text(self, size: DrawnSize, cx: &App) -> Self {
        match size {
            DrawnSize::Theme(size) => self.text_size(px(theme_font(size, cx))),
            DrawnSize::Compact(size) => self.input_text_size(size),
        }
    }

    /// The line height of an editable field; a compact field keeps its 1.25 rem.
    fn field_line_height(self, size: DrawnSize, cx: &App) -> Self {
        match size {
            DrawnSize::Theme(size) => self.line_height(px(theme_line(size, cx))),
            DrawnSize::Compact(_) => self.line_height(guiraffe_gpui::rems(1.25)),
        }
    }

    /// Height, padding and text of a field that shows one line.
    fn field(self, size: DrawnSize, cx: &App) -> Self {
        let this = self.field_h(size).px(size.field_px()).field_text(size, cx);
        match size {
            DrawnSize::Theme(_) => this,
            DrawnSize::Compact(size) => this.input_py(size),
        }
    }

    /// Padding and text of a row in a field's menu. The row's text lines up with the field's.
    fn field_row(self, size: DrawnSize, cx: &App) -> Self {
        match size {
            DrawnSize::Theme(step) => self
                .px(size.field_px() + px(FRAME) - guiraffe_core::props::DROPDOWN_LIST_PADDING)
                .py(px((step.spacing() / 3.).round()))
                .field_text(size, cx),
            DrawnSize::Compact(size) => self.list_size(size),
        }
    }
}

impl<T: Styled> FieldSized for T {}
