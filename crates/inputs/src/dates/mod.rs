//! Date and time pickers: [`DatePicker`], [`DateRangePicker`], [`TimePicker`],
//! [`DateTimePicker`] and [`DateTimeRangePicker`], with Mantine props (controlled or
//! uncontrolled value, min/max, excluded dates, presets, locale, 12/24 h, clearable,
//! size/variant/radius from the theme) and the shared [`InputWrapper`].
//!
//! All five are one control, [`Picker`], over two unstyled engines: a calendar (selection and
//! day, month and year views) and a segmented time field. Both came from GPUI Kit (#299).

mod calendar;
mod document;
pub mod locale;
pub mod logic;
pub mod picker;
mod time_field;
pub mod wrapper;

pub use locale::{DateLocale, HourFormat, PickerLabels, format_pattern};
pub use logic::{
    CursorMove, DatePredicate, DatePreset, DateRange, DateRules, DateTimeRange, Parts, PickerMode,
    PickerValue, PresetRange, clamp_time, month_grid, move_cursor, pick_range, preview_range,
    visible_days, week_start,
};
pub use picker::{
    DatePicker, DateRangePicker, DateTimePicker, DateTimeRangePicker, PICKER_CONTEXT, Picker,
    PickerEvent, PickerProps, TimePicker,
};
pub use wrapper::{FrameColors, InputVariant, InputWrapper, error_color, frame_colors};

/// Register the picker key bindings and the `picker` / `input-wrapper` document widgets.
pub fn init(cx: &mut guiraffe_gpui::App) {
    time_field::init(cx);
    picker::init(cx);
    document::register(cx);
}
