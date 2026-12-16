//! Behavior and infrastructure foundations for GPUI applications.
//!
//! Primitives deliberately avoid presentation styles. Layout, positioning,
//! colors, sizing, and motion belong to applications or the
//! `gpui-component` façade.

mod a11y_disabled;
mod accordion;
pub use guiraffe_text::actions;
mod alert_dialog;
pub use guiraffe_motion::kit::animation;
#[doc(hidden)]
pub use guiraffe_text::async_util;
mod avatar;
mod button;
mod calendar;
mod checkbox;
mod color_picker;
/// The control state traits, now in `guiraffe_core::props`.
pub mod component_traits {
    pub use guiraffe_core::props::{Collapsible, Disableable, FocusableExt, Selectable};
}
// Hidden: the `inputs` document date widget still draws Kit's picker until #299 WP13
// maps it onto `guiraffe_inputs::DatePicker`.
#[doc(hidden)]
pub mod date_picker;
mod dialog;
pub mod dock;
mod focus_trap;
mod hover_card;
mod index_path;
pub use guiraffe_text::input;
mod list_settings;
#[cfg(all(target_os = "macos", not(test)))]
mod macos_accessibility;
pub use guiraffe_motion::kit::motion;
mod popover;
mod popup;
mod positioner;
mod progress;
use guiraffe_motion::kit::reduce_motion;
mod root;
mod select;
mod sheet;
mod switch;
pub use guiraffe_text::text;
// Hidden: Kit's dock tab bar draws with it (the public Tabs are deleted, #299 D4).
#[doc(hidden)]
pub mod tabs;
// Hidden: only the colour picker draws its HSLA channels with it (the public Kit
// `Slider` is deleted, #299 D4).
#[doc(hidden)]
pub mod slider;
pub use guiraffe_text::theme_tokens;
mod time_field;
mod toast;
mod tooltip;

pub use accordion::{Accordion, AccordionHeader, AccordionItem, AccordionPanel, AccordionTrigger};
pub use alert_dialog::{
    AlertDialog, AlertDialogAction, AlertDialogBackdrop, AlertDialogCancel, AlertDialogClose,
    AlertDialogDescription, AlertDialogPopup, AlertDialogTitle, AlertDialogTrigger,
};
pub use avatar::{Avatar, AvatarFallback, AvatarImage};
pub use button::{Button, ButtonStyles};
pub use calendar::{
    Calendar, CalendarEvent, CalendarItem, CalendarItemKind, CalendarItemState, CalendarState,
    CalendarView, Date, IntervalMatcher, Matcher, RangeMatcher,
};
pub use checkbox::{
    Checkbox, CheckboxIndicator, CheckboxIndicatorStyles, CheckboxState, CheckboxStyles,
};
pub use color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState, ColorSwatch, HslaSliders};
pub use component_traits::FocusableExt;
pub use component_traits::{Disableable, Selectable};
#[doc(hidden)]
pub use date_picker::DatePicker;
pub use dialog::{
    Dialog, DialogBackdrop, DialogChangeReason, DialogClose, DialogDescription, DialogHandle,
    DialogPopup, DialogTitle, DialogTrigger,
};
pub use focus_trap::FocusTrapElement;
#[doc(hidden)]
pub use focus_trap::active_focus_trap;
pub use guiraffe_gpui::ElementExt;
pub use guiraffe_layout::scroll::{AutoScroll, ScrollBounce, ScrollBounceMotion};
pub use guiraffe_layout::scroll::{
    HorizontalScrollClaim, RoundedFrameCover, ScrollableMask, last_horizontal_scroll_claim,
};
pub use guiraffe_layout::scroll::{
    Scrollbar, ScrollbarAxis, ScrollbarEntrance, ScrollbarHandle, ScrollbarMode, ScrollbarMotion,
    ScrollbarStyles, ScrollbarThumbStyle, ScrollbarTrackStyle,
};
#[doc(hidden)]
pub use guiraffe_layout::splitter_engine::PANEL_MIN_SIZE;
pub use guiraffe_layout::splitter_engine::{
    HandleEdge, ResizablePanel, ResizablePanelEvent, ResizablePanelGroup, ResizableState,
    ResizeHandle, ResizeHandleContext, ResizeHandleRenderer, ResizeHandleState, h_resizable,
    resizable_panel, resize_handle, v_resizable,
};
#[doc(hidden)]
pub use guiraffe_layout::virtual_list::virtual_list;
pub use guiraffe_layout::virtual_list::{
    VirtualList, VirtualListScrollHandle, h_virtual_list, v_virtual_list,
};
pub use guiraffe_text::History;
pub use guiraffe_text::SelectableText;
pub use guiraffe_text::StateStyle;
pub use guiraffe_text::TextSelectionScopeExt;
pub use guiraffe_text::UndoHistory;
pub use guiraffe_text::{
    ColorTokens, RadiusTokens, SemanticThemeTokens, ShadowTokens, SpacingTokens, TextStyleToken,
    TypographyTokens,
};
pub use guiraffe_text::{
    Decrement, Increment, NumberInputEvent, NumberStep, StepAction, step_value,
};
pub use guiraffe_text::{DeferredPopover, GlobalState};
pub use guiraffe_text::{Editor, Input, InputBase, InputStyles, Textarea};
pub use guiraffe_text::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, RangeHighlight, RangeHighlightError, RenderedText, SelectionFormat, TableData,
    TaskToggleEvent, Text, TextView, TextViewDefaults, TextViewMotion, TextViewPlugin,
    TextViewState, TextViewStyle, html, markdown, markdown_ast,
};
pub use guiraffe_text::{OverlayNode, OverlaySurface};
pub use guiraffe_text::{ResizableTheme, ScrollbarTheme, Theme, ThemeAppearance};
pub use guiraffe_text::{SelectionEdge, TouchHandle, TouchSelectionSnapshot};
pub use guiraffe_text::{
    TextSelection, TextSelectionContentKey, TextSelectionCoverage, TextSelectionEndpoint,
    TextSelectionEvent, TextSelectionHandle, TextSelectionLayer, TextSelectionProjection,
    TextSelectionRegistration, TextSelectionRun, TextSelectionScopeId, TextSelectionSnapshot,
    TextSelectionWindowPoints, TouchHandleLayout,
};
pub use hover_card::{HoverCard, HoverCardState};
pub use index_path::IndexPath;
pub use list_settings::ListSettings;
#[cfg(all(target_os = "macos", not(test)))]
#[doc(hidden)]
pub use macos_accessibility::install_window_hit_test_forwarder;
pub use motion::{
    Discrete, DiscreteError, Easing, EasingError, Interpolate, IterationCount, Keyframe,
    KeyframeError, Keyframes, LinearStop, MotionPhase, MotionReveal, MotionStatus, MotionTransform,
    MotionValue, PlaybackDirection, Presence, PresencePhase, PresenceSample, ReducedMotion,
    Sequence, SequenceSample, SequenceStep, SignedDuration, Spring, SpringError, Stagger,
    StaggerOrigin, StepPosition, Timing, TimingSample, Transition, TransitionId, TransitionState,
    animate_keyframes, spring, transition, transition_with_status,
};
pub use popover::{Popover, PopoverState};
pub use popup::{POPUP_PRIORITY, Popup};
pub use positioner::{Align, Positioner, ResolvedPosition};
pub use progress::{Progress, ProgressIndicator, ProgressTrack};
pub use reduce_motion::apply_system_reduce_motion;
pub use root::{Root, RootPlugin};
pub use select::Select;
pub use sheet::Sheet;
#[doc(hidden)]
pub use slider::{Slider, SliderIndicator, SliderThumb, SliderTrack};
pub use switch::{
    Switch, SwitchStyles, SwitchThumb, SwitchThumbStyles, SwitchTrack, SwitchTrackStyles,
};
#[doc(hidden)]
pub use tabs::{Tab, TabStyles, Tabs};
pub use time_field::{
    HourCycle, TimeField, TimeFieldEvent, TimeFieldSegment, TimeFieldSegmentState, TimeFieldState,
    TimePrecision, TimeSegment,
};
pub use toast::{
    Toast, ToastAdvance, ToastManager, ToastMotion, ToastOptions, ToastStack, ToastStackState,
    ToastTransitionStatus,
};
pub use tooltip::{
    Tooltip, TooltipDefaults, TooltipOverlay, TooltipPositioner, TooltipRequest, TooltipTransition,
};

use gpui::App;
// Module paths Base code was written against, now in guiraffe-text.
#[allow(unused_imports)]
pub(crate) use guiraffe_text::{
    global_state, history, number_input, overlay_stack, selectable_text, state_style,
    text_boundary, text_selection, theme, touch_selection, undo_history,
};

/// Open a window with a Base [`Root`] and return the window and application content.
/// Applications own quit/close actions and confirmation flows.
/// Call [`init`] before opening application windows.
/// The builder returns application content, not another Root.
///
/// In an async context, call this inside `cx.update`.
pub fn open_window<V: gpui::Render>(
    options: gpui::WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut gpui::Window, &mut App) -> gpui::Entity<V>,
) -> anyhow::Result<(gpui::AnyWindowHandle, gpui::Entity<V>)> {
    use gpui::AppContext as _;
    let mut built = None;
    let window = cx.open_window(options, |window, cx| {
        let view = build(window, cx);
        built = Some(view.clone());
        cx.new(|cx| Root::new(view, window, cx))
    })?;
    let view = built.ok_or_else(|| anyhow::anyhow!("open_window did not run its build closure"))?;
    Ok((window.into(), view))
}

/// Initializes global infrastructure owned by the base layer.
pub fn init(cx: &mut App) {
    guiraffe_text::init(cx);
    reduce_motion::init(cx);
    dialog::init(cx);
    focus_trap::init(cx);
    popover::init(cx);
    sheet::init(cx);
    color_picker::init(cx);
    select::init(cx);
    time_field::init(cx);
    root::init(cx);
}

#[doc(hidden)]
#[cfg(guiraffe_test_support)]
pub use guiraffe_gpui::test_support;

#[doc(hidden)]
pub use guiraffe_gpui::measurement_enabled;
#[cfg(any(feature = "inspector", debug_assertions))]
pub use guiraffe_gpui::styled_ext_reflection_methods;
pub use guiraffe_gpui::{
    AxisExt, InteractiveElementExt, KitEdges as Edges, LengthExt, Measure, ObservedElement,
    ObservedTextElement, OngoingScrollExt, Placement, RoleOverride, Side, StyledExt,
    TestSupportExt, TestTextExt, box_shadow, h_flex, is_mobile, measure, measure_if, v_flex,
};
/// Kit's geometry, under the path Base used before it moved to the facade.
pub mod geometry {
    pub use guiraffe_gpui::{AxisExt, KitEdges as Edges, LengthExt, Placement, Side};
}
