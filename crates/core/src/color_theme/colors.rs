//! The plain colour table: one colour per role, resolved from a [`GuiraffeTheme`].

use super::roles::{Roles, opaque_rgb, readable_thumb};
use crate::{GuiraffeTheme, Rgb, Scheme};
use guiraffe_gpui::{Hsla, hsla};

/// One colour per role, derived from a [`GuiraffeTheme`] by [`ThemeColors::resolve`].
#[derive(Debug, Default, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct ThemeColors {
    /// Used for accents such as hover background on MenuItem, ListItem, etc.
    pub accent: Hsla,
    /// Used for accent text color.
    pub accent_foreground: Hsla,
    /// Default background color.
    pub background: Hsla,
    /// Default border color
    pub border: Hsla,
    /// Default Button background color.
    pub button: Hsla,
    /// Default Button active background color.
    pub button_active: Hsla,
    /// Default Button text color.
    pub button_foreground: Hsla,
    /// Default Button hover background color.
    pub button_hover: Hsla,
    /// Button danger background color, fallback to `danger`.
    pub button_danger: Hsla,
    /// Button danger active background color, fallback to `danger_active`.
    pub button_danger_active: Hsla,
    /// Button danger text color, fallback to `danger_foreground`.
    pub button_danger_foreground: Hsla,
    /// Button danger hover background color, fallback to `danger_hover`.
    pub button_danger_hover: Hsla,
    /// Button info background color, fallback to `info`.
    pub button_info: Hsla,
    /// Button info active background color, fallback to `info_active`.
    pub button_info_active: Hsla,
    /// Button info text color, fallback to `info_foreground`.
    pub button_info_foreground: Hsla,
    /// Button info hover background color, fallback to `info_hover`.
    pub button_info_hover: Hsla,
    /// Button primary background color, fallback to `primary`.
    pub button_primary: Hsla,
    /// Button primary active background color, fallback to `primary_active`.
    pub button_primary_active: Hsla,
    /// Button primary text color, fallback to `primary_foreground`.
    pub button_primary_foreground: Hsla,
    /// Button primary hover background color, fallback to `primary_hover`.
    pub button_primary_hover: Hsla,
    /// Button success background color, fallback to `success`.
    pub button_success: Hsla,
    /// Button success active background color, fallback to `success_active`.
    pub button_success_active: Hsla,
    /// Button success text color, fallback to `success_foreground`.
    pub button_success_foreground: Hsla,
    /// Button success hover background color, fallback to `success_hover`.
    pub button_success_hover: Hsla,
    /// Button warning background color, fallback to `warning`.
    pub button_warning: Hsla,
    /// Button warning active background color, fallback to `warning_active`.
    pub button_warning_active: Hsla,
    /// Button warning text color, fallback to `warning_foreground`.
    pub button_warning_foreground: Hsla,
    /// Button warning hover background color, fallback to `warning_hover`.
    pub button_warning_hover: Hsla,
    /// Input caret color (Blinking cursor).
    pub caret: Hsla,
    /// Danger background color.
    pub danger: Hsla,
    /// Danger active background color.
    pub danger_active: Hsla,
    /// Danger hover background color.
    pub danger_hover: Hsla,
    /// Description List label background color.
    pub description_list_label: Hsla,
    /// Description List label foreground color.
    pub description_list_label_foreground: Hsla,
    /// Drag border color.
    pub drag_border: Hsla,
    /// Drop target background color.
    pub drop_target: Hsla,
    /// Default text color.
    pub foreground: Hsla,
    /// Info background color.
    pub info: Hsla,
    /// Info active background color.
    pub info_active: Hsla,
    /// Info hover background color.
    pub info_hover: Hsla,
    /// Border color for inputs such as Input, Select, etc.
    pub input: Hsla,
    /// Link text color.
    pub link: Hsla,
    /// Active link text color.
    pub link_active: Hsla,
    /// Hover link text color.
    pub link_hover: Hsla,
    /// Background color for List and ListItem.
    pub list: Hsla,
    /// Background color for active ListItem.
    pub list_active: Hsla,
    /// Hover background color for ListItem.
    pub list_hover: Hsla,
    /// Muted backgrounds such as Skeleton and Switch.
    pub muted: Hsla,
    /// Muted text color, as used in disabled text.
    pub muted_foreground: Hsla,
    /// Background color for Popover.
    pub popover: Hsla,
    /// Text color for Popover.
    pub popover_foreground: Hsla,
    /// Primary background color.
    pub primary: Hsla,
    /// Active primary background color.
    pub primary_active: Hsla,
    /// Primary text color.
    pub primary_foreground: Hsla,
    /// Hover primary background color.
    pub primary_hover: Hsla,
    /// Progress bar background color.
    pub progress_bar: Hsla,
    /// Used for focus ring.
    pub ring: Hsla,
    /// Scrollbar background color.
    pub scrollbar: Hsla,
    /// Scrollbar thumb background color.
    pub scrollbar_thumb: Hsla,
    /// Scrollbar thumb hover background color.
    pub scrollbar_thumb_hover: Hsla,
    /// Secondary background color.
    pub secondary: Hsla,
    /// Active secondary background color.
    pub secondary_active: Hsla,
    /// Secondary text color, used for secondary Button text color or secondary text.
    pub secondary_foreground: Hsla,
    /// Hover secondary background color.
    pub secondary_hover: Hsla,
    /// Input selection background color.
    pub selection: Hsla,
    /// Skeleton background color.
    pub skeleton: Hsla,
    /// Slider bar background color.
    pub slider_bar: Hsla,
    /// Slider thumb background color.
    pub slider_thumb: Hsla,
    /// Success background color.
    pub success: Hsla,
    /// Success hover background color.
    pub success_hover: Hsla,
    /// Success active background color.
    pub success_active: Hsla,
    /// Switch background color.
    pub switch: Hsla,
    /// Switch thumb background color.
    pub switch_thumb: Hsla,
    /// Tab active background color.
    pub tab_active: Hsla,
    /// Tab active text color.
    pub tab_active_foreground: Hsla,
    /// TabBar background color.
    pub tab_bar: Hsla,
    /// TabBar segmented background color.
    pub tab_bar_segmented: Hsla,
    /// Tab text color.
    pub tab_foreground: Hsla,
    /// Table head background color.
    pub table_head: Hsla,
    /// Table head text color.
    pub table_head_foreground: Hsla,
    /// Table item hover background color.
    pub table_hover: Hsla,
    /// Warning background color.
    pub warning: Hsla,
    /// Warning active background color.
    pub warning_active: Hsla,
    /// Warning hover background color.
    pub warning_hover: Hsla,
    /// Overlay background color.
    pub overlay: Hsla,
    /// Window border color.
    ///
    /// # Platform specific:
    ///
    /// This is only works on Linux, other platforms we can't change the window border color.
    pub window_border: Hsla,

    /// The base red color.
    pub red: Hsla,
    /// The base red light color.
    pub red_light: Hsla,
    /// The base green color.
    pub green: Hsla,
    /// The base green light color.
    pub green_light: Hsla,
    /// The base blue color.
    pub blue: Hsla,
    /// The base blue light color.
    pub blue_light: Hsla,
    /// The base yellow color.
    pub yellow: Hsla,
    /// The base yellow light color.
    pub yellow_light: Hsla,
    /// The base magenta color.
    pub magenta: Hsla,
    /// The base magenta light color.
    pub magenta_light: Hsla,
    /// The base cyan color.
    pub cyan: Hsla,
    /// The base cyan light color.
    pub cyan_light: Hsla,
}

impl ThemeColors {
    /// The colours `theme` paints with. Every neutral surface comes from the theme's own
    /// ladder, so an app's `surfaces_light` and `surfaces_dark` repaint inputs, lists, tables,
    /// tabs, popovers and scrollbars.
    pub fn resolve(theme: &GuiraffeTheme) -> Self {
        let mut c = match theme.scheme {
            Scheme::Light => light(),
            Scheme::Dark => dark(),
        };
        let k = Roles::from_theme(theme);
        // Inputs and selects draw the same ring as GUIraffe controls and app rings.
        let ring = theme.focus_ring().to_hsla();
        // A thumb that would vanish on the "on" fill (a white accent) takes the fill's text.
        let thumb = opaque_rgb(c.switch_thumb);
        let readable = readable_thumb(thumb, k.primary, k.primary_foreground);
        if readable != thumb {
            c.switch_thumb = readable.to_hsla();
        }
        let (p, ph, pa, pf) = (
            k.primary.to_hsla(),
            k.primary_hover.to_hsla(),
            k.primary_active.to_hsla(),
            k.primary_foreground.to_hsla(),
        );
        c.primary = p;
        c.primary_hover = ph;
        c.primary_active = pa;
        c.primary_foreground = pf;
        c.button_primary = p;
        c.button_primary_hover = ph;
        c.button_primary_active = pa;
        c.button_primary_foreground = pf;
        c.progress_bar = p;
        c.slider_bar = p;
        c.slider_thumb = p;
        c.ring = ring;
        c.caret = p;
        c.link = p;
        c.link_hover = ph;
        c.link_active = ph;
        c.list_active = k.selection.to_hsla();
        c.selection = k.selection.to_hsla();
        c.background = k.background.to_hsla();
        c.foreground = k.foreground.to_hsla();
        c.border = k.border.to_hsla();
        c.muted = k.muted.to_hsla();
        c.muted_foreground = k.muted_foreground.to_hsla();
        c.popover = k.popover.to_hsla();
        c.popover_foreground = k.foreground.to_hsla();
        c.accent = k.accent.to_hsla();
        c.accent_foreground = k.foreground.to_hsla();
        let s = theme.surfaces();
        let h = |c: Rgb| c.to_hsla();
        c.input = h(s.outline);
        c.list = h(s.body);
        c.list_hover = h(s.hover);
        c.table_head = h(s.chrome);
        c.table_head_foreground = h(s.dimmed);
        c.table_hover = h(s.hover);
        c.tab_bar = h(s.chrome);
        c.tab_bar_segmented = h(s.track);
        c.tab_active = h(s.body);
        c.tab_foreground = h(s.dimmed);
        c.tab_active_foreground = h(s.text);
        c.secondary = h(s.surface);
        c.secondary_hover = h(s.hover);
        c.secondary_active = h(s.track);
        c.secondary_foreground = h(s.text);
        c.description_list_label = h(s.surface);
        c.description_list_label_foreground = h(s.dimmed);
        c.scrollbar_thumb = h(s.outline);
        c.scrollbar_thumb_hover = h(s.dimmed);
        c.window_border = h(s.border);
        // The semantic families follow the same rules as the primary. One
        // family paints the text of an alert on its tint, the fill of a
        // tag, the text of an outlined tag, the fill of a button and the
        // fill of a badge.
        let (danger, success, warning, info) = (k.danger, k.success, k.warning, k.info);
        c.danger = danger.base.to_hsla();
        c.danger_hover = danger.hover.to_hsla();
        c.danger_active = danger.active.to_hsla();
        c.success = success.base.to_hsla();
        c.success_hover = success.hover.to_hsla();
        c.success_active = success.active.to_hsla();
        c.warning = warning.base.to_hsla();
        c.warning_hover = warning.hover.to_hsla();
        c.warning_active = warning.active.to_hsla();
        c.info = info.base.to_hsla();
        c.info_hover = info.hover.to_hsla();
        c.info_active = info.active.to_hsla();
        // The buttons of the semantic variants take the same family.
        c.button_danger = danger.base.to_hsla();
        c.button_danger_hover = danger.hover.to_hsla();
        c.button_danger_active = danger.active.to_hsla();
        c.button_danger_foreground = danger.foreground.to_hsla();
        c.button_success = success.base.to_hsla();
        c.button_success_hover = success.hover.to_hsla();
        c.button_success_active = success.active.to_hsla();
        c.button_success_foreground = success.foreground.to_hsla();
        c.button_warning = warning.base.to_hsla();
        c.button_warning_hover = warning.hover.to_hsla();
        c.button_warning_active = warning.active.to_hsla();
        c.button_warning_foreground = warning.foreground.to_hsla();
        c.button_info = info.base.to_hsla();
        c.button_info_hover = info.hover.to_hsla();
        c.button_info_active = info.active.to_hsla();
        c.button_info_foreground = info.foreground.to_hsla();
        // A badge carries white text, so it takes the shade of the family that is
        // dark in both schemes.
        c.red = danger.fill.to_hsla();
        c
    }
}

/// The light scheme's colours that follow no [`GuiraffeTheme`] token.
fn light() -> ThemeColors {
    ThemeColors {
        button: hsla(0.0, 0.0, 1.0, 1.0),
        button_active: hsla(0.16666667, 2.9217964e-7, 0.898, 0.7),
        button_foreground: hsla(0.0, 0.0, 0.039, 1.0),
        button_hover: hsla(0.9166667, 5.8435927e-7, 0.898, 0.5),
        drag_border: hsla(0.0, 0.0, 0.09, 0.65),
        drop_target: hsla(0.6033868, 0.91219515, 0.5980392, 0.2509804),
        scrollbar: hsla(0.0, 0.0, 0.98039216, 0.0),
        skeleton: hsla(0.0, 0.0, 0.9607843, 1.0),
        switch: hsla(0.0, 0.0, 0.83137256, 1.0),
        overlay: hsla(0.0, 0.0, 0.0, 0.050980393),
        red_light: hsla(0.0, 0.90599996, 0.708, 1.0),
        green: hsla(0.39472225, 0.76199996, 0.363, 1.0),
        green_light: hsla(0.39416665, 0.692, 0.58, 1.0),
        blue: hsla(0.61444443, 0.83199996, 0.533, 1.0),
        blue_light: hsla(0.59194446, 0.939, 0.67800003, 1.0),
        yellow: hsla(0.11277778, 0.96099997, 0.404, 1.0),
        yellow_light: hsla(0.13305555, 0.958, 0.53099996, 1.0),
        magenta: hsla(0.75416666, 0.813, 0.559, 1.0),
        magenta_light: hsla(0.75, 0.95199996, 0.753, 1.0),
        cyan: hsla(0.5322222, 0.91400003, 0.365, 1.0),
        cyan_light: hsla(0.5219444, 0.857, 0.533, 1.0),
        switch_thumb: hsla(0.0, 0.0, 1.0, 1.0),
        ..ThemeColors::default()
    }
}

/// The dark scheme's colours that follow no [`GuiraffeTheme`] token.
fn dark() -> ThemeColors {
    ThemeColors {
        button: hsla(0.22222221, 2.425402e-7, 0.1843137, 0.3),
        button_active: hsla(0.22222221, 2.425402e-7, 0.1843137, 0.7),
        button_foreground: hsla(0.0, 0.0, 0.98, 1.0),
        button_hover: hsla(0.22222221, 2.425402e-7, 0.1843137, 0.5),
        drag_border: hsla(0.0, 0.0, 0.98, 0.65),
        drop_target: hsla(0.6033868, 0.91219515, 0.5980392, 0.09803922),
        scrollbar: hsla(0.0, 0.0, 0.09019608, 0.0),
        skeleton: hsla(0.0, 0.0, 0.09019608, 1.0),
        switch: hsla(0.0, 0.0, 0.2509804, 1.0),
        overlay: hsla(0.0, 0.0, 0.0, 0.2),
        red_light: hsla(0.0, 0.935, 0.818, 1.0),
        green: hsla(0.39416665, 0.692, 0.58, 1.0),
        green_light: hsla(0.3936111, 0.766, 0.731, 1.0),
        blue: hsla(0.59194446, 0.939, 0.67800003, 1.0),
        blue_light: hsla(0.58805555, 0.964, 0.78400004, 1.0),
        yellow: hsla(0.13305555, 0.958, 0.53099996, 1.0),
        yellow_light: hsla(0.14, 0.97800004, 0.635, 1.0),
        magenta: hsla(0.75, 0.95199996, 0.753, 1.0),
        magenta_light: hsla(0.7477778, 0.97400004, 0.851, 1.0),
        cyan: hsla(0.5219444, 0.857, 0.533, 1.0),
        cyan_light: hsla(0.51944447, 0.924, 0.69, 1.0),
        switch_thumb: hsla(0.0, 0.0, 0.039, 1.0),
        ..ThemeColors::default()
    }
}
