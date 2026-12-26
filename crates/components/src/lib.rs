//! GUIraffe components: Mantine-inspired components that GPUI Controls doesn't provide.
//!
//! Every component takes colors, radii, spacing and shadows from `guiraffe-core`'s theme,
//! uses Mantine prop names (`.size(Size::Md)`, `.variant(Variant::Light)`, `.color(..)`),
//! and is either a stateless *component* (`RenderOnce`) or a *control* (state entity).
//!
//! In `ui!`, place builder arguments after the component name and properties inside the block.
//!
//! ```ignore
//! ui! { Card { p: Size::Md;
//!     Text("Details") { fw: FontWeight::SEMIBOLD }
//! } }
//! ```

use guiraffe_core::widget_spec;
#[cfg(test)]
mod a11y_tests;
#[cfg(test)]
mod text_selection_tests;
mod widget_specs;
pub(crate) mod window_state;

pub mod avatar_group;
pub mod burger;
pub mod button;
pub use button::{Button, ButtonGroup, ButtonProps, DropdownButton};
pub mod avatar;
pub mod badge;
pub mod cached_canvas;
pub mod canvas;
pub mod checkbox;
pub mod color_picker;
pub mod color_swatch;
pub mod controls;
pub mod copy_button;
pub mod disclosure;
mod disclosure_data;
mod disclosure_motion;
mod drawn_size;
pub mod gesture;
pub mod highlight;
pub mod hit;
pub mod hover_card;
pub mod icon;
pub mod icons;
pub mod input;
pub mod kbd;
pub mod level_bar;
pub mod list;
pub mod live_layer;
pub mod live_readout;
pub mod loader;
pub mod mapping;
pub mod marker;
pub mod menu;
pub mod meter;
pub mod misc;
pub mod overflow;
pub mod paper;
pub mod popover;
pub mod position;
pub mod progress;
pub mod progress_rail;
pub mod retained_quads;
pub mod ring;
pub mod segmented;
pub mod select;
pub mod speed_dial;
pub mod spoiler;
pub mod strip;
mod style;
pub mod styled;
pub mod switch;
pub mod text_menu;
pub mod tooltip;
mod turned_text;
pub mod typography;
pub mod viewport;
pub mod window_border;

pub use avatar::{Avatar, AvatarProps};
pub use avatar_group::{AvatarGroup, AvatarGroupProps, Person};
pub use badge::{Badge, BadgeProps};
pub use burger::Burger;
pub use cached_canvas::{CachedCanvas, CachedCanvasState, CachedPath};
pub use canvas::{
    Canvas, CanvasEvent, CanvasState, Direction, ItemKeyEvent, ItemKeyOutcome, ItemNavigation,
    VirtualItem,
};
pub use checkbox::{Checkbox, CheckboxProps};
pub use color_picker::{ColorPicker, ColorPickerEvent, ColorPickerProps, ColorPickerState};
pub use color_swatch::{ColorSwatch, ColorSwatchProps, SwatchSelected, check_color};
pub use copy_button::CopyButton;
pub use disclosure::{
    BodyHeight, ChevronPosition, Disclosure, DisclosureChange, DisclosureItem, DisclosureStyle,
    DisclosureVariant,
};
pub use gesture::{
    Click, DRAG_THRESHOLD, Drag, Gesture, GestureExt, GestureHit, GestureStep, Gestures, Press,
    Wheel,
};
pub use guiraffe_gpui::QuarterTurn;
pub use highlight::{Highlight, Mark, highlight_ranges};
pub use hover_card::{HoverCard, HoverCardProps, HoverCardState};
pub use icon::{Icon, IconProps};
pub use icons::{ActionIcon, ActionIconProps, close_button};
pub use kbd::{Kbd, KbdGroup, KbdProps, KbdSeparator};
pub use level_bar::{
    LevelBar, LevelBarOptions, LevelColors, LevelReading, LevelScale, LevelZone, ScaleMark,
    ScaleSide, paint_level_bar, scale_label, scale_marks,
};
pub use live_layer::{LiveFrame, LiveLayer, LiveLayerExt, LiveSource};
pub use live_readout::{AnyReadout, LiveReadout, LiveReadoutExt, Probe, Readout, readout_zone};
pub use loader::{Loader, LoaderType};
pub use marker::{MarkerPaint, marker, paint_marker};
pub use meter::{
    Ballistics, ChannelState, ClipLatched, ClipReset, Level, MeterBank, MeterBankCell, MeterCells,
    MeterKey, MeterLevels, MeterMode, MeterOptions, MeterReadout, Orientation, ReadoutFormat,
    default_readout, readout_db,
};
pub use misc::{Blockquote, Indicator, IndicatorPosition, Pill};
pub use overflow::{OverflowRow, OverflowSplit, OverflowState, overflow_split};
pub use paper::{Card, CardSection, Paper};
pub use popover::{Popover, PopoverProps, PopoverState};
pub use progress::{Progress, ProgressProps};
pub use progress_rail::{
    ActiveLook, ProgressRail, ProgressRailStyle, RailBullet, RailItem, RailState,
    connector_complete, rail_state,
};
pub use retained_quads::RetainedQuads;
pub use ring::{RingProgress, arc_spans};
pub use segmented::{
    SegmentId, SegmentTarget, SegmentedAction, SegmentedActivation, SegmentedChange,
    SegmentedControl, SegmentedDoc, SegmentedEvent, SegmentedIndicator, SegmentedItem,
    SegmentedLook, SegmentedOverflow, SegmentedRole, SegmentedStyle, segmented_store,
};
pub use select::{
    Select, SelectEvent, SelectGroup, SelectOption, SelectProps, SelectState, SelectValue,
};
pub use speed_dial::{DialAction, DialArc, DialLayout, SpeedDial, SpeedDialEvent};
pub use spoiler::Spoiler;
pub use strip::{
    Ring, Strip, StripAlign, StripItem, StripKey, StripLayout, ring_offsets, strip_step,
};
pub use switch::{Switch, SwitchProps};
pub use tooltip::{FloatingTooltip, Tooltip, TooltipDefaults};
pub use typography::{Text, Title};

/// Initialize dependencies (theme, motion). Idempotent.
pub fn init(cx: &mut guiraffe_gpui::App) {
    if cx.has_global::<Initialized>() {
        return;
    }
    cx.set_global(Initialized);
    // Keep a theme the app applied before initializing the controls.
    let applied = cx.try_global::<guiraffe_core::GuiraffeTheme>().cloned();
    guiraffe_core::init(cx);
    if let Some(theme) = applied {
        guiraffe_core::apply(theme, cx);
    }
    guiraffe_layout::init_chrome(cx);
    window_state::init(cx);
    guiraffe_text::init(cx);
    guiraffe_motion::kit::reduce_motion::init(cx);
    color_picker::base::init(cx);
    guiraffe_core::root::init(cx);
    input::init(cx);
    list::init(cx);
    select::init(cx);
    popover::init(cx);
    menu::init(cx);
    guiraffe_motion::init(cx);
    segmented::init(cx);
    canvas::init(cx);
    segmented::document::register(cx);
    burger::document::register(cx);
    disclosure::document::register(cx);
    copy_button::document::register(cx);
    spoiler::document::register(cx);
    speed_dial::document::register(cx);
}

/// Marks [`init`] done: initializing again keeps the theme, key bindings and defaults the app
/// has set since.
struct Initialized;

impl guiraffe_gpui::Global for Initialized {}

/// Draws a frame that re-renders every view. GPUI Fast replays retained subtrees when nothing
/// was invalidated, so a bare `window.draw` in a test would skip `render`/`paint` and any
/// side-channel recording they do.
#[cfg(test)]
pub(crate) fn test_redraw(window: &mut gpui::Window, cx: &mut gpui::App) {
    window.refresh();
    window.draw(cx).clear(cx);
}
