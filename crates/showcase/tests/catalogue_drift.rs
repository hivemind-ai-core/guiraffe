//! Tracks additions to public document authoring surfaces across component crates.

#[path = "catalogue_drift/source.rs"]
mod source;

use std::{collections::BTreeSet, path::Path};

fn kind(surface: &str) -> Option<&'static str> {
    Some(match surface {
        "chat::Chat" | "chat::ChatState" | "chat::Composer" | "chat::ChatProps" => "chat",
        "charts::ChartView" | "charts::ChartOptions" | "charts::ChartSpec" => "chart",
        "code::CodeViewer" | "code::CodeOptions" => "code-viewer",
        "datagrid::DataGrid" | "datagrid::GridOptions" | "datagrid::GridEvents" => "data-grid",
        "dnd::SortableBoard" => "sortable-board",
        "dnd::fn new_dock" | "dnd::fn new_native_dock" => "dock",
        "flamegraph::FlameGraph" => "flame-graph",
        "flow::Flow" | "flow::FlowCanvas" | "flow::FlowState" | "flow::FlowViewport"
        | "flow::FlowOptions" => "flow",
        "code::DecorationLayerOptions" => "code-viewer",
        "flow-core::Edge" | "flow-core::LayoutOptions" => "flow",
        "components::CardSection" => "card-section",
        "components::Switch" | "components::SwitchProps" => "switch",
        "components::Checkbox" | "components::CheckboxProps" => "checkbox",
        "components::Input"
        | "components::InputProps"
        | "text::Input"
        | "text::InputState"
        | "text::InputBaseState" => "text-input",
        "components::Button" | "components::ButtonProps" => "button",
        "components::SpeedDial" => "speed-dial",
        "components::Spoiler" => "spoiler",
        "layout::AppShell" | "layout::AppShellState" => "app-shell",
        "layout::Grid" | "layout::Col" => "responsive-grid",
        "commands::CommandScope" => "command-scope",
        "commands::Menu" | "commands::MenuProps" => "command-menu",
        "commands::CommandRibbon"
        | "commands::fn ribbon_scope"
        | "commands::RibbonButton"
        | "commands::RibbonProps"
        | "commands::RibbonState" => "command-ribbon",
        "components::ActionIcon" | "components::ActionIconProps" => "action-icon",
        "components::Icon" | "components::IconProps" => "theme-icon",
        "components::fn close_button" => "close-button",
        "components::CopyButton" => "copy-button",
        "components::ProgressRail" | "components::ProgressRailStyle" => "stepper",
        "components::RailItem" => "activity-timeline",
        "components::Disclosure" | "components::DisclosureStyle" => "accordion",
        "components::AvatarGroup" | "components::AvatarGroupProps" => "avatar-group",
        "components::Burger" => "burger",
        "components::Card" => "card",
        "components::Blockquote" => "blockquote",
        "components::ColorSwatch" | "components::ColorSwatchProps" => "color-swatch",
        "components::Highlight" => "highlight",
        "components::Indicator" => "indicator",
        "components::KbdGroup" => "kbd-group",
        "components::Loader" => "loader",
        "components::Mark" => "mark",
        "components::Paper" => "paper",
        "components::Pill" => "pill",
        "components::RingProgress" => "ring",
        "components::SegmentedControl" => "segmented-control",
        "components::Text" => "text",
        "components::Title" => "title",
        "inputs::ChipGroup" => "chip-group",
        "inputs::PasswordStrength" => "password-strength",
        "inputs::Dropzone" => "dropzone",
        "inputs::RangeSlider" => "range-slider",
        "inputs::TagsInput" => "tags-input",
        "inputs::InputWrapper" => "input-wrapper",
        "inputs::Picker"
        | "inputs::PickerProps"
        | "inputs::DatePicker"
        | "inputs::DateRangePicker"
        | "inputs::TimePicker"
        | "inputs::DateTimePicker"
        | "inputs::DateTimeRangePicker" => "picker",
        "layout::AspectRatio" => "aspect-ratio",
        "layout::Center" => "center",
        "layout::Container" => "container",
        "layout::Divider" => "divider",
        "layout::Flex" => "flex",
        "layout::Group" => "group",
        "layout::ScrollArea" => "scroll-area",
        "layout::SimpleGrid" => "simple-grid",
        "layout::Space" => "space",
        "layout::Splitter" | "layout::SplitterState" => "splitter",
        "layout::Stack" => "stack",
        "markdown::MarkdownView" | "markdown::MarkdownState" | "text::TextViewState" => "markdown",
        "mermaid::Host" | "mermaid::MermaidView" | "mermaid::MermaidViewState" => "mermaid",
        "overlays::Modals"
        | "overlays::Modal"
        | "overlays::ModalAction"
        | "overlays::ModalClose" => "modal",
        "overlays::Drawer" | "overlays::DrawerPanel" => "drawer",
        "overlays::OverlayHost" => "toast-tray",
        "components::Popover" | "components::PopoverProps" => "popover",
        "components::HoverCard" | "components::HoverCardProps" => "hover-card",
        "components::Tooltip" => "tooltip",
        "components::PopupMenu" => "popup-menu",
        "components::ContextMenu" | "components::ContextMenuExt" => "context-menu",
        "components::DropdownMenu" => "dropdown-menu",
        "overlays::Affix" => "affix",
        "components::FloatingTooltip" | "components::FloatingOptions" => "floating-tooltip",
        "overlays::LoadingOverlay" => "loading-overlay",
        "overlays::Spotlight" | "overlays::SpotlightState" => "spotlight",
        "tree::TreeView" | "tree::PropertyGrid" | "tree::RowStyle" | "tree::PropertyOptions" => {
            "property-grid"
        }
        "tree::TreeList" => "tree-list",
        "sheet::Sheet" | "sheet::SheetState" => "sheet",
        "timeline::TracksView" => "tracks-view",
        "timeline::GanttView" => "gantt",
        "timeline::DopeSheet" => "dope-sheet",
        "timeline::BarCurveView" => "bar-curve",
        "timeline::CurveView" => "curve-editor",
        "timeline::EventTimeline" | "timeline::EventTimelineState" => "event-timeline",
        "calendar::Calendar" | "calendar::CalendarProps" | "calendar::CalendarState" => "calendar",
        _ => return None,
    })
}

// Exceptions deliberately name the owner and method. A new API must be classified explicitly.
const IMPERATIVE: &[(&str, &str)] = &[
    (
        "components::AppMenuBar",
        "Application menu bar built from the host's native menus",
    ),
    (
        "components::AppMenuBar::new",
        "Application menu bar built from the host's native menus",
    ),
    (
        "components::AppMenuBar::reload",
        "Application menu bar built from the host's native menus",
    ),
    (
        "components::DropdownMenuPopover",
        "What a native trigger's dropdown_menu returns; documents use the dropdown-menu kind",
    ),
    (
        "components::DropdownMenuPopover::anchor",
        "What a native trigger's dropdown_menu returns; documents use the dropdown-menu kind",
    ),
    (
        "components::DropdownMenuPopover::on_open_change",
        "What a native trigger's dropdown_menu returns; documents use the dropdown-menu kind",
    ),
    (
        "components::HoverCard::props",
        "Native replacement of every prop at once; documents set each property",
    ),
    (
        "components::Popover::props",
        "Native replacement of every prop at once; documents set each property",
    ),
    (
        "components::HoverCard::open",
        "Host control of the card; a document's card follows the pointer",
    ),
    (
        "components::HoverCardProps::field open",
        "Host control of the card; a document's card follows the pointer",
    ),
    (
        "components::PopoverState",
        "State handed to a native content builder",
    ),
    (
        "components::PopoverState::dismiss",
        "State handed to a native content builder",
    ),
    (
        "components::PopoverState::is_open",
        "State handed to a native content builder",
    ),
    (
        "components::PopoverState::show",
        "State handed to a native content builder",
    ),
    (
        "components::PopupMenu::event Activated",
        "Row number of a native menu; documents receive the item's id through select",
    ),
    (
        "components::PopupMenu::path",
        "ActionBus registration path supplied by the host",
    ),
    (
        "components::TextMenuLayer",
        "Window layer a native text view opens its menu through",
    ),
    (
        "components::ActionIcon::props",
        "Aggregate Rust presentation options",
    ),
    (
        "components::Avatar",
        "Native portrait with image and initials fallback inside an avatar group",
    ),
    (
        "components::Avatar::fallback",
        "Native portrait with image and initials fallback inside an avatar group",
    ),
    (
        "components::Avatar::image",
        "Native portrait with image and initials fallback inside an avatar group",
    ),
    (
        "components::Avatar::name",
        "Native portrait with image and initials fallback inside an avatar group",
    ),
    (
        "components::Avatar::new",
        "Native portrait with image and initials fallback inside an avatar group",
    ),
    (
        "components::Avatar::placeholder",
        "Native portrait with image and initials fallback inside an avatar group",
    ),
    (
        "components::Avatar::props",
        "Aggregate Rust presentation options",
    ),
    (
        "components::Avatar::src",
        "Native portrait with image and initials fallback inside an avatar group",
    ),
    (
        "components::AvatarFallback",
        "Native fallback element slot for a portrait",
    ),
    (
        "components::AvatarFallback::new",
        "Native fallback element slot for a portrait",
    ),
    (
        "components::AvatarGroup::ellipsis",
        "Custom avatar children and overflow decoration require native elements",
    ),
    (
        "components::AvatarGroup::from_avatars",
        "Custom avatar children and overflow decoration require native elements",
    ),
    (
        "components::AvatarGroup::props",
        "Aggregate Rust presentation options",
    ),
    (
        "components::AvatarGroupProps::field ellipsis",
        "Custom avatar children and overflow decoration require native elements",
    ),
    (
        "components::AvatarImage",
        "Native image element slot for a portrait",
    ),
    (
        "components::AvatarImage::new",
        "Native image element slot for a portrait",
    ),
    (
        "components::AvatarProps::field name",
        "Native portrait with image and initials fallback inside an avatar group",
    ),
    (
        "components::AvatarProps::field size",
        "Native portrait with image and initials fallback inside an avatar group",
    ),
    (
        "components::Badge",
        "Native count, dot or icon decoration attached to a child element",
    ),
    (
        "components::Badge::color",
        "Native count, dot or icon decoration attached to a child element",
    ),
    (
        "components::Badge::count",
        "Native count, dot or icon decoration attached to a child element",
    ),
    (
        "components::Badge::dot",
        "Native count, dot or icon decoration attached to a child element",
    ),
    (
        "components::Badge::icon",
        "Native count, dot or icon decoration attached to a child element",
    ),
    (
        "components::Badge::max",
        "Native count, dot or icon decoration attached to a child element",
    ),
    (
        "components::Badge::new",
        "Native count, dot or icon decoration attached to a child element",
    ),
    (
        "components::Badge::props",
        "Aggregate Rust presentation options",
    ),
    (
        "components::BadgeProps::field color",
        "Native count, dot or icon decoration attached to a child element",
    ),
    (
        "components::BadgeProps::field count",
        "Native count, dot or icon decoration attached to a child element",
    ),
    (
        "components::BadgeProps::field dot",
        "Native count, dot or icon decoration attached to a child element",
    ),
    (
        "components::BadgeProps::field max",
        "Native count, dot or icon decoration attached to a child element",
    ),
    (
        "components::BadgeProps::field size",
        "Native count, dot or icon decoration attached to a child element",
    ),
    (
        "components::Checkbox::indeterminate",
        "Native three-state indicator, outside the boolean checkbox value",
    ),
    (
        "components::Checkbox::props",
        "Aggregate Rust presentation options",
    ),
    (
        "components::Checkbox::state",
        "Native three-state indicator, outside the boolean checkbox value",
    ),
    (
        "components::Checkbox::track_focus",
        "Requires a native focus handle",
    ),
    (
        "components::CheckboxIndicator",
        "Native indicator part for a custom checkbox",
    ),
    (
        "components::CheckboxIndicator::checked",
        "Native indicator part for a custom checkbox",
    ),
    (
        "components::CheckboxIndicator::disabled",
        "Native indicator part for a custom checkbox",
    ),
    (
        "components::CheckboxIndicator::new",
        "Native indicator part for a custom checkbox",
    ),
    (
        "components::CheckboxIndicator::state",
        "Native indicator part for a custom checkbox",
    ),
    (
        "components::ColorPicker",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::accessibility_label",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::anchor",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::disabled",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::featured_colors",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::field",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::icon",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::key_context",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::label",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::new",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::on_open_change",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::open",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::palette_only",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::placeholder",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::props",
        "Aggregate Rust presentation options",
    ),
    (
        "components::ColorPicker::role",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::size",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPicker::track_focus",
        "Requires a native focus handle",
    ),
    (
        "components::ColorPickerProps::field accessibility_label",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPickerProps::field anchor",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPickerProps::field featured_colors",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPickerProps::field label",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPickerProps::field palette_only",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPickerProps::field placeholder",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPickerProps::field size",
        "Native popover trigger backed by a ColorPickerState entity",
    ),
    (
        "components::ColorPickerState",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::active_tab",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::clear_preview",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::clear_value",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::commit_hex",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::default_value",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::displayed_color",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::event Change",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::hex_input",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::is_open",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::new",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::preview",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::preview_color",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::preview_hex",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::select_color",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::set_active_tab",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::set_open",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::set_value",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::sliders",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::sync_pending_value",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::toggle_open",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::update_color",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorPickerState::value",
        "Native palette, hex editor and slider state for the color picker",
    ),
    (
        "components::ColorSwatch::props",
        "Aggregate Rust presentation options",
    ),
    ("components::Icon::data", "SVG bytes supplied by the host"),
    (
        "components::Icon::empty",
        "Placeholder for a native icon slot",
    ),
    (
        "components::Icon::props",
        "Aggregate Rust presentation options",
    ),
    ("components::Icon::rotate", "Native SVG rotation in radians"),
    (
        "components::Icon::transform",
        "Native GPUI transformation matrix",
    ),
    ("components::Icon::view", "Creates a native icon entity"),
    (
        "components::Kbd",
        "Native keyboard hint resolved from GPUI keystrokes and action bindings",
    ),
    (
        "components::Kbd::appearance",
        "Native keyboard hint resolved from GPUI keystrokes and action bindings",
    ),
    (
        "components::Kbd::binding_for_action",
        "Native keyboard hint resolved from GPUI keystrokes and action bindings",
    ),
    (
        "components::Kbd::binding_for_action_in",
        "Native keyboard hint resolved from GPUI keystrokes and action bindings",
    ),
    (
        "components::Kbd::format",
        "Native keyboard hint resolved from GPUI keystrokes and action bindings",
    ),
    (
        "components::Kbd::global_binding_for_action",
        "Native keyboard hint resolved from GPUI keystrokes and action bindings",
    ),
    (
        "components::Kbd::new",
        "Native keyboard hint resolved from GPUI keystrokes and action bindings",
    ),
    (
        "components::Kbd::outline",
        "Native keyboard hint resolved from GPUI keystrokes and action bindings",
    ),
    (
        "components::Kbd::props",
        "Aggregate Rust presentation options",
    ),
    (
        "components::KbdProps::field appearance",
        "Native keyboard hint resolved from GPUI keystrokes and action bindings",
    ),
    (
        "components::KbdProps::field outline",
        "Native keyboard hint resolved from GPUI keystrokes and action bindings",
    ),
    (
        "components::Loader::spinner",
        "Native animated glyph for use in an icon slot",
    ),
    (
        "components::Progress",
        "Native linear progress bar with determinate and animated modes",
    ),
    (
        "components::Progress::accessibility_label",
        "Native linear progress bar with determinate and animated modes",
    ),
    (
        "components::Progress::color",
        "Native linear progress bar with determinate and animated modes",
    ),
    (
        "components::Progress::indeterminate",
        "Native linear progress bar with determinate and animated modes",
    ),
    (
        "components::Progress::loading",
        "Native linear progress bar with determinate and animated modes",
    ),
    (
        "components::Progress::new",
        "Native linear progress bar with determinate and animated modes",
    ),
    (
        "components::Progress::props",
        "Aggregate Rust presentation options",
    ),
    (
        "components::Progress::value",
        "Native linear progress bar with determinate and animated modes",
    ),
    (
        "components::ProgressProps::field accessibility_label",
        "Native linear progress bar with determinate and animated modes",
    ),
    (
        "components::ProgressProps::field color",
        "Native linear progress bar with determinate and animated modes",
    ),
    (
        "components::ProgressProps::field loading",
        "Native linear progress bar with determinate and animated modes",
    ),
    (
        "components::ProgressProps::field size",
        "Native linear progress bar with determinate and animated modes",
    ),
    (
        "components::ProgressProps::field value",
        "Native linear progress bar with determinate and animated modes",
    ),
    (
        "components::Switch::props",
        "Aggregate Rust presentation options",
    ),
    (
        "components::Switch::track_focus",
        "Requires a native focus handle",
    ),
    (
        "components::SwitchThumb",
        "Native thumb part for a custom switch",
    ),
    (
        "components::SwitchThumb::disabled",
        "Native thumb part for a custom switch",
    ),
    (
        "components::SwitchThumb::new",
        "Native thumb part for a custom switch",
    ),
    (
        "components::SwitchTrack",
        "Native track part for a custom switch",
    ),
    (
        "components::SwitchTrack::checked",
        "Native track part for a custom switch",
    ),
    (
        "components::SwitchTrack::disabled",
        "Native track part for a custom switch",
    ),
    (
        "components::SwitchTrack::new",
        "Native track part for a custom switch",
    ),
    (
        "components::Editor",
        "Native code editor backed by EditorState",
    ),
    (
        "components::Editor::appearance",
        "Native code editor backed by EditorState",
    ),
    (
        "components::Editor::aria_label",
        "Native code editor backed by EditorState",
    ),
    (
        "components::Editor::bordered",
        "Native code editor backed by EditorState",
    ),
    (
        "components::Editor::context_menu",
        "Native code editor backed by EditorState",
    ),
    (
        "components::Editor::disabled",
        "Native code editor backed by EditorState",
    ),
    (
        "components::Editor::h",
        "Native code editor backed by EditorState",
    ),
    (
        "components::Editor::new",
        "Native code editor backed by EditorState",
    ),
    (
        "components::Editor::on_paste",
        "Native code editor backed by EditorState",
    ),
    (
        "components::Editor::readonly",
        "Native code editor backed by EditorState",
    ),
    (
        "components::Editor::role",
        "Native code editor backed by EditorState",
    ),
    (
        "components::Editor::tab_index",
        "Native code editor backed by EditorState",
    ),
    (
        "components::Input::accessibility_id",
        "Native element identity, accessibility and focus configuration",
    ),
    (
        "components::Input::appearance",
        "Field geometry and decoration use the host style context",
    ),
    (
        "components::Input::aria_label",
        "Native element identity, accessibility and focus configuration",
    ),
    (
        "components::Input::bordered",
        "Field geometry and decoration use the host style context",
    ),
    (
        "components::Input::cleanable",
        "Native clear button for an editor entity",
    ),
    (
        "components::Input::content_type",
        "Native platform text entry and password handling",
    ),
    (
        "components::Input::context_menu",
        "Callback receives native menu or clipboard data",
    ),
    (
        "components::Input::focus_bordered",
        "Field geometry and decoration use the host style context",
    ),
    (
        "components::Input::focus_policy",
        "Native element identity, accessibility and focus configuration",
    ),
    (
        "components::Input::h",
        "Field geometry and decoration use the host style context",
    ),
    (
        "components::Input::h_full",
        "Field geometry and decoration use the host style context",
    ),
    (
        "components::Input::id",
        "Native element identity, accessibility and focus configuration",
    ),
    (
        "components::Input::mask_toggle",
        "Native platform text entry and password handling",
    ),
    (
        "components::Input::on_paste",
        "Callback receives native menu or clipboard data",
    ),
    (
        "components::Input::on_token_click",
        "Inline token rendering and pointer callbacks use editor spans",
    ),
    (
        "components::Input::on_token_hover",
        "Inline token rendering and pointer callbacks use editor spans",
    ),
    ("components::Input::prefix", "Native child element slot"),
    (
        "components::Input::props",
        "Aggregate Rust presentation options",
    ),
    (
        "components::Input::readonly",
        "Native selectable read-only editor",
    ),
    (
        "components::Input::role",
        "Native element identity, accessibility and focus configuration",
    ),
    (
        "components::Input::size",
        "Field geometry and decoration use the host style context",
    ),
    ("components::Input::suffix", "Native child element slot"),
    (
        "components::Input::tab_index",
        "Native element identity, accessibility and focus configuration",
    ),
    (
        "components::Input::token",
        "Inline token rendering and pointer callbacks use editor spans",
    ),
    (
        "components::InputGroup",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroup::addon",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroup::aria_label",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroup::disabled",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroup::input",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroup::invalid",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroup::new",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroup::readonly",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroup::size",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupAddon",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupAddon::align",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupAddon::new",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton::accessibility_label",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton::dropdown_caret",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton::icon",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton::label",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton::loading",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton::loading_icon",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton::new",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton::on_click",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton::outline",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton::tab_index",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton::tooltip",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton::tooltip_show_delay",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupButton::variant",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupInput",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupText",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupText::new",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputGroupTextarea",
        "Native grouped field with arbitrary child elements",
    ),
    (
        "components::InputProps::field accessibility_id",
        "Native element identity, accessibility and focus configuration",
    ),
    (
        "components::InputProps::field appearance",
        "Field geometry and decoration use the host style context",
    ),
    (
        "components::InputProps::field aria_label",
        "Native element identity, accessibility and focus configuration",
    ),
    (
        "components::InputProps::field bordered",
        "Field geometry and decoration use the host style context",
    ),
    (
        "components::InputProps::field cleanable",
        "Native clear button for an editor entity",
    ),
    (
        "components::InputProps::field content_type",
        "Native platform text entry and password handling",
    ),
    (
        "components::InputProps::field focus_bordered",
        "Field geometry and decoration use the host style context",
    ),
    (
        "components::InputProps::field focus_policy",
        "Native element identity, accessibility and focus configuration",
    ),
    (
        "components::InputProps::field mask_toggle",
        "Native platform text entry and password handling",
    ),
    (
        "components::InputProps::field readonly",
        "Native selectable read-only editor",
    ),
    (
        "components::InputProps::field size",
        "Field geometry and decoration use the host style context",
    ),
    (
        "components::InputProps::field tab_index",
        "Native element identity, accessibility and focus configuration",
    ),
    (
        "components::InputToken",
        "Inline token rendering and pointer callbacks use editor spans",
    ),
    (
        "components::InputToken::icon",
        "Inline token rendering and pointer callbacks use editor spans",
    ),
    (
        "components::InputToken::new",
        "Inline token rendering and pointer callbacks use editor spans",
    ),
    (
        "components::Textarea",
        "Native multiline editor backed by TextareaState",
    ),
    (
        "components::Textarea::accessibility_id",
        "Native multiline editor backed by TextareaState",
    ),
    (
        "components::Textarea::appearance",
        "Native multiline editor backed by TextareaState",
    ),
    (
        "components::Textarea::aria_label",
        "Native multiline editor backed by TextareaState",
    ),
    (
        "components::Textarea::bordered",
        "Native multiline editor backed by TextareaState",
    ),
    (
        "components::Textarea::context_menu",
        "Native multiline editor backed by TextareaState",
    ),
    (
        "components::Textarea::disabled",
        "Native multiline editor backed by TextareaState",
    ),
    (
        "components::Textarea::h",
        "Native multiline editor backed by TextareaState",
    ),
    (
        "components::Textarea::new",
        "Native multiline editor backed by TextareaState",
    ),
    (
        "components::Textarea::on_paste",
        "Native multiline editor backed by TextareaState",
    ),
    (
        "components::Textarea::on_token_click",
        "Inline token rendering and pointer callbacks use editor spans",
    ),
    (
        "components::Textarea::on_token_hover",
        "Inline token rendering and pointer callbacks use editor spans",
    ),
    (
        "components::Textarea::readonly",
        "Native multiline editor backed by TextareaState",
    ),
    (
        "components::Textarea::role",
        "Native multiline editor backed by TextareaState",
    ),
    (
        "components::Textarea::tab_index",
        "Native multiline editor backed by TextareaState",
    ),
    (
        "components::Textarea::token",
        "Inline token rendering and pointer callbacks use editor spans",
    ),
    (
        "components::fn clear_button",
        "Native clear button for an editor entity",
    ),
    (
        "components::Button::active_bg",
        "Native pressed-state paint",
    ),
    (
        "components::Button::focus_policy",
        "Native keyboard and pointer focus policy",
    ),
    ("components::Button::hover_bg", "Native hover paint"),
    (
        "components::Button::path",
        "ActionBus registration path supplied by the host",
    ),
    (
        "components::Button::props",
        "Bulk setter for the individual ButtonProps fields",
    ),
    (
        "components::Button::tooltip_with_action",
        "Native action used to resolve the current shortcut",
    ),
    ("components::Button::track_focus", "Native focus handle"),
    (
        "components::Button::with_base",
        "Internal dialog interaction layer",
    ),
    (
        "components::ButtonFrame",
        "Internal interaction layer used by Button and dialogs",
    ),
    (
        "components::ButtonFrame::accessibility_label",
        "Internal interaction layer used by Button and dialogs",
    ),
    (
        "components::ButtonFrame::disabled",
        "Internal interaction layer used by Button and dialogs",
    ),
    (
        "components::ButtonFrame::focusable",
        "Internal interaction layer used by Button and dialogs",
    ),
    (
        "components::ButtonFrame::new",
        "Internal interaction layer used by Button and dialogs",
    ),
    (
        "components::ButtonFrame::on_click",
        "Internal interaction layer used by Button and dialogs",
    ),
    (
        "components::ButtonFrame::role",
        "Internal interaction layer used by Button and dialogs",
    ),
    (
        "components::ButtonFrame::selected",
        "Internal interaction layer used by Button and dialogs",
    ),
    (
        "components::ButtonFrame::styles",
        "Internal interaction layer used by Button and dialogs",
    ),
    (
        "components::ButtonFrame::tab_index",
        "Internal interaction layer used by Button and dialogs",
    ),
    (
        "components::ButtonFrame::tab_stop",
        "Internal interaction layer used by Button and dialogs",
    ),
    (
        "components::ButtonFrame::track_focus",
        "Internal interaction layer used by Button and dialogs",
    ),
    (
        "components::ButtonGroup",
        "Native group composition with shared selection and child styling",
    ),
    (
        "components::ButtonGroup::child",
        "Native group composition with shared selection and child styling",
    ),
    (
        "components::ButtonGroup::children",
        "Native group composition with shared selection and child styling",
    ),
    (
        "components::ButtonGroup::color",
        "Native group composition with shared selection and child styling",
    ),
    (
        "components::ButtonGroup::compact",
        "Native group composition with shared selection and child styling",
    ),
    (
        "components::ButtonGroup::layout",
        "Native group composition with shared selection and child styling",
    ),
    (
        "components::ButtonGroup::multiple",
        "Native group composition with shared selection and child styling",
    ),
    (
        "components::ButtonGroup::new",
        "Native group composition with shared selection and child styling",
    ),
    (
        "components::ButtonGroup::on_click",
        "Native group composition with shared selection and child styling",
    ),
    (
        "components::ButtonGroup::outline",
        "Native group composition with shared selection and child styling",
    ),
    (
        "components::ButtonGroup::size",
        "Native group composition with shared selection and child styling",
    ),
    (
        "components::ButtonGroup::variant",
        "Native group composition with shared selection and child styling",
    ),
    (
        "components::ButtonIcon",
        "Native icon element converted by Button::icon",
    ),
    (
        "components::ButtonIcon::new",
        "Native icon element converted by Button::icon",
    ),
    (
        "components::ButtonProps::field focus_policy",
        "Native keyboard and pointer focus policy",
    ),
    (
        "components::ButtonProps::field path",
        "ActionBus registration path supplied by the host",
    ),
    (
        "components::DropdownButton",
        "Split button with a native popup menu builder",
    ),
    (
        "components::DropdownButton::button",
        "Split button with a native popup menu builder",
    ),
    (
        "components::DropdownButton::color",
        "Split button with a native popup menu builder",
    ),
    (
        "components::DropdownButton::dropdown_menu",
        "Split button with a native popup menu builder",
    ),
    (
        "components::DropdownButton::dropdown_menu_with_anchor",
        "Split button with a native popup menu builder",
    ),
    (
        "components::DropdownButton::menu_accessibility_label",
        "Split button with a native popup menu builder",
    ),
    (
        "components::DropdownButton::new",
        "Split button with a native popup menu builder",
    ),
    (
        "components::DropdownButton::outline",
        "Split button with a native popup menu builder",
    ),
    (
        "components::DropdownButton::size",
        "Split button with a native popup menu builder",
    ),
    (
        "components::DropdownButton::variant",
        "Split button with a native popup menu builder",
    ),
    (
        "core::Root",
        "The window root is created by the host with the window, not by a document.",
    ),
    (
        "core::Root::extend_surface",
        "The window root is created by the host with the window, not by a document.",
    ),
    (
        "core::Root::new",
        "The window root is created by the host with the window, not by a document.",
    ),
    (
        "core::Root::plugin",
        "The window root is created by the host with the window, not by a document.",
    ),
    (
        "core::Root::read",
        "The window root is created by the host with the window, not by a document.",
    ),
    (
        "core::Root::register_plugin",
        "The window root is created by the host with the window, not by a document.",
    ),
    (
        "core::Root::update",
        "The window root is created by the host with the window, not by a document.",
    ),
    (
        "core::Root::view",
        "The window root is created by the host with the window, not by a document.",
    ),
    (
        "core::Popup",
        "Unstyled anchored layer; documents use the popover, menu and select controls built on it.",
    ),
    (
        "core::Popup::anchor",
        "Unstyled anchored layer; documents use the popover, menu and select controls built on it.",
    ),
    (
        "core::Popup::content",
        "Unstyled anchored layer; documents use the popover, menu and select controls built on it.",
    ),
    (
        "core::Popup::new",
        "Unstyled anchored layer; documents use the popover, menu and select controls built on it.",
    ),
    (
        "core::Popup::offset",
        "Unstyled anchored layer; documents use the popover, menu and select controls built on it.",
    ),
    (
        "core::Popup::on_position",
        "Unstyled anchored layer; documents use the popover, menu and select controls built on it.",
    ),
    (
        "core::Popup::resolved_corner",
        "Unstyled anchored layer; documents use the popover, menu and select controls built on it.",
    ),
    (
        "layout::ResizablePanel",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanel::fixed",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanel::size",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanel::size_range",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanel::visible",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanelGroup",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanelGroup::axis",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanelGroup::child",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanelGroup::children",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanelGroup::event Resized",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanelGroup::new",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanelGroup::on_resize",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanelGroup::size",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanelGroup::themed_handles",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanelGroup::with_handle_appearance",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizablePanelGroup::with_state",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::ResizableState::event Resized",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::Scrollable",
        "Native scroll wrapper for an existing GPUI element. Documents use ScrollArea.",
    ),
    (
        "layout::Scrollable::id",
        "Native scroll wrapper for an existing GPUI element. Documents use ScrollArea.",
    ),
    (
        "layout::Scrollable::scroll_bounce",
        "Native scroll wrapper for an existing GPUI element. Documents use ScrollArea.",
    ),
    (
        "layout::fn h_resizable",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::fn horizontal_scroll_area",
        "Native scroll wrapper for an existing GPUI element. Documents use ScrollArea.",
    ),
    (
        "layout::fn resizable_panel",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "layout::fn v_resizable",
        "Private panel implementation of Splitter, which owns document sizing and resize events.",
    ),
    (
        "timeline::PlotHandlesState::set_context_menu",
        "Native menu builder for a Rust host's plot handles.",
    ),
    (
        "timeline::PlotHandlesState::set_min_hit_diameter",
        "Pointer geometry for host-owned handles. Documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::set_snap",
        "Drag policy for host-owned handles. Documents have no plot-editing surface.",
    ),
    (
        "timeline::TracksView::cached_view",
        "Rust mount helper for a fixed-size cached GPUI view.",
    ),
    (
        "tree::TreeView::set_native_row_drag",
        "The Rust host supplies typed payloads and a destination renderer.",
    ),
    (
        "components::CanvasState::event PressCancel",
        "Canvas control for Rust hosts: pointer gestures and virtual items come from host code, not documents.",
    ),
    (
        "timeline::PlotHandlesState::event PressCancel",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "components::CanvasState::event Press",
        "Canvas control for Rust hosts: pointer gestures and virtual items come from host code, not documents.",
    ),
    (
        "timeline::PlotHandlesState::event AreaDrag",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event Click",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event Hover",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event Press",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::fine",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::set_fine",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::set_wheel_line_px",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "components::Popover::anchor_point",
        "Point anchor for host-positioned popovers (a plot handle's typed-value popover); documents anchor popovers to their trigger.",
    ),
    (
        "timeline::PlotHandlesState",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::anchor",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::cancel",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::canvas",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::drag",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event Begin",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event Cancel",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event ContextMenu",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event End",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event Focus",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event Move",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event Reset",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event Secondary",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event Step",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event TypeValue",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::event Wheel",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::focus",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::focus_ring",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::focused",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::handles",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::hovered",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::new",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::register",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::set_handles",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::set_plot",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "timeline::PlotHandlesState::set_size",
        "Plot handles over a host-owned PlotSurface: the host owns the values and writes them back per drag event; documents have no plot-editing surface.",
    ),
    (
        "flow-core::Edge::field color",
        "The native palette override is outside the DataUi flow graph schema.",
    ),
    (
        "flow-core::Edge::field stroke",
        "The native stroke pattern override is outside the DataUi flow graph schema.",
    ),
    (
        "components::SegmentedControl::doc",
        "Store-backed selection strip for Rust hosts (ids, a shared store, styles); documents use the `segmented-control` and `tabs` kinds with a `preset` and an index `value`.",
    ),
    (
        "components::SegmentedControl::store",
        "Store-backed selection strip for Rust hosts (ids, a shared store, styles); documents use the `segmented-control` and `tabs` kinds with a `preset` and an index `value`.",
    ),
    (
        "components::SegmentedControl::with_store",
        "Store-backed selection strip for Rust hosts (ids, a shared store, styles); documents use the `segmented-control` and `tabs` kinds with a `preset` and an index `value`.",
    ),
    (
        "components::SegmentedControl::selected_id",
        "Store-backed selection strip for Rust hosts (ids, a shared store, styles); documents use the `segmented-control` and `tabs` kinds with a `preset` and an index `value`.",
    ),
    (
        "components::SegmentedControl::set_selected_id",
        "Store-backed selection strip for Rust hosts (ids, a shared store, styles); documents use the `segmented-control` and `tabs` kinds with a `preset` and an index `value`.",
    ),
    (
        "components::SegmentedControl::selected_index",
        "Read side of the document `value`; documents bind the value, not a getter.",
    ),
    (
        "components::SegmentedControl::set_selected_index",
        "Host write behind the document `value` property.",
    ),
    (
        "components::SegmentedControl::style",
        "The style is the document `preset` property plus size, full-width and focusable; the whole struct is a Rust host override.",
    ),
    (
        "components::SegmentedControl::set_style",
        "The style is the document `preset` property plus size, full-width and focusable; the whole struct is a Rust host override.",
    ),
    (
        "components::SegmentedControl::update_style",
        "The style is the document `preset` property plus size, full-width and focusable; the whole struct is a Rust host override.",
    ),
    (
        "timeline::CurveView::segment_curve",
        "The host segment evaluator is a Rust trait object; documents use the built-in easing.",
    ),
    (
        "timeline::CurveView::set_segment_curve",
        "The host segment evaluator is a Rust trait object; documents use the built-in easing.",
    ),
    (
        "timeline::CurveView::value_at",
        "A Rust query of the evaluated curve; documents have no host evaluator to query.",
    ),
    (
        "timeline::DopeSheet::curve_lane",
        "A curve lane carries a Rust evaluator and value axis; it is a Rust host extension.",
    ),
    (
        "timeline::DopeSheet::add_foreground_layer",
        "A host plot layer is a Rust trait object; documents have no host painter.",
    ),
    (
        "timeline::DopeSheet::set_playhead_label",
        "The badge formatter is a Rust closure; documents use the sheet's time format.",
    ),
    (
        "timeline::DopeSheet::with_store_and_ruler",
        "A host-painted ruler is a Rust trait object; documents use the format's ruler.",
    ),
    (
        "timeline::DopeSheet::set_curve_lane",
        "A curve lane carries a Rust evaluator and value axis; it is a Rust host extension.",
    ),
    (
        "timeline::DopeSheet::set_default_curve_lane",
        "A curve lane carries a Rust evaluator and value axis; it is a Rust host extension.",
    ),
    (
        "timeline::DopeSheet::lane_view",
        "Returns the expanded lane's Rust view entity; documents address lanes by channel.",
    ),
    (
        "components::Text::id",
        "Names a turned text's accessibility label in Rust; documents use the node's own element id.",
    ),
    (
        "components::SegmentedControl::event Selected",
        "Documents receive it as the `change` event with the index.",
    ),
    (
        "components::SegmentedControl::event Closed",
        "Closing items edits the host's id-keyed store; documents have fixed items.",
    ),
    (
        "components::SegmentedControl::event Reselected",
        "Opt-in host signal (collapse a panel); nothing in the model changes.",
    ),
    (
        "components::SegmentedControl::reselect",
        "Opt-in host signal (collapse a panel); nothing in the model changes.",
    ),
    (
        "components::SegmentedControl::set_hidden",
        "Host layout control over id-keyed items; documents list only the items they show.",
    ),
    (
        "components::SegmentedControl::overflowed",
        "Layout readback of the last frame for Rust hosts.",
    ),
    (
        "components::SegmentedControl::focused_item",
        "Keyboard state readback for Rust hosts and tests.",
    ),
    (
        "components::SegmentedControl::focus_for_snapshot",
        "Golden-test hook (doc hidden).",
    ),
    (
        "components::ProgressRail::on_item_click",
        "Documents get it as the stepper kind's step-click event.",
    ),
    (
        "components::ProgressRail::rail_style",
        "Documents pick the preset by kind (stepper, activity-timeline).",
    ),
    (
        "components::ProgressRail::update_style",
        "Documents set the style fields as kind properties (focusable, bullet-size, line-width).",
    ),
    (
        "components::SegmentedControl::set_trailing",
        "A Rust render closure after the items; documents compose siblings instead.",
    ),
    (
        "commands::RibbonProps::field placement",
        "A document places its own ribbon, so DataUi ribbons are always slotted; overlay is for app roots.",
    ),
    (
        "components::fn knob_dial",
        "The painted dial of a knob, shared with the unbound-cost gate; documents use the knob.",
    ),
    (
        "ui::ControlSite::bind",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "ui::ControlSite::handle",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "timeline::Scope",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::channels",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::columns",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::event Frozen",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::frozen",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::new",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::options",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::register",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::set_frozen",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::set_options",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::set_range",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::set_trigger",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::set_window",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::toggle_frozen",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::trace_id",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Scope::trace_renders",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::ScopeOptions::field background",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::ScopeOptions::field channels",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::ScopeOptions::field divisions",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::ScopeOptions::field ink",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::ScopeOptions::field range",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::ScopeOptions::field surface",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::ScopeOptions::field trigger",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::ScopeOptions::field window",
        "Oscilloscope fed by the host per block through LiveRings of samples; documents cannot feed samples.",
    ),
    (
        "timeline::Spectrum",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::WaveformThumbnail",
        "A row preview of peaks the host decodes from an audio file; documents cannot supply peak data.",
    ),
    (
        "timeline::WaveformThumbnail::new",
        "Takes host-decoded peak pairs; documents cannot supply peak data.",
    ),
    (
        "timeline::WaveformThumbnail::color",
        "Styles a Rust-only row preview.",
    ),
    (
        "timeline::NoteThumbnail",
        "A row preview of notes the host reads from a MIDI clip; documents cannot supply note data.",
    ),
    (
        "timeline::NoteThumbnail::new",
        "Takes host-read notes; documents cannot supply note data.",
    ),
    (
        "timeline::NoteThumbnail::span",
        "Frames a Rust-only row preview.",
    ),
    (
        "timeline::NoteThumbnail::color",
        "Styles a Rust-only row preview.",
    ),
    (
        "timeline::SliceList",
        "Slice rows derived from host WaveformMarkers; documents cannot supply peaks or markers yet.",
    ),
    (
        "timeline::SliceList::event Activated",
        "Slice rows derived from host WaveformMarkers; documents cannot supply peaks or markers yet.",
    ),
    (
        "timeline::SliceList::new",
        "Slice rows derived from host WaveformMarkers; documents cannot supply peaks or markers yet.",
    ),
    (
        "timeline::SliceList::rows",
        "Slice rows derived from host WaveformMarkers; documents cannot supply peaks or markers yet.",
    ),
    (
        "timeline::SliceList::selected",
        "Slice rows derived from host WaveformMarkers; documents cannot supply peaks or markers yet.",
    ),
    (
        "timeline::SliceList::set_label",
        "Slice rows derived from host WaveformMarkers; documents cannot supply peaks or markers yet.",
    ),
    (
        "timeline::SliceList::set_markers",
        "Slice rows derived from host WaveformMarkers; documents cannot supply peaks or markers yet.",
    ),
    (
        "timeline::SliceList::set_selected",
        "Slice rows derived from host WaveformMarkers; documents cannot supply peaks or markers yet.",
    ),
    (
        "timeline::WaveformView",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::active_marker",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::axis",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::cancel_drag",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::event DragCancelled",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::event FadeChanged",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::event LoopCrossfadeChanged",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::event MarkerLocked",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::event MarkerMoved",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::event Seek",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::event SelectionChanged",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::event ViewChanged",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::fades",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::fit",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::is_dragging",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::markers",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::new",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::peaks",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::playhead",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::selection",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::set_active_marker",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::set_axis",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::set_fades",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::set_gain",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::set_markers",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::set_peaks",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::set_playhead",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::set_selection",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::set_show_rms",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::set_snap",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::snap",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::WaveformView::set_snap_targets",
        "Waveform editor over host-supplied peak mips (Arc<WaveformPeaks>); documents cannot supply peaks yet.",
    ),
    (
        "timeline::Spectrum::bins",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::Spectrum::event PeaksReset",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::Spectrum::new",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::Spectrum::options",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::Spectrum::readings",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::Spectrum::register",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::Spectrum::reset_peaks",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::Spectrum::set_options",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::Spectrum::set_peak_hold",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::Spectrum::set_range",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::Spectrum::set_sample_rate",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::Spectrum::set_smoothing",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::Spectrum::trace_id",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::Spectrum::trace_renders",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field background",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field ceiling_db",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field fill",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field floor_db",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field ink",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field labels",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field max_hz",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field min_hz",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field octave_fraction",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field peak_hold",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field peak_ink",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field sample_rate",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field smoothing",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field surface",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "timeline::SpectrumOptions::field ticks",
        "Spectrum analyser fed by the host per frame through a LiveRing of FFT magnitudes; documents cannot feed bins.",
    ),
    (
        "components::MeterBank::channel_states",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::options",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::lufs_readout",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field scale",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::bars_bounds",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::cell_bounds",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::cells",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::clipped",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::event ClipReset",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::level_cell",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::level_cells",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::is_empty",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::len",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::new",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::scale",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::scale_side",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::set_scale",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::LevelScale",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::LevelScale::marks",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::LevelScale::new",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::LevelScale::render_count",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::lufs_cell",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::level_bar",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::LevelBarOptions::field color",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field fill",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field from_end",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field latch_px",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field length",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field marker_px",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field max",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field min",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field orientation",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field secondary_inset",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field thickness",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field ticks",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field track_alpha",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field value_alpha",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field well",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::LevelBarOptions::field zones",
        "Level bar options built by the host for a LevelBar fed through a LiveCell<LevelReading>; documents cannot feed values (showcase entry pending (#253)).",
    ),
    (
        "components::MeterBank::register",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::reset_clip",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::event ClipLatched",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::hovered",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::is_animating",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::readout",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::readout_text",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterBank::set_readout",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field well",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::Paper::surface",
        "Rust builder taking a SurfaceKind; a document picks the surface through the card recipe.",
    ),
    (
        "components::MeterOptions::field ballistics",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field ceiling_db",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field channels",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field clip_color",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field floor_db",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field fill",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field length",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field lufs",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field mode",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field orientation",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field thickness",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field ticks",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::MeterOptions::field zones",
        "Real-time audio meter fed by the host per frame through LiveCell<MeterLevels>; documents cannot feed levels.",
    ),
    (
        "components::CanvasState::event Click",
        "Canvas control for Rust hosts: pointer gestures and virtual items come from host code, not documents.",
    ),
    (
        "components::CanvasState::event DragBegin",
        "Canvas control for Rust hosts: pointer gestures and virtual items come from host code, not documents.",
    ),
    (
        "components::CanvasState::event DragCancel",
        "Canvas control for Rust hosts: pointer gestures and virtual items come from host code, not documents.",
    ),
    (
        "components::CanvasState::event DragEnd",
        "Canvas control for Rust hosts: pointer gestures and virtual items come from host code, not documents.",
    ),
    (
        "components::CanvasState::event DragUpdate",
        "Canvas control for Rust hosts: pointer gestures and virtual items come from host code, not documents.",
    ),
    (
        "components::CanvasState::event FocusItem",
        "Canvas control for Rust hosts: pointer gestures and virtual items come from host code, not documents.",
    ),
    (
        "components::CanvasState::event Hover",
        "Canvas control for Rust hosts: pointer gestures and virtual items come from host code, not documents.",
    ),
    (
        "components::CanvasState::event HoverMove",
        "Canvas control for Rust hosts: pointer gestures and virtual items come from host code, not documents.",
    ),
    (
        "components::Strip",
        "Strip for Rust hosts: items are host elements with focus handles and callbacks or bus control ids.",
    ),
    (
        "components::Strip::align",
        "Strip for Rust hosts: items are host elements with focus handles and callbacks or bus control ids.",
    ),
    (
        "components::Strip::item",
        "Strip for Rust hosts: items are host elements with focus handles and callbacks or bus control ids.",
    ),
    (
        "components::Strip::items",
        "Strip for Rust hosts: items are host elements with focus handles and callbacks or bus control ids.",
    ),
    (
        "components::Strip::layout",
        "Strip for Rust hosts: items are host elements with focus handles and callbacks or bus control ids.",
    ),
    (
        "components::Strip::new",
        "Strip for Rust hosts: items are host elements with focus handles and callbacks or bus control ids.",
    ),
    (
        "components::Strip::orientation",
        "Strip for Rust hosts: items are host elements with focus handles and callbacks or bus control ids.",
    ),
    (
        "components::Strip::overflow",
        "Strip for Rust hosts: items are host elements with focus handles and callbacks or bus control ids.",
    ),
    (
        "components::Strip::size",
        "Strip for Rust hosts: items are host elements with focus handles and callbacks or bus control ids.",
    ),
    (
        "components::Strip::spacing",
        "Strip for Rust hosts: items are host elements with focus handles and callbacks or bus control ids.",
    ),
    (
        "inputs::ChipGroup::set_orientation",
        "Host-side orientation setter: the document node is horizontal only (showcase entry pending (#248)).",
    ),
    (
        "inputs::RangeSlider::set_orientation",
        "Host-side orientation setter: the document node is horizontal only (showcase entry pending (#248)).",
    ),
    (
        "components::fn more_button",
        "Overflow toolbar row for Rust hosts: items are host elements and callbacks or bus control ids.",
    ),
    (
        "components::SegmentedControl::is_enabled",
        "Host-side SegmentedControl item API (icon segments, per-segment disabled, no selection); the segmented-control node takes text items and an index.",
    ),
    (
        "components::SegmentedControl::set_item_disabled",
        "Host-side SegmentedControl item API (icon segments, per-segment disabled, no selection); the segmented-control node takes text items and an index.",
    ),
    (
        "components::SegmentedControl::control_id",
        "Host-side SegmentedControl API (bus registration, overflow mode, measurement); documents use the segmented-control node.",
    ),
    (
        "components::SegmentedControl::min_width",
        "Host-side SegmentedControl API (bus registration, overflow mode, measurement); documents use the segmented-control node.",
    ),
    (
        "components::SegmentedControl::natural_width",
        "Host-side SegmentedControl API (bus registration, overflow mode, measurement); documents use the segmented-control node.",
    ),
    (
        "components::SegmentedControl::perform",
        "Host-side SegmentedControl API (bus registration, overflow mode, measurement); documents use the segmented-control node.",
    ),
    (
        "components::SegmentedControl::register",
        "Host-side SegmentedControl API (bus registration, overflow mode, measurement); documents use the segmented-control node.",
    ),
    (
        "components::SegmentedControl::register_later",
        "Host-side SegmentedControl API (bus registration, overflow mode, measurement); documents use the segmented-control node.",
    ),
    (
        "components::PopupMenu::section_style",
        "Per-menu section label style for Rust hosts; documents style sections through the theme.",
    ),
    (
        "flow::FlowState::move_nodes",
        "Rust host and control-bus API for node moves; documents move nodes through the bound graph value.",
    ),
    (
        "flow::FlowState::perform",
        "Rust host and control-bus API for node moves; documents move nodes through the bound graph value.",
    ),
    (
        "flow::FlowState::register",
        "Rust host and control-bus API for node moves; documents move nodes through the bound graph value.",
    ),
    (
        "state::Bound",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::BoundList",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::BoundList::id",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::BoundList::mode",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::BoundList::mounted",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::BoundList::row_height",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::BoundView",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::BoundView::bindings",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::BoundView::renders",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::ListView",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::ListView::renders",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::ListView::rows",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::RowView",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::RowView::renders",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::fn bound",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::fn bound_at",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "state::fn bound_list",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "ui::ControlSite",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "ui::fn control_site",
        "Rust store binding generated by `ui!` (provisional); documents bind through DataUi slots.",
    ),
    (
        "commands::CommandRibbon::when_open",
        "Host layout helper that adds the bar only while open; documents use the `open` prop.",
    ),
    (
        "commands::RibbonState::set_leader",
        "The leader is a host keyboard setting, like a keymap entry, not a document property.",
    ),
    (
        "commands::RibbonState::window_id",
        "Read-only window identity for hosts with several windows.",
    ),
    (
        "commands::RibbonState::activate",
        "Activates an entry by index for pointer hosts; documents use chord keys.",
    ),
    (
        "commands::RibbonState::back",
        "Navigation step driven by Backspace or the Parent button, not a document property.",
    ),
    (
        "commands::RibbonState::root",
        "Navigation step driven by Escape or the Root button, not a document property.",
    ),
    (
        "commands::RibbonState::press",
        "Feeds one chord key; keyboard input, not a document property.",
    ),
    (
        "commands::RibbonState::submit",
        "Fills the prompted parameter; prompt input, not a document property.",
    ),
    (
        "commands::RibbonState::breadcrumbs",
        "Read-only navigation state for hosts and tests.",
    ),
    (
        "commands::RibbonState::depth",
        "Read-only navigation state for hosts and tests.",
    ),
    (
        "commands::RibbonState::message",
        "Read-only refusal text for hosts and tests.",
    ),
    (
        "commands::RibbonState::prompting",
        "Read-only prompt state for hosts and tests.",
    ),
    (
        "commands::RibbonState::model",
        "The compiled layout is built by the host from its registry.",
    ),
    (
        "commands::RibbonState::set_model",
        "The compiled layout is built by the host from its registry.",
    ),
    (
        "components::Popover::track_focus",
        "A caller supplies a native FocusHandle. Document triggers use the component default.",
    ),
    (
        "components::Tooltip::action",
        "A native GPUI action supplies its shortcut. The explicit key-binding string is the declarative equivalent.",
    ),
    (
        "components::PopupMenu::action_context",
        "A native FocusHandle controls how Rust actions dispatch. Documents receive select IDs.",
    ),
    (
        "components::PopupMenu::is_empty",
        "Read-only menu state query for native callers.",
    ),
    (
        "layout::ScrollState::event ScrollChange",
        "Rust-only virtualisation block (#242): a Rust event a ScrollSync entity emits to subscribed panes; no document kind.",
    ),
    (
        "layout::Overview",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::Overview::content",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::Overview::new",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::Overview::on_zoom",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::Overview::orientation",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualGrid",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualGrid::cell",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualGrid::frozen",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualGrid::key",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualGrid::new",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualGrid::overscan",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualGrid::probe",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualGrid::revision",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualList",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualList::item",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualList::key",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualList::new",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualList::orientation",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualList::overscan",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualList::probe",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::VirtualList::revision",
        "Rust-only virtualisation block (#242): it takes Rust item builders and a shared ScrollSync entity; no document kind.",
    ),
    (
        "layout::PaintView",
        "Rust-only compositing block (#241): it holds a Rust painter and is placed by a host view; no document kind.",
    ),
    (
        "layout::PaintView::bounds",
        "Rust-only compositing block (#241): it holds a Rust painter and is placed by a host view; no document kind.",
    ),
    (
        "layout::PaintView::new",
        "Rust-only compositing block (#241): it holds a Rust painter and is placed by a host view; no document kind.",
    ),
    (
        "layout::PaintView::painter",
        "Rust-only compositing block (#241): it holds a Rust painter and is placed by a host view; no document kind.",
    ),
    (
        "layout::PaintView::update",
        "Rust-only compositing block (#241): it holds a Rust painter and is placed by a host view; no document kind.",
    ),
    (
        "components::MeterBank::keyed",
        "Rust-only meter bank keys (#241): track ids address meters and resize the bank in place from Rust; documents use the bus reset_clip action.",
    ),
    (
        "components::MeterBank::keys",
        "Rust-only meter bank keys (#241): track ids address meters and resize the bank in place from Rust; documents use the bus reset_clip action.",
    ),
    (
        "components::MeterBank::set_cells",
        "Rust-only meter bank keys (#241): track ids address meters and resize the bank in place from Rust; documents use the bus reset_clip action.",
    ),
    (
        "components::CachedCanvas",
        "Rust-only paint block (#240): items are host-built Sketches keyed by id and painted from a retained cache; no document kind.",
    ),
    (
        "components::CachedCanvas::new",
        "Rust-only paint block (#240): items are host-built Sketches keyed by id and painted from a retained cache; no document kind.",
    ),
    (
        "components::Mark::world_bounds",
        "Rust-only paint block (#240): items are host-built Sketches keyed by id and painted from a retained cache; no document kind.",
    ),
    (
        "layout::Layers",
        "Rust-only layer stack (#225): its slots take views and elements and its input routing is driven through LayersState; no document kind yet.",
    ),
    (
        "layout::Layers::content",
        "Rust-only layer stack (#225): its slots take views and elements and its input routing is driven through LayersState; no document kind yet.",
    ),
    (
        "layout::Layers::new",
        "Rust-only layer stack (#225): its slots take views and elements and its input routing is driven through LayersState; no document kind yet.",
    ),
    (
        "layout::Layers::overlay",
        "Rust-only layer stack (#225): its slots take views and elements and its input routing is driven through LayersState; no document kind yet.",
    ),
    (
        "layout::Layers::slot",
        "Rust-only layer stack (#225): its slots take views and elements and its input routing is driven through LayersState; no document kind yet.",
    ),
    (
        "layout::Layers::underlay",
        "Rust-only layer stack (#225): its slots take views and elements and its input routing is driven through LayersState; no document kind yet.",
    ),
    (
        "layout::LayersState::event ActiveChanged",
        "Rust-only layer stack (#225): its slots take views and elements and its input routing is driven through LayersState; no document kind yet.",
    ),
    (
        "layout::fn live_view",
        "Rust-only live-value reader (#244): a PaintView over a LiveCell written from any thread, including the audio thread; live values are not document state and have no document kind.",
    ),
    (
        "layout::fn pulse_view",
        "Rust-only live-value reader (#244): a PaintView over a LivePulse written from any thread; live values are not document state and have no document kind.",
    ),
    (
        "layout::AppShellState::toggle_navbar",
        "Imperative toggle of local state. Documents drive navbar-collapsed.",
    ),
    (
        "layout::AppShellState::toggle_aside",
        "Imperative toggle of local state. Documents drive aside-collapsed.",
    ),
    (
        "overlays::DrawerPanel::footer",
        "Arbitrary elements under the scrolling body. Documents give a title and a message.",
    ),
    (
        "overlays::Modal::alert",
        "Accessible role for a modal whose content the Rust host writes itself.",
    ),
    (
        "overlays::OverlayHost::close_all",
        "Cross-document window operation. Documents toggle each owned modal request.",
    ),
    (
        "overlays::OverlayHost::entity",
        "Window-local native state handle used by Rust hosts.",
    ),
    (
        "overlays::OverlayHost::register_context",
        "Requires a native Modal factory. Documents open previously registered factories by context ID.",
    ),
    (
        "overlays::OverlayHost::remove_context",
        "Host-side inverse of registering a native context builder.",
    ),
    (
        "overlays::OverlayHost::stack",
        "Read-only query of the entire native overlay stack.",
    ),
    (
        "overlays::OverlayHost::toasts",
        "Read-only query of the entire native notification queue.",
    ),
    (
        "layout::Grid::layout",
        "Pure placement query for Rust. Documents configure placement records.",
    ),
    (
        "layout::Col::span_at",
        "Pure breakpoint resolution query. Documents configure spans.",
    ),
    (
        "layout::Col::offset_at",
        "Pure breakpoint resolution query. Documents configure offsets.",
    ),
    (
        "components::Spoiler::id",
        "Rust element identity. Documents key the native entity with node identity.",
    ),
    (
        "components::Spoiler::toggle",
        "Imperative inversion of the current value. Documents bind expanded or invoke the native action.",
    ),
    (
        "components::CopyButton::copied",
        "Read-only native copy confirmation.",
    ),
    (
        "components::CopyButton::copy",
        "Imperative clipboard write. Documents use the native action and copy event.",
    ),
    (
        "overlays::SpotlightState::open_at",
        "Anchors the panel as a non-modal popover from Rust; documents mount the same panel inline.",
    ),
    (
        "overlays::SpotlightState::close_anchored",
        "Closes the anchored popover opened from Rust. The inline document panel has nothing to close.",
    ),
    (
        "overlays::SpotlightState::set_availability",
        "Live per-row patch of an open palette from Rust (command availability changing several times a second); documents set `disabled` and `tooltip` on their actions.",
    ),
    (
        "overlays::SpotlightState::set_checked",
        "Live per-row patch of an open palette's toggle state from Rust (an app mode changing); documents set `checked` on their actions.",
    ),
    (
        "commands::RegistryState::event AvailabilityChanged",
        "Rust-side signal from the command registry so open palettes repaint one row; the registry is host state, not a document surface.",
    ),
    (
        "commands::RegistryState::event CheckedChanged",
        "Rust-side signal from the command registry so open palettes repaint one toggle row; the registry is host state, not a document surface.",
    ),
    (
        "overlays::SpotlightState::anchor",
        "Read-only popover position for Rust hosts.",
    ),
    (
        "overlays::Spotlight::anchored",
        "Rust host layer for the anchored popover; documents mount the panel inline.",
    ),
    (
        "overlays::Spotlight::inline",
        "Rust preset equal to Spotlight::new; documents mount the panel inline.",
    ),
    (
        "overlays::Spotlight::overlay",
        "Rust placeholder for the window overlay drawn by the overlay host; documents mount the panel inline.",
    ),
    (
        "overlays::Spotlight::presentation",
        "Rust presentation choice (overlay, inline, anchored); documents mount the panel inline.",
    ),
    (
        "overlays::SpotlightState::open",
        "Opens the palette in the host window's overlay stack with focus restore. Documents mount the same panel inline.",
    ),
    (
        "overlays::SpotlightState::close",
        "Closes the window overlay opened from Rust. The inline document panel has no overlay to close.",
    ),
    (
        "overlays::SpotlightState::toggle",
        "Toggles the window overlay opened from Rust. The inline document panel has no overlay to toggle.",
    ),
    (
        "overlays::SpotlightState::is_open",
        "Read-only overlay state for Rust hosts.",
    ),
    (
        "overlays::SpotlightState::transition",
        "Overlay open/close animation. The inline document panel does not animate in.",
    ),
    (
        "overlays::SpotlightState::event Opened",
        "Overlay lifecycle event; the inline document panel is never opened as an overlay.",
    ),
    (
        "overlays::SpotlightState::event Closed",
        "Overlay lifecycle event; the inline document panel is never opened as an overlay.",
    ),
    (
        "overlays::SpotlightState::filter",
        "Takes a native ranking closure. Documents use the built-in fuzzy filter.",
    ),
    (
        "overlays::SpotlightState::load",
        "Takes a native future. Documents supply actions and loading directly.",
    ),
    (
        "overlays::SpotlightState::input",
        "Native InputState handle for Rust focus management.",
    ),
    (
        "overlays::SpotlightState::model",
        "Read-only access to the pure row model for Rust tests and hosts.",
    ),
    (
        "overlays::SpotlightState::selected_action",
        "Read-only query. Documents receive selection-change.",
    ),
    (
        "dnd::SortableBoard::is_dragging",
        "Read-only drag state query for native callers.",
    ),
    (
        "dnd::BoardDragOverlay::is_pointer_dragging",
        "Read-only pointer drag state of the native drag surface.",
    ),
    (
        "inputs::Picker::shown_month_for_test",
        "Test hook reporting the month the calendar shows.",
    ),
    (
        "inputs::Picker::time_focus_for_test",
        "Test hook exposing the time fields' focus handles.",
    ),
    (
        "inputs::Picker::times_for_test",
        "Test hook reporting the times the time fields show.",
    ),
    (
        "inputs::Picker::cursor",
        "Read-only keyboard day cursor. Documents receive change.",
    ),
    (
        "inputs::Picker::props",
        "Read-only access to the applied native props.",
    ),
    (
        "calendar::Calendar::event_block_renderer",
        "Takes a native element closure. Documents show each item's title, time, color and icon.",
    ),
    (
        "calendar::Calendar::month_chip_renderer",
        "Takes a native element closure. Documents show each item's title, time, color and icon.",
    ),
    (
        "timeline::EventTimelineState::item_content",
        "Takes a native element closure. Documents show each event's label, content and tags.",
    ),
    (
        "timeline::EventTimelineState::selected",
        "Read-only selection query. Documents receive select.",
    ),
    (
        "overlays::NotificationCenter::event DesktopEvent",
        "Platform notification daemon replies for the application process. Documents show in-window toasts through toast-tray.",
    ),
    (
        "tray::TrayOptions::field badge_color",
        "Process-wide system tray icon registered with the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayOptions::field double_click",
        "Process-wide system tray icon registered with the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayOptions::field icon",
        "Process-wide system tray icon registered with the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayOptions::field id",
        "Process-wide system tray icon registered with the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayOptions::field menu",
        "Process-wide system tray icon registered with the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayOptions::field title",
        "Process-wide system tray icon registered with the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayOptions::field tooltip_body",
        "Process-wide system tray icon registered with the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayOptions::field tooltip_title",
        "Process-wide system tray icon registered with the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayService::event Click",
        "Process-wide system tray icon events from the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayService::event DoubleClick",
        "Process-wide system tray icon events from the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayService::event Error",
        "Process-wide system tray icon events from the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayService::event HostAvailable",
        "Process-wide system tray icon events from the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayService::event MenuItem",
        "Process-wide system tray icon events from the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayService::event MiddleClick",
        "Process-wide system tray icon events from the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayService::event Ready",
        "Process-wide system tray icon events from the desktop shell, not content of a document view.",
    ),
    (
        "tray::TrayService::event Scroll",
        "Process-wide system tray icon events from the desktop shell, not content of a document view.",
    ),
    (
        "windows::NotificationCard",
        "Content of a desktop notification window, mounted by the notification stack outside any document.",
    ),
    (
        "windows::NotificationCard::height",
        "Content of a desktop notification window, mounted by the notification stack outside any document.",
    ),
    (
        "windows::NotificationCard::new",
        "Content of a desktop notification window, mounted by the notification stack outside any document.",
    ),
    (
        "windows::NotificationCard::on_action",
        "Content of a desktop notification window, mounted by the notification stack outside any document.",
    ),
    (
        "windows::NotificationCard::on_click",
        "Content of a desktop notification window, mounted by the notification stack outside any document.",
    ),
    (
        "windows::NotificationCard::on_close",
        "Content of a desktop notification window, mounted by the notification stack outside any document.",
    ),
    (
        "windows::NotificationCard::test_id",
        "Content of a desktop notification window, mounted by the notification stack outside any document.",
    ),
    (
        "windows::NotificationStack::event WindowNotificationEvent",
        "Events of the application's desktop notification windows, outside any document.",
    ),
    (
        "windows::StackView",
        "Root view of a desktop notification window, outside any document.",
    ),
    (
        "devtools::DevtoolsPanel",
        "Feature-gated diagnostics for the application's own window and instrumented view registry.",
    ),
    (
        "devtools::DevtoolsRoot",
        "Window host infrastructure that mounts diagnostic content around an application view.",
    ),
    (
        "goldens::ComparePanel",
        "Golden review tool (a dogfood application, not a document widget): detachable compare panel of the review window.",
    ),
    (
        "goldens::ListPanel",
        "Golden review tool (a dogfood application, not a document widget): golden list and verdict panel of the review window.",
    ),
    (
        "goldens::ListPanel::reason_focus",
        "Golden review tool (a dogfood application, not a document widget): focus handle of the reason field, for keyboard-only review.",
    ),
    (
        "goldens::ReviewApp",
        "Golden review tool (a dogfood application, not a document widget): root view of the review window.",
    ),
    (
        "goldens::ReviewApp::commands",
        "Golden review tool (a dogfood application, not a document widget): the window's command registry (shortcuts and Spotlight).",
    ),
    (
        "goldens::ReviewApp::compare",
        "Golden review tool (a dogfood application, not a document widget): the dockable compare panel's pop-out and dock-back commands.",
    ),
    (
        "goldens::ReviewApp::list",
        "Golden review tool (a dogfood application, not a document widget): the list panel entity.",
    ),
    (
        "goldens::ReviewApp::new",
        "Golden review tool (a dogfood application, not a document widget): constructs the review window over a review store.",
    ),
    (
        "goldens::ReviewApp::ribbon",
        "Golden review tool (a dogfood application, not a document widget): the window's command ribbon.",
    ),
    (
        "goldens::ReviewApp::store",
        "Golden review tool (a dogfood application, not a document widget): the review store that holds all state.",
    ),
    (
        "markdown::MarkdownState::reveal_heading",
        "Host command that takes a parsed Heading returned by the Rust view state.",
    ),
    (
        "mermaid::Host::request_redraw",
        "The document renderer responds to source and theme changes automatically.",
    ),
    (
        "mermaid::MermaidViewState::fit",
        "Native viewport action available from the diagram controls and double click.",
    ),
    (
        "mermaid::MermaidViewState::reset_zoom",
        "Native viewport action available from the diagram controls.",
    ),
    (
        "mermaid::MermaidViewState::zoom_in",
        "Native zoom action exposed by the diagram controls.",
    ),
    (
        "mermaid::MermaidViewState::zoom_out",
        "Native zoom action exposed by the diagram controls.",
    ),
    (
        "ui::BoundNode",
        "An internal view allocated for a document node that reads a binding.",
    ),
    (
        "ui::DataUi",
        "The Rust host owns a complete compiled document and its application logic.",
    ),
    (
        "ui::DataUi::events_handled",
        "Read-only host event counter for instrumentation.",
    ),
    (
        "ui::DataUi::from_template",
        "Rust constructor for a host that compiles or shares a template before mounting it.",
    ),
    (
        "ui::DataUi::handle",
        "Returns the Rust integration handle for patching a mounted document.",
    ),
    (
        "ui::DataUi::host_renders",
        "Read-only host render counter for instrumentation.",
    ),
    (
        "ui::DataUi::new",
        "Rust constructor joining document, application registry and application logic.",
    ),
    (
        "ui::DataUi::node_renders",
        "Read-only node render counter for instrumentation.",
    ),
    (
        "ui::DataUi::register",
        "Rust host registration on the action bus; document events become control actions.",
    ),
    (
        "ui::DataUi::set_document",
        "Rust hot-reload operation that swaps the document mounted by an existing host.",
    ),
    (
        "ui::DataUi::slot_value",
        "Read the desired data through a document binding.",
    ),
    (
        "ui::DataUi::stale_events",
        "Read-only host counter for events rejected across document generations.",
    ),
    (
        "ui::DataUi::template",
        "Returns the Rust host's compiled and shared template.",
    ),
    (
        "components::AvatarGroup::id",
        "Set the document node id to identify the group.",
    ),
    (
        "components::Burger::id",
        "Set the document node id to identify the navigation toggle.",
    ),
    (
        "components::Burger::toggle",
        "Interaction command. Documents supply the value and receive a change event.",
    ),
    (
        "inputs::ChipGroup::selected",
        "Read the current selection from the value binding.",
    ),
    (
        "inputs::ChipGroup::toggle",
        "Host-side action. Document users drive the value binding or click a chip.",
    ),
    (
        "inputs::PasswordStrength::strength",
        "The meter derives this read-only score from its password.",
    ),
    (
        "markdown::MarkdownView::state",
        "A document supplies source data. An application-owned MarkdownState entity is a Rust API.",
    ),
    (
        "markdown::MarkdownState::append",
        "Streaming producers append to the bound source string, which updates the native view.",
    ),
    (
        "markdown::MarkdownState::context_menu",
        "Returns the native host menu assembled for the current text selection.",
    ),
    (
        "markdown::MarkdownState::document",
        "Returns the retained parsed document to Rust callers integrating analysis.",
    ),
    (
        "markdown::MarkdownState::extensions",
        "Returns the fixed parser extension set used by the viewer.",
    ),
    (
        "markdown::MarkdownState::headings",
        "Read-only extraction from the retained Markdown source.",
    ),
    (
        "markdown::MarkdownState::shown_len",
        "Returns the internal display buffer length for streaming instrumentation.",
    ),
    (
        "markdown::MarkdownState::stats",
        "Read-only renderer instrumentation.",
    ),
    (
        "markdown::MarkdownState::text",
        "Returns the internal native text entity for Rust hosts.",
    ),
    (
        "mermaid::MermaidView::state",
        "The document owns keyed state and supplies diagram source through a property.",
    ),
    (
        "mermaid::MermaidView::create_state",
        "Allocates an application-owned entity for callers building a view in Rust.",
    ),
    (
        "mermaid::MermaidViewState::status",
        "Read-only status of the asynchronous diagram renderer.",
    ),
    (
        "mermaid::MermaidViewState::has_preview",
        "Reports an internal distinction between the raster preview and the final diagram.",
    ),
    (
        "mermaid::MermaidViewState::image",
        "Returns the native image object from the last successful render.",
    ),
    (
        "mermaid::MermaidViewState::svg",
        "Read-only export of the last successful render.",
    ),
    (
        "mermaid::MermaidViewState::viewport",
        "Returns the current viewport for Rust hosts that build a separate toolbar.",
    ),
    (
        "timeline::GanttView::axis",
        "Returns the native viewport axis computed by the schedule view.",
    ),
    (
        "timeline::GanttView::schedule",
        "Returns the derived schedule or graph errors for Rust hosts.",
    ),
    (
        "timeline::GanttView::is_locked",
        "Read the controlled locked ids from the document input.",
    ),
    (
        "timeline::GanttView::grab",
        "Native hit testing converts pointer coordinates into an editing gesture.",
    ),
    (
        "timeline::GanttView::press",
        "Starts an input gesture from native pointer coordinates.",
    ),
    (
        "timeline::GanttView::drag_to",
        "Continues an active input gesture from native pointer coordinates.",
    ),
    (
        "timeline::GanttView::release",
        "Finishes the active native input gesture.",
    ),
    (
        "timeline::GanttView::nudge",
        "An imperative keyboard action. Documents supply key-step and task input.",
    ),
    (
        "timeline::GanttView::reschedule",
        "A Rust edit command. Update task inputs to drive scheduling and bind the reschedule event to receive user edits.",
    ),
    (
        "timeline::GanttView::resize_edge",
        "A Rust edit command. Update task duration directly or bind the resize event to receive user edits.",
    ),
    (
        "timeline::DopeSheet::axis",
        "Returns the native viewport axis. Documents supply the initial length and time format.",
    ),
    (
        "timeline::DopeSheet::model",
        "Returns the Rust view model and derived row and selection state.",
    ),
    (
        "timeline::DopeSheet::select_all",
        "Native editor command. The selection-change event exposes updates to application logic.",
    ),
    (
        "timeline::DopeSheet::delete_selected",
        "Native editor command. Documents supply channel keyframes and receive change events.",
    ),
    (
        "timeline::DopeSheet::duplicate_selected",
        "Native editor command. Documents supply channel keyframes and receive change events.",
    ),
    (
        "timeline::DopeSheet::nudge",
        "Native editor command. Documents can bind the changed channel keys.",
    ),
    (
        "timeline::DopeSheet::press",
        "Starts a native pointer gesture against one rendered row.",
    ),
    (
        "timeline::DopeSheet::press_with",
        "Starts a native pointer gesture with a selection mode.",
    ),
    (
        "timeline::DopeSheet::drag_to",
        "Continues the active native input gesture.",
    ),
    (
        "timeline::DopeSheet::release",
        "Finishes the active native input gesture.",
    ),
    (
        "timeline::DopeSheet::set_content_handler",
        "Native extension hook: a Rust trait object hears pointer gestures over the rows first.",
    ),
    (
        "timeline::CurveView::set_curve",
        "Host write for an embedding view; documents bind the curves prop.",
    ),
    (
        "timeline::CurveView::set_view",
        "Host write for an embedding view (a dope sheet lane).",
    ),
    (
        "timeline::CurveView::event Released",
        "Ends a drag for an embedding view; documents receive change.",
    ),
    (
        "timeline::DopeSheet::with_store",
        "Store-backed constructor for Rust hosts; documents construct from props.",
    ),
    (
        "timeline::DopeSheet::register",
        "Registers the sheet on the action bus; a Rust host concern.",
    ),
    (
        "timeline::DopeSheet::control_id",
        "Bus identity for Rust hosts.",
    ),
    (
        "timeline::DopeSheet::store",
        "Store state for Rust hosts; documents pass channels as a prop.",
    ),
    (
        "timeline::DopeSheet::doc",
        "Store state for Rust hosts; documents pass channels as a prop.",
    ),
    (
        "timeline::DopeSheet::perform",
        "Applies a typed action for Rust hosts and bus clients.",
    ),
    (
        "timeline::DopeSheet::selected_keys",
        "Read-only selection for Rust hosts; documents receive selection-change.",
    ),
    (
        "timeline::DopeSheet::set_row_header",
        "Hosts build native controls for a visible channel header.",
    ),
    (
        "timeline::DopeSheet::set_row_overlay",
        "Hosts supply native row elements and live telemetry entities.",
    ),
    (
        "timeline::DopeSheet::set_key_edit_locked",
        "A Rust host protects its source-driven channel independently of the document's user lock.",
    ),
    (
        "timeline::DopeSheet::set_value_formatter",
        "A value formatter trait implementation is application-owned Rust code.",
    ),
    (
        "timeline::DopeSheet::set_expanded",
        "The rendered channel header expands curve lanes.",
    ),
    (
        "timeline::DopeSheet::set_show_segments",
        "A Rust host display option; documents always show segments.",
    ),
    (
        "timeline::DopeSheet::seek",
        "The rendered ruler handles seeking; documents set the playhead prop.",
    ),
    (
        "timeline::DopeSheet::playhead",
        "Read-only playhead for Rust hosts; documents set the playhead prop.",
    ),
    (
        "timeline::DopeSheet::cursor_row",
        "Read-only keyboard cursor for Rust hosts.",
    ),
    (
        "timeline::DopeSheet::event Seek",
        "Rust hosts observe seeks; documents set the playhead prop.",
    ),
    (
        "timeline::DopeSheet::set_view",
        "A Rust host pans and zooms the native view; documents supply the length.",
    ),
    (
        "timeline::DopeSheet::scroll_to_time",
        "A Rust host pans the native view to a time.",
    ),
    (
        "timeline::DopeSheet::visible_range",
        "Read-only view range for Rust hosts syncing rulers and minimaps.",
    ),
    (
        "timeline::DopeSheet::event ViewChanged",
        "Rust hosts observe user navigation to sync rulers and minimaps; documents own no view.",
    ),
    (
        "timeline::DopeSheet::set_time_scrollbar",
        "A Rust host display option for the native view.",
    ),
    (
        "timeline::DopeSheet::time_scrollbar",
        "Read-only display option for Rust hosts.",
    ),
    (
        "timeline::DopeSheet::set_row_scrollbar",
        "A Rust host display option for the native view.",
    ),
    (
        "timeline::DopeSheet::row_scrollbar",
        "Read-only display option for Rust hosts.",
    ),
    (
        "timeline::DopeSheet::set_time_extent",
        "A Rust host sets the range its time scrollbar spans (the song or clip).",
    ),
    (
        "timeline::DopeSheet::time_extent",
        "Read-only scrollbar extent for Rust hosts.",
    ),
    (
        "timeline::TracksView::visible_range",
        "Read-only view range for Rust hosts syncing rulers and minimaps.",
    ),
    (
        "timeline::TracksView::set_visible_range",
        "A Rust host pans and zooms the native view; documents supply the length.",
    ),
    (
        "timeline::TracksView::event ViewChanged",
        "Rust hosts observe user navigation to sync rulers and minimaps; documents own no view.",
    ),
    (
        "timeline::TracksView::set_time_scrollbar",
        "A Rust host display option for the native view.",
    ),
    (
        "timeline::TracksView::time_scrollbar",
        "Read-only display option for Rust hosts.",
    ),
    (
        "timeline::TracksView::set_row_scroll_padding",
        "A native host reserves empty drop space below its last row.",
    ),
    (
        "timeline::TracksView::row_scroll_padding",
        "A Rust host reads back the reserved drop space.",
    ),
    (
        "timeline::TracksView::set_row_scrollbar",
        "A Rust host display option for the native view.",
    ),
    (
        "timeline::TracksView::row_scrollbar",
        "Read-only display option for Rust hosts.",
    ),
    (
        "timeline::TracksView::set_time_extent",
        "A Rust host sets the range its time scrollbar spans (the song).",
    ),
    (
        "timeline::TracksView::time_extent",
        "Read-only scrollbar extent for Rust hosts.",
    ),
    (
        "timeline::RangeScrollbar",
        "The native scrollbar inside the timeline views; it reports ranges to Rust callbacks.",
    ),
    (
        "timeline::RangeScrollbar::new",
        "The native scrollbar takes a Rust-held state.",
    ),
    (
        "timeline::RangeScrollbar::content",
        "Native scrollbar geometry supplied by its Rust owner.",
    ),
    (
        "timeline::RangeScrollbar::view",
        "Native scrollbar geometry supplied by its Rust owner.",
    ),
    (
        "timeline::RangeScrollbar::zoomable",
        "Native scrollbar option set by its Rust owner.",
    ),
    (
        "timeline::RangeScrollbar::style",
        "A Rust style override; documents take the theme.",
    ),
    (
        "timeline::RangeScrollbar::on_change",
        "A Rust callback the owning view writes its range from.",
    ),
    (
        "timeline::RangeScrollbar::notify",
        "Names the Rust view to re-render; no document meaning.",
    ),
    (
        "timeline::DopeSheet::set_follow_playhead",
        "A Rust host display option tied to its transport.",
    ),
    (
        "timeline::DopeSheet::follow_playhead",
        "Read-only display option for Rust hosts.",
    ),
    (
        "timeline::DopeSheet::scroll_to_row",
        "A Rust host request that reveals a channel row; no document state.",
    ),
    (
        "timeline::DopeSheet::focus_channel",
        "A Rust host request that reveals and focuses a channel row.",
    ),
    (
        "timeline::DopeSheet::set_time_bounds",
        "Host write for a Rust host's clip range; documents set the length.",
    ),
    (
        "timeline::DopeSheet::time_bounds",
        "Read-only clip range for Rust hosts.",
    ),
    (
        "timeline::DopeSheet::set_out_of_bounds_shade",
        "A Rust host display option for its time bounds.",
    ),
    (
        "timeline::DopeSheet::offset",
        "Read-only scroll offset for Rust host overlays.",
    ),
    (
        "timeline::DopeSheet::set_offset",
        "Rust host row scroll for its own pan gestures.",
    ),
    (
        "timeline::DopeSheet::row_rect",
        "Read-only row geometry for Rust host overlays.",
    ),
    (
        "timeline::DopeSheet::set_modifiers",
        "A Rust host input option; documents use the default gestures.",
    ),
    (
        "timeline::DopeSheet::modifiers",
        "Read-only input option for Rust hosts.",
    ),
    (
        "timeline::DopeSheet::set_key_map",
        "A Rust host input option; documents use the default key map.",
    ),
    (
        "timeline::DopeSheet::key_map",
        "Read-only input option for Rust hosts.",
    ),
    (
        "timeline::DopeSheet::set_transform_box",
        "A Rust host display option; documents always show the transform box.",
    ),
    (
        "timeline::DopeSheet::selected_segments",
        "Read-only segment selection for Rust hosts; documents receive selection-change.",
    ),
    (
        "timeline::DopeSheet::hovered",
        "Read-only pointer state for Rust hosts.",
    ),
    (
        "timeline::DopeSheet::copy_selected",
        "A Rust host clipboard command; the rendered key map copies.",
    ),
    (
        "timeline::DopeSheet::paste",
        "A Rust host clipboard command; the rendered key map pastes.",
    ),
    (
        "timeline::DopeSheet::event KeysScaled",
        "Rust hosts observe scales; documents receive channel changes.",
    ),
    (
        "timeline::DopeSheet::event KeysPasted",
        "Rust hosts observe pastes; documents receive channel changes.",
    ),
    (
        "timeline::DopeSheet::event SegmentClicked",
        "Rust hosts observe segment clicks; documents receive selection-change.",
    ),
    (
        "timeline::BarCurveView::draw_to",
        "Native pointer gesture. Documents supply bar values and receive indexed changes.",
    ),
    (
        "timeline::BarCurveView::focused_bar",
        "Keyboard editing state for Rust hosts; documents receive indexed changes.",
    ),
    (
        "timeline::BarCurveView::key",
        "Native keyboard input (navigation and nudges); documents receive indexed changes.",
    ),
    (
        "timeline::BarCurveView::set_focused_bar",
        "Keyboard editing state for Rust hosts; documents receive indexed changes.",
    ),
    (
        "timeline::BarCurveView::release",
        "Finishes the active native input gesture.",
    ),
    (
        "timeline::CurveView::axis",
        "Returns the current viewport axis. The document supplies time-start and time-end.",
    ),
    (
        "timeline::CurveView::range",
        "Returns the current viewport range. The document supplies minimum and maximum.",
    ),
    (
        "timeline::CurveView::insert_at",
        "Imperative editor command that interpolates a new key. Documents supply the desired key data.",
    ),
    (
        "timeline::CurveView::remove_selected",
        "Imperative editor command. A document can replace its curve key list.",
    ),
    (
        "timeline::CurveView::split_segment",
        "Imperative edit preserving curve continuity. A document supplies complete keys and handles.",
    ),
    (
        "timeline::CurveView::remove_segment",
        "Imperative edit. A document can replace its curve key list.",
    ),
    (
        "timeline::CurveView::press",
        "Begins a native pointer gesture from editor coordinates.",
    ),
    (
        "timeline::CurveView::drag_to",
        "Continues the native pointer gesture.",
    ),
    (
        "timeline::CurveView::release",
        "Finishes the native pointer gesture.",
    ),
    (
        "tree::TreeView::forget_removed",
        "The data owner reports permanent deletion. DataUi reconciles removals when it replaces document rows.",
    ),
    (
        "tree::TreeView::expand_loaded",
        "An imperative batch command. Documents name the desired expanded row ids.",
    ),
    (
        "tree::TreeView::collapse_all",
        "An imperative command. Setting expanded to an empty list closes every row.",
    ),
    (
        "inputs::Dropzone::disabled",
        "Read-only accessor for the disabled property.",
    ),
    (
        "inputs::Dropzone::receive",
        "Host-side delivery of native paths. Document users receive accept or reject events from the drop surface.",
    ),
    (
        "inputs::RangeSlider::values",
        "Read current bounds through the value binding.",
    ),
    (
        "inputs::RangeSlider::set",
        "Drive either thumb through the value pair.",
    ),
    (
        "inputs::TagsInput::input_for_test",
        "Test-only native editor reference.",
    ),
    (
        "inputs::TagsInput::tags",
        "Read the current list through the value binding.",
    ),
    (
        "inputs::TagsInput::add",
        "Update the value list or use the input.",
    ),
    (
        "inputs::TagsInput::remove",
        "Update the value list or use the remove control.",
    ),
    (
        "layout::ScrollArea::track_scroll",
        "Host-owned native scroll handle. DataUi keeps scroll state by node identity.",
    ),
    (
        "layout::SimpleGrid::container_width",
        "Host-owned measurement entity. DataUi uses its grid's measured width.",
    ),
    (
        "layout::SimpleGrid::cols_at",
        "Read-only evaluation of column count at a supplied width.",
    ),
    (
        "layout::SimpleGrid::spacing_at",
        "Read-only evaluation of spacing at a supplied width.",
    ),
    (
        "layout::SimpleGrid::vertical_spacing_at",
        "Read-only evaluation of row spacing at a supplied width.",
    ),
    (
        "flamegraph::FlameGraph::is_loading",
        "Read-only state of the background indexing job.",
    ),
    (
        "flamegraph::FlameGraph::load_failure",
        "Read-only issue detail shown by the widget.",
    ),
    (
        "flamegraph::FlameGraph::full_plot_height",
        "Computed geometry for Rust hosts.",
    ),
    (
        "flamegraph::FlameGraph::reset",
        "The graph provides an interactive viewport reset command.",
    ),
    (
        "timeline::TracksView::add_layer",
        "A native plot-layer trait implementation is application-owned Rust code.",
    ),
    (
        "timeline::BarCurveView::add_layer",
        "A native plot-layer trait implementation is application-owned Rust code.",
    ),
    (
        "timeline::CurveView::add_layer",
        "A native plot-layer trait implementation is application-owned Rust code.",
    ),
    (
        "timeline::DopeSheet::add_layer",
        "A native plot-layer trait implementation is application-owned Rust code.",
    ),
    (
        "timeline::GanttView::add_layer",
        "A native plot-layer trait implementation is application-owned Rust code.",
    ),
    (
        "components::ViewportState::event Changed",
        "View state (#245): viewport changes for Rust surfaces; not document state.",
    ),
    (
        "timeline::DopeSheet::body_origin",
        "Hit-test geometry for Rust callers (#239).",
    ),
    (
        "timeline::CurveView::set_transform",
        "Shared ViewTransform from the one Viewport (#245), for Rust callers.",
    ),
    (
        "timeline::CurveView::transform",
        "Shared ViewTransform from the one Viewport (#245), for Rust callers.",
    ),
    (
        "timeline::DopeCurves::set_transform",
        "Shared ViewTransform from the one Viewport (#245), for Rust callers.",
    ),
    (
        "timeline::DopeCurves::transform",
        "Shared ViewTransform from the one Viewport (#245), for Rust callers.",
    ),
    (
        "timeline::DopeSheet::set_transform",
        "Shared ViewTransform from the one Viewport (#245), for Rust callers.",
    ),
    (
        "timeline::DopeSheet::transform",
        "Shared ViewTransform from the one Viewport (#245), for Rust callers.",
    ),
    (
        "timeline::TracksView::set_transform",
        "Shared ViewTransform from the one Viewport (#245), for Rust callers.",
    ),
    (
        "timeline::TracksView::transform",
        "Shared ViewTransform from the one Viewport (#245), for Rust callers.",
    ),
    (
        "timeline::WaveformView::set_transform",
        "Shared ViewTransform from the one Viewport (#245), for Rust callers.",
    ),
    (
        "timeline::WaveformView::transform",
        "Shared ViewTransform from the one Viewport (#245), for Rust callers.",
    ),
    (
        "timeline::TracksView::axis",
        "Computed axis geometry for Rust callers.",
    ),
    (
        "timeline::TracksView::drag_to",
        "The rendered clip handles pointer dragging.",
    ),
    (
        "timeline::TracksView::grab",
        "The view computes its own hit target during input.",
    ),
    (
        "timeline::TracksView::is_locked",
        "The clip record supplies its lock state.",
    ),
    (
        "timeline::TracksView::nudge",
        "The timeline provides its own keyboard and pointer editing.",
    ),
    (
        "timeline::TracksView::press",
        "The rendered clip handles pointer interaction.",
    ),
    (
        "timeline::TracksView::release",
        "The rendered clip handles pointer interaction.",
    ),
    (
        "timeline::TracksView::cancel_drag",
        "The rendered view ends its own drags.",
    ),
    (
        "timeline::TracksView::control_id",
        "Bus identity for Rust hosts; documents drive the view through its props.",
    ),
    (
        "timeline::TracksView::drag_resize_to",
        "The rendered row edge handles pointer resizing.",
    ),
    (
        "timeline::TracksView::press_resize",
        "The rendered row edge handles pointer resizing.",
    ),
    (
        "timeline::TracksView::event ContextMenu",
        "Rust hosts open their own popup at this window position; the timeline document adapter exposes no clip menu.",
    ),
    (
        "timeline::TracksView::event ClipsTransferred",
        "Only with set_cross_track_drag, a Rust host policy; documents keep clips on their tracks.",
    ),
    (
        "timeline::TracksView::event EmptyDoubleClick",
        "Rust hosts add the clip in their own document; the timeline document adapter has no clip insertion.",
    ),
    (
        "timeline::TracksView::event SelectionChanged",
        "Rust hosts observe it; documents bind the selected prop.",
    ),
    (
        "timeline::TracksView::event TrackResized",
        "Track heights are store state for Rust hosts; documents do not set heights yet.",
    ),
    (
        "timeline::TracksView::fit",
        "Documents refit through the length prop.",
    ),
    (
        "timeline::TracksView::layout",
        "Computed row geometry for Rust callers.",
    ),
    (
        "timeline::TracksView::model",
        "Store state for Rust hosts; documents pass tracks as a prop.",
    ),
    (
        "timeline::TracksView::store",
        "Store state for Rust hosts; documents pass tracks as a prop.",
    ),
    (
        "timeline::TracksView::with_store",
        "Store-backed constructor for Rust hosts; documents construct from props.",
    ),
    (
        "timeline::TracksView::perform",
        "Applies a typed action for Rust hosts and bus clients.",
    ),
    (
        "timeline::TracksView::register",
        "Registers the view on the action bus; a Rust host concern.",
    ),
    (
        "timeline::TracksView::scroll_y",
        "Read-only row scroll for Rust hosts.",
    ),
    (
        "timeline::TracksView::set_scroll_y",
        "The rendered view scrolls its own rows.",
    ),
    (
        "timeline::TracksView::set_meter",
        "Rust host meter map (an app's tempo/meter map) for a musical snap grid.",
    ),
    (
        "timeline::TracksView::set_select_modifiers",
        "Rust host choice of the selection modifiers.",
    ),
    (
        "timeline::TracksView::select_modifiers",
        "Reads the Rust host selection modifiers.",
    ),
    (
        "datagrid::GridOptions::field select_modifiers",
        "Rust host choice of the selection modifiers.",
    ),
    (
        "dnd::SortableBoard::select_click",
        "Rust hosts drive a modified card click like the pointer would.",
    ),
    (
        "dnd::SortableBoard::selected",
        "Reads the selected card ids.",
    ),
    (
        "dnd::SortableBoard::set_select_modifiers",
        "Rust host choice of the selection modifiers.",
    ),
    (
        "timeline::TimeRuler::set_meter",
        "Rust host meter map (an app's tempo/meter map) for a musical snap grid.",
    ),
    (
        "timeline::TimeRuler::set_snap",
        "Rust host snap policy for loop, locator and seek drags.",
    ),
    (
        "timeline::TimeRuler::snap",
        "Reads the Rust host snap policy.",
    ),
    (
        "timeline::TimeRuler::snap_time",
        "Rust hosts snap their own times like a drag would.",
    ),
    (
        "timeline::TracksView::snap",
        "Reads the Rust host snap policy.",
    ),
    (
        "timeline::TracksView::drag_preview_action",
        "Read-only drag preview for Rust host overlays.",
    ),
    (
        "timeline::TimeRuler",
        "A native ruler mounted against a host-owned store and time axis.",
    ),
    (
        "timeline::TimeRuler::new",
        "Constructs the editor with a shared ruler store.",
    ),
    (
        "timeline::TimeRuler::event RulerEvent",
        "Native source-tagged notifications for applied store edits.",
    ),
    (
        "timeline::TimeRuler::register",
        "Registers window-scoped action bus paths for the range and locators.",
    ),
    (
        "timeline::TimeRuler::set_axis",
        "Synchronizes a native editor viewport.",
    ),
    (
        "timeline::TimeRuler::set_selection",
        "Supplies the host time selection for the loop shortcut.",
    ),
    (
        "timeline::TimeRuler::active_locator",
        "Read-only native accessor for the locator a host menu acts on.",
    ),
    (
        "timeline::TimeRuler::event LocatorEvent",
        "Native source-tagged locator context-menu and double-click notifications.",
    ),
    (
        "timeline::TimeRuler::hovered_locator",
        "Read-only native accessor for the locator under the pointer.",
    ),
    (
        "timeline::TimeRuler::loop_toggle",
        "Read-only native accessor for the loop toggle option.",
    ),
    (
        "timeline::TimeRuler::set_active_locator",
        "Window-free host write of the active locator.",
    ),
    (
        "timeline::TimeRuler::set_bounds",
        "Window-free silent host write of the store's time bounds; bus clients send set_bounds.",
    ),
    (
        "timeline::TimeRuler::set_loop_toggle",
        "Native option showing the pointer loop toggle.",
    ),
    (
        "timeline::TimeRuler::store",
        "Read-only accessor for the host-owned ruler store.",
    ),
    (
        "timeline::TracksView::set_ghost_style",
        "Native host callback styling the cross-track drag ghost.",
    ),
    (
        "timeline::TracksView::set_time_rulers",
        "Mounts a stack of shared native ruler rows.",
    ),
    (
        "timeline::DopeSheet::set_key_painter",
        "Rust host paint hook for custom key shapes.",
    ),
    (
        "timeline::DopeSheet::set_row_painter",
        "Rust host paint hook for per-row content behind the keys.",
    ),
    (
        "timeline::TimeRuler::event TimeSelectionEvent",
        "Native source-tagged notifications for time selection edits.",
    ),
    (
        "timeline::TimeRuler::playhead_cell",
        "The live playhead cell a Rust host writes during playback.",
    ),
    (
        "timeline::TimeRuler::selection",
        "Reads the host time selection.",
    ),
    (
        "timeline::DopeCurves::playhead",
        "Reads the live playhead; a document reads the control's value.",
    ),
    (
        "timeline::DopeCurves::playhead_cell",
        "The live playhead cell a Rust host writes during playback.",
    ),
    (
        "timeline::DopeCurves::set_playhead_cell",
        "Shares one live playhead cell across editors and rulers.",
    ),
    (
        "timeline::DopeSheet::playhead_cell",
        "The live playhead cell a Rust host writes during playback.",
    ),
    (
        "timeline::DopeSheet::set_playhead_cell",
        "Shares one live playhead cell across editors and rulers.",
    ),
    (
        "timeline::TracksView::add_live_layer",
        "A live layer is a Rust painter; documents have no host painter.",
    ),
    (
        "timeline::TracksView::playhead_cell",
        "The live playhead cell a Rust host writes during playback.",
    ),
    (
        "timeline::TracksView::set_playhead_cell",
        "Shares one live playhead cell across editors and rulers.",
    ),
    (
        "timeline::TracksView::set_row_playheads",
        "Live cells a Rust host writes, one clock per row.",
    ),
    (
        "timeline::WaveformView::playhead_cell",
        "The live playhead cell a Rust host writes during playback.",
    ),
    (
        "timeline::WaveformView::set_playhead_cell",
        "Shares one live playhead cell across editors and rulers.",
    ),
    (
        "timeline::TimeRuler::set_playhead_cell",
        "Shares one live playhead cell across ruler rows and content views.",
    ),
    (
        "timeline::TimeRuler::set_style",
        "Rust host choice of a ruler row's layers (sections, loop, bars).",
    ),
    (
        "timeline::TimeRuler::set_transform",
        "Synchronizes a ruler row with the shared viewport transform.",
    ),
    (
        "timeline::TimeRuler::style",
        "Reads the ruler row's layers.",
    ),
    (
        "timeline::TimeRuler::transform",
        "Reads the ruler row's time window as a transform.",
    ),
    (
        "timeline::TracksView::hovered_zone",
        "Reads the host clip zone under the pointer.",
    ),
    (
        "timeline::TracksView::set_clip_zones",
        "Rust host grab zones inside clips (fades, gain, repeat).",
    ),
    (
        "timeline::TracksView::set_drag_slop",
        "Rust host override of the theme's drag slop.",
    ),
    (
        "timeline::TracksView::set_edge_grab",
        "Rust host trim zone width.",
    ),
    (
        "timeline::TracksView::set_overlap_policy",
        "Rust host choice of clamping or running over clips (trim under).",
    ),
    (
        "timeline::TracksView::overlap_policy",
        "Reads the overlap policy.",
    ),
    (
        "timeline::TracksView::overlap_preview",
        "Read-only overlap preview for Rust host overlays.",
    ),
    (
        "timeline::TracksView::event OverlapEdit",
        "Native notification handing an overlapping edit to the host to trim under.",
    ),
    (
        "timeline::TracksView::set_lane_painter",
        "Rust host paint hook for per-row lanes behind clips.",
    ),
    (
        "timeline::TracksView::select_many",
        "Window-free host write of a selection of stable clip keys.",
    ),
    (
        "timeline::TracksView::selected_clips",
        "Read-only native iterator over selected stable clip keys.",
    ),
    (
        "timeline::TracksView::selection_style",
        "Read-only effective style for Rust hosts.",
    ),
    (
        "timeline::TracksView::set_selection_style",
        "Theme-derived by default; an override is application Rust code.",
    ),
    (
        "timeline::TracksView::set_clip_painter",
        "A clip painter trait implementation is application-owned Rust code.",
    ),
    (
        "timeline::TracksView::set_clip_content_handler",
        "A clip content handler trait implementation is application-owned Rust code.",
    ),
    (
        "timeline::TracksView::set_cross_track_drag",
        "Cross-track drags are application Rust policy; documents keep clips on their tracks.",
    ),
    (
        "timeline::DopeSheet::cancel_drag",
        "Cancelling a live pointer gesture is Rust host policy (Escape is built in).",
    ),
    (
        "timeline::DopeSheet::is_dragging",
        "Read-only gesture state for Rust hosts.",
    ),
    (
        "timeline::TracksView::trim_preview",
        "A live drag-preview query for Rust hosts.",
    ),
    (
        "timeline::TracksView::transfer_preview",
        "Read-only gesture state for Rust hosts.",
    ),
    (
        "timeline::TracksView::set_snap_targets",
        "Host snap targets come from the application's own document (edges, markers, playhead).",
    ),
    (
        "timeline::TracksView::snap_targets",
        "Read-only snap configuration for Rust hosts.",
    ),
    (
        "timeline::TracksView::drag_snapped",
        "Read-only gesture state for Rust hosts.",
    ),
    (
        "timeline::TracksView::drag_across",
        "A test and scripting driver for the pointer's clip drag; the rendered body drives it.",
    ),
    (
        "timeline::TracksView::set_drop_filter",
        "A drop filter closure is application-owned Rust policy, like set_cross_track_drag.",
    ),
    (
        "timeline::TracksView::refused_drop",
        "Read-only gesture state for Rust hosts.",
    ),
    (
        "timeline::TracksView::set_external_drop",
        "Typed drag payloads and their accept and drop closures are application-owned Rust code.",
    ),
    (
        "timeline::TracksView::clear_external_drop",
        "Removes the Rust host's external drop closures.",
    ),
    (
        "timeline::TracksView::external_drop_preview",
        "Read-only gesture state for Rust hosts.",
    ),
    (
        "timeline::TracksView::external_drop_at",
        "A window-position query for Rust hosts.",
    ),
    (
        "tree::TreeView::row_drag",
        "Typed drag payload closures are application-owned Rust code.",
    ),
    (
        "tree::TreeView::set_row_drag",
        "Typed drag payload closures are application-owned Rust code.",
    ),
    (
        "tree::TreeView::clear_row_drag",
        "Removes the Rust host's row drag closure.",
    ),
    (
        "tree::TreeView::row_drag_status",
        "Live ghost status shared with Rust drop targets.",
    ),
    (
        "tree::TreeView::set_fill_height",
        "Sizing a live view to its Rust host's panel; documents lay out their own height.",
    ),
    (
        "tree::TreeView::set_viewport_height",
        "Sizing a live view from Rust host code; documents lay out their own height.",
    ),
    (
        "tree::TreeView::viewport_height",
        "A measured-height query for Rust hosts.",
    ),
    (
        "tree::TreeView::set_filter",
        "A row predicate closure is application-owned Rust code; documents filter their rows.",
    ),
    (
        "tree::TreeView::event CursorMoved",
        "Previewing the row under the keyboard cursor is Rust host policy.",
    ),
    (
        "tree::TreeView::event RowHovered",
        "Previewing (auditioning) the row under the pointer is Rust host policy.",
    ),
    (
        "tree::TreeView::hovered",
        "A pointer-hover query for Rust hosts.",
    ),
    (
        "tree::TreeView::cursor",
        "A keyboard-cursor query for Rust hosts.",
    ),
    (
        "tree::TreeView::event Activated",
        "Opening a row is Rust host policy; documents react to the selection.",
    ),
    (
        "tree::TreeView::event Secondary",
        "The secondary row action is Rust host policy; documents react to the selection.",
    ),
    (
        "tree::TreeView::event ContextMenu",
        "Rust hosts open their own popup at this window position; the tree document adapter exposes no row menu.",
    ),
    (
        "tree::TreeView::has_filter",
        "Read-only state of the Rust host filter.",
    ),
    (
        "timeline::TracksView::content_captured",
        "Read-only gesture state of the Rust content handler.",
    ),
    (
        "timeline::TracksView::hit_test",
        "Window-coordinate geometry query for Rust hosts.",
    ),
    (
        "timeline::TracksView::body_bounds",
        "Window-coordinate geometry query for Rust hosts.",
    ),
    (
        "timeline::TracksView::row_bounds",
        "Window-coordinate geometry query for Rust hosts.",
    ),
    (
        "timeline::TracksView::clip_bounds",
        "Window-coordinate geometry query for Rust hosts.",
    ),
    (
        "timeline::TracksView::header_hidden",
        "Read-only state of the header prop for Rust hosts.",
    ),
    (
        "timeline::TracksView::set_header",
        "A custom header renderer is application-owned Rust code.",
    ),
    (
        "timeline::TracksView::set_resizable_tracks",
        "Track heights are store state for Rust hosts; documents do not resize tracks yet.",
    ),
    (
        "timeline::TracksView::track_height",
        "Read-only store state for Rust hosts.",
    ),
    (
        "dnd::SortableBoard::drag_overlay",
        "A Rust host can mount an explicit overlay entity. Document boards mount their own drag layer.",
    ),
    (
        "dnd::SortableBoard::lists",
        "Read ordered card ids from the reorder event.",
    ),
    (
        "charts::ChartOptions::field data_table",
        "Only native hosts can provide an alternate presentation of the chart values",
    ),
    (
        "charts::ChartView::canvas_paint_count",
        "Diagnostic counter for native tests.",
    ),
    (
        "charts::ChartView::hovered",
        "Read-only state of the interactive pointer.",
    ),
    (
        "charts::ChartView::replace",
        "Accepts an application-owned prepared buffer. A document changes layers, axes, or labels.",
    ),
    (
        "charts::ChartView::scene_build_count",
        "Diagnostic counter for native tests.",
    ),
    (
        "charts::ChartView::series_visible",
        "Read the current state through series-visibility events.",
    ),
    (
        "charts::ChartView::toggle_series",
        "The interactive legend controls visibility.",
    ),
    (
        "charts::ChartView::viewport",
        "Read the current bounds through viewport-change events.",
    ),
    (
        "devtools::fn root",
        "Window-root instrumentation is installed by the application.",
    ),
    (
        "ui::fn cached",
        "Internal ui! cache helper. The document host owns its render cache.",
    ),
    (
        "ui::fn keyed",
        "Internal ui! repeater helper. DataUi uses the document key field.",
    ),
    (
        "chat::MessageView",
        "Private history row type controlled by the chat adapter.",
    ),
    (
        "chat::ChatState::cancel_edit",
        "Native composer command performed via its Cancel control.",
    ),
    (
        "chat::ChatState::composer",
        "Native composer entity owned by ChatState.",
    ),
    (
        "chat::ChatState::edit_last_user",
        "Native chat command performed on the last user message.",
    ),
    (
        "chat::ChatState::is_streaming",
        "Read-only state with a document streaming-message binding.",
    ),
    (
        "chat::ChatState::jump_to_latest",
        "Interactive scroll command owned by the chat view.",
    ),
    (
        "chat::ChatState::message",
        "Read provider-owned messages through the messages binding.",
    ),
    (
        "chat::ChatState::message_count",
        "Read the current transcript length from the messages binding.",
    ),
    (
        "chat::ChatState::stop",
        "Native Stop control sends the stop event.",
    ),
    (
        "chat::ChatState::submit",
        "Native Send control sends the submit event.",
    ),
    (
        "chat::Composer::input",
        "Native textarea entity. The document drives the draft string.",
    ),
    (
        "chat::Composer::is_busy",
        "Read-only native state derived from streaming-message.",
    ),
    (
        "flow::FlowState::cancel_layout",
        "Host-side layout task cancellation.",
    ),
    (
        "flow::FlowState::connection_validator",
        "A Rust callback is required for custom validation; use the declarative connection policy for structural constraints.",
    ),
    (
        "flow::FlowState::node_bounds",
        "Read-only native screen geometry recorded during paint.",
    ),
    (
        "flow::FlowState::port_anchor",
        "Read-only native screen geometry recorded during paint.",
    ),
    (
        "flow::FlowViewport::node_bounds",
        "Read-only native screen geometry recorded during paint.",
    ),
    (
        "flow::FlowViewport::port_anchor",
        "Read-only native screen geometry recorded during paint.",
    ),
    (
        "flow::FlowViewport::event AnchorsMoved",
        "A once-per-frame paint notification for native overlays; documents have no screen geometry.",
    ),
    (
        "flow::FlowState::edge_at",
        "Native edge picking uses a window pointer position and the painted canvas clip.",
    ),
    (
        "flow::FlowViewport::edge_at",
        "Native edge picking uses a window pointer position and the painted canvas clip.",
    ),
    (
        "flow::FlowState::edge_centerline_at",
        "Native overlays use painted window geometry and the picked edge's centerline.",
    ),
    (
        "flow::FlowViewport::edge_centerline_at",
        "Native overlays use painted window geometry and the picked edge's centerline.",
    ),
    (
        "flow::FlowState::edge_centerline_is_current",
        "Validate whether a native overlay still matches the painted canvas and route.",
    ),
    (
        "flow::FlowViewport::edge_centerline_is_current",
        "Validate whether a native overlay still matches the painted canvas and route.",
    ),
    (
        "flow::FlowState::edge_route_anchor",
        "Read a displayed world-space port anchor for a host routing job.",
    ),
    (
        "flow::FlowViewport::edge_route_anchor",
        "Read a displayed world-space port anchor for a host routing job.",
    ),
    (
        "flow::FlowState::node_world_bounds",
        "Read displayed node geometry including the current host and drag preview offsets.",
    ),
    (
        "flow::FlowViewport::node_world_bounds",
        "Read displayed node geometry including the current host and drag preview offsets.",
    ),
    (
        "flow::FlowState::edge_route_revision",
        "Capture an opaque canvas revision for publishing a background routing result.",
    ),
    (
        "flow::FlowViewport::edge_route_revision",
        "Capture an opaque canvas revision for publishing a background routing result.",
    ),
    (
        "flow::FlowState::enable_edge_routing",
        "Opt the native viewport into display-based edge picking and routing notifications.",
    ),
    (
        "flow::FlowViewport::enable_edge_routing",
        "Opt the native viewport into display-based edge picking and routing notifications.",
    ),
    (
        "flow::FlowState::update_edge_routes",
        "Publish host-computed geometry against a native canvas revision outside document history.",
    ),
    (
        "flow::FlowViewport::update_edge_routes",
        "Publish host-computed geometry against a native canvas revision outside document history.",
    ),
    (
        "flow::FlowViewport::event EdgeRouteGeometryChanged",
        "Notify the native routing host when it needs fresh geometry for a background job.",
    ),
    (
        "components::fn marker",
        "A paint block (marker glyph element) for native widgets; documents use the controls that draw markers.",
    ),
    (
        "flow::FlowOptions::field dimmed_node_opacity",
        "Native styling of nodes faded by host emphasis; documents keep the default.",
    ),
    (
        "flow::FlowState::node_emphasis",
        "Read-only native view state (which nodes are faded).",
    ),
    (
        "flow::FlowState::set_node_emphasis",
        "Native view state set from host hover logic each frame; not a document or bus property.",
    ),
    (
        "flow::FlowViewport::node_emphasis",
        "Read-only native view state on the canvas leaf.",
    ),
    (
        "flow::FlowViewport::set_node_emphasis",
        "Native view state on the canvas leaf; not a document or bus property.",
    ),
    (
        "flow::FlowOptions::field ghost_node_opacity",
        "Native styling of host ghost nodes; documents keep the default.",
    ),
    (
        "flow::FlowViewport::set_ghost_nodes",
        "Transient host view state (drag and paste previews); not a document or bus property.",
    ),
    (
        "flow::FlowViewport::ghost_nodes",
        "Read-only transient host view state on the canvas leaf.",
    ),
    (
        "flow::fn node_card",
        "A presentation block (a node card for any node) for native widgets; documents use the Flow control.",
    ),
    (
        "flow::FlowState::set_live_tooltips",
        "Rust closures returning live readouts; not expressible in a document.",
    ),
    (
        "flow::FlowViewport::set_live_tooltips",
        "Rust closures returning live readouts on the canvas leaf; not expressible in a document.",
    ),
    (
        "flow::FlowOptions::field overview_card_height",
        "A native level-of-detail threshold for large fitted graphs; documents keep the default.",
    ),
    (
        "flow::FlowOptions::field grid",
        "Native grid styling (colour, step, dot size); documents keep the background choice.",
    ),
    (
        "flow::FlowState::can_undo",
        "Read-only native history state.",
    ),
    (
        "flow::FlowState::set_selection",
        "Native selection by id for hosts that sync another view; documents select with the bus select action.",
    ),
    (
        "flow::FlowViewport::set_selection",
        "Native selection by id on the canvas leaf; documents select with the bus select action.",
    ),
    (
        "flow::FlowState::preview",
        "Read-only native view of the host's transient preview.",
    ),
    (
        "flow::FlowState::set_preview",
        "Native transient preview (GraphPatch) during a host drag; it never edits the document, so documents have nothing to bind.",
    ),
    (
        "flow::FlowViewport::preview",
        "Read-only native view of the host's transient preview.",
    ),
    (
        "flow::FlowViewport::set_preview",
        "Native transient preview on the canvas leaf; it never edits the document.",
    ),
    (
        "flow::FlowState::edit",
        "Native API for undoable edits; documents receive the changed graph through change.",
    ),
    (
        "flow::FlowState::fit",
        "The user can fit the graph through the native viewport controls.",
    ),
    (
        "flow::FlowState::gesture_entity",
        "Internal native pointer gesture layer.",
    ),
    (
        "flow::FlowState::last_error",
        "The renderer reports errors through the error event.",
    ),
    (
        "flow::FlowState::node_renderer",
        "Application-owned custom view factory. The document renders the default node content.",
    ),
    (
        "flow::FlowState::paint_timings",
        "Instrumentation for native rendering tests.",
    ),
    (
        "flow::FlowState::redo",
        "Native undo history can be redone through viewport keyboard shortcuts.",
    ),
    (
        "flow::FlowState::selected_edges",
        "Receive selected edge IDs through selection-change.",
    ),
    (
        "flow::FlowState::selected_nodes",
        "Receive selected node IDs through selection-change.",
    ),
    (
        "flow::FlowState::size",
        "Computed viewport geometry for the Rust host.",
    ),
    (
        "flow::FlowState::undo",
        "Native history can be undone through viewport keyboard shortcuts.",
    ),
    (
        "flow::FlowState::viewport",
        "The viewport-change event carries camera values.",
    ),
    (
        "flow::FlowState::viewport_entity",
        "Internal native viewport entity.",
    ),
    (
        "flow::FlowState::visible_counts",
        "Instrumentation for native rendering tests.",
    ),
    (
        "flow::FlowViewport::connection_validator",
        "A Rust callback is required for custom validation; use the declarative connection policy for structural constraints.",
    ),
    (
        "flow::FlowViewport::edit",
        "Native API for undoable edits; documents receive the changed graph through change.",
    ),
    (
        "flow::FlowViewport::fit",
        "The user can fit the graph through the native viewport controls.",
    ),
    (
        "flow::FlowViewport::last_error",
        "The renderer reports errors through the error event.",
    ),
    (
        "flow::FlowViewport::node_renderer",
        "Application-owned custom view factory. The document renders the default node content.",
    ),
    (
        "flow::FlowViewport::paint_timings",
        "Instrumentation for native rendering tests.",
    ),
    (
        "flow::FlowViewport::redo",
        "Native undo history can be redone through viewport keyboard shortcuts.",
    ),
    (
        "flow::FlowViewport::selected_edges",
        "Receive selected edge IDs through selection-change.",
    ),
    (
        "flow::FlowViewport::selected_nodes",
        "Receive selected node IDs through selection-change.",
    ),
    (
        "flow::FlowViewport::undo",
        "Native history can be undone through viewport keyboard shortcuts.",
    ),
    (
        "flow::FlowViewport::viewport",
        "The viewport-change event carries camera values.",
    ),
    (
        "flow::FlowViewport::visible_counts",
        "Instrumentation for native rendering tests.",
    ),
    (
        "flow::FlowGesture",
        "Native pointer gesture layer mounted by the flow canvas.",
    ),
    (
        "sheet::SheetState::with_engine",
        "A Rust FormulaEngine trait object replaces the built-in engine. Documents use the built-in formulas.",
    ),
    (
        "sheet::SheetState::model",
        "Read-only model query for native callers. Documents receive changed cells through edit.",
    ),
    (
        "sheet::SheetState::calculation",
        "Read-only query for the finished background calculation, for native callers. Documents receive changed cells through edit.",
    ),
    (
        "dnd::DockDragOverlay",
        "Native drag surface mounted by a managed dock.",
    ),
    (
        "dnd::BoardDragOverlay",
        "Native drag surface mounted by a sortable board.",
    ),
    (
        "timeline::CurveView::frame_keys",
        "Native framing of the view. Documents supply the initial time and value range.",
    ),
    (
        "timeline::CurveView::frame_selected",
        "Native framing of the selection (F).",
    ),
    (
        "timeline::CurveView::frame_time",
        "Native framing of a time range. Documents supply the initial range.",
    ),
    (
        "timeline::CurveView::set_snap",
        "Rust host snap policy (a Snap2) for breakpoint drags.",
    ),
    (
        "timeline::CurveView::set_meter",
        "Rust host meter map (an app's tempo/meter map) for a musical snap grid.",
    ),
    (
        "timeline::CurveView::set_snap_targets",
        "Rust host snap targets for breakpoint drags.",
    ),
    (
        "timeline::CurveView::snap",
        "Reads the Rust host snap policy.",
    ),
    (
        "timeline::CurveView::set_held_modifiers",
        "Native modifier state for hosts that track modifiers themselves.",
    ),
    (
        "timeline::CurveView::snap_point",
        "Rust hosts snap their own breakpoint inserts like a drag would.",
    ),
    (
        "timeline::CurveView::set_tab_navigation",
        "Native key-context policy for hosts that bind Tab themselves.",
    ),
    (
        "timeline::CurveView::set_value_axis",
        "A native value mapping object (log or taper axis); not serialisable as a prop.",
    ),
    (
        "timeline::CurveView::set_value_window",
        "Native viewport write. Documents supply the initial value range.",
    ),
    (
        "timeline::CurveView::axis_map",
        "Returns the native vertical mapping.",
    ),
    (
        "timeline::CurveView::value_window",
        "Returns the native value viewport.",
    ),
    (
        "timeline::DopeSheet::event HandleMoved",
        "Graph-mode edits (DopeCurves actions) applied through the sheet by a bus client.",
    ),
    (
        "timeline::DopeSheet::event KeysDrawn",
        "Graph-mode edits (DopeCurves actions) applied through the sheet by a bus client.",
    ),
    (
        "timeline::DopeSheet::event KeysMoved",
        "Graph-mode edits (DopeCurves actions) applied through the sheet by a bus client.",
    ),
    (
        "timeline::DopeSheet::frame_keys",
        "Native framing of the view. Documents supply the initial length.",
    ),
    (
        "timeline::DopeSheet::frame_selected",
        "Native framing of the selection (F).",
    ),
    (
        "timeline::DopeSheet::frame_time",
        "Native framing of a time range. Documents supply the initial length.",
    ),
    (
        "timeline::DopeSheet::set_tab_navigation",
        "Native key-context policy for hosts that bind Tab themselves.",
    ),
    (
        "timeline::DopeCurves",
        "A native graph over a host-owned dope store; documents use the dope-sheet kind.",
    ),
    (
        "timeline::DopeCurves::event DopeCurvesEvent",
        "Native edit events with their source, from the shared dope store.",
    ),
    (
        "timeline::DopeCurves::active_channel",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::add_layer",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::axis",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::channel_value_window",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::control_id",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::doc",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::for_sheet",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::frame_home",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::frame_keys",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::frame_selected",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::frame_time",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::handle_point",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::key_point",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::new",
        "A native graph over a host-owned dope store; documents use the dope-sheet kind.",
    ),
    (
        "timeline::DopeCurves::perform",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::register",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_active",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_draw_tolerance",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_editable",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_evaluator",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_content_handler",
        "A native gesture callback for host tools operating on the shared store.",
    ),
    (
        "timeline::DopeCurves::set_gutter",
        "A native graph aligns its plot with adjacent host controls.",
    ),
    (
        "timeline::DopeCurves::set_key_drag_adjuster",
        "A Rust callback constrains key proposals against the host document.",
    ),
    (
        "timeline::DopeCurves::set_focusable",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_handle_clamp",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_home",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_show_ruler",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_shown",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_tab_navigation",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_time_view",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_tool",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_value_axes",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::set_value_window",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::store",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::time_format",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::tool",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
    (
        "timeline::DopeCurves::value_window",
        "A native host setter or query on a store-backed view; documents supply the initial view.",
    ),
];

// Related native operations share a reason. Keep exact names so additions and removals fail the scan.
const NATIVE_OPERATIONS: &[(&str, &[&str])] = &[
    (
        "A virtual list requires a Rust ListDelegate for row rendering, queries and selection.",
        &[
            "components::List",
            "components::List::new",
            "components::List::scroll_bounce",
            "components::List::scrollbar_visible",
            "components::List::search_placeholder",
            "components::ListState",
            "components::ListState::delegate",
            "components::ListState::delegate_mut",
            "components::ListState::event Cancel",
            "components::ListState::event Confirm",
            "components::ListState::event Select",
            "components::ListState::focus",
            "components::ListState::hover_moves_cursor",
            "components::ListState::new",
            "components::ListState::right_clicked_index",
            "components::ListState::scroll_handle",
            "components::ListState::scroll_to_item",
            "components::ListState::scroll_to_selected_item",
            "components::ListState::searchable",
            "components::ListState::selectable",
            "components::ListState::selected_index",
            "components::ListState::set_item_to_measure_index",
            "components::ListState::set_query",
            "components::ListState::set_right_clicked_index",
            "components::ListState::set_searchable",
            "components::ListState::set_selectable",
            "components::ListState::set_selected_index",
        ],
    ),
    (
        "Native row presentation and pointer handlers supplied by the list delegate.",
        &[
            "components::ListItem",
            "components::ListItem::accessibility_label",
            "components::ListItem::check_icon",
            "components::ListItem::confirmed",
            "components::ListItem::disabled",
            "components::ListItem::new",
            "components::ListItem::on_click",
            "components::ListItem::on_mouse_down",
            "components::ListItem::on_mouse_enter",
            "components::ListItem::props",
            "components::ListItem::selected",
            "components::ListItem::separator",
            "components::ListItem::suffix",
            "components::ListItemProps::field accessibility_label",
            "components::ListItemProps::field confirmed",
            "components::ListItemProps::field disabled",
            "components::ListItemProps::field secondary_selected",
            "components::ListItemProps::field selected",
            "components::ListSeparatorItem",
            "components::ListSeparatorItem::new",
        ],
    ),
    (
        "Window decoration and resize edges belong to the native root window.",
        &[
            "components::WindowBorder",
            "components::WindowBorder::new",
            "components::WindowBorder::resize_hit_size",
            "components::WindowBorder::shadow_size",
            "components::fn window_border",
        ],
    ),
    (
        "Hidden resize handle renderer used by Splitter.",
        &["layout::fn render_resize_handle"],
    ),
    (
        "Completion menu geometry belongs to the editor completion provider.",
        &["text::CompletionMenuOptions::field max_width"],
    ),
    (
        "DescriptionList lays out native label and value elements with column spans.",
        &[
            "text::DescriptionList",
            "text::DescriptionList::bordered",
            "text::DescriptionList::child",
            "text::DescriptionList::children",
            "text::DescriptionList::columns",
            "text::DescriptionList::horizontal",
            "text::DescriptionList::item",
            "text::DescriptionList::label_width",
            "text::DescriptionList::layout",
            "text::DescriptionList::new",
            "text::DescriptionList::separator",
            "text::DescriptionList::vertical",
            "text::DescriptionText",
        ],
    ),
    (
        "Multiline and code editing use typed editor entities with their own input modes.",
        &[
            "text::Editor",
            "text::Editor::new",
            "text::EditorState",
            "text::Textarea",
            "text::Textarea::new",
            "text::TextareaState",
        ],
    ),
    (
        "Inline tokens use Rust renderers and pointer callbacks.",
        &[
            "text::Input::on_token_click",
            "text::Input::on_token_hover",
            "text::Input::token",
            "text::Textarea::on_token_click",
            "text::Textarea::on_token_hover",
            "text::Textarea::token",
        ],
    ),
    (
        "Native input frame with an accessibility owner tied to a GPUI entity.",
        &[
            "text::InputBase",
            "text::InputBase::accessibility_label",
            "text::InputBase::new",
            "text::InputBase::role",
            "text::InputBase::semantic_owner",
        ],
    ),
    (
        "Live editor focus, selection, scrolling and measured text geometry.",
        &[
            "text::InputBaseState::add_selection",
            "text::InputBaseState::begin_edge_drag",
            "text::InputBaseState::configure_focus",
            "text::InputBaseState::cursor",
            "text::InputBaseState::cursor_layout",
            "text::InputBaseState::cursor_position",
            "text::InputBaseState::cursor_surrounding_lines",
            "text::InputBaseState::display_map",
            "text::InputBaseState::end_edge_drag",
            "text::InputBaseState::focus",
            "text::InputBaseState::has_selection_focus",
            "text::InputBaseState::input_bounds",
            "text::InputBaseState::is_selection_reversed",
            "text::InputBaseState::line_height",
            "text::InputBaseState::prepaint_caret_geometry",
            "text::InputBaseState::range_to_bounds",
            "text::InputBaseState::scroll_beyond_last_line",
            "text::InputBaseState::scroll_bounce",
            "text::InputBaseState::scroll_offset",
            "text::InputBaseState::select_all",
            "text::InputBaseState::select_all_from_edit_menu",
            "text::InputBaseState::selected_range",
            "text::InputBaseState::selected_text",
            "text::InputBaseState::selected_value",
            "text::InputBaseState::set_cursor_position",
            "text::InputBaseState::set_cursor_surrounding_lines",
            "text::InputBaseState::set_scroll_beyond_last_line",
            "text::InputBaseState::set_scroll_bounce",
            "text::InputBaseState::set_scroll_offset",
            "text::InputBaseState::set_scrollbar_renderer",
            "text::InputBaseState::set_selected_range",
            "text::InputBaseState::set_selected_range_with_direction",
            "text::InputBaseState::set_selection_focus",
            "text::InputBaseState::text_bounds",
            "text::InputBaseState::touch_selection",
            "text::InputBaseState::unselect",
            "text::InputBaseState::update_edge_drag",
            "text::InputBaseState::visible_row_range",
        ],
    ),
    (
        "Editor language services, diagnostics and native popup management.",
        &[
            "text::InputBaseState::apply_highlighter_fold_candidates",
            "text::InputBaseState::apply_lsp_edits",
            "text::InputBaseState::clear_diagnostic_popover",
            "text::InputBaseState::clear_hover_state",
            "text::InputBaseState::code_action_menu_state",
            "text::InputBaseState::completion_menu_state",
            "text::InputBaseState::diagnostic_popover",
            "text::InputBaseState::diagnostics",
            "text::InputBaseState::diagnostics_mut",
            "text::InputBaseState::dismiss_code_action_overlay",
            "text::InputBaseState::dismiss_completion_overlay",
            "text::InputBaseState::dismiss_lsp_overlays",
            "text::InputBaseState::ensure_highlighter_factory",
            "text::InputBaseState::has_overlay_action_handler",
            "text::InputBaseState::hover_popover",
            "text::InputBaseState::insert_completion",
            "text::InputBaseState::install_token_hover_presentation",
            "text::InputBaseState::perform_code_action",
            "text::InputBaseState::present_code_actions",
            "text::InputBaseState::present_completion_items",
            "text::InputBaseState::present_diagnostic",
            "text::InputBaseState::present_hover",
            "text::InputBaseState::route_overlay_action",
            "text::InputBaseState::set_highlighter",
            "text::InputBaseState::set_highlighter_factory",
            "text::InputBaseState::set_overlay_action_handler",
            "text::InputBaseState::show_completions",
        ],
    ),
    (
        "Native editing commands and buffer configuration beyond the document value binding.",
        &[
            "text::InputBaseState::auto_close",
            "text::InputBaseState::autocapitalize",
            "text::InputBaseState::autocorrect",
            "text::InputBaseState::clean",
            "text::InputBaseState::clean_on_escape",
            "text::InputBaseState::host_disabled",
            "text::InputBaseState::insert",
            "text::InputBaseState::is_copyable",
            "text::InputBaseState::is_editable",
            "text::InputBaseState::is_single_line",
            "text::InputBaseState::set_auto_close",
            "text::InputBaseState::set_clean_on_escape",
            "text::InputBaseState::set_loading",
            "text::InputBaseState::set_readonly",
            "text::InputBaseState::set_submit_on_enter",
            "text::InputBaseState::set_text_align",
            "text::InputBaseState::submit_on_enter",
            "text::InputBaseState::text",
            "text::InputBaseState::text_input_configuration",
        ],
    ),
    (
        "Multiline and code editor layout, syntax and decoration settings.",
        &[
            "text::InputBaseState::auto_grow",
            "text::InputBaseState::create_decorations_collection",
            "text::InputBaseState::create_gutter_decorations_collection",
            "text::InputBaseState::create_overview_ruler_decorations_collection",
            "text::InputBaseState::create_range_decorations_collection",
            "text::InputBaseState::folding",
            "text::InputBaseState::gutter_decorations_width",
            "text::InputBaseState::indent_guides",
            "text::InputBaseState::is_code_editor",
            "text::InputBaseState::is_multi_line",
            "text::InputBaseState::language",
            "text::InputBaseState::language_name",
            "text::InputBaseState::line_number",
            "text::InputBaseState::prewrap",
            "text::InputBaseState::rows",
            "text::InputBaseState::set_auto_grow",
            "text::InputBaseState::set_editor_paddings",
            "text::InputBaseState::set_editor_style",
            "text::InputBaseState::set_fold_background",
            "text::InputBaseState::set_fold_placeholder_renderer",
            "text::InputBaseState::set_folding",
            "text::InputBaseState::set_gutter_decorations_width",
            "text::InputBaseState::set_indent_guides",
            "text::InputBaseState::set_line_number",
            "text::InputBaseState::set_rows",
            "text::InputBaseState::set_show_whitespaces",
            "text::InputBaseState::set_smart_indent",
            "text::InputBaseState::set_soft_wrap",
            "text::InputBaseState::set_tab_size",
            "text::InputBaseState::set_wrapping_indent",
            "text::InputBaseState::show_whitespaces",
            "text::InputBaseState::smart_indent",
            "text::InputBaseState::soft_wrap",
            "text::InputBaseState::tab_size",
            "text::InputBaseState::unfold_at",
            "text::InputBaseState::wrapping_indent",
        ],
    ),
    (
        "Host bindings, menus and presentation hooks for the mounted input entity.",
        &[
            "text::InputBaseState::builder",
            "text::InputBaseState::close_edit_menu",
            "text::InputBaseState::context_menu",
            "text::InputBaseState::context_menu_capabilities",
            "text::InputBaseState::control_id",
            "text::InputBaseState::element_id",
            "text::InputBaseState::input_action",
            "text::InputBaseState::install_token_presentation",
            "text::InputBaseState::on_context_menu",
            "text::InputBaseState::prepare",
            "text::InputBaseState::presentation",
            "text::InputBaseState::refresh",
            "text::InputBaseState::set_accessibility",
            "text::InputBaseState::set_context_menu_enabled",
            "text::InputBaseState::set_presentation_disabled",
        ],
    ),
    (
        "Commands and live session state for native find and replace.",
        &[
            "text::InputBaseState::close_search",
            "text::InputBaseState::is_replaceable",
            "text::InputBaseState::next_search_match",
            "text::InputBaseState::open_search",
            "text::InputBaseState::previous_search_match",
            "text::InputBaseState::replace",
            "text::InputBaseState::replace_all",
            "text::InputBaseState::replace_all_search_matches",
            "text::InputBaseState::replace_current_search_match",
            "text::InputBaseState::replaceable",
            "text::InputBaseState::search_activation_revision",
            "text::InputBaseState::search_session",
            "text::InputBaseState::searchable",
            "text::InputBaseState::set_search_query",
            "text::InputBaseState::set_search_replace_mode",
            "text::InputBaseState::set_searchable",
        ],
    ),
    (
        "Native masking, validation and numeric stepping on the editing buffer.",
        &[
            "text::InputBaseState::ensure_number_mask",
            "text::InputBaseState::mask_pattern",
            "text::InputBaseState::masked",
            "text::InputBaseState::max",
            "text::InputBaseState::min",
            "text::InputBaseState::pattern",
            "text::InputBaseState::set_mask_pattern",
            "text::InputBaseState::set_masked",
            "text::InputBaseState::set_max",
            "text::InputBaseState::set_min",
            "text::InputBaseState::set_pattern",
            "text::InputBaseState::set_step",
            "text::InputBaseState::set_validator",
            "text::InputBaseState::step",
            "text::InputBaseState::step_by",
            "text::InputBaseState::toggle_masked",
            "text::InputBaseState::unmask_value",
            "text::InputBaseState::validate",
        ],
    ),
    (
        "Native editor lifecycle, submission and edit deltas. The document field emits change.",
        &[
            "text::InputBaseState::event Blur",
            "text::InputBaseState::event Focus",
            "text::InputBaseState::event InputEditsEvent",
            "text::InputBaseState::event Submitted",
        ],
    ),
    (
        "Native rich text content and style used inside text elements.",
        &["text::Text", "text::Text::get_text", "text::Text::style"],
    ),
    (
        "Native text view layout, scrolling, highlights and motion on the rendered document.",
        &[
            "text::TextViewState::bounds",
            "text::TextViewState::clear_range_highlights",
            "text::TextViewState::focus_handle",
            "text::TextViewState::invalidate_inline_layout",
            "text::TextViewState::is_clamped",
            "text::TextViewState::list_state",
            "text::TextViewState::motion",
            "text::TextViewState::rendered_text",
            "text::TextViewState::reveal_range",
            "text::TextViewState::set_motion",
            "text::TextViewState::set_range_highlights",
        ],
    ),
    (
        "Live text selection, source offsets and clipboard formatting on a rendered document.",
        &[
            "text::TextViewState::clear_selection",
            "text::TextViewState::has_selection",
            "text::TextViewState::is_selecting",
            "text::TextViewState::select_all",
            "text::TextViewState::selected_source_range",
            "text::TextViewState::selected_text",
            "text::TextViewState::selection_format",
            "text::TextViewState::set_selection_format",
        ],
    ),
    (
        "Native parsing, incremental loading and streaming into the text view.",
        &[
            "text::TextViewState::html",
            "text::TextViewState::markdown",
            "text::TextViewState::markdown_with_estimated_block_height",
            "text::TextViewState::markdown_with_initial_sections",
            "text::TextViewState::push_str",
        ],
    ),
];

fn imperative_apis() -> impl Iterator<Item = (&'static str, &'static str)> {
    IMPERATIVE.iter().copied().chain(
        NATIVE_OPERATIONS
            .iter()
            .flat_map(|&(reason, apis)| apis.iter().map(move |&api| (api, reason))),
    )
}

/// Native protocol control entities (`guiraffe_components::controls`). Documents reach
/// them through `ui!` lowering (item 9) and the action bus, not through their own kinds.
const PROTOCOL_CONTROLS: &[&str] = &[
    "components::ToggleControl",
    "components::CycleControl",
    "components::Select",
    "components::SelectProps",
    "components::SelectState",
    "components::ValueControl",
    "components::XyPadControl",
    "components::XyAxisControl",
];

fn covered(surface: &str) -> bool {
    if PROTOCOL_CONTROLS.iter().any(|control| {
        surface == *control
            || surface
                .strip_prefix(control)
                .is_some_and(|rest| rest.starts_with("::"))
    }) {
        return true;
    }
    if imperative_apis().any(|(api, reason)| api == surface && !reason.is_empty()) {
        return true;
    }
    if let Some((kind, prop)) = match surface {
        "tree::TreeView::set_highlight_query" => Some(("tree-list", "highlight-query")),
        "overlays::OverlayHost::close" | "overlays::OverlayHost::open" => Some(("modal", "open")),
        "overlays::OverlayHost::confirm" => Some(("modal", "ok-label")),
        "overlays::OverlayHost::open_context" => Some(("modal", "context")),
        "overlays::OverlayHost::clear_toasts"
        | "overlays::OverlayHost::notify"
        | "overlays::OverlayHost::dismiss_toast" => Some(("toast-tray", "toasts")),
        _ => None,
    } {
        return guiraffe_ui::catalog::lookup(kind)
            .is_some_and(|spec| spec.props.iter().any(|property| property.name == prop));
    }
    if let Some(kind) = kind(surface) {
        return guiraffe_ui::catalog::lookup(kind).is_some();
    }
    let Some((owner, method)) = surface.rsplit_once("::") else {
        return false;
    };
    let Some(spec) = kind(owner).and_then(guiraffe_ui::catalog::lookup) else {
        return false;
    };
    if let Some(event) = method.strip_prefix("event ") {
        let id = match (owner, event) {
            ("tree::TreeView", "LoadChildren") => "load-children",
            ("tree::TreeView", "PickPath") => "pick-path",
            ("tree::TreeView", "Checked") => "check",
            ("tree::TreeView", "Reorder") | ("dnd::SortableBoard", "SortEvent") => "reorder",
            ("charts::ChartView", "Brushed") => "brush",
            ("charts::ChartView", "SeriesVisibility") => "series-visibility",
            ("inputs::Dropzone", "Accepted") => "accept",
            ("inputs::Dropzone", "BrowseRequested") => "browse",
            ("flamegraph::FlameGraph", "FrameClicked") => "frame-click",
            ("components::Disclosure", "DisclosureChange")
            | ("text::InputBaseState", "Changed") => "change",
            ("timeline::TracksView", "ClipChanged") => "clip-change",
            ("timeline::TracksView", "Seek") => "seek",
            ("timeline::GanttView", "Rescheduled") => "reschedule",
            ("timeline::GanttView", "Resized") => "resize",
            ("timeline::DopeSheet", "KeysRetimed") => "key-retime",
            ("timeline::DopeSheet", "SelectionChanged") => "selection-change",
            (
                "timeline::DopeSheet",
                "KeyInserted"
                | "KeysRemoved"
                | "KeysDuplicated"
                | "KeyValueChanged"
                | "SegmentInterpChanged"
                | "SegmentBent"
                | "SegmentTensionChanged"
                | "SpanToggled"
                | "CurveEdited",
            ) => "change",
            ("timeline::DopeSheet", "ChannelChanged") => "channel-change",
            ("components::SpeedDial", "Open") => "change",
            ("components::SpeedDial", "Action") => "action",
            ("layout::AppShellState", "NavbarCollapsed") => "navbar-collapsed",
            ("layout::AppShellState", "AsideCollapsed") => "aside-collapsed",
            ("layout::AppShellState", "NavbarResized") => "navbar-resized",
            ("layout::AppShellState", "AsideResized") => "aside-resized",
            ("layout::SplitterState", "Resized") => "resize",
            ("timeline::BarCurveView", "BarEvent") => "change",
            ("timeline::CurveView", "KeyMoved") => "key-move",
            ("chat::ChatState", "Submitted") => "submit",
            ("chat::ChatState", "Retry") => "retry",
            ("chat::ChatState", "Stopped") => "stop",
            ("chat::ChatState", "AttachmentRequested") => "attachment-request",
            ("chat::ChatState", "Finished") => "finish",
            ("overlays::SpotlightState", "Activated") => "activate",
            ("commands::RibbonState", "Opened") => "opened",
            ("commands::RibbonState", "Closed") => "closed",
            ("commands::RibbonState", "Ran") => "ran",
            ("commands::RibbonState", "Refused") => "refused",
            ("timeline::EventTimelineState", "Activated") => "activate",
            ("inputs::Picker", "Change") => "change",
            ("inputs::Picker", "OpenChange") => "open-change",
            ("overlays::SpotlightState", "QueryChanged") => "query-change",
            ("datagrid::GridEvents", "SortChanged") => "sort-change",
            ("datagrid::GridEvents", "CellEdited") => "cell-edit",
            ("datagrid::GridEvents", "EditCancelled") => "edit-cancel",
            ("datagrid::GridEvents", "Copied") => "copy",
            ("datagrid::GridEvents", "EditRejected") => "edit-reject",
            ("datagrid::GridEvents", "RowActivated") => "row-activate",
            ("datagrid::GridEvents", "ColumnResized") => "column-resize",
            ("datagrid::GridEvents", "ColumnReordered") => "column-reorder",
            ("datagrid::GridEvents", "CellsChanged") => "cells-change",
            ("datagrid::GridEvents", "CellsRejected") => "cells-reject",
            ("calendar::CalendarState", "Announcement") => "announce",
            ("calendar::CalendarState", "DateSelected") => "date-select",
            ("calendar::CalendarState", "EditRequested") => "edit-request",
            ("calendar::CalendarState", "ItemSelected") => "item-select",
            ("calendar::CalendarState", "Navigated") => "navigate",
            ("calendar::CalendarState", "OverflowRequested") => "overflow",
            ("calendar::CalendarState", "SourceVisibilityChanged") => "source-visibility",
            ("calendar::CalendarState", "ViewChanged") => "view-change",
            (_, "Changed") => "change",
            (_, "Error") => "error",
            (_, "Edited") => "edit",
            (_, "Rejected") => "reject",
            (_, "Selected") => "select",
            (_, "SelectionChanged") => "selection-change",
            (_, "ViewportChanged") => "viewport-change",
            _ => return false,
        };
        return spec.events.iter().any(|event| event.id == id);
    }
    if let Some(field) = method.strip_prefix("field ") {
        let name = match (owner, field) {
            ("components::CheckboxProps" | "components::SwitchProps", "checked") => "value".into(),
            ("components::CheckboxProps" | "components::SwitchProps", "focus_ring_enabled") => {
                "focus-ring".into()
            }
            ("charts::ChartSpec", "x" | "y" | "right") => "axes".into(),
            ("components::HoverCardProps", "open_delay") => "open-delay-ms".into(),
            ("components::HoverCardProps", "close_delay") => "close-delay-ms".into(),
            (_, field) => field.replace('_', "-"),
        };
        if owner == "code::DecorationLayerOptions" {
            let name = match field {
                "merge_identical" => "mergeIdentical",
                "z_index" => "zIndex",
                _ => return false,
            };
            return spec
                .props
                .iter()
                .find(|prop| prop.name == "decoration-layers")
                .is_some_and(|prop| prop.schema()["items"]["properties"].get(name).is_some());
        }
        if owner == "flow-core::LayoutOptions" {
            let name = if field == "crossing_weight" {
                "crossingWeight"
            } else {
                field
            };
            return spec
                .props
                .iter()
                .find(|prop| prop.name == "layout")
                .is_some_and(|prop| prop.schema()["properties"].get(name).is_some());
        }
        if owner == "flow-core::Edge" {
            return spec
                .props
                .iter()
                .find(|prop| prop.name == "graph")
                .is_some_and(|prop| {
                    prop.schema()["properties"]["edges"]["additionalProperties"]["properties"]
                        .get(field)
                        .is_some()
                });
        }
        if owner == "tree::PropertyOptions" {
            let name = match field {
                "multiline_rows" => "multilineRows",
                "reset_button" => "resetButton",
                _ => field,
            };
            return spec
                .props
                .iter()
                .find(|prop| prop.name == "nodes")
                .is_some_and(|nodes| {
                    nodes.schema()["items"]["properties"]["property"]["properties"]
                        .get(name)
                        .is_some()
                });
        }
        return spec.props.iter().any(|prop| prop.name == name);
    }
    if owner == "components::RailItem" && matches!(method, "description" | "color" | "bullet") {
        return spec
            .props
            .iter()
            .find(|prop| prop.name == "items")
            .is_some_and(|prop| prop.schema()["items"]["properties"].get(method).is_some());
    }
    if owner == "layout::Col" && matches!(method, "span" | "offset") {
        return spec
            .props
            .iter()
            .find(|prop| prop.name == "placements")
            .is_some_and(|prop| prop.schema()["items"]["properties"].get(method).is_some());
    }
    if method == "content" && matches!(owner, "components::Popover" | "components::HoverCard") {
        return spec.accepts_children;
    }
    match method {
        "first" | "second" | "pane" | "panes" if owner == "layout::Splitter" => {
            spec.accepts_children
        }
        "new" => true, // Constructor parameters are declared by the kind's descriptor.
        "child" | "children" => spec.accepts_children,
        "more" if owner == "components::AvatarGroup" => spec.accepts_children,
        _ => {
            let property = match (owner, method) {
                ("components::Icon", "tile_size") => "size".into(),
                ("components::Icon", "themed" | "path") => "icon".into(),
                ("components::Checkbox" | "components::Switch", "checked") => "value".into(),
                ("components::Checkbox" | "components::Switch", "tooltip_show_delay") => {
                    "tooltip-show-delay-ms".into()
                }
                ("components::Checkbox" | "components::Switch", "on_click") => "change".into(),
                ("components::Button", "toggle_state") => "toggled".into(),
                ("components::Button", "tooltip_show_delay") => "tooltip-show-delay-ms".into(),
                ("components::Button", "on_activate") => "click".into(),
                ("dnd::SortableBoard", "with_grid") => "cards-per-row".into(),
                ("flamegraph::FlameGraph", "from_source") => "frames".into(),
                ("timeline::TracksView", "seek") => "playhead".into(),
                ("timeline::TracksView", "select") => "selected".into(),
                ("timeline::TracksView", "set_locked") => "tracks".into(),
                ("timeline::GanttView", "select") => "selected".into(),
                ("timeline::DopeSheet", "set_locked") => "channels".into(),
                ("timeline::BarCurveView", "model" | "set_model") => "values".into(),
                (
                    "timeline::CurveView",
                    "curve" | "add_curve" | "add_key" | "set_curve_visible" | "set_interpolation"
                    | "set_tangent",
                ) => "curves".into(),
                ("timeline::CurveView", "select_key") => "selection".into(),
                ("timeline::CurveView", "fit_view") => "fit".into(),
                ("chat::ChatState", "begin_reply") => "streaming-message".into(),
                ("chat::ChatState", "add_attachment") => "attachments".into(),
                ("chat::ChatState", "with_props" | "props" | "set_props") => "title".into(),
                ("chat::ChatState", "push_message" | "set_reasoning" | "update_tool") => {
                    "messages".into()
                }
                ("chat::Composer", "set_completions") => "commands".into(),
                ("charts::ChartView", "from_spec" | "replace_spec") => "layers".into(),
                ("flow::FlowState" | "flow::FlowViewport", "options") => "background".into(),
                ("flow::FlowState" | "flow::FlowViewport", "connection_policy") => {
                    "allow-self".into()
                }
                ("flow::FlowState" | "flow::FlowViewport", "set_viewport") => "zoom".into(),
                ("flow::FlowState", "from_editor") => "graph".into(),
                ("components::Card" | "components::Paper", "p") => "padding".into(),
                ("components::Card", "section") => "section-borders".into(),
                ("components::SpeedDial", "is_open") => "open".into(),
                ("components::Spoiler", "is_expanded") => "expanded".into(),
                ("text::TextViewState", "set_text") => "source".into(),
                ("text::InputBaseState", "default_value" | "set_bound_value") => "value".into(),
                ("text::InputBaseState", "set_bound_placeholder") => "placeholder".into(),
                ("components::Spoiler", "set_content") => "text".into(),
                ("components::Spoiler", "set_timing") => "duration-ms".into(),
                ("layout::Grid", "container_width") => "width-source".into(),
                ("layout::AppShell", "header" | "navbar" | "main" | "aside" | "footer") => {
                    "slots".into()
                }
                ("flow::FlowState", "arrange") => "layout".into(),
                ("components::Popover" | "components::HoverCard", "trigger") => {
                    "trigger-label".into()
                }
                ("components::Popover" | "components::HoverCard", "trigger_style") => {
                    "trigger-full-width".into()
                }
                ("components::Popover" | "components::HoverCard", "on_open_change") => {
                    "change".into()
                }
                ("components::HoverCard", "open_delay") => "open-delay-ms".into(),
                ("components::HoverCard", "close_delay") => "close-delay-ms".into(),
                ("components::Tooltip", "element" | "build") => "text".into(),
                ("components::ContextMenuExt", "context_menu") => "items".into(),
                ("components::DropdownMenu", "dropdown_menu") => "items".into(),
                ("components::DropdownMenu", "dropdown_menu_with_anchor") => "anchor".into(),
                ("components::PopupMenu", "min_w") => "min-width".into(),
                ("components::PopupMenu", "max_w") => "max-width".into(),
                ("components::PopupMenu", "max_h") => "max-height".into(),
                (
                    "components::PopupMenu",
                    "build" | "rebuild" | "item" | "label" | "separator" | "submenu" | "link"
                    | "menu",
                ) => "items".into(),
                ("overlays::Modal", "content") => "message".into(),
                ("overlays::Modal", "footer") => "ok-label".into(),
                ("overlays::Modal", "w") => "width".into(),
                ("overlays::ModalClose", "trigger") => "cancel-label".into(),
                ("layout::AppShellState", "collapse_navbar" | "expand_navbar") => {
                    "navbar-collapsed".into()
                }
                ("commands::Menu", "props") => "show-categories".into(),
                ("commands::RibbonState", "props" | "set_props") => "rows-per-column".into(),
                ("commands::RibbonState", "open" | "close" | "toggle" | "is_open") => "open".into(),
                ("components::ActionIcon" | "components::Icon", "from_asset") => "icon".into(),
                ("layout::Splitter", "pane_size") => "pane-sizes".into(),
                ("layout::Splitter", "pane_min_size") => "pane-min-sizes".into(),
                ("layout::Splitter", "pane_max_size") => "pane-max-sizes".into(),
                ("components::Loader", "set_period") => "period-ms".into(),
                ("components::Disclosure", "open" | "set_open" | "set_controlled") => {
                    "value".into()
                }
                ("components::Disclosure", "set_style" | "update_style" | "style") => {
                    "variant".into()
                }
                ("components::Burger", "is_open" | "set_open" | "set_open_instant") => {
                    "value".into()
                }
                ("components::Burger", "set_labels") => "closed-label".into(),
                ("components::SegmentedControl", "select" | "selected") => "value".into(),
                ("components::ColorSwatch", "from_color") => "color".into(),
                ("components::Paper", "p_0") => "no-padding".into(),
                ("components::Text", "fw") => "font-weight".into(),
                ("components::RingProgress", "section") => "sections".into(),
                ("layout::Divider", "vertical") => "orientation".into(),
                ("layout::Splitter", "orientation") => "axis".into(),
                ("layout::ScrollArea", "both") => "scroll-x".into(),
                ("layout::Space", "h") => "height".into(),
                ("layout::Space", "w") => "width".into(),
                ("components::FloatingTooltip", "options") => "side".into(),
                ("tree::TreeView", "inspector_controls") => "searchable".into(),
                ("overlays::SpotlightState", "group") => "actions".into(),
                ("timeline::EventTimelineState", "replace") => "events".into(),
                ("calendar::Calendar", "props") => "show-toolbar".into(),
                ("inputs::Picker", "apply_preset") => "presets".into(),
                ("inputs::Picker", "clear") => "value".into(),
                ("inputs::Picker", "is_open") => "open".into(),
                ("inputs::Picker", "with_props" | "update_props") => "label".into(),
                ("overlays::SpotlightState", "recent_ids") => "recents".into(),
                ("tree::TreeView", "row_style" | "set_row_style") => "density".into(),
                ("sheet::SheetState", "freeze" | "frozen") => "frozen-rows".into(),
                ("sheet::SheetState", "edit") => "cells".into(),
                ("layout::Stack", "animate_layout_with") => "animate-layout".into(),
                ("tree::TreeView", "row_heights" | "set_row_heights" | "replace_source") => {
                    "nodes".into()
                }
                (_, name) => name.strip_prefix("set_").unwrap_or(name).replace('_', "-"),
            };
            let event = method
                .strip_prefix("on_")
                .map(|name| name.replace('_', "-"));
            spec.props.iter().any(|p| p.name == property)
                || spec.events.iter().any(|e| {
                    event.as_deref() == Some(e.id) || method.starts_with("on_") && property == e.id
                })
        }
    }
}

#[test]
fn flow_edge_width_is_optional_positive_graph_data() {
    let flow = guiraffe_ui::catalog::lookup("flow").expect("flow descriptor");
    let schema = flow
        .props
        .iter()
        .find(|prop| prop.name == "graph")
        .expect("graph schema")
        .schema();
    let edge = &schema["properties"]["edges"]["additionalProperties"];
    let width = &edge["properties"]["stroke_width"];
    assert_eq!(width["type"], "number");
    assert_eq!(width["exclusiveMinimum"], 0);
    assert!(
        edge["required"]
            .as_array()
            .expect("required fields")
            .iter()
            .all(|field| field != "stroke_width")
    );
}

#[test]
fn public_document_surface_does_not_regress() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let public = source::public_surface(&crates);
    for (api, reason) in imperative_apis() {
        assert!(public.contains(api), "stale imperative exception for {api}");
        assert!(
            !reason.trim().is_empty(),
            "document the exception for {api}"
        );
    }

    let uncovered: BTreeSet<_> = public
        .iter()
        .filter(|api| !covered(api))
        .map(String::as_str)
        .collect();
    assert!(
        uncovered.is_empty(),
        "Unclassified public DataUi APIs: {uncovered:#?}"
    );
}
