use crate::collapse_motion::CollapseMotion;
use crate::geometry::RowGeometry;
use crate::search::{SearchScan, match_range, valid_highlight_ranges};
use crate::{
    Children, Navigation, NodeId, Property, PropertyOptions, TreeModel, TreeSource, Value,
};
use guiraffe_components::kit::base::Selectable;
use guiraffe_components::menu::{ContextMenuExt, PopupMenuItem};
use guiraffe_components::{
    button::Button,
    controls::{ValueControl, ValueEvent, ValueStyle},
    mapping::ValueMap,
};
use guiraffe_components::{
    input::{IndentInline, Input, InputEvent, InputState, OutdentInline, Textarea, TextareaState},
    {
        checkbox::Checkbox,
        color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState},
        kit::{Sizable, Size as ControlSize},
    },
};
use guiraffe_core::{
    GuiraffeTheme, Variant,
    control::{focus_ring, ring_visible},
    protocol::Source,
};
use guiraffe_gpui::prelude::FluentBuilder as _;
use guiraffe_gpui::{
    AnyElement, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render, Role,
    ScrollEvent, SharedString, StatefulInteractiveElement, Styled, TestSupportExt, Window, div, px,
};
use guiraffe_icons::IconName;
use std::{cell::Cell, ops::Range, rc::Rc, time::Instant};

const ROW: f64 = 36.;
/// Nodes visited per search step before yielding to the UI thread.
const SEARCH_BATCH: usize = 512;

/// Default row height for a TreeList or PropertyGrid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowDensity {
    Compact,
    #[default]
    Default,
    Comfortable,
}

impl RowDensity {
    fn height(self) -> f64 {
        match self {
            Self::Compact => 28.,
            Self::Default => ROW,
            Self::Comfortable => 44.,
        }
    }
}

/// Viewport decoration options shared by TreeList and PropertyGrid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowStyle {
    pub density: RowDensity,
    pub alternating: bool,
    pub grid_lines: bool,
    pub indent_guides: bool,
    pub group_headers: bool,
    pub sticky_headers: bool,
}

pub trait TreeData: TreeSource {
    /// Optional highlights for the native TreeList label from [`TreeSource::label`].
    /// Byte ranges must be nonempty, ordered by start, non-overlapping, and within the
    /// label on UTF-8 character boundaries. `None` or an invalid slice uses the built-in
    /// phrase highlight. `Some(&[])` explicitly clears the marks for this row.
    ///
    /// Called while rendering visible labels. These ranges affect painting only.
    fn label_highlight_ranges(&self, _: NodeId) -> Option<&[Range<usize>]> {
        None
    }

    fn icon(&self, _: NodeId) -> Option<&str> {
        None
    }
    /// Render a custom row icon. The default preserves text icons supplied by
    /// [Self::icon].
    fn icon_element(&self, id: NodeId) -> Option<AnyElement> {
        self.icon(id)
            .map(|icon| div().child(icon.to_owned()).into_any_element())
    }
    fn badge(&self, _: NodeId) -> Option<&str> {
        None
    }
    fn checked(&self, _: NodeId) -> Option<bool> {
        None
    }
    fn property(&self, _: NodeId) -> Option<Property<'_>> {
        None
    }
    fn property_options(&self, _: NodeId) -> PropertyOptions<'_> {
        PropertyOptions::default()
    }
    fn validate(&self, _: NodeId, _: &Value) -> Result<(), String> {
        Ok(())
    }
    /// Elements at the row's trailing edge, after the badge and before the checkbox: status
    /// icons, a "missing" marker, a favourite toggle. TreeList only. Called for visible rows
    /// on every render, so keep it cheap; a host element that handles clicks should stop
    /// propagation so the row is not also selected.
    fn trailing_element(&self, _: NodeId) -> Option<AnyElement> {
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TreeEvent {
    LoadChildren(NodeId),
    Selected(NodeId),
    Checked(NodeId, bool),
    Reorder {
        node: NodeId,
        before: NodeId,
    },
    Edited(NodeId, Value),
    PickPath(NodeId),
    /// The keyboard moved the cursor to `node` (arrow keys, Home, End, typing to find a
    /// row). The selection does not follow it; a host previews the row here, as a file
    /// browser does. See [`TreeView::cursor`].
    CursorMoved {
        node: NodeId,
    },
    /// The pointer moved onto another row (`Some`), or off the rows (`None`). Emitted once
    /// per change: on pointer moves, and whenever rows move under a still pointer (any
    /// scroll, expand or collapse, a filter, new data, removal of the hovered row); a sticky
    /// header reports the row it stands for. The cursor and selection do not follow it, and the
    /// tree does not repaint for it, so a host can preview (audition) the row after a rest
    /// at no cost when it does not listen. TreeList only.
    RowHovered(Option<NodeId>),
    /// Enter or a double-click on the row: open it, audition it, load it.
    Activated {
        node: NodeId,
        source: Source,
    },
    /// Shift+Enter on the row: the secondary action (for example "open in a new place").
    Secondary {
        node: NodeId,
        source: Source,
    },
    /// A right-click on the row (`Source::Pointer`), or Shift+F10 or the Menu key on the
    /// cursor row (`Source::Keyboard`, `position` just under its label): open the host's
    /// menu at `position` (window coordinates). The row is selected first unless it already
    /// was. TreeList only.
    ContextMenu {
        node: NodeId,
        position: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
        source: Source,
    },
}

/// Commit and cancel buttons shown beside an open text editor. Enter commits and Escape
/// cancels whether or not they are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditButtons {
    /// Keyboard and the context menu only (default).
    #[default]
    Hidden,
    /// Compact tick and cross icon buttons.
    Icons,
    /// "Save" and "Cancel" text buttons.
    Labels,
}

/// The largest Kit control size whose height (plus a little breathing room) fits `height`.
fn row_control_size(height: f32) -> ControlSize {
    if height <= 28. {
        ControlSize::XSmall
    } else if height < 36. {
        ControlSize::Small
    } else {
        ControlSize::Medium
    }
}

/// Multi-line editors use the tighter text padding of small inputs so one line fits any row.
fn multiline_size(size: ControlSize) -> ControlSize {
    if size == ControlSize::XSmall {
        size
    } else {
        ControlSize::Small
    }
}

/// Space kept above and below an open editor that sets its row's height.
const EDITOR_MARGIN: f64 = 2.;
/// Line height of Kit text inputs (1.25 rem).
const EDITOR_LINE: f64 = 20.;

/// Estimated outer height of a multi-line editor showing `text`, before it is first measured:
/// one line per paragraph up to `max_rows`, plus the input's vertical padding and border.
fn multiline_height(text: &str, max_rows: usize, size: ControlSize) -> f64 {
    let lines = text.split('\n').take(max_rows).count().max(1) as f64;
    let padding = if size == ControlSize::XSmall { 0. } else { 2. };
    lines * EDITOR_LINE + 2. * padding + 2.
}

/// Show a multi-line value on one row, marking each line break with "↵".
fn one_line(text: String) -> String {
    if text.contains('\n') {
        text.split('\n').collect::<Vec<_>>().join(" ↵ ")
    } else {
        text
    }
}

struct Edit {
    id: NodeId,
    input: EditorInput,
    /// Laid-out height of the open value cell (estimated for multi-line editors until the first
    /// frame measures it). The row grows to fit it.
    height: Option<f64>,
    _subscriptions: Vec<guiraffe_gpui::Subscription>,
}

enum EditorInput {
    Single(Entity<InputState>),
    Multiline(Entity<TextareaState>),
    Components(Vec<Entity<InputState>>),
}

impl EditorInput {
    fn value(&self, cx: &guiraffe_gpui::App) -> SharedString {
        match self {
            Self::Single(input) => input.read(cx).value(),
            Self::Multiline(input) => input.read(cx).value(),
            Self::Components(inputs) => inputs
                .iter()
                .map(|input| input.read(cx).value().to_string())
                .collect::<Vec<_>>()
                .join(",")
                .into(),
        }
    }

    fn focus_adjacent(
        &self,
        reverse: bool,
        window: &mut Window,
        cx: &mut guiraffe_gpui::App,
    ) -> bool {
        let Self::Components(inputs) = self else {
            return false;
        };
        let Some(current) = inputs
            .iter()
            .position(|input| input.read(cx).focus_handle(cx).is_focused(window))
        else {
            return false;
        };
        let next = if reverse {
            current.checked_sub(1)
        } else {
            Some(current + 1)
        };
        if let Some(input) = next.and_then(|index| inputs.get(index)) {
            let focus = input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
            true
        } else {
            false
        }
    }
}

pub struct TreeView<const PROPERTIES: bool> {
    source: Rc<dyn TreeData>,
    model: TreeModel,
    focus: FocusHandle,
    tab_stop: bool,
    scroll: f64,
    height: f32,
    /// Whether the viewport fills its parent's height, measured each layout,
    /// instead of keeping `height`.
    fill_height: bool,
    row_style: RowStyle,
    geometry: RowGeometry,
    split: Option<Split>,
    split_origin: f32,
    search: Option<(Entity<InputState>, guiraffe_gpui::Subscription)>,
    filter: Option<Filter>,
    show_advanced: bool,
    expand_task: Option<guiraffe_gpui::Task<()>>,
    colour_picker: Option<(
        NodeId,
        Entity<ColorPickerState>,
        guiraffe_gpui::Subscription,
    )>,
    slider: Option<(NodeId, Entity<ValueControl>, guiraffe_gpui::Subscription)>,
    scrub: Option<Scrub>,
    drag: Option<(NodeId, guiraffe_gpui::Point<guiraffe_gpui::Pixels>)>,
    edit: Option<Edit>,
    error: Option<(NodeId, String)>,
    focus_row: bool,
    reset_button: bool,
    edit_buttons: EditButtons,
    /// Opt-in collapse/expand animation; see `collapse_motion.rs`.
    collapse_motion: CollapseMotion,
    /// Typed drag of rows out to other views; see [`Self::set_row_drag`].
    row_drag: Option<browser::RowDrag>,
    row_width: Rc<Cell<guiraffe_gpui::Pixels>>,
    highlight_query: Option<String>,
    /// The host's row filter; see [`Self::set_filter`].
    external_filter: Option<RowFilter>,
    /// The rows' window origin as of the last paint.
    origin: Rc<Cell<guiraffe_gpui::Point<guiraffe_gpui::Pixels>>>,
    /// The row under the pointer, as last reported by [`TreeEvent::RowHovered`].
    hovered: Option<NodeId>,
    /// The pointer's window y while it is over the tree, so rows that move under a still
    /// pointer (scrolling, expanding, filtering, new data) are re-hit-tested after layout.
    pointer: Rc<Cell<Option<guiraffe_gpui::Pixels>>>,
    /// The sticky header painted last: its row and its top in the viewport.
    sticky: Option<(NodeId, f64)>,
}

struct Filter {
    query: String,
    ranks: Vec<usize>,
    task: Option<guiraffe_gpui::Task<()>>,
    pending: bool,
}

struct Scrub {
    id: NodeId,
    start: f32,
    initial: f64,
    preview: f64,
}

struct Split {
    ratio: f32,
    key: Option<String>,
    width: Rc<Cell<f32>>,
    dragging: bool,
}

impl Split {
    fn clamp(&self, ratio: f32) -> f32 {
        let margin = (96. / self.width.get().max(1.)).min(0.5);
        ratio.clamp(margin, 1. - margin)
    }
}

impl<const P: bool> TreeView<P> {
    /// Enable the property inspector toolbar and persisted split together.
    /// This builder leaves TreeList unchanged.
    pub fn inspector_controls(
        self,
        key: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if P {
            self.searchable(window, cx).persist_key(key, cx)
        } else {
            self
        }
    }

    /// Show a search box that filters every loaded property, opening collapsed groups that
    /// contain matches and keeping each match's ancestors as its path.
    pub fn searchable(mut self, window: &mut Window, cx: &mut Context<Self>) -> Self {
        if !P {
            return self;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter properties"));
        let subscription = cx.subscribe(&input, |this, input, event, cx| {
            if matches!(event, InputEvent::Changed(_)) {
                let query = input.read(cx).value().trim().to_lowercase();
                if this
                    .filter
                    .as_ref()
                    .is_none_or(|filter| filter.query != query)
                {
                    this.filter_rows(query, true, cx);
                }
            }
        });
        self.search = Some((input, subscription));
        self
    }

    /// Enable a draggable divider with an initial name-column fraction.
    pub fn split_ratio(mut self, ratio: f32) -> Self {
        if P && ratio.is_finite() {
            self.split = Some(Split {
                ratio: ratio.clamp(0.05, 0.95),
                key: None,
                width: Rc::new(Cell::new(0.)),
                dragging: false,
            });
        }
        self
    }

    /// Restore and save the split ratio through the application's layout store.
    pub fn persist_key(self, key: impl Into<String>, cx: &mut Context<Self>) -> Self {
        let key = key.into();
        let initial = self.split.as_ref().map_or(0.5, |split| split.ratio);
        if guiraffe_layout::layout_store(cx).is_none() {
            cx.set_global(guiraffe_layout::LayoutStore::in_memory());
        }
        let ratio = guiraffe_layout::layout_store(cx)
            .and_then(|store| store.splitter_sizes(&key))
            .and_then(|sizes| sizes.get(0))
            .unwrap_or(initial);
        let mut this = self.split_ratio(ratio);
        if let Some(split) = &mut this.split {
            split.key = Some(key);
        }
        this
    }
}

pub type TreeList = TreeView<false>;
pub type PropertyGrid = TreeView<true>;

impl<const P: bool> EventEmitter<TreeEvent> for TreeView<P> {}

impl<const P: bool> TreeView<P> {
    pub fn new(source: Rc<dyn TreeData>, cx: &mut Context<Self>) -> Self {
        Self {
            model: TreeModel::new(source.as_ref()),
            source,
            focus: cx.focus_handle(),
            tab_stop: false,
            height: 288.,
            fill_height: false,
            scroll: 0.,
            row_style: RowStyle::default(),
            geometry: RowGeometry::default(),
            split: None,
            split_origin: 0.,
            search: None,
            filter: None,
            show_advanced: true,
            expand_task: None,
            colour_picker: None,
            slider: None,
            scrub: None,
            drag: None,
            edit: None,
            error: None,
            focus_row: true,
            reset_button: true,
            edit_buttons: EditButtons::Hidden,
            collapse_motion: CollapseMotion::default(),
            row_drag: None,
            row_width: Rc::default(),
            highlight_query: None,
            external_filter: None,
            origin: Rc::default(),
            hovered: None,
            pointer: Rc::default(),
            sticky: None,
        }
    }

    /// The row under the pointer, as last reported by [`TreeEvent::RowHovered`].
    /// A row removed since then is not reported.
    pub fn hovered(&self) -> Option<NodeId> {
        self.hovered
            .filter(|&id| self.model.row_index(id).is_some())
    }

    /// The row at `y` pixels below the top of the viewport: a sticky header over it wins.
    fn row_at(&self, y: f64) -> Option<NodeId> {
        if !(0. ..f64::from(self.height)).contains(&y) {
            return None;
        }
        let base = self.row_style.density.height();
        if let Some((id, top)) = self.sticky
            && (top..top + base).contains(&y)
        {
            return Some(id);
        }
        let rank = self
            .geometry
            .rank_at(self.row_count(), self.scroll + y, base)?;
        self.model.row(self.model_rank(rank)?).map(|row| row.id)
    }

    /// Report the row under the last known pointer (`None`: it left), if it changed. Called
    /// on pointer moves and at the end of every render, after scroll, sticky header and rows
    /// are current. Never notifies: hovering repaints nothing.
    fn refresh_hover(&mut self, cx: &mut Context<Self>) {
        let node = self
            .pointer
            .get()
            .and_then(|y| self.row_at(f64::from(f32::from(y - self.origin.get().y))));
        if node != self.hovered {
            self.hovered = node;
            cx.emit(TreeEvent::RowHovered(node));
        }
    }

    /// Animate group expand/collapse. `None` (the default) follows
    /// `guiraffe_motion::MotionPrefs::layout`; reduced motion always makes it instant.
    pub fn animate_layout(mut self, enabled: Option<bool>) -> Self {
        self.collapse_motion.enabled = enabled;
        self
    }

    /// Runtime form of [`Self::animate_layout`].
    pub fn set_animate_layout(&mut self, enabled: Option<bool>) {
        self.collapse_motion.enabled = enabled;
        if enabled == Some(false) {
            self.collapse_motion.reset();
        }
    }

    /// Add the view to the tab order. Clicking a TreeList label also focuses the view
    /// when enabled.
    pub fn focusable(mut self, enabled: bool) -> Self {
        self.tab_stop = enabled;
        self
    }

    /// Highlight the selected and keyboard-cursor rows (default). When disabled, no row is ever
    /// highlighted, including the row whose value is being edited, and Tab between editors
    /// leaves the selection alone.
    pub fn focus_row(mut self, enabled: bool) -> Self {
        self.focus_row = enabled;
        self
    }

    pub fn set_focus_row(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.focus_row != enabled {
            self.focus_row = enabled;
            cx.notify();
        }
    }

    /// Show a "Reset" button on properties whose value differs from their default (default).
    /// [PropertyOptions::reset_button] overrides this per property; the context menu keeps
    /// "Reset to default" either way.
    pub fn reset_button(mut self, enabled: bool) -> Self {
        self.reset_button = enabled;
        self
    }

    pub fn set_reset_button(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.reset_button != enabled {
            self.reset_button = enabled;
            cx.notify();
        }
    }

    /// Show commit and cancel buttons beside an open text editor. Hidden by default.
    pub fn edit_buttons(mut self, buttons: EditButtons) -> Self {
        self.edit_buttons = buttons;
        self
    }

    pub fn set_edit_buttons(&mut self, buttons: EditButtons, cx: &mut Context<Self>) {
        if self.edit_buttons != buttons {
            self.edit_buttons = buttons;
            cx.notify();
        }
    }

    pub fn row_style(mut self, style: RowStyle) -> Self {
        self.row_style = style;
        self.rebuild_geometry();
        self
    }

    /// Gives the viewport a fixed height in pixels (288 by default). Turns off
    /// [Self::set_fill_height].
    pub fn set_viewport_height(&mut self, height: f32, cx: &mut Context<Self>) {
        let height = height.max(0.);
        if self.fill_height || (self.height - height).abs() >= 0.5 {
            self.fill_height = false;
            self.set_measured_height(height, cx);
        }
    }

    /// Makes the viewport fill its parent's height (give the parent a definite
    /// height, as a flex child or panel does). Scrolling and the rows drawn
    /// follow the height measured at layout.
    pub fn set_fill_height(&mut self, fill: bool, cx: &mut Context<Self>) {
        if self.fill_height != fill {
            self.fill_height = fill;
            cx.notify();
        }
    }

    /// The viewport's height in pixels: the fixed one, or the last measured.
    pub fn viewport_height(&self) -> f32 {
        self.height
    }

    fn set_measured_height(&mut self, height: f32, cx: &mut Context<Self>) {
        if (self.height - height).abs() >= 0.5 {
            self.height = height;
            self.clamp_scroll();
            cx.notify();
        }
    }

    pub fn set_row_style(&mut self, style: RowStyle, cx: &mut Context<Self>) {
        if self.row_style != style {
            self.row_style = style;
            self.rebuild_geometry();
            self.clamp_scroll();
            cx.notify();
        }
    }

    /// Override heights by stable node ID. Heights are expressed in pixels.
    pub fn row_heights(mut self, overrides: impl IntoIterator<Item = (NodeId, f32)>) -> Self {
        self.geometry.set(overrides);
        self.rebuild_geometry();
        self
    }

    pub fn set_row_heights(
        &mut self,
        overrides: impl IntoIterator<Item = (NodeId, f32)>,
        cx: &mut Context<Self>,
    ) {
        self.geometry.set(overrides);
        self.rebuild_geometry();
        self.clamp_scroll();
        cx.notify();
    }

    fn rebuild_geometry(&mut self) {
        let model = &self.model;
        let filter = &self.filter;
        let editor = self
            .edit
            .as_ref()
            .and_then(|edit| Some((edit.id, edit.height? + 2. * EDITOR_MARGIN)));
        self.geometry
            .rebuild(self.row_style.density.height(), editor, |id| {
                let rank = model.row_index(id)?;
                match filter {
                    Some(filter) => filter.ranks.binary_search(&rank).ok(),
                    None => Some(rank),
                }
            });
    }

    /// Open loaded branches in batches. Unloaded branches remain closed.
    pub fn expand_loaded(&mut self, cx: &mut Context<Self>) {
        if let Some(filter) = &mut self.filter {
            filter.pending = true;
            filter.ranks.clear();
            filter.task = None;
            self.clamp_scroll();
            cx.notify();
        }
        let executor = cx.background_executor().clone();
        self.expand_task = Some(cx.spawn(async move |view, cx| {
            let mut start = 0;
            loop {
                executor.timer(std::time::Duration::from_millis(1)).await;
                let Ok(next) = view.update(cx, |this, cx| {
                    let viewport_end = this.window().end;
                    let mut changed = false;
                    let mut visible_change = false;
                    let next = start + 32;
                    for rank in start..next {
                        let Some(row) = this.model.row(rank) else {
                            break;
                        };
                        if !this.model.expanded(row.id)
                            && let Children::Ready(children) = this.source.children(row.id)
                            && !children.is_empty()
                        {
                            this.model.set_expanded(row.id, true, this.source.as_ref());
                            changed = true;
                            visible_change |= rank < viewport_end;
                        }
                    }
                    if changed {
                        this.rebuild_geometry();
                    }
                    if visible_change {
                        cx.notify();
                    }
                    if next >= this.model.row_count() {
                        this.restart_filter(cx);
                        None
                    } else {
                        Some(next)
                    }
                }) else {
                    break;
                };
                let Some(next) = next else { break };
                start = next;
            }
        }));
    }

    pub fn collapse_all(&mut self, cx: &mut Context<Self>) {
        self.expand_task = None;
        if self.model.collapse_all(self.source.as_ref()) {
            self.rebuild_geometry();
            self.restart_filter(cx);
            self.clamp_scroll();
            cx.notify();
        }
    }

    /// Replace the filter projection. A non-empty query searches every loaded node; with
    /// `reveal`, collapsed branches that contain matches open when the scan completes. An empty
    /// query only hides advanced rows of the current projection.
    fn filter_rows(&mut self, query: String, reveal: bool, cx: &mut Context<Self>) {
        if query.is_empty() && self.show_advanced && self.external_filter.is_none() {
            if self.filter.take().is_some() {
                self.scroll = 0.;
                self.rebuild_geometry();
                cx.notify();
            }
            return;
        }
        self.scroll = 0.;
        let executor = cx.background_executor().clone();
        let task = if query.is_empty() && self.external_filter.is_none() {
            cx.spawn(async move |view, cx| {
                let mut matches = Vec::new();
                let mut start = 0;
                loop {
                    executor.timer(std::time::Duration::from_millis(1)).await;
                    let Ok((end, done)) = view.read_with(cx, |this, _| {
                        let count = this.model.row_count();
                        let end = (start + SEARCH_BATCH).min(count);
                        for rank in start..end {
                            if let Some(row) = this.model.row(rank)
                                && !this.source.property_options(row.id).advanced
                            {
                                matches.push(rank);
                            }
                        }
                        (end, end == count)
                    }) else {
                        break;
                    };
                    if done {
                        let _ = view.update(cx, |this, cx| this.finish_filter(matches, cx));
                        break;
                    }
                    start = end;
                }
            })
        } else {
            let mut scan = SearchScan::new(query.clone(), reveal);
            cx.spawn(async move |view, cx| {
                loop {
                    executor.timer(std::time::Duration::from_millis(1)).await;
                    let Ok(done) = view.read_with(cx, |this, _| this.search_step(&mut scan)) else {
                        break;
                    };
                    if done {
                        let _ = view.update(cx, |this, cx| {
                            let source = this.source.clone();
                            let ranks = scan.finish(source.as_ref(), &mut this.model);
                            this.finish_filter(ranks, cx);
                        });
                        break;
                    }
                }
            })
        };
        self.filter = Some(Filter {
            query,
            ranks: Vec::new(),
            task: Some(task),
            pending: true,
        });
        self.rebuild_geometry();
        cx.notify();
    }

    fn search_step(&self, scan: &mut SearchScan) -> bool {
        let show_advanced = self.show_advanced;
        let source = self.source.as_ref();
        let external = self.external_filter.as_deref();
        scan.step(source, &self.model, SEARCH_BATCH, |id| {
            (show_advanced || !source.property_options(id).advanced)
                && external.is_none_or(|filter| filter(id))
        })
    }

    fn finish_filter(&mut self, ranks: Vec<usize>, cx: &mut Context<Self>) {
        if let Some(filter) = &mut self.filter {
            filter.ranks = ranks;
            filter.pending = false;
            filter.task = None;
            self.rebuild_geometry();
            self.clamp_scroll();
            cx.notify();
        }
    }

    /// Type `query` into the search box and finish the search synchronously.
    #[cfg(test)]
    fn search_now(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let needle = query.trim().to_lowercase();
        // Install the filter first so the input's change event sees an unchanged query.
        self.filter = Some(Filter {
            query: needle.clone(),
            ranks: Vec::new(),
            task: None,
            pending: true,
        });
        if let Some((input, _)) = &self.search {
            input.update(cx, |input, cx| input.set_value(query, window, cx));
        }
        let mut scan = SearchScan::new(needle, true);
        while !self.search_step(&mut scan) {}
        let source = self.source.clone();
        let ranks = scan.finish(source.as_ref(), &mut self.model);
        self.finish_filter(ranks, cx);
    }

    fn restart_filter(&mut self, cx: &mut Context<Self>) {
        if let Some(filter) = &self.filter {
            self.filter_rows(filter.query.clone(), false, cx);
        }
    }

    fn row_count(&self) -> usize {
        self.filter
            .as_ref()
            .map_or_else(|| self.model.row_count(), |filter| filter.ranks.len())
    }

    fn model_rank(&self, display: usize) -> Option<usize> {
        match &self.filter {
            Some(filter) => filter.ranks.get(display).copied(),
            None => Some(display),
        }
    }

    fn display_rank(&self, id: NodeId) -> Option<usize> {
        let rank = self.model.row_index(id)?;
        match &self.filter {
            Some(filter) => filter.ranks.binary_search(&rank).ok(),
            None => Some(rank),
        }
    }

    fn row_top(&self, rank: usize) -> f64 {
        self.geometry.top(rank, self.row_style.density.height())
    }

    fn window(&self) -> std::ops::Range<usize> {
        self.geometry.window(
            self.row_count(),
            self.scroll,
            f64::from(self.height),
            self.row_style.density.height(),
        )
    }

    /// Forget state for permanently deleted IDs before calling
    /// [Self::replace_source]. Include every deleted descendant explicitly.
    pub fn forget_removed(&mut self, ids: impl IntoIterator<Item = NodeId>) {
        for id in ids {
            self.model.forget_removed([id]);
            self.geometry.remove_override(id);
            if self.edit.as_ref().is_some_and(|edit| edit.id == id) {
                self.edit = None;
            }
            if self.error.as_ref().is_some_and(|error| error.0 == id) {
                self.error = None;
            }
            if self
                .colour_picker
                .as_ref()
                .is_some_and(|picker| picker.0 == id)
            {
                self.colour_picker = None;
            }
            if self.slider.as_ref().is_some_and(|slider| slider.0 == id) {
                self.slider = None;
            }
            if self.scrub.as_ref().is_some_and(|scrub| scrub.id == id) {
                self.scrub = None;
            }
            if self.drag.as_ref().is_some_and(|drag| drag.0 == id) {
                self.drag = None;
            }
        }
    }

    pub fn replace_source(&mut self, source: Rc<dyn TreeData>, cx: &mut Context<Self>) {
        self.expand_task = None;
        self.source = source;
        self.model.refresh(self.source.as_ref());
        if self.edit.as_ref().is_some_and(|edit| {
            self.model.row_index(edit.id).is_none()
                || self
                    .source
                    .property(edit.id)
                    .is_none_or(|property| property.read_only)
        }) {
            self.edit = None;
            self.error = None;
        }
        self.rebuild_geometry();
        self.restart_filter(cx);
        self.clamp_scroll();
        cx.notify();
    }

    pub fn set_expanded(&mut self, id: NodeId, open: bool, cx: &mut Context<Self>) {
        self.expand_task = None;
        let previously_visible = self
            .model
            .row_index(id)
            .filter(|_| self.model.expanded(id) != open)
            .map(|rank| (rank < self.window().end, self.model.cursor()));
        // Collapse motion: rows after the group move by the change in total height.
        let motion_anchor = previously_visible
            .filter(|_| self.filter.is_none())
            .and_then(|_| self.display_rank(id))
            .map(|rank| (rank + 1, self.row_top(self.row_count())));
        if let Some(id) = self.model.set_expanded(id, open, self.source.as_ref()) {
            cx.emit(TreeEvent::LoadChildren(id));
        }
        if let Some((in_viewport, cursor)) = previously_visible {
            self.rebuild_geometry();
            if let Some((anchor, before)) = motion_anchor {
                let delta = self.row_top(self.row_count()) - before;
                let prefs = guiraffe_motion::MotionPrefs::global(cx);
                let now = cx.background_executor().now();
                self.collapse_motion.toggled(anchor, delta, now, &prefs);
            }
            self.restart_filter(cx);
            let scroll = self.scroll;
            self.clamp_scroll();
            if in_viewport || self.scroll != scroll || self.model.cursor() != cursor {
                cx.notify();
            }
        }
    }

    /// Left/Right while a filter is set: fold or unfold the cursor's branch (the projection
    /// is rescanned without revealing, so a folded branch hides its matches and stays listed
    /// as their path) or move to its parent or first listed child.
    fn fold_filtered(&mut self, direction: Navigation, cx: &mut Context<Self>) {
        let Some(id) = self.model.cursor() else {
            return;
        };
        let expanded = self.model.expanded(id);
        let toggles = match direction {
            Navigation::Left => expanded,
            Navigation::Right => !expanded && self.source.children(id) != Children::Ready(&[]),
            _ => false,
        };
        if toggles {
            self.set_expanded(id, !expanded, cx);
            return;
        }
        let Some(filter) = &self.filter else {
            return;
        };
        let ranks = &filter.ranks;
        self.model
            .navigate_shown(direction, self.source.as_ref(), |rank| {
                ranks.binary_search(&rank).is_ok()
            });
        cx.notify();
    }

    fn clamp_scroll(&mut self) {
        self.scroll = self.scroll.clamp(
            0.,
            (self.row_top(self.row_count()) - f64::from(self.height)).max(0.),
        );
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.model.cursor();
        self.key_inner(event, window, cx);
        if let Some(node) = self.model.cursor().filter(|now| Some(*now) != before) {
            cx.emit(TreeEvent::CursorMoved { node });
        }
    }

    /// The keyboard cursor's row: the one the arrow keys move and Enter activates.
    pub fn cursor(&self) -> Option<NodeId> {
        self.model.cursor()
    }

    fn key_inner(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if key == "escape" && self.edit.is_none() {
            let picker = self.colour_picker.take().is_some();
            let slider = self.slider.take().is_some();
            let scrub = self.scrub.take().is_some();
            if picker || slider || scrub {
                if self.tab_stop {
                    window.focus(&self.focus, cx);
                }
                cx.notify();
                cx.stop_propagation();
                return;
            }
        }

        if key == "tab"
            && self.edit.is_some()
            && self.tab_to_editor(event.keystroke.modifiers.shift, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.edit.is_some() {
            if key == "escape" {
                self.cancel_edit(window, cx);
                cx.stop_propagation();
            } else if key == "enter" && !event.keystroke.modifiers.shift {
                // The editor commits on its submit event; keep the key from also being typed.
                cx.stop_propagation();
            }
            return;
        }
        if !P && guiraffe_components::text_menu::is_menu_key(event) {
            if let Some(id) = self
                .model
                .cursor()
                .filter(|&id| self.display_rank(id).is_some())
            {
                let position = self.menu_anchor(id);
                self.row_context_menu(id, position, Source::Keyboard, cx);
            }
            cx.stop_propagation();
            return;
        }
        let modifiers = event.keystroke.modifiers;
        if P && (modifiers.control || modifiers.platform)
            && let Some(id) = self
                .model
                .cursor()
                .filter(|&id| self.display_rank(id).is_some())
            && let Some(property) = self.source.property(id)
        {
            match key {
                "c" => cx.write_to_clipboard(guiraffe_gpui::ClipboardItem::new_string(
                    property.value.text(),
                )),
                "v" if !property.read_only => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.commit_text(id, &text, cx);
                    }
                }
                _ => return,
            }
            cx.stop_propagation();
            return;
        }
        let direction = match key {
            "up" => Some(Navigation::Up),
            "down" => Some(Navigation::Down),
            "left" => Some(Navigation::Left),
            "right" => Some(Navigation::Right),
            "home" => Some(Navigation::Home),
            "end" => Some(Navigation::End),
            _ => None,
        };
        if let Some(direction) = direction {
            if self.filter.is_some() {
                let current = self.model.cursor().and_then(|id| self.display_rank(id));
                let next = match direction {
                    Navigation::Up => current.map_or(0, |i| i.saturating_sub(1)),
                    Navigation::Down => current.map_or(0, |i| i.saturating_add(1)),
                    Navigation::Home => 0,
                    Navigation::End => self.row_count().saturating_sub(1),
                    Navigation::Left | Navigation::Right => {
                        self.fold_filtered(direction, cx);
                        cx.stop_propagation();
                        return;
                    }
                }
                .min(self.row_count().saturating_sub(1));
                if let Some(row) = self.model_rank(next).and_then(|rank| self.model.row(rank)) {
                    if P {
                        self.model.select(row.id, false);
                    } else {
                        self.model.set_cursor(row.id);
                    }
                }
            } else {
                if matches!(direction, Navigation::Left | Navigation::Right) {
                    self.expand_task = None;
                }
                if let Some(id) = self.model.navigate(direction, self.source.as_ref()) {
                    cx.emit(TreeEvent::LoadChildren(id));
                }
                if matches!(direction, Navigation::Left | Navigation::Right) {
                    self.rebuild_geometry();
                }
            }
        } else if key == "enter"
            && P
            && let Some(id) = self
                .model
                .cursor()
                .filter(|&id| self.display_rank(id).is_some())
            && let Some(property) = self.source.property(id).filter(|p| !p.read_only)
        {
            match property.value {
                Value::Bool(value) => self.edit_value(id, Value::Bool(!value), cx),
                _ => self.start_edit(id, window, cx),
            }
        } else if key == "enter"
            && let Some(id) = self
                .model
                .cursor()
                .filter(|&id| self.display_rank(id).is_some())
        {
            if !self.model.selected(id) {
                self.model.select(id, false);
                cx.emit(TreeEvent::Selected(id));
            }
            let source = Source::Keyboard;
            cx.emit(if event.keystroke.modifiers.shift {
                TreeEvent::Secondary { node: id, source }
            } else {
                TreeEvent::Activated { node: id, source }
            });
        } else if key == "space" {
            if let Some(id) = self.model.cursor() {
                self.model.select(id, event.keystroke.modifiers.shift);
                cx.emit(TreeEvent::Selected(id));
            }
        } else if !event.keystroke.modifiers.control
            && !event.keystroke.modifiers.platform
            && let Some(text) = &event.keystroke.key_char
            && let Some(ch) = text.chars().next()
        {
            self.model
                .type_ahead(ch, Instant::now(), self.source.as_ref());
        } else {
            return;
        }

        if let Some(index) = self.model.cursor().and_then(|id| self.display_rank(id)) {
            self.reveal(index);
        }
        self.clamp_scroll();
        cx.notify();
        cx.stop_propagation();
    }

    /// Scroll the least distance that shows the whole row at display rank `index`.
    fn reveal(&mut self, index: usize) {
        let top = self.row_top(index);
        let bottom = self.row_top(index + 1);
        self.scroll = self
            .scroll
            .clamp((bottom - f64::from(self.height)).max(0.).min(top), top);
    }

    /// Close the open editor without committing.
    fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.take().is_some() {
            self.error = None;
            self.rebuild_geometry();
            self.clamp_scroll();
            if self.tab_stop {
                window.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    /// Commit the open editor's text. An invalid value keeps the editor open with its error.
    fn commit_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &self.edit else { return };
        let (id, text) = (edit.id, edit.input.value(cx));
        self.commit_text(id, &text, cx);
        if self.edit.is_none() && self.tab_stop {
            window.focus(&self.focus, cx);
        }
    }

    /// Record the measured height of the open value cell, growing or shrinking its row.
    fn set_editor_height(&mut self, id: NodeId, height: f64, cx: &mut Context<Self>) {
        let base = self.base_row_height(id);
        let Some(edit) = self.edit.as_mut().filter(|edit| edit.id == id) else {
            return;
        };
        if edit.height.is_some_and(|old| (old - height).abs() < 0.5) {
            return;
        }
        let row = |height: Option<f64>| height.map_or(base, |h| base.max(h + 2. * EDITOR_MARGIN));
        let changed = row(edit.height) != row(Some(height));
        edit.height = Some(height);
        if changed {
            self.rebuild_geometry();
            self.clamp_scroll();
            cx.notify();
        }
    }

    /// Whether the row paints the selection highlight.
    fn highlighted(&self, id: NodeId) -> bool {
        self.focus_row && (self.model.selected(id) || self.model.cursor() == Some(id))
    }

    /// Whether `id` has an open multi-line editor, whose measured height sets the row's.
    /// Single-line editors are sized to fit the configured row.
    fn growing_editor(&self, id: NodeId) -> bool {
        self.edit
            .as_ref()
            .is_some_and(|edit| edit.id == id && matches!(edit.input, EditorInput::Multiline(_)))
    }

    /// The configured height of a row, ignoring any open editor.
    fn base_row_height(&self, id: NodeId) -> f64 {
        self.geometry
            .override_height(id)
            .unwrap_or_else(|| self.row_style.density.height())
    }

    /// Commit the open editor and open the next (or previous) visible, editable text value.
    /// Rows inside collapsed groups are skipped; nothing expands. Past the last editor the edit
    /// is committed and closed. Returns false when no editor is open.
    fn tab_to_editor(
        &mut self,
        reverse: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(edit) = &self.edit else { return false };
        let id = edit.id;
        if edit.input.focus_adjacent(reverse, window, cx) {
            return true;
        }
        self.commit_edit(window, cx);
        if self.edit.is_some() {
            return true;
        }
        let Some(rank) = self.display_rank(id) else {
            return true;
        };
        let next = if reverse {
            (0..rank)
                .rev()
                .find_map(|rank| Some((rank, self.inline_editor_at(rank)?)))
        } else {
            (rank + 1..self.row_count()).find_map(|rank| Some((rank, self.inline_editor_at(rank)?)))
        };
        if let Some((rank, next)) = next {
            if self.focus_row {
                self.model.select(next, false);
            }
            self.start_edit(next, window, cx);
            self.reveal(rank);
            self.clamp_scroll();
            cx.notify();
        }
        true
    }

    fn inline_editor_at(&self, rank: usize) -> Option<NodeId> {
        let id = self.model.row(self.model_rank(rank)?)?.id;
        let property = self.source.property(id)?;
        (!property.read_only
            && !matches!(
                property.value,
                Value::Bool(_) | Value::Enum(_) | Value::Flags(_)
            ))
        .then_some(id)
    }

    fn edit_value(&mut self, id: NodeId, value: Value, cx: &mut Context<Self>) {
        let Some(property) = self.source.property(id).filter(|p| !p.read_only) else {
            return;
        };
        let options = self.source.property_options(id);
        let valid = match &value {
            Value::Number(value) => {
                value.is_finite()
                    && options.min.is_none_or(|min| *value >= min)
                    && options.max.is_none_or(|max| *value <= max)
            }
            Value::Enum(value) => property.choices.contains(value),
            Value::Flags(values) => values.iter().all(|value| property.choices.contains(value)),
            _ => true,
        };
        let validation = if valid {
            self.source.validate(id, &value)
        } else {
            Err("Value is outside the allowed range or choices".to_owned())
        };
        match validation {
            Ok(()) => {
                let mut redraw = self.error.take().is_some();
                if self
                    .colour_picker
                    .as_ref()
                    .is_some_and(|(row, _, _)| *row == id)
                {
                    self.colour_picker = None;
                    redraw = true;
                }
                if self.slider.as_ref().is_some_and(|(row, _, _)| *row == id) {
                    self.slider = None;
                    redraw = true;
                }
                if self.edit.take().is_some() {
                    redraw = true;
                    self.rebuild_geometry();
                    self.clamp_scroll();
                }
                cx.emit(TreeEvent::Edited(id, value));
                if redraw {
                    cx.notify();
                }
                return;
            }
            Err(error) => self.error = Some((id, error)),
        }
        cx.notify();
    }

    fn commit_text(&mut self, id: NodeId, text: &str, cx: &mut Context<Self>) {
        if let Some(value) = self
            .source
            .property(id)
            .and_then(|property| property.value.parse(text))
        {
            self.edit_value(id, value, cx);
        } else {
            self.error = Some((id, "Invalid value".to_owned()));
            cx.notify();
        }
    }

    fn start_edit(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.as_ref().is_some_and(|edit| edit.id != id) {
            // Opening another editor commits this one, like Tab.
            self.commit_edit(window, cx);
            if self.edit.is_some() {
                return;
            }
        }
        let Some(property) = self
            .source
            .property(id)
            .filter(|property| !property.read_only)
        else {
            return;
        };
        let options = self.source.property_options(id);
        let text = if options.mixed {
            String::new()
        } else {
            property.value.text()
        };
        let multiline = options
            .multiline_rows
            .filter(|_| matches!(property.value, Value::Text(_)))
            .map(|rows| rows.clamp(2, 8));
        let coordinates: &[f64] = match property.value {
            Value::Vector(values) => values,
            Value::Rect(values) => values,
            _ => &[],
        };
        let (input, focus, height, subscriptions) = if !coordinates.is_empty() {
            let values: Vec<_> = coordinates
                .iter()
                .map(|value| {
                    if options.mixed {
                        String::new()
                    } else {
                        value.to_string()
                    }
                })
                .collect();
            let mut inputs = Vec::with_capacity(values.len());
            let mut subscriptions = Vec::with_capacity(values.len());
            for value in values {
                let input = cx.new(|cx| InputState::new(window, cx));
                input.update(cx, |input, cx| input.set_value(value, window, cx));
                subscriptions.push(cx.subscribe_in(
                    &input,
                    window,
                    move |this, _, event, window, cx| {
                        if matches!(event, InputEvent::Submitted { .. })
                            && this.edit.as_ref().is_some_and(|edit| edit.id == id)
                        {
                            this.commit_edit(window, cx);
                        }
                    },
                ));
                inputs.push(input);
            }
            let Some(first) = inputs.first() else { return };
            let focus = first.read(cx).focus_handle(cx);
            (EditorInput::Components(inputs), focus, None, subscriptions)
        } else if let Some(rows) = multiline {
            let size = multiline_size(row_control_size(self.base_row_height(id) as f32));
            let height = multiline_height(&text, rows, size);
            // Enter commits like a single-line editor; Shift+Enter starts a new line.
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, rows)
                    .submit_on_enter(true)
            });
            input.update(cx, |input, cx| input.set_value(text, window, cx));
            let subscription =
                cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
                    if matches!(event, InputEvent::Submitted { shift: false, .. })
                        && this.edit.as_ref().is_some_and(|edit| edit.id == id)
                    {
                        this.commit_edit(window, cx);
                    }
                });
            let focus = input.read(cx).focus_handle(cx);
            (
                EditorInput::Multiline(input),
                focus,
                Some(height),
                vec![subscription],
            )
        } else {
            let input = cx.new(|cx| InputState::new(window, cx));
            input.update(cx, |input, cx| input.set_value(text, window, cx));
            let subscription =
                cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
                    if matches!(event, InputEvent::Submitted { .. })
                        && this.edit.as_ref().is_some_and(|edit| edit.id == id)
                    {
                        this.commit_edit(window, cx);
                    }
                });
            let focus = input.read(cx).focus_handle(cx);
            (EditorInput::Single(input), focus, None, vec![subscription])
        };
        window.focus(&focus, cx);
        self.error = None;
        self.edit = Some(Edit {
            id,
            input,
            height,
            _subscriptions: subscriptions,
        });
        self.rebuild_geometry();
        cx.notify();
    }

    fn resize_split(&mut self, ratio: f32, save: bool, cx: &mut Context<Self>) {
        if let Some(split) = &mut self.split {
            let ratio = split.clamp(ratio);
            if split.ratio != ratio {
                split.ratio = ratio;
                cx.notify();
            }
            if save
                && let Some(key) = &split.key
                && let Some(store) = guiraffe_layout::layout_store(cx)
            {
                store.save_splitter_sizes(
                    key,
                    &guiraffe_layout::SplitterSizes::from_pixels(&[px(ratio)]),
                );
            }
        }
    }

    fn finish_split(&mut self, cx: &mut Context<Self>) {
        if let Some(split) = &mut self.split
            && split.dragging
        {
            split.dragging = false;
            let ratio = split.ratio;
            self.resize_split(ratio, true, cx);
        }
    }

    fn fit_split(&mut self, cx: &mut Context<Self>) {
        let Some(split) = &self.split else { return };
        let longest = self
            .window()
            .filter_map(|display| {
                self.model_rank(display)
                    .and_then(|rank| self.model.row(rank))
            })
            .map(|row| {
                let label = self.source.label(row.id);
                44 + row.depth.min(45) * 16 + label.chars().take(256).count() * 8
            })
            .max()
            .unwrap_or(96);
        self.resize_split(longest as f32 / split.width.get().max(1.), true, cx);
    }

    fn open_colour_picker(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Property {
            value: Value::Colour(rgb),
            read_only: false,
            ..
        }) = self.source.property(id)
        else {
            return;
        };
        let rgb = *rgb;
        let state =
            cx.new(|cx| ColorPickerState::new(window, cx).default_value(guiraffe_gpui::rgb(rgb)));
        state.update(cx, |state, cx| state.set_open(true, cx));
        let subscription = cx.subscribe(&state, move |this, _, event, cx| {
            if let ColorPickerEvent::Change(Some(colour)) = event {
                let colour = guiraffe_gpui::Rgba::from(*colour);
                let rgb = |channel: f32| (channel.clamp(0., 1.) * 255.).round() as u32;
                this.edit_value(
                    id,
                    Value::Colour(rgb(colour.r) << 16 | rgb(colour.g) << 8 | rgb(colour.b)),
                    cx,
                );
            }
        });
        self.colour_picker = Some((id, state, subscription));
        cx.notify();
    }

    fn open_slider(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let Some(Property {
            value: Value::Number(number),
            read_only: false,
            ..
        }) = self.source.property(id)
        else {
            return;
        };
        let Some((min, max, step)) = self.source.property_options(id).slider_range() else {
            return;
        };
        let number = (*number as f32).clamp(min, max);
        let state = ValueControl::new()
            .style(ValueStyle::SLIDER)
            .mapping(ValueMap::new(f64::from(min), f64::from(max)).step(f64::from(step)))
            .value(f64::from(number))
            .label(self.source.label(id).to_owned())
            .tab_stop(self.tab_stop)
            .build_later(cx);
        let subscription = cx.subscribe(&state, move |this, _, event, cx| {
            if let ValueEvent::Changed(value, _) = event {
                this.edit_value(id, Value::Number(*value), cx);
            }
        });
        self.slider = Some((id, state, subscription));
        cx.notify();
    }

    fn dragging_property(&self) -> bool {
        self.scrub.is_some() || self.split.as_ref().is_some_and(|split| split.dragging)
    }

    fn move_property_drag(&mut self, x: f32, cx: &mut Context<Self>) {
        if let Some(scrub) = &mut self.scrub
            && let Some(value) = self
                .source
                .property_options(scrub.id)
                .scrub_value(scrub.initial, x - scrub.start)
            && scrub.preview != value
        {
            scrub.preview = value;
            cx.notify();
        }
        if let Some(split) = &self.split
            && split.dragging
        {
            self.resize_split(
                (x - self.split_origin) / split.width.get().max(1.),
                false,
                cx,
            );
        }
    }

    fn finish_property_drag(&mut self, x: Option<f32>, cx: &mut Context<Self>) {
        if let Some(scrub) = self.scrub.take() {
            if let Some(x) = x
                && let Some(value) = self
                    .source
                    .property_options(scrub.id)
                    .scrub_value(scrub.initial, x - scrub.start)
                && value != scrub.initial
            {
                self.edit_value(scrub.id, Value::Number(value), cx);
            }
            if scrub.preview != scrub.initial {
                cx.notify();
            }
        }
        self.finish_split(cx);
    }

    /// Commit and cancel buttons for the open text editor of `id`, when enabled.
    fn edit_button_row(
        &self,
        id: NodeId,
        size: ControlSize,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<P>> {
        if self.edit_buttons == EditButtons::Hidden
            || !self.edit.as_ref().is_some_and(|edit| edit.id == id)
        {
            return None;
        }
        let commit = Button::new(("property-edit-commit", id as usize))
            .with_size(size)
            .tab_stop(false)
            .on_click(cx.listener(|this, _, window, cx| this.commit_edit(window, cx)));
        let cancel = Button::new(("property-edit-cancel", id as usize))
            .with_size(size)
            .tab_stop(false)
            .on_click(cx.listener(|this, _, window, cx| this.cancel_edit(window, cx)));
        let (commit, cancel) = if self.edit_buttons == EditButtons::Icons {
            (
                commit
                    .variant(guiraffe_components::button::Variant::Subtle)
                    .compact()
                    .icon(IconName::Check)
                    .accessibility_label("Apply"),
                cancel
                    .variant(guiraffe_components::button::Variant::Subtle)
                    .compact()
                    .icon(IconName::Close)
                    .accessibility_label("Cancel"),
            )
        } else {
            (commit.label("Save"), cancel.label("Cancel"))
        };
        Some(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(2.))
                .child(commit)
                .child(cancel),
        )
    }

    fn property_cell(&self, id: NodeId, row_height: f32, cx: &Context<Self>) -> Option<AnyElement> {
        let size = row_control_size(row_height);
        let property = self.source.property(id)?;
        let text = || {
            self.scrub
                .as_ref()
                .filter(|scrub| scrub.id == id)
                .map_or_else(
                    || one_line(property.value.text()),
                    |scrub| scrub.preview.to_string(),
                )
        };
        let options = self.source.property_options(id);
        let editing = self.edit.as_ref().is_some_and(|edit| edit.id == id);
        let value =
            match property.value {
                _ if property.read_only => div()
                    .child(if options.mixed {
                        "—".to_owned()
                    } else {
                        one_line(property.value.text())
                    })
                    .into_any_element(),
                _ if editing => {
                    let label = self.source.label(id).to_owned();
                    match &self.edit.as_ref()?.input {
                        EditorInput::Single(input) => Input::new(input)
                            .with_size(size)
                            .aria_label(label)
                            .w_full()
                            .into_any_element(),
                        EditorInput::Components(inputs) => div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .gap(px(4.))
                            .children(inputs.iter().zip(["X", "Y", "W", "H"]).map(
                                |(input, field)| {
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(2.))
                                        .child(field)
                                        .child(
                                            Input::new(input)
                                                .with_size(size)
                                                .aria_label(format!("{label} {field}"))
                                                .w_full(),
                                        )
                                },
                            ))
                            .into_any_element(),
                        EditorInput::Multiline(input) => div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Textarea::new(input)
                                    .with_size(multiline_size(size))
                                    .aria_label(label)
                                    .w_full(),
                            )
                            .into_any_element(),
                    }
                }
                _ if options.mixed => Button::new(("property-mixed", id as usize))
                    .with_size(size)
                    .tab_stop(self.tab_stop)
                    .label("—")
                    .accessibility_label(format!("{}: Mixed values", self.source.label(id)))
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.start_edit(id, window, cx)),
                    )
                    .into_any_element(),
                Value::Bool(value) => Checkbox::new(("property-bool", id as usize))
                    .with_size(size)
                    .accessibility_label(self.source.label(id).to_owned())
                    .tab_stop(self.tab_stop)
                    .checked(*value)
                    .on_change(cx.listener(move |this, value: &bool, _, cx| {
                        this.edit_value(id, Value::Bool(*value), cx)
                    }))
                    .into_any_element(),
                Value::Enum(value) => div()
                    .flex()
                    .gap(px(2.))
                    .children(property.choices.iter().map(|choice| {
                        let selected = choice == value;
                        let choice = choice.clone();
                        let button = Button::new(choice.clone())
                            .with_size(size)
                            .tab_stop(self.tab_stop)
                            .label(choice.clone())
                            .selected(selected);
                        // The kit's selected fill is too close to the default in dark themes.
                        let button = if selected {
                            button.variant(guiraffe_components::button::Variant::Filled)
                        } else {
                            button
                        };
                        button.on_click(cx.listener(move |this, _, _, cx| {
                            this.edit_value(id, Value::Enum(choice.clone()), cx)
                        }))
                    }))
                    .into_any_element(),
                Value::Flags(flags) => {
                    div()
                        .flex()
                        .gap(px(4.))
                        .children(property.choices.iter().enumerate().map(
                            |(choice_index, choice)| {
                                Checkbox::new(("property-flag", choice_index))
                                    .with_size(size)
                                    .tab_stop(self.tab_stop)
                                    .label(choice.clone())
                                    .checked(flags.contains(choice))
                                    .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                                        if let Some(property) = this.source.property(id)
                                            && let Value::Flags(flags) = property.value
                                            && let Some(choice) = property.choices.get(choice_index)
                                        {
                                            let mut flags = flags.clone();
                                            flags.retain(|flag| flag != choice);
                                            if *checked {
                                                flags.push(choice.clone());
                                            }
                                            this.edit_value(id, Value::Flags(flags), cx);
                                        }
                                    }))
                            },
                        ))
                        .into_any_element()
                }
                _ => {
                    if self.tab_stop {
                        Button::new(("property-value", id as usize))
                            .with_size(size)
                            .tab_stop(true)
                            .label(text())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_edit(id, window, cx)
                            }))
                            .into_any_element()
                    } else {
                        let text = SharedString::from(text());
                        div()
                            .id(("property-value", id as usize))
                            .test_support()
                            .role(Role::Button)
                            .aria_label(text.clone())
                            .flex_1()
                            .text_ellipsis()
                            .pr(px(8.))
                            .py(px(4.))
                            .cursor_pointer()
                            .child(text)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_edit(id, window, cx)
                            }))
                            .into_any_element()
                    }
                }
            };
        let cell = div()
            .id(("property-cell", id as usize))
            .flex()
            .items_center()
            .gap(px(4.))
            .w(self.split.as_ref().map_or_else(
                || guiraffe_gpui::Length::from(px(240.)),
                |split| guiraffe_gpui::relative(1. - split.ratio).into(),
            ))
            .flex_none()
            .overflow_hidden()
            // Keep controls clear of the divider line.
            .pl(px(8.))
            .pr(px(4.))
            .child(value)
            .children(options.units.map(str::to_owned))
            .children(if let Value::Colour(rgb) = property.value {
                let rgb = *rgb;
                let swatch = div()
                    .flex_none()
                    .size(px(12.))
                    .rounded_sm()
                    .bg(guiraffe_gpui::rgb(rgb));
                if let Some((_, state, _)) =
                    self.colour_picker.as_ref().filter(|(row, _, _)| *row == id)
                {
                    Some(ColorPicker::new(state).with_size(size).into_any_element())
                } else if property.read_only {
                    Some(swatch.into_any_element())
                } else {
                    Some(
                        Button::new(("property-swatch", id as usize))
                            .with_size(size)
                            .compact()
                            .tab_stop(self.tab_stop)
                            .accessibility_label("Choose colour")
                            .child(swatch)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_colour_picker(id, window, cx)
                            }))
                            .into_any_element(),
                    )
                }
            } else {
                None
            })
            .children(
                if let Value::Number(number) = property.value
                    && !property.read_only
                    && !options.mixed
                    && options.step.is_some()
                {
                    let number = *number;
                    Some(
                        div()
                            .id(("property-scrub", id as usize))
                            .test_support()
                            .aria_label("Drag to adjust value")
                            .cursor_col_resize()
                            .px(px(4.))
                            .child("↔")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(
                                    move |this, event: &guiraffe_gpui::MouseDownEvent, _, cx| {
                                        this.scrub = Some(Scrub {
                                            id,
                                            start: f32::from(event.position.x),
                                            initial: number,
                                            preview: number,
                                        });
                                        cx.stop_propagation();
                                    },
                                ),
                            ),
                    )
                } else {
                    None
                },
            )
            .children(
                (!property.read_only
                    && matches!(property.value, Value::Number(_))
                    && options.slider_range().is_some())
                .then(|| {
                    if let Some((_, state, _)) =
                        self.slider.as_ref().filter(|(row, _, _)| *row == id)
                    {
                        return div()
                            .flex_1()
                            .w(px(100.))
                            .child(state.clone())
                            .into_any_element();
                    }
                    Button::new(("property-slider", id as usize))
                        .with_size(size)
                        .compact()
                        .label("Range")
                        .tab_stop(self.tab_stop)
                        .on_click(cx.listener(move |this, _, _, cx| this.open_slider(id, cx)))
                        .into_any_element()
                }),
            )
            .children(
                (!property.read_only && matches!(property.value, Value::Path(_))).then(|| {
                    Button::new(("property-path", id as usize))
                        .with_size(size)
                        .label("Browse")
                        .tab_stop(self.tab_stop)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(TreeEvent::PickPath(id))))
                }),
            )
            .children(self.edit_button_row(id, size, cx))
            .children(
                (!property.read_only
                    && options.reset_button.unwrap_or(self.reset_button)
                    && (options.mixed || property.value != property.default))
                    .then(|| {
                        let default = property.default.clone();
                        Button::new(("property-reset", id as usize))
                            .with_size(size)
                            .tab_stop(self.tab_stop)
                            .label("Reset")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.edit_value(id, default.clone(), cx);
                            }))
                    }),
            )
            .children(
                self.error
                    .as_ref()
                    .filter(|(row, _)| *row == id)
                    .map(|(_, error)| {
                        div()
                            .id("tree-edit-error")
                            .test_support()
                            .role(Role::Alert)
                            .aria_label(error.clone())
                            .text_ellipsis()
                            .child(error.clone())
                    }),
            );
        let cell = if self.growing_editor(id) {
            // Measure the open editor so its row grows (or shrinks back) to fit it.
            let view = cx.weak_entity();
            cell.relative().child(
                guiraffe_gpui::canvas(
                    move |bounds, _, cx| {
                        let height = f64::from(f32::from(bounds.size.height));
                        let stale = view.upgrade().filter(|view| {
                            view.read(cx).edit.as_ref().is_some_and(|edit| {
                                edit.id == id
                                    && edit.height.is_none_or(|old| (old - height).abs() >= 0.5)
                            })
                        });
                        if let Some(view) = stale {
                            cx.defer(move |cx| {
                                view.update(cx, |this, cx| this.set_editor_height(id, height, cx))
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
        } else {
            cell
        };
        if self.split.is_none() {
            return Some(cell.into_any_element());
        }
        let view = cx.entity().downgrade();
        Some(
            cell.context_menu(move |menu, _, cx| {
                let Some(view) = view.upgrade() else {
                    return menu;
                };
                let this = view.read(cx);
                let Some(property) = this.source.property(id) else {
                    return menu;
                };
                let text = property.value.text();
                let mut menu =
                    menu.item(PopupMenuItem::new("Copy value").on_click(move |_, _, cx| {
                        cx.write_to_clipboard(guiraffe_gpui::ClipboardItem::new_string(
                            text.clone(),
                        ));
                    }));
                if !property.read_only {
                    let value = property.default.clone();
                    menu = menu.item(PopupMenuItem::new("Reset to default").on_click(
                        move |_, _, cx| {
                            view.update(cx, |this, cx| this.edit_value(id, value.clone(), cx));
                        },
                    ));
                }
                menu
            })
            .into_any_element(),
        )
    }
}

impl<const P: bool> TreeView<P> {
    fn render_rows<'a>(
        &'a self,
        range: std::ops::Range<usize>,
        preview: bool,
        cx: &'a Context<Self>,
    ) -> impl Iterator<Item = browser::Row> + 'a {
        let theme = GuiraffeTheme::global(cx);
        let colours = theme.press_colors(Variant::Light, None);
        let surfaces = theme.surfaces();
        let border = surfaces.border.to_hsla();
        let alternate = surfaces.track.to_hsla();
        let dimmed = surfaces.dimmed.to_hsla();
        // Half the border over the body: distinct from alternate rows in both schemes.
        let group = surfaces.border.alpha(0.5).over(surfaces.body).to_hsla();
        let needle = self
            .filter
            .as_ref()
            .map(|filter| filter.query.as_str())
            .filter(|query| !query.is_empty());
        let mark = guiraffe_gpui::HighlightStyle {
            background_color: Some(surfaces.mark.to_hsla()),
            ..Default::default()
        };
        let hover_background = colours.hover.background.to_hsla();
        let selection_background = colours.selected.background.to_hsla();
        range.filter_map(move |index| {
            let (row, siblings) = self.model.row_and_siblings(self.model_rank(index)?)?;
            let id = row.id;
            let height = (self.row_top(index + 1) - self.row_top(index)) as f32;
            let editing = P && self.edit.as_ref().is_some_and(|edit| edit.id == id);
            // Controls keep the configured row's size while an editor grows the row.
            let control_height = if editing {
                self.base_row_height(id) as f32
            } else {
                height
            };
            let size = row_control_size(control_height);
            let open = self.model.expanded(id);
            let branch = self.source.children(id) != Children::Ready(&[]);
            let selected = self.model.selected(id);
            let active = self.model.cursor() == Some(id);
            let label = SharedString::from(self.source.label(id).to_owned());
            let select = cx.listener(move |this, event: &guiraffe_gpui::ClickEvent, window, cx| {
                if !P && !preview && this.tab_stop {
                    // The label button suppresses default mouse focus. Transfer focus on
                    // click so a press that becomes a drag leaves focus alone.
                    window.focus(&this.focus, cx);
                }
                let extend = event.modifiers().control || event.modifiers().platform;
                // The second click of a double-click keeps the row selected.
                if event.click_count() < 2 || !this.model.selected(id) {
                    this.model.select(id, extend);
                    cx.emit(TreeEvent::Selected(id));
                }
                if event.click_count() == 2 && !extend {
                    cx.emit(TreeEvent::Activated {
                        node: id,
                        source: Source::Pointer,
                    });
                }
                cx.notify();
            });
            let mut element = div()
                .id((
                    if preview {
                        "tree-preview-row"
                    } else {
                        "tree-row"
                    },
                    id as usize,
                ))
                .test_support()
                .role(Role::TreeItem)
                .aria_label(label.clone())
                .aria_selected(selected)
                .aria_level(row.depth + 1)
                .w_full()
                .flex()
                .items_center()
                .gap(px(4.))
                .hover(|style| style.bg(hover_background));
            // A multi-line editor's row is at least its measured height and never clips it.
            element = if self.growing_editor(id) {
                element.min_h(px(height))
            } else {
                element.h(px(height))
            };
            if let Some((position, count)) = siblings {
                element = element
                    .aria_position_in_set(position)
                    .aria_size_of_set(count);
            }
            if active {
                element = element.aria_active_descendant();
            }
            if branch {
                element = element.aria_expanded(open);
            }
            if self.row_style.group_headers && branch {
                element = element
                    .bg(group)
                    .font_weight(guiraffe_gpui::FontWeight::SEMIBOLD);
            } else if self.row_style.alternating && index % 2 == 1 {
                element = element.bg(alternate);
            }
            if self.row_style.grid_lines {
                element = element.border_b_1().border_color(border);
            }
            if self.row_style.indent_guides && row.depth > 0 {
                element = element
                    .relative()
                    .children((0..row.depth.min(45)).map(|depth| {
                        div()
                            .absolute()
                            .left(px((depth * 16 + 13) as f32))
                            .top_0()
                            .bottom_0()
                            .w(px(1.))
                            .bg(border)
                    }));
            }
            if self.highlighted(id) {
                element = element
                    .bg(selection_background)
                    .font_weight(guiraffe_gpui::FontWeight::SEMIBOLD);
            }
            if P && let Some(description) = self.source.property_options(id).description {
                let description = SharedString::from(description.to_owned());
                element = element.tooltip(move |window, cx| {
                    guiraffe_components::tooltip::Tooltip::new(description.clone())
                        .build(window, cx)
                });
            }
            if !P {
                element = element
                    // Keep the trailing badge and checkbox off the edge.
                    .pr(px(8.))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &guiraffe_gpui::MouseDownEvent, _, _| {
                            this.drag = Some((id, event.position));
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |this, event: &guiraffe_gpui::MouseUpEvent, _, cx| {
                            if let Some((node, start)) = this.drag.take()
                                && node != id
                                && f32::from((event.position.y - start.y).abs()) >= 4.
                                && this
                                    .model
                                    .row_index(node)
                                    .zip(this.model.row_index(id))
                                    .is_some_and(|(a, b)| {
                                        this.model
                                            .row(a)
                                            .zip(this.model.row(b))
                                            .is_some_and(|(a, b)| a.parent == b.parent)
                                    })
                            {
                                cx.emit(TreeEvent::Reorder { node, before: id });
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &guiraffe_gpui::MouseDownEvent, _, cx| {
                            this.row_context_menu(id, event.position, Source::Pointer, cx);
                            cx.stop_propagation();
                        }),
                    );
                if !preview && let Some(drag) = &self.row_drag {
                    let native = drag.native.then(|| {
                        let tree = cx.weak_entity();
                        let width = self.row_width.clone();
                        let pressed = tree.clone();
                        browser::NativeRow {
                            press: Rc::new(move |app| {
                                pressed
                                    .upgrade()?
                                    .read(app)
                                    .drag
                                    .filter(|(node, _)| *node == id)
                                    .map(|(_, p)| p)
                            }),
                            render: Rc::new(move |app: &mut guiraffe_gpui::App| {
                                let row = tree
                                    .update(app, |tree, cx| {
                                        let rank = tree.display_rank(id)?;
                                        tree.render_rows(rank..rank + 1, true, cx).next()
                                    })
                                    .ok()
                                    .flatten();
                                div()
                                    .id("tree-lift")
                                    .test_support()
                                    .w(width.get())
                                    .h(px(height))
                                    .bg(GuiraffeTheme::global(app).surfaces().raised.to_hsla())
                                    .children(row)
                                    .into_any_element()
                            }),
                        }
                    });
                    element = (drag.attach)(element, id, label.clone(), native, cx);
                }
            }
            Some(
                element
                    .children((row.depth > 0).then(|| {
                        div()
                            .w(px((row.depth.min(45) * 16) as f32))
                            .mr(px(-4.))
                            .flex_none()
                    }))
                    .child(div().w(px(28.)).flex_none().children(branch.then(|| {
                        Button::new(("tree-expand", id as usize))
                            // Medium is wider than the 28px gutter and would touch the label.
                            .with_size(if size == ControlSize::XSmall {
                                size
                            } else {
                                ControlSize::Small
                            })
                            .tab_stop(false)
                            .compact()
                            .w_full()
                            .label(if open { "▾" } else { "▸" })
                            .accessibility_label(format!(
                                "{} {label}",
                                if open { "Collapse" } else { "Expand" }
                            ))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.set_expanded(id, !open, cx)),
                            )
                    })))
                    .children((!P).then(|| self.source.icon_element(id)).flatten())
                    .child(if P {
                        div()
                            .id(("tree-select", id as usize))
                            .flex_1()
                            .text_ellipsis()
                            // While the row fits its editor only the editor sets its height.
                            .py(px(if self.growing_editor(id) { 0. } else { 6. }))
                            .cursor_pointer()
                            .child(
                                match needle.and_then(|needle| match_range(&label, needle)) {
                                    Some(range) => guiraffe_gpui::StyledText::new(label)
                                        .with_highlights([(range, mark)])
                                        .into_any_element(),
                                    None => label.into_any_element(),
                                },
                            )
                            .on_click(select)
                            .into_any_element()
                    } else {
                        let query = self.highlight_query.as_deref().or(needle);
                        let host_ranges = self
                            .source
                            .label_highlight_ranges(id)
                            .filter(|ranges| valid_highlight_ranges(&label, ranges));
                        let text = if let Some(ranges) = host_ranges {
                            if ranges.is_empty() {
                                label.clone().into_any_element()
                            } else {
                                guiraffe_gpui::StyledText::new(label.clone())
                                    .with_highlights(
                                        ranges.iter().cloned().map(|range| (range, mark)),
                                    )
                                    .into_any_element()
                            }
                        } else if let Some(query) = query {
                            let mut ranges = crate::search::matches_in(&label, query).peekable();
                            if ranges.peek().is_some() {
                                guiraffe_gpui::StyledText::new(label.clone())
                                    .with_highlights(ranges.map(|range| (range, mark)))
                                    .into_any_element()
                            } else {
                                label.clone().into_any_element()
                            }
                        } else {
                            label.clone().into_any_element()
                        };
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .child(
                                Button::new(("tree-select", id as usize))
                                    .with_size(size)
                                    .tab_stop(false)
                                    .variant(guiraffe_components::button::Variant::Subtle)
                                    .justify_start()
                                    .accessibility_label(label.clone())
                                    .child(div().w_full().text_left().child(text))
                                    .on_click(select),
                            )
                            .into_any_element()
                    })
                    .children((!P).then(|| self.source.badge(id)).flatten().map(|badge| {
                        div()
                            .flex_none()
                            .text_sm()
                            .text_color(dimmed)
                            .child(badge.to_owned())
                    }))
                    .children(
                        (!P).then(|| self.source.trailing_element(id))
                            .flatten()
                            .map(|trailing| {
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .child(trailing)
                            }),
                    )
                    .children(
                        (!P).then(|| self.source.checked(id))
                            .flatten()
                            .map(|checked| {
                                Checkbox::new(("tree-check", id as usize))
                                    .with_size(size)
                                    .accessibility_label(format!("Check {}", self.source.label(id)))
                                    .tab_stop(false)
                                    .checked(checked)
                                    .on_change(cx.listener(move |_, value: &bool, _, cx| {
                                        cx.emit(TreeEvent::Checked(id, *value))
                                    }))
                            }),
                    )
                    .children(if P {
                        self.property_cell(id, control_height, cx)
                    } else {
                        None
                    }),
            )
        })
    }
}

impl<const P: bool> Render for TreeView<P> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = GuiraffeTheme::global(cx);
        let colours = theme.press_colors(Variant::Light, None);
        let range = self.window();
        let row_height = self.row_style.density.height();
        let offset = self.row_top(range.start) - self.scroll;
        // Collapse motion: rows from the anchor on are painted shifted; while they
        // are drawn higher than laid out, render enough extra rows to fill the viewport.
        let shift = if self.filter.is_some() {
            self.collapse_motion.reset();
            None
        } else {
            let prefs = guiraffe_motion::MotionPrefs::global(cx);
            self.collapse_motion
                .sample(cx.background_executor().now(), &prefs)
        };
        let range = match shift {
            Some(shift) if shift.offset < 0. => {
                let extra = (f64::from(-shift.offset) / row_height).ceil() as usize;
                range.start..(range.end + extra).min(self.row_count())
            }
            _ => range,
        };
        if shift.is_some_and(|shift| shift.moving) {
            let entity = cx.entity_id();
            window.on_next_frame(move |_, cx| cx.notify(entity));
        }
        let surfaces = theme.surfaces();
        let border = surfaces.border.to_hsla();
        // Half the border over the body: distinct from alternate rows in both schemes.
        let group = surfaces.border.alpha(0.5).over(surfaces.body).to_hsla();
        let sticky = self
            .row_style
            .sticky_headers
            .then(|| {
                if self.filter.is_some() {
                    return None;
                }
                let first = self.model.row(range.start)?;
                let header = if offset < 0. && self.model.expanded(first.id) {
                    first
                } else {
                    let parent = self.model.row_index(first.parent?)?;
                    self.model.row(parent)?
                };
                let next = range.clone().skip(1).find(|&rank| {
                    self.model
                        .row(rank)
                        .is_some_and(|row| row.depth <= header.depth)
                });
                let top = next.map_or(0., |rank| {
                    (self.row_top(rank) - self.scroll - row_height).min(0.)
                });
                Some((header.id, header.depth, top))
            })
            .flatten();
        self.sticky = sticky.map(|(id, _, top)| (id, top));
        // Rows, scroll and the sticky header are current now: whatever moved them (a scroll,
        // expand or collapse, a filter, new data, a removal), the row under a still pointer
        // is re-hit-tested here, once per render, and reported only if it changed.
        if !P {
            self.refresh_hover(cx);
        }
        let range_start = range.start;
        let rows = self.render_rows(range, false, cx);
        let moving = cx.weak_entity();
        let dropped = moving.clone();
        let cancelled = moving.clone();
        let mut tree = div()
            .id("virtual-tree")
            .role(Role::Tree)
            .aria_label(if P { "Properties" } else { "Tree" })
            .relative()
            .overflow_hidden()
            .when(self.fill_height, |tree| tree.flex_1().min_h_0())
            .when(!self.fill_height, |tree| tree.h(px(self.height)))
            .w_full()
            .on_mouse_move(move |event: &guiraffe_gpui::MouseMoveEvent, _, cx| {
                let Some(view) = moving.upgrade() else { return };
                if event.pressed_button == Some(MouseButton::Left)
                    && view.read(cx).dragging_property()
                {
                    view.update(cx, |this, cx| {
                        this.move_property_drag(f32::from(event.position.x), cx)
                    });
                }
                // Hover reports: a read-only hit-test, updating only when the row changes.
                if !P {
                    let tree = view.read(cx);
                    tree.pointer.set(Some(event.position.y));
                    let y = event.position.y - tree.origin.get().y;
                    if tree.row_at(f64::from(f32::from(y))) != tree.hovered {
                        view.update(cx, |this, cx| this.refresh_hover(cx));
                    }
                }
            })
            .when(!P, |tree| {
                tree.on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    if !*hovered {
                        this.pointer.set(None);
                        this.refresh_hover(cx);
                    }
                }))
            })
            .on_mouse_up(
                MouseButton::Left,
                move |event: &guiraffe_gpui::MouseUpEvent, _, cx| {
                    if let Some(view) = dropped.upgrade()
                        && view.read(cx).dragging_property()
                    {
                        view.update(cx, |this, cx| {
                            this.finish_property_drag(Some(f32::from(event.position.x)), cx)
                        });
                    }
                },
            )
            .on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
                if let Some(view) = cancelled.upgrade()
                    && view.read(cx).dragging_property()
                {
                    view.update(cx, |this, cx| this.finish_property_drag(None, cx));
                }
            })
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                let before = this.scroll;
                this.scroll -= f64::from(f32::from(event.delta.pixel_delta(px(24.)).y));
                this.clamp_scroll();
                if this.scroll != before {
                    // The rows move under a still pointer: the render re-hit-tests them
                    // against the new sticky header.
                    if !P {
                        this.pointer.set(Some(event.position.y));
                    }
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .on_key_down(
                cx.listener(|this, event: &KeyDownEvent, window, cx| this.key(event, window, cx)),
            )
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this.tab_to_editor(false, window, cx) {
                    cx.stop_propagation();
                } else {
                    cx.propagate();
                }
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, window, cx| {
                if this.tab_to_editor(true, window, cx) {
                    cx.stop_propagation();
                } else {
                    cx.propagate();
                }
            }))
            .child(match shift {
                None => div()
                    .absolute()
                    .w_full()
                    .top(px(offset as f32))
                    .children(rows),
                Some(shift) => {
                    let mut rows = rows;
                    let before: Vec<_> = rows
                        .by_ref()
                        .take(shift.anchor.saturating_sub(range_start))
                        .collect();
                    div()
                        .absolute()
                        .w_full()
                        .top(px(offset as f32))
                        .children(before)
                        .child(
                            div().w_full().overflow_hidden().child(
                                div()
                                    .relative()
                                    .w_full()
                                    .top(px(shift.offset))
                                    .children(rows),
                            ),
                        )
                }
            })
            .children(sticky.map(|(parent, depth, top)| {
                div()
                    .absolute()
                    .top(px(top as f32))
                    .w_full()
                    .h(px(row_height as f32))
                    .flex()
                    .items_center()
                    // Line the label up with the row it stands in for (indent, gutter, gaps).
                    .pl(px((depth.min(45) * 16 + 32) as f32))
                    .pr(px(8.))
                    .bg(group)
                    .border_b_1()
                    .border_color(border)
                    .font_weight(guiraffe_gpui::FontWeight::SEMIBOLD)
                    .text_ellipsis()
                    .child(self.source.label(parent).to_owned())
            }));
        if !P {
            // Where the rows are in the window, for menus opened from the keyboard.
            let origin = self.origin.clone();
            let width = self.row_width.clone();
            tree = tree.child(
                guiraffe_gpui::canvas(
                    move |bounds, _, _| {
                        origin.set(bounds.origin);
                        width.set(bounds.size.width);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .w_full()
                .h_0(),
            );
        }
        if self.fill_height {
            // Measure the viewport, so that scrolling and the rows drawn follow it.
            let view = cx.weak_entity();
            let height = self.height;
            tree = tree.child(
                guiraffe_gpui::canvas(
                    move |bounds, _, cx| {
                        let measured = f32::from(bounds.size.height);
                        if (measured - height).abs() >= 0.5
                            && let Some(view) = view.upgrade()
                        {
                            cx.defer(move |cx| {
                                view.update(cx, |this, cx| {
                                    if this.fill_height {
                                        this.set_measured_height(measured, cx);
                                    }
                                })
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .w_0()
                .h_full(),
            );
        }
        if let Some(split) = &self.split {
            let width = split.width.clone();
            tree = tree
                .child(
                    guiraffe_gpui::canvas(
                        move |bounds, _, _| width.set(f32::from(bounds.size.width)),
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .top_0()
                    .w_full()
                    .h_0(),
                )
                .child(
                    div()
                        .id("property-divider")
                        .test_support()
                        .role(Role::Splitter)
                        .aria_label("Resize property columns")
                        .focusable()
                        .tab_stop(self.tab_stop)
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(guiraffe_gpui::relative(split.ratio))
                        .w(px(6.))
                        .border_l_1()
                        .border_color(border)
                        .cursor_col_resize()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &guiraffe_gpui::MouseDownEvent, _, cx| {
                                if let Some(split) = &mut this.split {
                                    this.split_origin = f32::from(event.position.x)
                                        - split.ratio * split.width.get();
                                    split.dragging = true;
                                }
                                cx.stop_propagation();
                            }),
                        )
                        .on_click(
                            cx.listener(|this, event: &guiraffe_gpui::ClickEvent, _, cx| {
                                if event.click_count() == 2 {
                                    this.fit_split(cx);
                                }
                            }),
                        )
                        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                            let offset = match event.keystroke.key.as_str() {
                                "left" => -0.025,
                                "right" => 0.025,
                                "enter" => {
                                    this.fit_split(cx);
                                    cx.stop_propagation();
                                    return;
                                }
                                _ => return,
                            };
                            if let Some(split) = &this.split {
                                this.resize_split(split.ratio + offset, true, cx);
                            }
                            cx.stop_propagation();
                        })),
                );
        }
        if self.tab_stop {
            tree = tree.track_focus(&self.focus).tab_stop(true);
        }
        let fill = self.fill_height;
        div()
            .w_full()
            .when(fill, |outer| outer.h_full().flex().flex_col())
            .children(self.search.as_ref().map(|(input, _)| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        div().flex_1().child(
                            Input::new(input)
                                .size(guiraffe_core::Size::Md)
                                .aria_label("Filter properties")
                                .w_full(),
                        ),
                    )
                    .child(
                        Checkbox::new("show-advanced-properties")
                            .label("Advanced")
                            .checked(self.show_advanced)
                            .on_change(cx.listener(|this, show: &bool, _, cx| {
                                if this.show_advanced != *show {
                                    this.expand_task = None;
                                    this.show_advanced = *show;
                                    let query = this
                                        .filter
                                        .as_ref()
                                        .map_or_else(String::new, |filter| filter.query.clone());
                                    this.filter_rows(query, true, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("expand-properties")
                            .with_size(guiraffe_components::kit::Size::Medium)
                            .label("Expand all")
                            .on_click(cx.listener(|this, _, _, cx| this.expand_loaded(cx))),
                    )
                    .child(
                        Button::new("collapse-properties")
                            .with_size(guiraffe_components::kit::Size::Medium)
                            .label("Collapse all")
                            .on_click(cx.listener(|this, _, _, cx| this.collapse_all(cx))),
                    )
            }))
            .children(
                self.filter
                    .as_ref()
                    .filter(|filter| filter.pending)
                    .map(|_| {
                        div().child(if P {
                            "Filtering properties…"
                        } else {
                            "Filtering…"
                        })
                    }),
            )
            .child(focus_ring(
                div()
                    .w_full()
                    .when(fill, |ring| ring.flex_1().min_h_0().flex().flex_col())
                    .child(tree),
                self.tab_stop && ring_visible(&self.focus, window),
                px(0.),
                colours.ring,
            ))
    }
}

mod browser;
pub use browser::RowFilter;

#[cfg(test)]
#[path = "view/visual_tests.rs"]
mod visual_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use guiraffe_gpui::{
        Modifiers, ScrollDelta, ScrollSource, StyleRefinement, TestAppContext, TouchPhase, point,
    };
    use std::cell::{Cell, RefCell};

    struct Data(Vec<NodeId>, Value, Value);
    impl TreeSource for Data {
        fn roots(&self) -> &[NodeId] {
            &[0]
        }
        fn children(&self, id: NodeId) -> Children<'_> {
            Children::Ready(if id == 0 { &self.0 } else { &[] })
        }
        fn label(&self, id: NodeId) -> &str {
            if id == 0 { "Settings" } else { "Property" }
        }
    }
    impl TreeData for Data {
        fn checked(&self, id: NodeId) -> Option<bool> {
            (id > 0).then_some(false)
        }
        fn property(&self, id: NodeId) -> Option<Property<'_>> {
            (id > 0).then_some(Property {
                value: &self.1,
                default: &self.2,
                choices: &[],
                read_only: id == 2,
            })
        }
        fn property_options(&self, id: NodeId) -> PropertyOptions<'_> {
            PropertyOptions {
                step: (id == 1 && matches!(self.1, Value::Number(_))).then_some(1.),
                ..Default::default()
            }
        }
        fn validate(&self, _: NodeId, value: &Value) -> Result<(), String> {
            if matches!(value, Value::Number(n) if *n < 0.) {
                Err("Out of range".into())
            } else {
                Ok(())
            }
        }
    }

    struct Host(Entity<PropertyGrid>, Rc<Cell<usize>>);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.1.set(self.1.get() + 1);
            div().size_full().child(
                self.0
                    .clone()
                    .cached(StyleRefinement::default().w_full().h(px(320.))),
            )
        }
    }

    struct Container(Entity<Host>);
    impl Render for Container {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                self.0
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            )
        }
    }

    struct Panel(Entity<PropertyGrid>, f32);
    impl Render for Panel {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(300.)).h(px(self.1)).child(self.0.clone())
        }
    }

    #[guiraffe_gpui::test]
    fn a_filling_viewport_follows_its_parent_height(cx: &mut TestAppContext) {
        cx.update(|cx| {
            guiraffe_components::kit::base::init(cx);
            guiraffe_components::kit::init(cx);
            guiraffe_core::apply(Default::default(), cx);
        });
        let data = Rc::new(Data(vec![1], Value::Number(10.), Value::Number(5.)));
        let tree = cx.new(|cx| PropertyGrid::new(data, cx));
        let panel = tree.clone();
        let (host, window) = cx.add_window_view(|_, _| Panel(panel, 600.));
        window.run_until_parked();
        assert_eq!(
            tree.read_with(window, |tree, _| tree.viewport_height()),
            288.
        );

        tree.update(window, |tree, cx| tree.set_fill_height(true, cx));
        window.run_until_parked();
        assert_eq!(
            tree.read_with(window, |tree, _| tree.viewport_height()),
            600.
        );

        host.update(window, |host, cx| {
            host.1 = 420.;
            cx.notify();
        });
        window.run_until_parked();
        assert_eq!(
            tree.read_with(window, |tree, _| tree.viewport_height()),
            420.
        );

        tree.update(window, |tree, cx| tree.set_viewport_height(150., cx));
        window.run_until_parked();
        assert_eq!(
            tree.read_with(window, |tree, _| tree.viewport_height()),
            150.
        );
    }

    #[guiraffe_gpui::test]
    fn hidden_and_unchanged_expansion_do_not_notify(cx: &mut TestAppContext) {
        let notifications = Rc::new(Cell::new(0));
        let tree = cx.new(|cx| {
            let count = notifications.clone();
            cx.observe_self(move |_, _| count.set(count.get() + 1))
                .detach();
            TreeList::new(
                Rc::new(Data(vec![1], Value::Number(10.), Value::Number(5.))),
                cx,
            )
        });

        tree.update(cx, |tree, cx| tree.set_expanded(1, true, cx));
        assert_eq!(notifications.get(), 0);
        tree.update(cx, |tree, cx| tree.set_expanded(0, true, cx));
        assert_eq!(notifications.get(), 1);
        tree.update(cx, |tree, cx| tree.set_expanded(0, true, cx));
        assert_eq!(notifications.get(), 1);
    }

    #[guiraffe_gpui::test]
    fn keyboard_expand_scroll_and_validation(cx: &mut TestAppContext) {
        use guiraffe_gpui::test::TestQueryExt;

        cx.update(|cx| {
            guiraffe_components::kit::base::init(cx);
            guiraffe_components::kit::init(cx);
            guiraffe_core::apply(Default::default(), cx);
        });
        let renders = Rc::new(Cell::new(0));
        let events = Rc::new(RefCell::new(Vec::new()));
        let view = cx.new(|cx| {
            PropertyGrid::new(
                Rc::new(Data(
                    (1..50).collect(),
                    Value::Number(10.),
                    Value::Number(5.),
                )),
                cx,
            )
            .focusable(true)
        });
        let (_, window) = cx.add_window_view(|window, cx| {
            let events = events.clone();
            cx.subscribe(&view, move |_, _, event: &TreeEvent, _| {
                events.borrow_mut().push(event.clone())
            })
            .detach();
            let host = cx.new(|_| Host(view.clone(), renders.clone()));
            let container = cx.new(|_| Container(host));
            guiraffe_components::kit::base::Root::new(container, window, cx)
        });
        window.run_until_parked();
        window.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            window.draw(cx).clear(cx);
        });
        window.run_until_parked();
        window.simulate_keystrokes("home");
        window.run_until_parked();
        let initial = renders.get();
        window.simulate_keystrokes("right down space");
        window.run_until_parked();
        window.update(|window, _| {
            let rows = window.find_all_by_role(Role::TreeItem);
            assert!(
                rows.iter()
                    .any(|row| { row.label() == Some("Settings") && row.expanded() == Some(true) })
            );
            assert!(
                rows.iter()
                    .any(|row| { row.label() == Some("Property") && row.selected() == Some(true) })
            );
        });
        window.simulate_keystrokes("end");
        window.run_until_parked();
        assert_eq!(
            view.read_with(window, |view, _| view.model.rows().len()),
            50
        );
        assert_eq!(
            view.read_with(window, |view, _| view.model.cursor()),
            Some(49)
        );
        assert!(events.borrow().contains(&TreeEvent::Selected(1)));
        assert_eq!(
            renders.get(),
            initial,
            "expand and navigation invalidated host"
        );
        let before = view.read_with(window, |view, _| view.scroll);
        let position = point(px(15.), px(120.));
        window.simulate_mouse_move(position, None, Modifiers::default());
        window.run_until_parked();
        let initial = renders.get();
        window.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(100.))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        window.run_until_parked();
        assert!(view.read_with(window, |view, _| view.scroll) < before);
        assert_eq!(renders.get(), initial, "scroll invalidated host");
        window.simulate_keystrokes("home down enter");
        window.run_until_parked();
        let input = view
            .read_with(window, |view, _| {
                view.edit.as_ref().and_then(|edit| match &edit.input {
                    EditorInput::Single(input) => Some(input.clone()),
                    EditorInput::Multiline(_) | EditorInput::Components(_) => None,
                })
            })
            .expect("Enter opens the number editor");
        window.update(|window, cx| input.update(cx, |input, cx| input.set_value("-1", window, cx)));
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        assert!(view.read_with(window, |view, _| view.error.is_some()));
        window.update(|window, _| {
            assert_eq!(
                window.find_by_label("Out of range").role(),
                Some(Role::Alert)
            );
        });
        window.update(|window, cx| input.update(cx, |input, cx| input.set_value("5", window, cx)));
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        assert!(view.read_with(window, |view, _| view.error.is_none()));
        window.simulate_keystrokes("down enter");
        window.run_until_parked();
        assert!(view.read_with(window, |view, _| view.edit.is_none()));
        assert!(
            events
                .borrow()
                .contains(&TreeEvent::Edited(1, Value::Number(5.)))
        );
        assert!(!events.borrow().iter().any(|e| matches!(
            e,
            TreeEvent::Edited(2, _) | TreeEvent::Edited(1, Value::Number(-1.))
        )));
    }
    struct ListPanel(Entity<TreeList>);
    impl Render for ListPanel {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(div().w(px(300.)).child(self.0.clone()))
        }
    }

    type Hovers = Rc<RefCell<Vec<Option<NodeId>>>>;

    /// A 500-row TreeList (root 0, children 1..500, expanded) in a 300-wide panel, with its
    /// RowHovered reports and notification count.
    fn hover_fixture(
        cx: &mut TestAppContext,
        sticky: bool,
    ) -> (
        Entity<TreeList>,
        &mut guiraffe_gpui::VisualTestContext,
        Hovers,
        Rc<Cell<usize>>,
    ) {
        cx.update(|cx| {
            guiraffe_components::kit::base::init(cx);
            guiraffe_components::kit::init(cx);
            guiraffe_core::apply(Default::default(), cx);
        });
        let hovers: Hovers = Rc::default();
        let notified = Rc::new(Cell::new(0));
        let view = cx.new(|cx| {
            let count = notified.clone();
            cx.observe_self(move |_, _| count.set(count.get() + 1))
                .detach();
            let mut list = TreeList::new(
                Rc::new(Data(
                    (1..500).collect(),
                    Value::Bool(false),
                    Value::Bool(false),
                )),
                cx,
            )
            .row_style(RowStyle {
                sticky_headers: sticky,
                ..RowStyle::default()
            });
            list.set_expanded(0, true, cx);
            list
        });
        let (_, window) = cx.add_window_view(|window, cx| {
            let hovers = hovers.clone();
            cx.subscribe(&view, move |_, _, event: &TreeEvent, _| {
                if let TreeEvent::RowHovered(node) = event {
                    hovers.borrow_mut().push(*node);
                }
            })
            .detach();
            let panel = cx.new(|_| ListPanel(view.clone()));
            guiraffe_components::kit::base::Root::new(panel, window, cx)
        });
        window.run_until_parked();
        (view, window, hovers, notified)
    }

    fn row_bounds(
        window: &mut guiraffe_gpui::VisualTestContext,
        id: usize,
    ) -> guiraffe_gpui::Bounds<guiraffe_gpui::Pixels> {
        use guiraffe_gpui::test::TestWindowExt;
        window.update(|window, _| window.find(("tree-row", id)).bounds())
    }

    fn wheel(
        window: &mut guiraffe_gpui::VisualTestContext,
        at: guiraffe_gpui::Point<guiraffe_gpui::Pixels>,
        rows: f32,
    ) {
        window.simulate_event(ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(-(ROW as f32) * rows))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        window.run_until_parked();
    }

    #[guiraffe_gpui::test]
    fn row_hover_reports_changes_only_and_follows_scrolling(cx: &mut TestAppContext) {
        use guiraffe_gpui::test::TestWindowExt;
        let (view, window, hovers, _) = hover_fixture(cx, false);
        let third = row_bounds(window, 3);
        let at = point(third.left() + px(150.), third.center().y);
        window.simulate_mouse_move(at, None, Modifiers::default());
        window.run_until_parked();
        assert_eq!(*hovers.borrow(), [Some(3)]);
        // Within the same row: nothing new.
        window.simulate_mouse_move(at + point(px(10.), px(4.)), None, Modifiers::default());
        let fourth = row_bounds(window, 4).center();
        window.simulate_mouse_move(point(at.x, fourth.y), None, Modifiers::default());
        window.run_until_parked();
        assert_eq!(*hovers.borrow(), [Some(3), Some(4)]);
        let (cursor, selected, hovered) = view.read_with(window, |view, _| {
            (view.model.cursor(), view.model.selected(4), view.hovered())
        });
        assert_eq!((cursor, selected, hovered), (None, false, Some(4)));
        window.simulate_mouse_move(at, None, Modifiers::default());
        window.run_until_parked();

        // Scrolling 100 rows under a still pointer reports the row now under it, one the
        // first frame never drew (the rows are virtualised).
        assert!(window.update(|window, _| window.try_find(("tree-row", 103usize)).is_none()));
        wheel(window, at, 100.);
        assert_eq!(hovers.borrow().last(), Some(&Some(103)));
        assert!(
            row_bounds(window, 103).contains(&at),
            "the row drawn under the pointer"
        );

        // Leaving the tree (to its right, in the window) reports `None`, once.
        let outside = point(at.x + px(250.), at.y);
        window.simulate_mouse_move(outside, None, Modifiers::default());
        window.run_until_parked();
        window.simulate_mouse_move(outside + point(px(5.), px(0.)), None, Modifiers::default());
        window.run_until_parked();
        assert_eq!(hovers.borrow().last(), Some(&None));
        assert_eq!(hovers.borrow().iter().filter(|n| n.is_none()).count(), 1);
    }

    /// GPUI merges notifications within an update and notifies the tree for its rows' hover
    /// backgrounds anyway, so the hover path is checked directly: moving the known pointer
    /// across rows and re-hit-testing reports each new row and notifies nothing.
    #[guiraffe_gpui::test]
    fn the_hover_report_crosses_rows_without_notifying(cx: &mut TestAppContext) {
        let (view, window, hovers, notified) = hover_fixture(cx, false);
        let ys: Vec<_> = (2..7).map(|id| row_bounds(window, id).center().y).collect();
        let before = notified.get();
        for y in ys {
            view.update(window, |tree, cx| {
                tree.pointer.set(Some(y));
                tree.refresh_hover(cx);
            });
        }
        window.run_until_parked();
        assert_eq!(
            *hovers.borrow(),
            [Some(2), Some(3), Some(4), Some(5), Some(6)]
        );
        assert_eq!(notified.get(), before, "the hover path never notifies");
    }

    #[guiraffe_gpui::test]
    fn a_sticky_header_under_a_still_pointer_is_reported_after_a_scroll(cx: &mut TestAppContext) {
        let (view, window, hovers, _) = hover_fixture(cx, true);
        // The pointer rests on row 2; scrolling 50 rows brings the sticky header (the root,
        // id 0) over the top of the viewport, and a still pointer there reports the header.
        let top = row_bounds(window, 0);
        let at = point(top.left() + px(150.), top.top() + px(4.));
        let second = point(at.x, row_bounds(window, 2).center().y);
        window.simulate_mouse_move(second, None, Modifiers::default());
        window.run_until_parked();
        assert_eq!(hovers.borrow().last(), Some(&Some(2)));
        window.simulate_mouse_move(at, None, Modifiers::default());
        window.run_until_parked();
        assert_eq!(hovers.borrow().last(), Some(&Some(0)));
        wheel(window, at, 50.);
        assert_eq!(
            view.read_with(window, |view, _| view.hovered()),
            Some(0),
            "the header painted after the scroll, not the row beneath it"
        );
        assert_eq!(hovers.borrow().last(), Some(&Some(0)));
        // Under the header: the row below it, in the new scroll position.
        let below = point(at.x, at.y + px(ROW as f32));
        window.simulate_mouse_move(below, None, Modifiers::default());
        window.run_until_parked();
        assert_eq!(hovers.borrow().last(), Some(&Some(51)));
        wheel(window, below, 10.);
        assert_eq!(hovers.borrow().last(), Some(&Some(61)));
    }

    #[guiraffe_gpui::test]
    fn collapse_expand_and_removal_under_a_still_pointer_are_reported(cx: &mut TestAppContext) {
        let (view, window, hovers, _) = hover_fixture(cx, false);
        let third = row_bounds(window, 3);
        let at = point(third.left() + px(150.), third.center().y);
        window.simulate_mouse_move(at, None, Modifiers::default());
        window.run_until_parked();
        assert_eq!(*hovers.borrow(), [Some(3)]);
        // Collapsing leaves only the root: no row under the pointer.
        view.update(window, |tree, cx| tree.set_expanded(0, false, cx));
        window.run_until_parked();
        assert_eq!(hovers.borrow().last(), Some(&None));
        view.update(window, |tree, cx| tree.set_expanded(0, true, cx));
        window.run_until_parked();
        assert_eq!(hovers.borrow().last(), Some(&Some(3)));
        // The hovered row is deleted: its id is never reported again, and the row that
        // takes its place is.
        view.update(window, |tree, cx| {
            tree.forget_removed([3]);
            let children = (1..500).filter(|&id| id != 3).collect();
            tree.replace_source(
                Rc::new(Data(children, Value::Bool(false), Value::Bool(false))),
                cx,
            );
            assert_ne!(tree.hovered(), Some(3));
        });
        window.run_until_parked();
        assert_eq!(hovers.borrow().last(), Some(&Some(4)));
        assert_eq!(view.read_with(window, |view, _| view.hovered()), Some(4));
        // A programmatic (or keyboard) scroll under a still pointer is followed too.
        view.update(window, |tree, cx| {
            tree.scroll += ROW * 20.;
            cx.notify();
        });
        window.run_until_parked();
        assert_eq!(hovers.borrow().last(), Some(&Some(24)));
    }

    #[guiraffe_gpui::test]
    fn tree_pointer_selection_check_and_reorder(cx: &mut TestAppContext) {
        use guiraffe_gpui::test::{TestQueryExt, TestWindowExt};
        cx.update(|cx| {
            guiraffe_components::kit::base::init(cx);
            guiraffe_components::kit::init(cx);
            guiraffe_core::apply(Default::default(), cx);
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let view = cx.new(|cx| {
            TreeList::new(
                Rc::new(Data(vec![1, 2], Value::Bool(false), Value::Bool(false))),
                cx,
            )
        });
        let (_, window) = cx.add_window_view(|window, cx| {
            let events = events.clone();
            cx.subscribe(&view, move |_, _, event: &TreeEvent, _| {
                events.borrow_mut().push(event.clone())
            })
            .detach();
            guiraffe_components::kit::base::Root::new(view.clone(), window, cx)
        });
        window.run_until_parked();
        let expand =
            window.update(|window, _| window.find_by_label("Expand Settings").bounds().center());
        window.simulate_click(expand, Modifiers::default());
        window.run_until_parked();
        assert!(view.read_with(window, |view, _| view.model.expanded(0)));

        let from = expand + point(px(75.), px(ROW as f32));
        let to = from + point(px(0.), px(ROW as f32));
        window.simulate_click(from, Modifiers::default());
        window.simulate_click(
            to,
            Modifiers {
                control: true,
                ..Default::default()
            },
        );
        window.run_until_parked();
        assert!(view.read_with(window, |view, _| view.model.selected(1)
            && view.model.selected(2)));
        window.update(|window, cx| assert!(window.focused(cx).is_none()));

        window.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        window.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
        window.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        window.run_until_parked();
        assert!(
            events
                .borrow()
                .contains(&TreeEvent::Reorder { node: 1, before: 2 })
        );

        let check =
            window.update(|window, _| window.find(("tree-check", 1usize)).bounds().center());
        window.simulate_click(check, Modifiers::default());
        window.run_until_parked();
        assert!(events.borrow().contains(&TreeEvent::Checked(1, true)));
    }
    #[guiraffe_gpui::test]
    fn arrow_keys_report_the_cursor_and_leave_the_selection(cx: &mut TestAppContext) {
        use guiraffe_gpui::test::TestQueryExt;
        cx.update(|cx| {
            guiraffe_components::kit::base::init(cx);
            guiraffe_components::kit::init(cx);
            guiraffe_core::apply(Default::default(), cx);
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let view = cx.new(|cx| {
            TreeList::new(
                Rc::new(Data(vec![1, 2], Value::Bool(false), Value::Bool(false))),
                cx,
            )
            .focusable(true)
        });
        let (_, window) = cx.add_window_view(|window, cx| {
            let events = events.clone();
            cx.subscribe(&view, move |_, _, event: &TreeEvent, _| {
                events.borrow_mut().push(event.clone())
            })
            .detach();
            guiraffe_components::kit::base::Root::new(view.clone(), window, cx)
        });
        window.run_until_parked();
        let expand =
            window.update(|window, _| window.find_by_label("Expand Settings").bounds().center());
        window.simulate_click(expand, Modifiers::default());
        window.run_until_parked();
        let first = expand + point(px(75.), px(ROW as f32));
        window.simulate_click(first, Modifiers::default());
        window.run_until_parked();
        let selected = |window: &mut guiraffe_gpui::VisualTestContext| {
            view.read_with(window, |view, _| {
                (view.model.selected(1), view.model.selected(2))
            })
        };
        assert_eq!(selected(window), (true, false));
        events.borrow_mut().clear();

        window.simulate_keystrokes("down");
        window.run_until_parked();
        let moved = |events: &Rc<RefCell<Vec<TreeEvent>>>| {
            events
                .borrow()
                .iter()
                .filter_map(|event| match event {
                    TreeEvent::CursorMoved { node } => Some(*node),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let cursor = view.read_with(window, |view, _| view.cursor());
        assert_eq!(moved(&events), cursor.into_iter().collect::<Vec<_>>());
        assert_eq!(cursor, Some(2), "down moved the cursor to the next row");
        assert_eq!(
            selected(window),
            (true, false),
            "the selection did not follow"
        );

        events.borrow_mut().clear();
        window.simulate_keystrokes("down");
        window.run_until_parked();
        assert!(
            moved(&events).is_empty(),
            "down on the last row reports nothing: {:?}",
            events.borrow()
        );
    }

    #[guiraffe_gpui::test]
    fn divider_resizes_and_restores_from_layout_store(cx: &mut TestAppContext) {
        use guiraffe_gpui::test::TestQueryExt;
        cx.update(|cx| {
            guiraffe_components::kit::base::init(cx);
            guiraffe_components::kit::init(cx);
            guiraffe_core::apply(
                GuiraffeTheme {
                    scheme: guiraffe_core::Scheme::Dark,
                    ..Default::default()
                },
                cx,
            );
        });
        let data = Rc::new(Data(vec![1], Value::Number(10.), Value::Number(5.)));
        let view = cx.new(|cx| {
            PropertyGrid::new(data.clone(), cx)
                .focusable(true)
                .split_ratio(0.5)
                .persist_key("divider-test", cx)
        });
        let (_, window) = cx.add_window_view(|window, cx| {
            guiraffe_components::kit::base::Root::new(view.clone(), window, cx)
        });
        window.run_until_parked();
        window.update(|_, cx| {
            assert_eq!(
                GuiraffeTheme::global(cx).scheme,
                guiraffe_core::Scheme::Dark
            );
        });
        let divider = window.update(|window, _| {
            let divider = window.find_by_label("Resize property columns");
            assert_eq!(divider.role(), Some(Role::Splitter));
            divider.bounds().center()
        });
        let end = divider + point(px(60.), px(0.));
        window.simulate_mouse_down(divider, MouseButton::Left, Modifiers::default());
        window.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
        window.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
        window.run_until_parked();
        let moved = view.read_with(window, |view, _| view.split.as_ref().map(|s| s.ratio));
        assert!(moved.is_some_and(|ratio| ratio > 0.5));
        let restored = cx.new(|cx| PropertyGrid::new(data, cx).persist_key("divider-test", cx));
        assert_eq!(
            restored.read_with(cx, |view, _| view.split.as_ref().map(|s| s.ratio)),
            moved
        );
    }

    #[guiraffe_gpui::test]
    fn number_scrub_previews_until_pointer_release(cx: &mut TestAppContext) {
        use guiraffe_gpui::test::TestWindowExt;
        cx.update(|cx| {
            guiraffe_components::kit::base::init(cx);
            guiraffe_components::kit::init(cx);
            guiraffe_core::apply(Default::default(), cx);
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let view = cx.new(|cx| {
            let mut grid = PropertyGrid::new(
                Rc::new(Data(vec![1], Value::Number(10.), Value::Number(10.))),
                cx,
            );
            grid.set_expanded(0, true, cx);
            grid
        });
        let (_, window) = cx.add_window_view(|window, cx| {
            let events = events.clone();
            cx.subscribe(&view, move |_, _, event: &TreeEvent, _| {
                events.borrow_mut().push(event.clone())
            })
            .detach();
            guiraffe_components::kit::base::Root::new(view.clone(), window, cx)
        });
        window.run_until_parked();
        let grip =
            window.update(|window, _| window.find(("property-scrub", 1usize)).bounds().center());
        let end = grip + point(px(-12.), px(0.));
        window.simulate_mouse_down(grip, MouseButton::Left, Modifiers::default());
        window.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
        window.run_until_parked();
        assert_eq!(
            view.read_with(window, |view, _| view
                .scrub
                .as_ref()
                .map(|scrub| scrub.preview)),
            Some(7.)
        );
        assert!(events.borrow().is_empty());
        window.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
        window.run_until_parked();
        assert!(
            events
                .borrow()
                .contains(&TreeEvent::Edited(1, Value::Number(7.)))
        );
    }

    #[guiraffe_gpui::test]
    fn filter_replaces_pending_work_and_preserves_expansion(cx: &mut TestAppContext) {
        let view = cx.new(|cx| {
            PropertyGrid::new(
                Rc::new(Data(
                    (1..=800).collect(),
                    Value::Number(10.),
                    Value::Number(5.),
                )),
                cx,
            )
        });
        view.update(cx, |view, cx| {
            view.set_expanded(0, true, cx);
            view.filter_rows("property".to_owned(), true, cx);
            view.filter_rows("settings".to_owned(), true, cx);
        });
        cx.run_until_parked();
        for _ in 0..3 {
            cx.background_executor
                .advance_clock(std::time::Duration::from_millis(2));
            cx.run_until_parked();
        }
        assert_eq!(view.read_with(cx, |view, _| view.row_count()), 1);
        assert_eq!(view.read_with(cx, |view, _| view.model_rank(0)), Some(0));
        view.update(cx, |view, cx| view.filter_rows(String::new(), true, cx));
        assert_eq!(view.read_with(cx, |view, _| view.row_count()), 801);
    }

    #[guiraffe_gpui::test]
    fn search_reveals_collapsed_matches_and_cancels_superseded_scans(cx: &mut TestAppContext) {
        let view = cx.new(|cx| {
            PropertyGrid::new(
                Rc::new(Data(
                    (1..=800).collect(),
                    Value::Number(10.),
                    Value::Number(5.),
                )),
                cx,
            )
        });
        let settle = |cx: &mut TestAppContext| {
            for _ in 0..4 {
                cx.background_executor
                    .advance_clock(std::time::Duration::from_millis(2));
                cx.run_until_parked();
            }
        };
        // A superseded scan never reveals: only the root matches "settings".
        view.update(cx, |view, cx| {
            view.filter_rows("property".to_owned(), true, cx);
            view.filter_rows("settings".to_owned(), true, cx);
        });
        settle(cx);
        assert!(!view.read_with(cx, |view, _| view.model.expanded(0)));
        assert_eq!(view.read_with(cx, |view, _| view.row_count()), 1);

        // Children of the collapsed root match: the root opens and stays as their path.
        view.update(cx, |view, cx| {
            view.filter_rows("property".to_owned(), true, cx)
        });
        assert!(view.read_with(cx, |view, _| {
            view.filter.as_ref().is_some_and(|f| f.pending)
        }));
        settle(cx);
        assert!(view.read_with(cx, |view, _| view.model.expanded(0)));
        assert_eq!(view.read_with(cx, |view, _| view.row_count()), 801);
        assert_eq!(view.read_with(cx, |view, _| view.model_rank(0)), Some(0));

        // Collapsing during a search is respected by the rescan; the root stays as the path.
        view.update(cx, |view, cx| view.set_expanded(0, false, cx));
        settle(cx);
        assert!(!view.read_with(cx, |view, _| view.model.expanded(0)));
        assert_eq!(view.read_with(cx, |view, _| view.row_count()), 1);
    }

    struct Editors {
        rows: [(Value, Value); 4],
        choices: [String; 2],
    }

    impl TreeSource for Editors {
        fn roots(&self) -> &[NodeId] {
            &[0, 1, 2, 3]
        }
        fn children(&self, _: NodeId) -> Children<'_> {
            Children::Ready(&[])
        }
        fn label(&self, id: NodeId) -> &str {
            ["Name", "Enabled", "Mode", "Accent"][id as usize]
        }
    }

    impl TreeData for Editors {
        fn property(&self, id: NodeId) -> Option<Property<'_>> {
            let (value, default) = self.rows.get(id as usize)?;
            Some(Property {
                value,
                default,
                choices: &self.choices,
                read_only: false,
            })
        }
    }

    #[guiraffe_gpui::test]
    fn property_controls_emit_typed_edits_and_reset(cx: &mut TestAppContext) {
        use guiraffe_gpui::test::{TestQueryExt, TestWindowExt};
        cx.update(|cx| {
            guiraffe_components::kit::base::init(cx);
            guiraffe_components::kit::init(cx);
            guiraffe_core::apply(Default::default(), cx);
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let source = Editors {
            rows: [
                (Value::Text("Current".into()), Value::Text("Default".into())),
                (Value::Bool(false), Value::Bool(false)),
                (Value::Enum("Auto".into()), Value::Enum("Auto".into())),
                (Value::Colour(0x123456), Value::Colour(0x123456)),
            ],
            choices: ["Auto".into(), "Manual".into()],
        };
        let view = cx.new(|cx| PropertyGrid::new(Rc::new(source), cx));
        let (_, window) = cx.add_window_view(|window, cx| {
            let events = events.clone();
            cx.subscribe(&view, move |_, _, event: &TreeEvent, _| {
                events.borrow_mut().push(event.clone())
            })
            .detach();
            guiraffe_components::kit::base::Root::new(view.clone(), window, cx)
        });
        window.run_until_parked();

        let checkbox =
            window.update(|window, _| window.find(("property-bool", 1usize)).bounds().center());
        window.simulate_click(checkbox, Modifiers::default());
        window.run_until_parked();
        assert!(
            events
                .borrow()
                .contains(&TreeEvent::Edited(1, Value::Bool(true)))
        );

        for (label, id, value) in [
            ("Manual", 2, Value::Enum("Manual".into())),
            ("Reset", 0, Value::Text("Default".into())),
        ] {
            let position = window.update(|window, _| window.find_by_label(label).bounds().center());
            window.simulate_click(position, Modifiers::default());
            window.run_until_parked();
            assert!(events.borrow().contains(&TreeEvent::Edited(id, value)));
        }

        for (label, text, id, value) in [
            ("Current", "Updated", 0, Value::Text("Updated".into())),
            ("#123456", "#abcdef", 3, Value::Colour(0xabcdef)),
        ] {
            let position = window.update(|window, _| window.find_by_label(label).bounds().center());
            window.simulate_click(position, Modifiers::default());
            window.run_until_parked();
            let input = view
                .read_with(window, |view, _| {
                    view.edit.as_ref().and_then(|edit| match &edit.input {
                        EditorInput::Single(input) => Some(input.clone()),
                        EditorInput::Multiline(_) | EditorInput::Components(_) => None,
                    })
                })
                .expect("value click opens the editor");
            window.update(|window, cx| {
                input.update(cx, |input, cx| input.set_value(text, window, cx))
            });
            window.simulate_keystrokes("enter");
            window.run_until_parked();
            assert!(events.borrow().contains(&TreeEvent::Edited(id, value)));
        }
    }

    /// Text fields for the editing tests: a read-only row and a collapsed group sit between
    /// "Name" and "Size", and "Notes" opts into a multi-line editor.
    struct Fields {
        values: [(Value, Value); 6],
        reset: Option<bool>,
    }

    const FIELDS: [&str; 6] = ["Name", "Locked", "Group", "Hidden", "Size", "Notes"];

    impl Fields {
        fn new() -> Self {
            let text = |text: &str| (Value::Text(text.into()), Value::Text(text.into()));
            Self {
                values: [
                    (Value::Text("Alpha".into()), Value::Text("Default".into())),
                    text("Fixed"),
                    text(""),
                    text("Inner"),
                    (Value::Number(3.), Value::Number(3.)),
                    text("One line"),
                ],
                reset: None,
            }
        }
    }

    impl TreeSource for Fields {
        fn roots(&self) -> &[NodeId] {
            &[0, 1, 2, 4, 5]
        }
        fn children(&self, id: NodeId) -> Children<'_> {
            Children::Ready(if id == 2 { &[3] } else { &[] })
        }
        fn label(&self, id: NodeId) -> &str {
            FIELDS.get(id as usize).copied().unwrap_or("")
        }
    }

    impl TreeData for Fields {
        fn property(&self, id: NodeId) -> Option<Property<'_>> {
            let (value, default) = self.values.get(id as usize).filter(|_| id != 2)?;
            Some(Property {
                value,
                default,
                choices: &[],
                read_only: id == 1,
            })
        }
        fn property_options(&self, id: NodeId) -> PropertyOptions<'_> {
            PropertyOptions {
                multiline_rows: (id == 5).then_some(4),
                reset_button: (id == 0).then_some(self.reset).flatten(),
                ..Default::default()
            }
        }
    }

    type Events = Rc<RefCell<Vec<TreeEvent>>>;

    fn open_fields(
        cx: &mut TestAppContext,
        source: Fields,
        build: impl FnOnce(PropertyGrid) -> PropertyGrid,
    ) -> (
        Entity<PropertyGrid>,
        &mut guiraffe_gpui::VisualTestContext,
        Events,
    ) {
        cx.update(|cx| {
            guiraffe_components::kit::base::init(cx);
            guiraffe_components::kit::init(cx);
            guiraffe_core::apply(Default::default(), cx);
        });
        let events: Events = Rc::new(RefCell::new(Vec::new()));
        let view = cx.new(|cx| build(PropertyGrid::new(Rc::new(source), cx)));
        let (_, window) = cx.add_window_view(|window, cx| {
            let events = events.clone();
            cx.subscribe(&view, move |_, _, event: &TreeEvent, _| {
                events.borrow_mut().push(event.clone())
            })
            .detach();
            guiraffe_components::kit::base::Root::new(view.clone(), window, cx)
        });
        window.run_until_parked();
        (view, window, events)
    }

    fn editing(
        view: &Entity<PropertyGrid>,
        window: &mut guiraffe_gpui::VisualTestContext,
    ) -> Option<NodeId> {
        view.read_with(window, |view, _| view.edit.as_ref().map(|edit| edit.id))
    }

    /// Replace the open editor's text.
    fn type_text(
        view: &Entity<PropertyGrid>,
        window: &mut guiraffe_gpui::VisualTestContext,
        text: &str,
    ) {
        let input = view.read_with(window, |view, _| {
            view.edit.as_ref().map(|edit| match &edit.input {
                EditorInput::Single(input) => Ok(input.clone()),
                EditorInput::Multiline(input) => Err(input.clone()),
                EditorInput::Components(_) => panic!("component editor"),
            })
        });
        window.update(|window, cx| match input {
            Some(Ok(input)) => input.update(cx, |input, cx| input.set_value(text, window, cx)),
            Some(Err(input)) => input.update(cx, |input, cx| input.set_value(text, window, cx)),
            None => panic!("no editor is open"),
        });
        window.run_until_parked();
    }

    fn click_label(window: &mut guiraffe_gpui::VisualTestContext, label: &str) {
        use guiraffe_gpui::test::TestQueryExt;
        let position = window.update(|window, _| window.find_by_label(label).bounds().center());
        window.simulate_click(position, Modifiers::default());
        window.run_until_parked();
    }

    /// The bounds of the row labelled `label` and of every other element with that label (the
    /// open editor), which must lie inside it.
    fn row_and_editor(
        window: &mut guiraffe_gpui::VisualTestContext,
        label: &str,
    ) -> (
        guiraffe_gpui::Bounds<guiraffe_gpui::Pixels>,
        Vec<guiraffe_gpui::Bounds<guiraffe_gpui::Pixels>>,
    ) {
        use guiraffe_gpui::test::TestQueryExt;
        window.update(|window, _| {
            let found = window.find_all_by_label(label);
            let row = found
                .iter()
                .find(|node| node.role() == Some(Role::TreeItem))
                .map(|node| node.bounds())
                .expect("row");
            let editor = found
                .iter()
                .filter(|node| node.role() != Some(Role::TreeItem))
                .map(|node| node.bounds())
                .collect();
            (row, editor)
        })
    }

    fn assert_editor_fits(window: &mut guiraffe_gpui::VisualTestContext, label: &str) -> f32 {
        let (row, editors) = row_and_editor(window, label);
        assert!(!editors.is_empty(), "{label}: no editor");
        for editor in editors {
            assert!(
                editor.top() >= row.top() && editor.bottom() <= row.bottom(),
                "{label}: editor {editor:?} spills out of row {row:?}"
            );
        }
        f32::from(row.size.height)
    }

    #[guiraffe_gpui::test]
    fn enter_commits_and_escape_cancels_single_line_text(cx: &mut TestAppContext) {
        use guiraffe_gpui::test::TestQueryExt;
        let (view, window, events) = open_fields(cx, Fields::new(), |grid| grid.focusable(true));
        click_label(window, "Alpha");
        assert!(view.read_with(window, |view, _| matches!(
            view.edit.as_ref().map(|edit| &edit.input),
            Some(EditorInput::Single(_))
        )));
        // No commit or cancel buttons by default.
        window.update(|window, _| {
            for label in ["Save", "Apply", "Cancel"] {
                assert!(window.try_find_by_label(label).is_none(), "{label} shown");
            }
        });
        type_text(&view, window, "Beta");
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        assert_eq!(editing(&view, window), None);
        assert_eq!(
            events.borrow().last(),
            Some(&TreeEvent::Edited(0, Value::Text("Beta".into())))
        );

        let count = events.borrow().len();
        click_label(window, "Alpha");
        type_text(&view, window, "Discarded");
        window.simulate_keystrokes("escape");
        window.run_until_parked();
        assert_eq!(editing(&view, window), None);
        assert_eq!(events.borrow().len(), count, "Escape emitted an edit");
    }

    #[guiraffe_gpui::test]
    fn tab_and_shift_tab_traverse_editable_visible_values(cx: &mut TestAppContext) {
        let (view, window, events) = open_fields(cx, Fields::new(), |grid| grid);
        click_label(window, "Alpha");
        type_text(&view, window, "Beta");
        // Skips the read-only row, the group row and the collapsed group's child.
        window.simulate_keystrokes("tab");
        window.run_until_parked();
        assert_eq!(editing(&view, window), Some(4));
        assert!(
            events
                .borrow()
                .contains(&TreeEvent::Edited(0, Value::Text("Beta".into())))
        );
        assert!(!view.read_with(window, |view, _| view.model.expanded(2)));
        assert!(view.read_with(window, |view, _| view.model.selected(4)));
        window.simulate_keystrokes("tab");
        window.run_until_parked();
        assert_eq!(editing(&view, window), Some(5));
        window.simulate_keystrokes("shift-tab shift-tab");
        window.run_until_parked();
        assert_eq!(editing(&view, window), Some(0));
        // Past the last editor Tab commits and closes.
        window.simulate_keystrokes("shift-tab");
        window.run_until_parked();
        assert_eq!(editing(&view, window), None);
        assert!(!view.read_with(window, |view, _| view.model.expanded(2)));
    }

    #[guiraffe_gpui::test]
    fn multiline_rows_grow_to_fit_then_cap_and_shrink(cx: &mut TestAppContext) {
        let (view, window, events) = open_fields(cx, Fields::new(), |grid| grid);
        let closed = assert_editor_fits_row_only(window, "Notes");
        click_label(window, "One line");
        assert!(view.read_with(window, |view, _| matches!(
            view.edit.as_ref().map(|edit| &edit.input),
            Some(EditorInput::Multiline(_))
        )));
        let one = assert_editor_fits(window, "Notes");
        assert_eq!(one, closed, "one line fits the default row");
        type_text(&view, window, "one\ntwo\nthree");
        window.run_until_parked();
        let three = assert_editor_fits(window, "Notes");
        assert!(three > one + 30., "three lines: {three} vs {one}");
        // The model's geometry agrees with the laid-out row.
        let geometry = view.read_with(window, |view, _| {
            let rank = view.display_rank(5).expect("rank");
            (view.row_top(rank + 1) - view.row_top(rank)) as f32
        });
        assert!((geometry - three).abs() < 1., "{geometry} vs {three}");
        type_text(&view, window, &"line\n".repeat(12));
        window.run_until_parked();
        let capped = assert_editor_fits(window, "Notes");
        assert!(
            capped > three && capped < one + 4. * 20.,
            "capped at {capped}"
        );
        type_text(&view, window, "short");
        window.run_until_parked();
        assert_eq!(assert_editor_fits(window, "Notes"), one);
        // Shift+Enter starts a new line; Enter commits the multi-line text.
        type_text(&view, window, "first");
        window.simulate_keystrokes("end shift-enter");
        window.simulate_input("second");
        window.run_until_parked();
        assert_eq!(editing(&view, window), Some(5));
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        assert_eq!(editing(&view, window), None);
        assert_eq!(
            events.borrow().last(),
            Some(&TreeEvent::Edited(5, Value::Text("first\nsecond".into())))
        );
    }

    fn assert_editor_fits_row_only(
        window: &mut guiraffe_gpui::VisualTestContext,
        label: &str,
    ) -> f32 {
        f32::from(row_and_editor(window, label).0.size.height)
    }

    #[guiraffe_gpui::test]
    fn editors_stay_inside_their_rows_at_every_density(cx: &mut TestAppContext) {
        let (view, window, _) = open_fields(cx, Fields::new(), |grid| {
            grid.edit_buttons(EditButtons::Labels)
        });
        for density in [
            RowDensity::Compact,
            RowDensity::Default,
            RowDensity::Comfortable,
        ] {
            view.update(window, |view, cx| {
                view.set_row_style(
                    RowStyle {
                        density,
                        ..Default::default()
                    },
                    cx,
                )
            });
            window.run_until_parked();
            for (value, label) in [("Alpha", "Name"), ("3", "Size"), ("One line", "Notes")] {
                click_label(window, value);
                let height = assert_editor_fits(window, label);
                assert_eq!(
                    f64::from(height),
                    density.height(),
                    "{label} {density:?} editor grew a one-line row"
                );
                window.simulate_keystrokes("escape");
                window.run_until_parked();
            }
        }
    }

    #[guiraffe_gpui::test]
    fn edit_buttons_commit_and_cancel(cx: &mut TestAppContext) {
        let (view, window, events) = open_fields(cx, Fields::new(), |grid| {
            grid.edit_buttons(EditButtons::Icons)
        });
        click_label(window, "Alpha");
        type_text(&view, window, "Dropped");
        click_label(window, "Cancel");
        assert_eq!(editing(&view, window), None);
        assert!(events.borrow().is_empty());
        click_label(window, "Alpha");
        type_text(&view, window, "Kept");
        click_label(window, "Apply");
        assert_eq!(editing(&view, window), None);
        assert_eq!(
            events.borrow().last(),
            Some(&TreeEvent::Edited(0, Value::Text("Kept".into())))
        );
    }

    /// Collapse motion composes with the editing options: an open editor and its
    /// buttons keep working while rows below an expanding group slide, rows are never
    /// highlighted with focus_row(false), and everything settles at the laid-out position.
    #[guiraffe_gpui::test]
    fn collapse_motion_composes_with_editing_options(cx: &mut TestAppContext) {
        use guiraffe_gpui::test::TestQueryExt;
        let (view, window, events) = open_fields(cx, Fields::new(), |grid| {
            grid.animate_layout(Some(true))
                .focus_row(false)
                .reset_button(false)
                .edit_buttons(EditButtons::Icons)
        });
        let top = |window: &mut guiraffe_gpui::VisualTestContext, label: &str| {
            window.update(|window, _| f32::from(window.find_by_label(label).bounds().origin.y))
        };
        let frame = |window: &mut guiraffe_gpui::VisualTestContext| {
            window
                .executor()
                .advance_clock(std::time::Duration::from_millis(16));
            window.update(|window, cx| window.simulate_next_frame(cx));
            window.run_until_parked();
        };
        let size_before = top(window, "Size");
        click_label(window, "Alpha");
        assert_eq!(editing(&view, window), Some(0));
        type_text(&view, window, "Moving");
        view.update(window, |view, cx| view.set_expanded(2, true, cx));
        window.run_until_parked();
        frame(window);
        // Mid-flight: the rows below the group start where they were and the editor stays open.
        let size_mid = top(window, "Size");
        assert!(
            size_mid < size_before + 32.,
            "Size jumped to its final row: {size_before} -> {size_mid}"
        );
        assert_eq!(editing(&view, window), Some(0));
        view.read_with(window, |view, _| {
            assert!((0..6).all(|id| !view.highlighted(id)), "focus_row(false)");
        });
        click_label(window, "Apply");
        assert_eq!(editing(&view, window), None);
        assert_eq!(
            events.borrow().last(),
            Some(&TreeEvent::Edited(0, Value::Text("Moving".into())))
        );
        for _ in 0..40 {
            frame(window);
        }
        let inner = top(window, "Inner");
        let size_after = top(window, "Size");
        assert!(inner > top(window, "Group"), "child below its group");
        assert!(size_after > inner, "Size settles below the new row");
        assert!(
            window.update(|window, _| window.try_find_by_label("Reset").is_none()),
            "reset_button(false) still hides Reset after the animation"
        );
        // Rows that moved stay editable at their settled position.
        click_label(window, "3");
        assert_eq!(editing(&view, window), Some(4));
    }

    #[guiraffe_gpui::test]
    fn focus_row_false_never_highlights(cx: &mut TestAppContext) {
        let (view, window, _) = open_fields(cx, Fields::new(), |grid| grid.focus_row(false));
        view.update(window, |view, cx| {
            view.model.select(0, false);
            cx.notify();
        });
        assert!(view.read_with(window, |view, _| view.model.selected(0)));
        click_label(window, "Alpha");
        window.simulate_keystrokes("tab");
        window.run_until_parked();
        assert_eq!(editing(&view, window), Some(4));
        view.read_with(window, |view, _| {
            assert!(!view.model.selected(4), "Tab moved the selection");
            for id in 0..6 {
                assert!(!view.highlighted(id), "row {id} highlighted");
            }
        });
        view.update(window, |view, cx| view.set_focus_row(true, cx));
        assert!(view.read_with(window, |view, _| view.highlighted(0)));
    }

    #[guiraffe_gpui::test]
    fn reset_button_is_configurable_per_grid_and_property(cx: &mut TestAppContext) {
        use guiraffe_gpui::test::TestQueryExt;
        let reset_shown = |window: &mut guiraffe_gpui::VisualTestContext| {
            window.run_until_parked();
            window.update(|window, _| window.try_find_by_label("Reset").is_some())
        };
        let (view, window, _) = open_fields(cx, Fields::new(), |grid| grid);
        assert!(reset_shown(window), "Reset shows by default");
        view.update(window, |view, cx| view.set_reset_button(false, cx));
        assert!(!reset_shown(window), "reset_button(false) hides Reset");
        let source = |reset| {
            Rc::new(Fields {
                reset,
                ..Fields::new()
            })
        };
        view.update(window, |view, cx| {
            view.replace_source(source(Some(true)), cx)
        });
        assert!(reset_shown(window), "per-property override shows Reset");
        view.update(window, |view, cx| {
            view.set_reset_button(true, cx);
            view.replace_source(source(Some(false)), cx);
        });
        assert!(!reset_shown(window), "per-property override hides Reset");
    }

    #[test]
    fn multiline_values_display_on_one_line() {
        assert_eq!(one_line("a\nb".into()), "a ↵ b");
        assert_eq!(one_line("plain".into()), "plain");
    }
}

pub(crate) mod document;
