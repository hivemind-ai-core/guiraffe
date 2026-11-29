//! Tabs: a GUIraffe-themed tab row keyed by stable host ids, with icons, badges and closable
//! tabs.
//!
//! The model ([`TabsDoc`]) lives in a [`Store`] ([`tabs_store`]). Hosts write it with
//! [`SetTabs`] and [`SetSelected`], which never come back as user events. Users select and
//! close tabs with the protocol's `select` and `close` actions (payload: the tab id), from the
//! pointer, the keyboard or any bus client alike, once the row is registered
//! ([`Tabs::register`]). Each applied action emits one [`TabsEvent`].
//!
//! Keyboard (roving focus): Left/Right move between tabs, Home/End jump, Enter/Space select,
//! Delete or Ctrl+W closes a closable tab.
//!
//! Size ([`TabsOptions::size`], the shared Xs/Sm/Md scale; Sm is the default) and variant
//! ([`TabsVariant`]: an underlined row or a compact pill/segmented row) set the hierarchy
//! between primary and secondary rows. Hosts change both with [`Tabs::set_size`] and
//! [`Tabs::set_variant`]; keyboard and bus behaviour are the same for every look.
//!
//! Overflow ([`TabsOptions::overflow`], on by default): when the row (or a vertical strip)
//! runs out of room, the first tab that doesn't fully fit and every tab after it move into
//! a trailing "…" menu ([`crate::overflow`]). The selected tab, and the tab with keyboard
//! focus, are swapped into the row instead of being hidden, so arrowing past the last
//! visible tab brings the next one in. Overflowed tabs stay on the bus: `select` and
//! `close` reach them as before. [`Tabs::set_hidden`] keeps tabs out of the row and the
//! menu altogether, and [`TabsOptions::trailing`] renders a slot after the row.

use std::{collections::BTreeSet, rc::Rc, sync::Arc};

use gpui_kit::{
    AnyElement, App, AppContext, Context, ElementId, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Render, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt, WeakEntity, Window,
    assets::IconName, component::Icon, div, prelude::*, px,
};
use guiraffe_core::{
    ColorName, GuiraffeTheme, Rgb, Size, StateKind, Variant,
    protocol::{
        Action, ActionBus, ActionError, Capabilities, ControlId, ControlSnapshot, Drive, Observe,
        Outcome, Source, names,
    },
    widget_value::Value,
};
use guiraffe_state::{Event, Fx, Store};

use crate::overflow::{OverflowRow, OverflowState, more_button};
use gpui_kit::component::menu::PopupMenuItem;

/// A tab's stable key, provided by the host. At most [`MAX_BUS_ID`](guiraffe_core::protocol::MAX_BUS_ID) (2^53 - 1): the
/// action bus carries it as an `f64` and rejects larger ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(pub u64);

impl From<u64> for TabId {
    fn from(id: u64) -> Self {
        Self(id)
    }
}

/// One tab.
#[derive(Debug, Clone, PartialEq)]
pub struct TabItem {
    pub id: TabId,
    pub label: SharedString,
    pub icon: Option<IconName>,
    /// A short count or note shown as a pill after the label.
    pub badge: Option<SharedString>,
    pub closable: bool,
    pub disabled: bool,
    /// Hover text. A vertical strip shows the label when this is unset, since its labels
    /// can be ellipsized.
    pub tooltip: Option<SharedString>,
    /// The name announced to assistive technology when it differs from the visible label
    /// (an icon and "Ins" announced as "Instrument").
    pub accessibility_label: Option<SharedString>,
}

impl TabItem {
    pub fn new(id: impl Into<TabId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            badge: None,
            closable: false,
            disabled: false,
            tooltip: None,
            accessibility_label: None,
        }
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// The accessible name: the accessibility label, else the visible label.
    pub fn accessible_name(&self) -> &SharedString {
        self.accessibility_label.as_ref().unwrap_or(&self.label)
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    pub fn closable(mut self) -> Self {
        self.closable = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// The tab row's model.
#[derive(Debug, Clone, PartialEq)]
pub struct TabsDoc {
    tabs: Arc<Vec<TabItem>>,
    pub selected: Option<TabId>,
}

/// What a [`TabsAction`] changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabsChange {
    Selected {
        id: TabId,
    },
    /// `selected` is the selection after the close.
    Closed {
        id: TabId,
        selected: Option<TabId>,
    },
}

/// A user action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabsAction {
    Select(TabId),
    Close(TabId),
}

impl TabsDoc {
    /// Tabs in order; the first enabled one is selected.
    pub fn new(tabs: Vec<TabItem>) -> Self {
        let mut doc = Self {
            tabs: Arc::new(Vec::new()),
            selected: None,
        };
        doc.set_tabs(tabs);
        doc
    }

    pub fn tabs(&self) -> &[TabItem] {
        &self.tabs
    }

    pub fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    pub fn tab(&self, id: TabId) -> Option<&TabItem> {
        self.tabs.iter().find(|t| t.id == id)
    }

    /// Replace the tabs (later duplicates of an id are dropped). The selection is kept while
    /// its tab exists, else the first enabled tab is selected.
    pub fn set_tabs(&mut self, tabs: Vec<TabItem>) -> bool {
        let mut seen = BTreeSet::new();
        let tabs: Vec<TabItem> = tabs.into_iter().filter(|t| seen.insert(t.id)).collect();
        let changed = *self.tabs != tabs;
        if changed {
            self.tabs = Arc::new(tabs);
        }
        let selected = self
            .selected
            .filter(|id| self.tab(*id).is_some())
            .or_else(|| self.tabs.iter().find(|t| !t.disabled).map(|t| t.id));
        let moved = selected != self.selected;
        self.selected = selected;
        changed || moved
    }

    /// Apply a user action; `None` for a no-op or refused one.
    pub fn apply(&mut self, action: TabsAction) -> Option<TabsChange> {
        match action {
            TabsAction::Select(id) => {
                let tab = self.tab(id).filter(|t| !t.disabled)?;
                (self.selected != Some(tab.id)).then(|| {
                    self.selected = Some(id);
                    TabsChange::Selected { id }
                })
            }
            TabsAction::Close(id) => {
                let i = self.index_of(id)?;
                if !self.tabs[i].closable || self.tabs[i].disabled {
                    return None;
                }
                Arc::make_mut(&mut self.tabs).remove(i);
                if self.selected == Some(id) {
                    // The tab that took its place, else the one before it.
                    let enabled = |t: &&TabItem| !t.disabled;
                    self.selected = self.tabs[i.min(self.tabs.len())..]
                        .iter()
                        .find(enabled)
                        .or_else(|| {
                            self.tabs[..i.min(self.tabs.len())]
                                .iter()
                                .rev()
                                .find(enabled)
                        })
                        .map(|t| t.id);
                }
                Some(TabsChange::Closed {
                    id,
                    selected: self.selected,
                })
            }
        }
    }
}

fn id_payload(action: &Action) -> Result<TabId, ActionError> {
    let v = match &action.payload {
        Value::Num(n) => *n,
        p => p
            .field(&[SharedString::new_static("id")])
            .as_f64()
            .ok_or(ActionError::Invalid("tab id"))?,
    };
    guiraffe_core::protocol::bus_id(v)
        .map(TabId)
        .ok_or(ActionError::Invalid("tab id"))
}

impl TabsAction {
    /// The erased form: `select` or `close` with the tab id as a number.
    pub fn to_action(self) -> Action {
        let (name, id) = match self {
            Self::Select(id) => (names::SELECT, id),
            Self::Close(id) => (names::CLOSE, id),
        };
        Action {
            name: SharedString::new_static(name),
            payload: Value::Num(id.0 as f64),
        }
    }

    pub fn decode(action: &Action) -> Result<Self, ActionError> {
        match action.name.as_ref() {
            names::SELECT => Ok(Self::Select(id_payload(action)?)),
            names::CLOSE => Ok(Self::Close(id_payload(action)?)),
            _ => Err(ActionError::Unsupported),
        }
    }
}

impl From<TabsChange> for Value {
    fn from(c: TabsChange) -> Self {
        let field = |k: &'static str, v: Value| (SharedString::new_static(k), v);
        let id = |t: TabId| Value::Num(t.0 as f64);
        let fields = match c {
            TabsChange::Selected { id: t } => vec![
                field("kind", Value::Str("selected".into())),
                field("id", id(t)),
            ],
            TabsChange::Closed { id: t, selected } => vec![
                field("kind", Value::Str("closed".into())),
                field("id", id(t)),
                field("selected", selected.map_or(Value::Null, id)),
            ],
        };
        Value::Record(Arc::new(fields.into_iter().collect()))
    }
}

/// A store for a tab row (no undo: selection and closing are view state for most hosts).
pub fn tabs_store(doc: TabsDoc, cx: &mut App) -> Store<TabsDoc> {
    Store::new(doc, cx)
}

#[derive(Debug, Clone, Copy)]
struct ApplyTabsAction(TabsAction);

impl Event<TabsDoc> for ApplyTabsAction {
    fn handle(self, fx: &mut Fx<'_, TabsDoc>) {
        let mut next = fx.state().clone();
        if next.apply(self.0).is_some() {
            fx.set(next);
        }
    }
}

/// Host write: replace the tabs. Never echoes.
#[derive(Debug, Clone)]
pub struct SetTabs(pub Vec<TabItem>);

impl Event<TabsDoc> for SetTabs {
    fn handle(self, fx: &mut Fx<'_, TabsDoc>) {
        let mut next = fx.state().clone();
        if next.set_tabs(self.0) {
            fx.set(next);
        }
    }
    fn undoable(&self) -> bool {
        false
    }
}

/// Host write: the selection (ignored for a missing or disabled tab). Never echoes.
#[derive(Debug, Clone, Copy)]
pub struct SetSelected(pub TabId);

impl Event<TabsDoc> for SetSelected {
    fn handle(self, fx: &mut Fx<'_, TabsDoc>) {
        if fx.state().tab(self.0).is_some_and(|t| !t.disabled)
            && fx.state().selected != Some(self.0)
        {
            fx.update(|d| d.selected = Some(self.0));
        }
    }
    fn undoable(&self) -> bool {
        false
    }
}

/// Emitted per applied user action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabsEvent {
    Selected(TabId),
    Closed {
        id: TabId,
        selected: Option<TabId>,
    },
    /// The already selected tab was activated again (click, Enter or Space). Opt in with
    /// [`TabsOptions::reselect_events`]; a host can collapse its panel on it. Nothing in the
    /// model changes, so it is not a bus action.
    Reselected {
        id: TabId,
        source: Source,
    },
}

/// Renders the slot after the visible tabs (the overflow hook).
pub type TabsTrailing = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// The row's look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabsVariant {
    /// Tabs on a baseline; the selected one has an accent underline (primary rows).
    #[default]
    Underline,
    /// A compact segmented row: tabs on a recessed track, the selected one a raised pill
    /// (secondary rows such as tool modes).
    Pill,
}

/// Which way the tabs run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabsOrientation {
    /// A row; Left/Right move between tabs.
    #[default]
    Horizontal,
    /// A fixed-width strip with tabs stacked top to bottom; Up/Down move between tabs and
    /// labels ellipsize.
    Vertical,
}

/// One keyboard step through the visible, enabled tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabStep {
    Previous,
    Next,
    First,
    Last,
}

/// The navigation key for `orientation`: Left/Right for a row, Up/Down for a strip, and
/// Home/End for both. Keys of the other axis do nothing, so they stay free for the host.
pub fn tab_step(key: &str, orientation: TabsOrientation) -> Option<TabStep> {
    match (key, orientation) {
        ("left", TabsOrientation::Horizontal) | ("up", TabsOrientation::Vertical) => {
            Some(TabStep::Previous)
        }
        ("right", TabsOrientation::Horizontal) | ("down", TabsOrientation::Vertical) => {
            Some(TabStep::Next)
        }
        ("home", _) => Some(TabStep::First),
        ("end", _) => Some(TabStep::Last),
        _ => None,
    }
}

/// Pixel metrics of one size, derived from the shared size tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabMetrics {
    pub height: f32,
    pub pad_x: f32,
    pub gap: f32,
    pub font: f32,
    pub icon: f32,
    pub badge_font: f32,
}

/// Metrics for `size`; sizes above Md are clamped to Md (the issue's Xs/Sm/Md scale).
/// Sm reproduces the original row (32 px high, 12 px padding, 13 px text).
pub fn tab_metrics(size: Size) -> TabMetrics {
    let size = size.min(Size::Md);
    let pad_x = size.spacing();
    TabMetrics {
        height: size.control_height() - 4.,
        pad_x,
        gap: pad_x / 2.,
        font: size.font_size() - 1.,
        icon: size.icon_size() + 2.,
        badge_font: size.font_size() - 4.,
    }
}

#[derive(Clone)]
pub struct TabsOptions {
    /// Rendered after the last visible tab; an overflow row puts its "…" menu here.
    pub trailing: Option<TabsTrailing>,
    /// Xs, Sm (default) or Md.
    pub size: Size,
    pub variant: TabsVariant,
    pub orientation: TabsOrientation,
    /// Width of a vertical strip; `None` is twice the tab height (64 px at Sm). Ignored
    /// for a row.
    pub strip_width: Option<f32>,
    /// Emit [`TabsEvent::Reselected`] when the selected tab is activated again.
    pub reselect_events: bool,
    /// Move tabs that don't fit into a trailing "…" menu (default). Off, the row clips.
    pub overflow: bool,
    /// The selection colour of this row: the underline, the strip's bar and the pill chip.
    /// `None` follows the theme's [`selected`](GuiraffeTheme::selected) token.
    pub selected_color: Option<ColorName>,
}

impl Default for TabsOptions {
    fn default() -> Self {
        Self {
            trailing: None,
            size: Size::Sm,
            variant: TabsVariant::Underline,
            orientation: TabsOrientation::Horizontal,
            strip_width: None,
            reselect_events: false,
            overflow: true,
            selected_color: None,
        }
    }
}

impl TabsOptions {
    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }
    pub fn variant(mut self, variant: TabsVariant) -> Self {
        self.variant = variant;
        self
    }
    pub fn orientation(mut self, orientation: TabsOrientation) -> Self {
        self.orientation = orientation;
        self
    }
    /// A vertical strip: tabs stacked top to bottom.
    pub fn vertical(self) -> Self {
        self.orientation(TabsOrientation::Vertical)
    }
    /// Opt in to [`TabsEvent::Reselected`].
    pub fn reselect_events(mut self, enabled: bool) -> Self {
        self.reselect_events = enabled;
        self
    }
    pub fn strip_width(mut self, width: f32) -> Self {
        self.strip_width = Some(width);
        self
    }
    /// Turn the "…" overflow menu on (default) or off.
    pub fn overflow(mut self, enabled: bool) -> Self {
        self.overflow = enabled;
        self
    }
    /// This row's selection colour, over the theme's
    /// [`selected`](GuiraffeTheme::selected) token.
    pub fn selected_color(mut self, color: ColorName) -> Self {
        self.selected_color = Some(color);
        self
    }
}

/// What a selected tab paints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabSelection {
    /// The underline of a row and the bar on a vertical strip's inner edge.
    pub indicator: Rgb,
    /// The pill variant's chip.
    pub chip: Rgb,
    /// The selected pill's label on the chip.
    pub chip_label: Rgb,
}

/// The selection colours of a row in `color` (`None`: the theme's token). With neither
/// set, the primary underline and the raised neutral chip as before; with either, the
/// contrast-checked [`GuiraffeTheme::selected_colors`] for the underline and the chip alike.
pub fn tab_selection(theme: &GuiraffeTheme, color: Option<ColorName>) -> TabSelection {
    if color.is_none() && !theme.has_selected() {
        let s = theme.surfaces();
        return TabSelection {
            indicator: theme.variant(None, Variant::Filled).background,
            chip: s.raised,
            chip_label: s.text,
        };
    }
    let sel = theme.selected_colors(color);
    TabSelection {
        indicator: sel.fill,
        chip: sel.fill,
        chip_label: sel.foreground,
    }
}

/// The width of a vertical strip: the option when finite and positive, else twice the tab
/// height of `size`.
pub fn strip_width(options: &TabsOptions) -> f32 {
    options
        .strip_width
        .filter(|w| w.is_finite() && *w > 0.)
        .unwrap_or(tab_metrics(options.size).height * 2.)
}

/// A tab as the overflow menu lists it: id, label, icon, disabled.
type MenuTab = (TabId, SharedString, Option<IconName>, bool);

/// The tab row.
pub struct Tabs {
    store: Store<TabsDoc>,
    doc: guiraffe_state::Selected<TabsDoc>,
    options: TabsOptions,
    hidden: BTreeSet<TabId>,
    /// The tab with roving keyboard focus.
    focused: Option<TabId>,
    focus: FocusHandle,
    id: Option<ControlId>,
    /// Test hook: draw the focus ring without keyboard focus (goldens).
    force_ring: bool,
    /// What the overflow row showed last frame (indices into the non-hidden tabs).
    overflow: OverflowState,
}

impl EventEmitter<TabsEvent> for Tabs {}

impl Focusable for Tabs {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn route(
    view: &WeakEntity<Tabs>,
    action: TabsAction,
    source: Source,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(entity) = view.upgrade() else { return };
    match entity.read(cx).id {
        Some(id) => {
            ActionBus::dispatch(id, &action.to_action(), source, window, cx).ok();
        }
        None => {
            entity.update(cx, |tabs, cx| tabs.perform(action, cx).ok());
        }
    }
}

/// Pointer or keyboard activation of a tab: a reselect event for the selected tab when the
/// host opted in, otherwise a `select` action.
fn activate(view: &WeakEntity<Tabs>, id: TabId, source: Source, window: &mut Window, cx: &mut App) {
    let Some(entity) = view.upgrade() else { return };
    if !entity.update(cx, |tabs, cx| tabs.reselect(id, source, cx)) {
        route(view, TabsAction::Select(id), source, window, cx);
    }
}

impl Tabs {
    pub fn new(store: Store<TabsDoc>, options: TabsOptions, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            doc: store.select(cx, |d: &TabsDoc| d.clone()),
            store,
            options,
            hidden: BTreeSet::new(),
            focused: None,
            focus: cx.focus_handle(),
            id: None,
            force_ring: false,
            overflow: OverflowState::new(),
        })
    }

    /// The tabs in the "…" menu as of the last frame, in order.
    pub fn overflowed(&self, cx: &App) -> Vec<TabId> {
        let split = self.overflow.split();
        let visible: Vec<TabId> = self.visible(self.doc(cx)).map(|t| t.id).collect();
        split
            .hidden()
            .filter_map(|i| visible.get(i).copied())
            .collect()
    }

    /// Turn the overflow menu on or off (window-free host write); notifies only on a change.
    pub fn set_overflow(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.options.overflow != enabled {
            self.options.overflow = enabled;
            cx.notify();
        }
    }

    /// Register on the window's action bus at `path` (`select` and `close`).
    pub fn register(view: &Entity<Self>, path: &str, window: &Window, cx: &mut App) -> ControlId {
        let id = ActionBus::register(
            path,
            view,
            "tabs",
            Capabilities::SELECT | Capabilities::CLOSE,
            window,
            cx,
        );
        view.update(cx, |t, _| t.id = Some(id));
        id
    }

    pub fn store(&self) -> &Store<TabsDoc> {
        &self.store
    }

    pub fn doc<'a>(&self, cx: &'a App) -> &'a TabsDoc {
        self.doc.get(cx)
    }

    pub fn selected(&self, cx: &App) -> Option<TabId> {
        self.doc(cx).selected
    }

    /// Test hook for goldens: give `id` the roving focus and draw its focus ring.
    #[doc(hidden)]
    pub fn focus_for_snapshot(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        self.focused = Some(id);
        self.force_ring = true;
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The tab with keyboard focus.
    pub fn focused_tab(&self) -> Option<TabId> {
        self.focused
    }

    /// Change the size (window-free host write); notifies only on a change.
    pub fn set_size(&mut self, size: Size, cx: &mut Context<Self>) {
        if self.options.size != size {
            self.options.size = size;
            cx.notify();
        }
    }

    /// Change the variant (window-free host write); notifies only on a change.
    pub fn set_variant(&mut self, variant: TabsVariant, cx: &mut Context<Self>) {
        if self.options.variant != variant {
            self.options.variant = variant;
            cx.notify();
        }
    }

    /// Emit [`TabsEvent::Reselected`] when reselect events are on and `id` is the enabled,
    /// selected tab. Returns whether it did (the caller then routes nothing).
    pub fn reselect(&mut self, id: TabId, source: Source, cx: &mut Context<Self>) -> bool {
        let doc = self.doc(cx);
        let hit = self.options.reselect_events
            && doc.selected == Some(id)
            && doc.tab(id).is_some_and(|t| !t.disabled);
        if hit {
            cx.emit(TabsEvent::Reselected { id, source });
        }
        hit
    }

    /// Turn reselect events on or off (window-free host write).
    pub fn set_reselect_events(&mut self, enabled: bool) {
        self.options.reselect_events = enabled;
    }

    /// Change the orientation (window-free host write); notifies only on a change.
    pub fn set_orientation(&mut self, orientation: TabsOrientation, cx: &mut Context<Self>) {
        if self.options.orientation != orientation {
            self.options.orientation = orientation;
            cx.notify();
        }
    }

    pub fn orientation(&self) -> TabsOrientation {
        self.options.orientation
    }

    pub fn size(&self) -> Size {
        self.options.size
    }

    pub fn variant(&self) -> TabsVariant {
        self.options.variant
    }

    /// Change this row's selection colour (`None` follows the theme's token); a
    /// window-free host write that notifies only on a change.
    pub fn set_selected_color(&mut self, color: Option<ColorName>, cx: &mut Context<Self>) {
        if self.options.selected_color != color {
            self.options.selected_color = color;
            cx.notify();
        }
    }

    /// This row's own selection colour, if it has one.
    pub fn selected_color(&self) -> Option<ColorName> {
        self.options.selected_color
    }

    /// Keep these tabs out of the row (an overflow row lists them in its menu). They stay
    /// selectable over the bus.
    pub fn set_hidden(&mut self, hidden: impl IntoIterator<Item = TabId>, cx: &mut Context<Self>) {
        let hidden: BTreeSet<TabId> = hidden.into_iter().collect();
        if hidden != self.hidden {
            self.hidden = hidden;
            cx.notify();
        }
    }

    /// Apply a user action; emits one [`TabsEvent`].
    pub fn perform(
        &mut self,
        action: TabsAction,
        cx: &mut Context<Self>,
    ) -> Result<Option<TabsChange>, ActionError> {
        let mut next = self.doc(cx).clone();
        let Some(change) = next.apply(action) else {
            return Ok(None);
        };
        self.store.dispatch_now(ApplyTabsAction(action), cx);
        if let TabsChange::Closed { id, selected } = change {
            if self.focused == Some(id) {
                self.focused = selected;
            }
            cx.emit(TabsEvent::Closed { id, selected });
        } else if let TabsChange::Selected { id } = change {
            cx.emit(TabsEvent::Selected(id));
        }
        cx.notify();
        Ok(Some(change))
    }

    fn visible<'a>(&'a self, doc: &'a TabsDoc) -> impl Iterator<Item = &'a TabItem> + 'a {
        doc.tabs().iter().filter(|t| !self.hidden.contains(&t.id))
    }

    /// The keyboard map; returns the action to route.
    fn key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) -> Option<TabsAction> {
        let doc = self.doc(cx).clone();
        let visible: Vec<&TabItem> = self.visible(&doc).filter(|t| !t.disabled).collect();
        if visible.is_empty() {
            return None;
        }
        let at = self
            .focused
            .or(doc.selected)
            .and_then(|id| visible.iter().position(|t| t.id == id))
            .unwrap_or(0);
        let m = &e.keystroke.modifiers;
        let move_to = |i: usize| visible[i].id;
        let step = tab_step(e.keystroke.key.as_str(), self.options.orientation);
        let next = match e.keystroke.key.as_str() {
            _ if step.is_some() => step.map(|step| match step {
                TabStep::Previous => move_to(at.saturating_sub(1)),
                TabStep::Next => move_to((at + 1).min(visible.len() - 1)),
                TabStep::First => move_to(0),
                TabStep::Last => move_to(visible.len() - 1),
            }),
            "enter" | "space" => return Some(TabsAction::Select(visible[at].id)),
            "delete" => {
                return visible[at]
                    .closable
                    .then_some(TabsAction::Close(visible[at].id));
            }
            "w" if m.control || m.platform => {
                return visible[at]
                    .closable
                    .then_some(TabsAction::Close(visible[at].id));
            }
            _ => None,
        };
        if let Some(id) = next
            && self.focused != Some(id)
        {
            self.focused = Some(id);
            cx.notify();
        }
        None
    }
}

impl Observe for Tabs {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, cx: &App) -> ControlSnapshot {
        let doc = self.doc(cx);
        ControlSnapshot {
            value: doc.selected.map(|id| Value::Num(id.0 as f64)),
            selected: doc
                .selected
                .and_then(|id| doc.index_of(id))
                .map(|i| Rc::from([i].as_slice())),
            ..Default::default()
        }
    }
}

/// The bus outcome of a [`TabsAction`].
pub struct TabsOutcome(pub Option<TabsChange>);

impl From<TabsOutcome> for Outcome {
    fn from(o: TabsOutcome) -> Self {
        o.0.map_or(Outcome::EMPTY, |c| Outcome(c.into()))
    }
}

impl Drive for Tabs {
    type Action = TabsAction;
    type Output = TabsOutcome;
    fn decode(action: &Action) -> Result<TabsAction, ActionError> {
        TabsAction::decode(action)
    }
    fn apply(
        &mut self,
        action: TabsAction,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TabsOutcome, ActionError> {
        self.perform(action, cx).map(TabsOutcome)
    }
}

/// Element id of tab `id` (for tests and accessibility).
pub fn tab_element_id(id: TabId) -> ElementId {
    ElementId::NamedInteger("tab".into(), id.0)
}

/// Element id of tab `id`'s close button.
pub fn tab_close_id(id: TabId) -> ElementId {
    ElementId::NamedInteger("tab-close".into(), id.0)
}

/// Element id of the row's "…" overflow button.
pub fn tabs_more_id() -> ElementId {
    ElementId::Name("tabs-more".into())
}

impl Render for Tabs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let doc = self.doc(cx).clone();
        let theme = GuiraffeTheme::global(cx).clone();
        let s = theme.surfaces();
        let selection = tab_selection(&theme, self.options.selected_color);
        let accent = selection.indicator.to_hsla();
        let hover = theme
            .state(StateKind::Hover, Variant::Subtle, None)
            .background
            .to_hsla();
        let disabled = theme
            .state(StateKind::Disabled, Variant::Subtle, None)
            .foreground
            .to_hsla();
        let ring = theme
            .state(StateKind::FocusRing, Variant::Default, None)
            .border
            .to_hsla();
        let ring_on = self.force_ring || guiraffe_core::ring_visible(&self.focus, window);
        let badge_bg = theme.variant(None, Variant::Light).background.to_hsla();
        let badge_fg = theme.variant(None, Variant::Light).foreground.to_hsla();
        let m = tab_metrics(self.options.size);
        let pill = self.options.variant == TabsVariant::Pill;
        let (chip, chip_label) = (selection.chip.to_hsla(), selection.chip_label.to_hsla());
        let coloured = self.options.selected_color.or(theme.selected).is_some();
        let radius = theme.default_radius.radius();
        // Pills sit inside the track's padding, so they are a little shorter than the row.
        let inset = if pill { (m.gap / 3.).max(2.) } else { 0. };
        let tab_height = m.height - 2. * inset;
        let vertical = self.options.orientation == TabsOrientation::Vertical;
        let strip = strip_width(&self.options);
        // A tab's rounded corners face away from the baseline (or the strip's inner edge).
        let round = move |d: gpui_kit::Div| {
            if pill {
                d.rounded(px(radius))
            } else if vertical {
                d.rounded_r(px(radius))
            } else {
                d.rounded_t(px(radius))
            }
        };
        let view = cx.weak_entity();
        let shown: Vec<&TabItem> = self.visible(&doc).collect();
        let overflow = self.options.overflow.then(|| {
            let index = |id: Option<TabId>| id.and_then(|id| shown.iter().position(|t| t.id == id));
            let keyboard = self.focus.is_focused(window);
            let pins = [
                index(doc.selected),
                if keyboard { index(self.focused) } else { None },
            ];
            let entries: Rc<[MenuTab]> = shown
                .iter()
                .map(|t| (t.id, t.label.clone(), t.icon, t.disabled))
                .collect();
            let state = self.overflow.clone();
            let view = view.clone();
            let selected = doc.selected;
            let more = more_button(
                tabs_more_id(),
                "More tabs",
                self.options.size,
                false,
                None,
                move |mut menu, _, _| {
                    for i in state.split().hidden() {
                        let Some((id, label, icon, disabled)) = entries.get(i).cloned() else {
                            continue;
                        };
                        let view = view.clone();
                        let mut item = PopupMenuItem::new(label)
                            .disabled(disabled)
                            .checked(selected == Some(id))
                            .on_click(move |_, window, cx| {
                                activate(&view, id, Source::Pointer, window, cx)
                            });
                        if let Some(icon) = icon {
                            item = item.icon(icon);
                        }
                        menu = menu.item(item);
                    }
                    menu
                },
            );
            (pins, more)
        });
        let tabs = shown.into_iter().map(|tab| {
            let selected = doc.selected == Some(tab.id);
            let focused = ring_on && self.focused.or(doc.selected) == Some(tab.id);
            let id = tab.id;
            let select = {
                let view = view.clone();
                move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
                    activate(&view, id, Source::Pointer, window, cx)
                }
            };
            div()
                .id(tab_element_id(tab.id))
                .test_support()
                .role(Role::Tab)
                .aria_label(tab.accessible_name().clone())
                .aria_selected(selected)
                .relative()
                .flex()
                .items_center()
                .gap(px(m.gap))
                .h(px(tab_height))
                .map(|d| {
                    if vertical {
                        // Fixed strip: the tab fills it and its label ellipsizes.
                        d.w_full().min_w_0().px(px(m.gap))
                    } else {
                        d.px(px(m.pad_x))
                    }
                })
                .map(|d| {
                    if pill {
                        d.rounded(px(radius))
                    } else if vertical {
                        d.rounded_r(px(radius))
                    } else {
                        d.rounded_t(px(radius))
                    }
                })
                .when_some(
                    tab.tooltip
                        .clone()
                        .or_else(|| vertical.then(|| tab.label.clone())),
                    |d, tip| {
                        d.tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                .build(window, cx)
                        })
                    },
                )
                .when(pill && selected, |d| d.bg(chip))
                .text_color(if tab.disabled {
                    disabled
                } else if selected && pill {
                    chip_label
                } else if selected {
                    s.text.to_hsla()
                } else {
                    s.dimmed.to_hsla()
                })
                .when(selected, |d| d.font_weight(gpui_kit::FontWeight::SEMIBOLD))
                .when(!tab.disabled, |d| {
                    d.cursor_pointer()
                        // A coloured chip keeps its fill under the pointer.
                        .when(!(pill && selected && coloured), |d| {
                            d.hover(move |st| st.bg(hover))
                        })
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(select)
                })
                .when_some(tab.icon, |d, icon| {
                    d.child(Icon::new(icon).size(px(m.icon)))
                })
                .map(|d| {
                    if vertical {
                        d.child(div().flex_1().min_w_0().truncate().child(tab.label.clone()))
                    } else {
                        d.child(tab.label.clone())
                    }
                })
                .when_some(tab.badge.clone(), |d, badge| {
                    d.child(
                        div()
                            .px(px(6.))
                            .rounded(px(8.))
                            .text_size(px(m.badge_font))
                            .bg(badge_bg)
                            .text_color(badge_fg)
                            .child(badge),
                    )
                })
                .when(tab.closable && !tab.disabled, |d| {
                    let view = view.clone();
                    d.child(
                        div()
                            .id(tab_close_id(id))
                            .test_support()
                            .role(Role::Button)
                            .aria_label(SharedString::from(format!("Close {}", tab.label)))
                            .rounded(px(3.))
                            .hover(move |st| st.bg(hover))
                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                route(&view, TabsAction::Close(id), Source::Pointer, window, cx)
                            })
                            .child(Icon::new(IconName::Close).size(px(m.icon - 4.))),
                    )
                })
                // Underline selection: an accent underline (a shape cue, not colour alone);
                // pill selection is the raised chip plus the semibold label.
                .when(selected && !pill, |d| {
                    d.child(div().absolute().bg(accent).map(|bar| {
                        if vertical {
                            // On the strip's inner (leading) edge.
                            bar.left_0().top_0().bottom_0().w(px(2.))
                        } else {
                            bar.left_0().right_0().bottom_0().h(px(2.))
                        }
                    }))
                })
                // Focus ring as an overlay: focus never changes layout.
                .when(focused, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .map(round)
                            .border_1()
                            .border_color(ring),
                    )
                })
        });
        let trailing = self.options.trailing.clone().map(|t| t(window, cx));
        div()
            .id("tabs")
            .test_support()
            .role(Role::TabList)
            .track_focus(&self.focus)
            .key_context("Tabs")
            .on_key_down({
                let view = view.clone();
                move |e: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                    let Some(tabs) = view.upgrade() else { return };
                    let action = tabs.update(cx, |t, cx| t.key(e, cx));
                    if let Some(action) = action {
                        match action {
                            TabsAction::Select(id) => {
                                activate(&view, id, Source::Keyboard, window, cx)
                            }
                            action => route(&view, action, Source::Keyboard, window, cx),
                        }
                    }
                }
            })
            .flex()
            .when(vertical, |strip_el| {
                strip_el.flex_col().w(px(strip)).flex_shrink_0()
            })
            .map(|row| {
                if pill {
                    row.when(!vertical, |r| r.items_center())
                        .gap(px(inset))
                        .p(px(inset))
                        .rounded(px(radius + inset))
                        .bg(s.track.to_hsla())
                } else if vertical {
                    row.border_l_1().border_color(s.border.to_hsla())
                } else {
                    row.items_end()
                        .border_b_1()
                        .border_color(s.border.to_hsla())
                }
            })
            .text_size(px(m.font))
            .map(|root| match overflow {
                Some((pins, more)) => root.min_w_0().child(
                    OverflowRow::new(&self.overflow)
                        .axis(if vertical {
                            gpui_kit::Axis::Vertical
                        } else {
                            gpui_kit::Axis::Horizontal
                        })
                        .spacing(inset)
                        .pins(pins)
                        .items(tabs)
                        .more(more)
                        .map(|row| {
                            if vertical {
                                row.flex_col().min_h_0()
                            } else if pill {
                                row.items_center().min_w_0()
                            } else {
                                row.items_end().min_w_0()
                            }
                        }),
                ),
                None => root.children(tabs),
            })
            .children(trailing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> TabsDoc {
        TabsDoc::new(vec![
            TabItem::new(1, "Mixer").closable(),
            TabItem::new(2, "Piano").closable(),
            TabItem::new(3, "Off").disabled(true),
            TabItem::new(4, "Browser").closable(),
        ])
    }

    #[test]
    fn select_refuses_missing_and_disabled_tabs() {
        let mut d = doc();
        assert_eq!(d.selected, Some(TabId(1)));
        assert_eq!(
            d.apply(TabsAction::Select(TabId(2))),
            Some(TabsChange::Selected { id: TabId(2) })
        );
        assert_eq!(d.apply(TabsAction::Select(TabId(2))), None);
        assert_eq!(d.apply(TabsAction::Select(TabId(3))), None, "disabled");
        assert_eq!(d.apply(TabsAction::Select(TabId(9))), None, "missing");
    }

    #[test]
    fn closing_the_selected_tab_selects_its_right_then_left_neighbour() {
        let mut d = doc();
        d.apply(TabsAction::Select(TabId(2)));
        assert_eq!(
            d.apply(TabsAction::Close(TabId(2))),
            Some(TabsChange::Closed {
                id: TabId(2),
                selected: Some(TabId(4))
            }),
            "the next enabled tab to the right (3 is disabled)"
        );
        assert_eq!(
            d.apply(TabsAction::Close(TabId(4))),
            Some(TabsChange::Closed {
                id: TabId(4),
                selected: Some(TabId(1))
            }),
            "the last tab: the one to the left"
        );
        assert_eq!(d.apply(TabsAction::Close(TabId(3))), None, "not closable");
        assert_eq!(
            d.apply(TabsAction::Close(TabId(1))),
            Some(TabsChange::Closed {
                id: TabId(1),
                selected: None
            })
        );
    }

    #[test]
    fn closing_another_tab_keeps_the_selection() {
        let mut d = doc();
        assert_eq!(
            d.apply(TabsAction::Close(TabId(4))),
            Some(TabsChange::Closed {
                id: TabId(4),
                selected: Some(TabId(1))
            })
        );
    }

    #[test]
    fn set_tabs_keeps_the_selection_by_id() {
        let mut d = doc();
        d.apply(TabsAction::Select(TabId(4)));
        let mut tabs = d.tabs().to_vec();
        tabs.reverse();
        assert!(d.set_tabs(tabs));
        assert_eq!(d.selected, Some(TabId(4)));
        assert!(d.set_tabs(vec![TabItem::new(7, "New"), TabItem::new(7, "Dup")]));
        assert_eq!((d.tabs().len(), d.selected), (1, Some(TabId(7))));
    }

    #[test]
    fn sm_metrics_reproduce_the_original_row_and_sizes_are_ordered() {
        let sm = tab_metrics(Size::Sm);
        assert_eq!((sm.height, sm.pad_x, sm.font), (32., 12., 13.));
        let (xs, md) = (tab_metrics(Size::Xs), tab_metrics(Size::Md));
        assert!(xs.height < sm.height && sm.height < md.height);
        assert!(xs.font < sm.font && sm.font < md.font);
        assert_eq!(tab_metrics(Size::Xl), md, "clamped to the Xs/Sm/Md scale");
        assert_eq!(TabsOptions::default().size, Size::Sm);
    }

    #[test]
    fn navigation_keys_follow_the_orientation() {
        use TabsOrientation::{Horizontal, Vertical};
        assert_eq!(tab_step("left", Horizontal), Some(TabStep::Previous));
        assert_eq!(tab_step("right", Horizontal), Some(TabStep::Next));
        assert_eq!(tab_step("up", Horizontal), None, "free for the host");
        assert_eq!(tab_step("up", Vertical), Some(TabStep::Previous));
        assert_eq!(tab_step("down", Vertical), Some(TabStep::Next));
        assert_eq!(tab_step("left", Vertical), None);
        for o in [Horizontal, Vertical] {
            assert_eq!(tab_step("home", o), Some(TabStep::First));
            assert_eq!(tab_step("end", o), Some(TabStep::Last));
        }
    }

    #[test]
    fn strip_width_defaults_to_twice_the_tab_height_and_rejects_bad_values() {
        let options = TabsOptions::default().vertical();
        assert_eq!(strip_width(&options), 64.);
        assert_eq!(strip_width(&options.clone().strip_width(80.)), 80.);
        assert_eq!(strip_width(&options.clone().strip_width(-1.)), 64.);
        assert_eq!(strip_width(&options.strip_width(f32::NAN)), 64.);
    }

    #[test]
    fn erased_actions_round_trip() {
        for a in [TabsAction::Select(TabId(3)), TabsAction::Close(TabId(12))] {
            assert_eq!(TabsAction::decode(&a.to_action()), Ok(a));
        }
    }
}
