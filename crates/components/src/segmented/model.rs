//! The segmented control's model: items keyed by stable ids, an optional selection, and
//! the user actions that change it. Pure: no GPUI.

use std::{collections::BTreeSet, sync::Arc};

use crate::icon::IconNamed;
use guiraffe_core::{
    protocol::{Action, ActionError, bus_id, names},
    widget_value::Value,
};
use guiraffe_gpui::SharedString;
use guiraffe_state::{Event, Fx, Store};

/// An item's stable key. At most [`MAX_BUS_ID`](guiraffe_core::protocol::MAX_BUS_ID) (2^53 - 1): the action bus carries it as
/// an `f64`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SegmentId(pub u64);

impl SegmentId {
    /// The id of an item built without one ([`SegmentedItem::new`]): the model gives it
    /// its position (or the next free id) when the items are set.
    pub const AUTO: SegmentId = SegmentId(u64::MAX);
}

impl From<u64> for SegmentId {
    fn from(id: u64) -> Self {
        Self(id)
    }
}

/// One item. Every feature works in every style.
///
/// ```
/// # use guiraffe_components::SegmentedItem;
/// # use guiraffe_icons::IconName;
/// let draw = SegmentedItem::new("Draw").icon(IconName::Plus).icon_only().tooltip("Draw (P)");
/// assert!(!draw.shows_label());
/// assert_eq!(draw.tooltip_text(false).as_deref(), Some("Draw (P)"));
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentedItem {
    /// [`SegmentId::AUTO`] until the model assigns one.
    pub id: SegmentId,
    pub label: SharedString,
    /// The icon's SVG asset path (from any [`IconNamed`]).
    pub icon: Option<SharedString>,
    /// Show only the icon (when there is one); the label stays the accessible name and
    /// becomes the tooltip unless one is set.
    pub icon_only: bool,
    /// Hover text.
    pub tooltip: Option<SharedString>,
    /// A disabled item can't be selected or closed; the keyboard skips it.
    pub disabled: bool,
    /// A short count or note shown as a pill after the label.
    pub badge: Option<SharedString>,
    /// Shows a close button (when the style is closable).
    pub closable: bool,
    /// The name announced to assistive technology when it differs from the label.
    pub accessibility_label: Option<SharedString>,
}

impl SegmentedItem {
    /// An item with an automatic id (its position).
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self::keyed(SegmentId::AUTO, label)
    }

    /// An item with a stable host id.
    pub fn keyed(id: impl Into<SegmentId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            icon_only: false,
            tooltip: None,
            disabled: false,
            badge: None,
            closable: false,
            accessibility_label: None,
        }
    }

    pub fn id(mut self, id: impl Into<SegmentId>) -> Self {
        self.id = id.into();
        self
    }

    /// An icon before the label: any [`IconNamed`] (the kit's `IconName`s or an app's own).
    pub fn icon(mut self, icon: impl IconNamed) -> Self {
        self.icon = Some(icon.path());
        self
    }

    /// Show only the icon; the label is still announced and shown as the tooltip.
    pub fn icon_only(mut self) -> Self {
        self.icon_only = true;
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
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

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// The accessible name: the accessibility label, else the visible label.
    pub fn accessible_name(&self) -> &SharedString {
        self.accessibility_label.as_ref().unwrap_or(&self.label)
    }

    /// Whether the label is drawn (not an icon-only item).
    pub fn shows_label(&self) -> bool {
        !(self.icon_only && self.icon.is_some())
    }

    /// The hover text: the tooltip, else the label when it is hidden or may be cut off
    /// (`truncated`: a vertical strip ellipsizes its labels).
    pub fn tooltip_text(&self, truncated: bool) -> Option<SharedString> {
        self.tooltip
            .clone()
            .or_else(|| (truncated || !self.shows_label()).then(|| self.label.clone()))
    }
}

impl From<&str> for SegmentedItem {
    fn from(label: &str) -> Self {
        Self::new(SharedString::from(label.to_owned()))
    }
}

impl From<String> for SegmentedItem {
    fn from(label: String) -> Self {
        Self::new(label)
    }
}

impl From<SharedString> for SegmentedItem {
    fn from(label: SharedString) -> Self {
        Self::new(label)
    }
}

impl From<&SharedString> for SegmentedItem {
    fn from(label: &SharedString) -> Self {
        Self::new(label.clone())
    }
}

/// The model: items in order and the selected id (`None`: nothing selected).
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentedDoc {
    items: Arc<Vec<SegmentedItem>>,
    pub selected: Option<SegmentId>,
}

impl Default for SegmentedDoc {
    fn default() -> Self {
        Self {
            items: Arc::new(Vec::new()),
            selected: None,
        }
    }
}

/// What an applied action changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentedChange {
    Selected {
        id: SegmentId,
    },
    /// `selected` is the selection after the close.
    Closed {
        id: SegmentId,
        selected: Option<SegmentId>,
    },
}

/// Give automatic ids their position, or the next id nobody uses; drop later duplicates.
fn resolve(items: Vec<SegmentedItem>) -> Vec<SegmentedItem> {
    let taken: BTreeSet<SegmentId> = items
        .iter()
        .map(|i| i.id)
        .filter(|id| *id != SegmentId::AUTO)
        .collect();
    let mut seen = BTreeSet::new();
    let mut next = 0u64;
    let mut out = Vec::with_capacity(items.len());
    for (i, mut item) in items.into_iter().enumerate() {
        if item.id == SegmentId::AUTO {
            let at = SegmentId(i as u64);
            item.id = if !taken.contains(&at) && !seen.contains(&at) {
                at
            } else {
                while taken.contains(&SegmentId(next)) || seen.contains(&SegmentId(next)) {
                    next += 1;
                }
                SegmentId(next)
            };
        }
        if seen.insert(item.id) {
            out.push(item);
        }
    }
    out
}

impl SegmentedDoc {
    /// Items in order; the first enabled one is selected.
    pub fn new(items: impl IntoIterator<Item = impl Into<SegmentedItem>>) -> Self {
        let items = resolve(items.into_iter().map(Into::into).collect());
        let selected = items.iter().find(|t| !t.disabled).map(|t| t.id);
        Self {
            items: Arc::new(items),
            selected,
        }
    }

    pub fn items(&self) -> &[SegmentedItem] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn index_of(&self, id: SegmentId) -> Option<usize> {
        self.items.iter().position(|t| t.id == id)
    }

    pub fn item(&self, id: SegmentId) -> Option<&SegmentedItem> {
        self.items.iter().find(|t| t.id == id)
    }

    /// The id of the item at `index`.
    pub fn id_at(&self, index: usize) -> Option<SegmentId> {
        self.items.get(index).map(|t| t.id)
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.selected.and_then(|id| self.index_of(id))
    }

    /// Replace the items (automatic ids resolved, later duplicates dropped). The
    /// selection is kept while its item exists; when it is gone, the enabled item nearest
    /// its old position takes it. No selection stays none. Returns whether anything
    /// changed.
    pub fn set_items(&mut self, items: impl IntoIterator<Item = impl Into<SegmentedItem>>) -> bool {
        let items = resolve(items.into_iter().map(Into::into).collect());
        let old = self.selected_index();
        let changed = *self.items != items;
        if changed {
            self.items = Arc::new(items);
        }
        let selected = match self.selected {
            Some(id) if self.item(id).is_some() => Some(id),
            Some(_) => old.and_then(|at| self.nearest_enabled(at)),
            None => None,
        };
        let moved = selected != self.selected;
        self.selected = selected;
        changed || moved
    }

    /// The enabled item at `at` or nearest it, preferring the one after.
    fn nearest_enabled(&self, at: usize) -> Option<SegmentId> {
        let at = at.min(self.items.len());
        let enabled = |t: &&SegmentedItem| !t.disabled;
        self.items[at..]
            .iter()
            .find(enabled)
            .or_else(|| self.items[..at].iter().rev().find(enabled))
            .map(|t| t.id)
    }

    /// Host write: select `id` (`None` clears). Ignored for a missing or disabled item.
    /// Returns whether the selection changed.
    pub fn set_selected(&mut self, id: Option<SegmentId>) -> bool {
        if id.is_some_and(|id| self.item(id).is_none_or(|t| t.disabled)) {
            return false;
        }
        let changed = self.selected != id;
        self.selected = id;
        changed
    }

    /// Enable or disable one item; returns whether it changed. A selected item that is
    /// disabled stays selected.
    pub fn set_disabled(&mut self, id: SegmentId, disabled: bool) -> bool {
        let Some(i) = self.index_of(id) else {
            return false;
        };
        if self.items[i].disabled == disabled {
            return false;
        }
        if let Some(item) = Arc::make_mut(&mut self.items).get_mut(i) {
            item.disabled = disabled;
        }
        true
    }

    /// Apply a select or close; `Ok(None)` for a no-op (already selected, not closable).
    pub fn apply(
        &mut self,
        action: SegmentedChangeRequest,
    ) -> Result<Option<SegmentedChange>, ActionError> {
        match action {
            SegmentedChangeRequest::Select(id) => {
                let item = self
                    .item(id)
                    .ok_or(ActionError::Invalid("no such segment"))?;
                if item.disabled {
                    return Err(ActionError::Disabled);
                }
                Ok((self.selected != Some(id)).then(|| {
                    self.selected = Some(id);
                    SegmentedChange::Selected { id }
                }))
            }
            SegmentedChangeRequest::Close(id) => {
                let i = self
                    .index_of(id)
                    .ok_or(ActionError::Invalid("no such segment"))?;
                if self.items[i].disabled {
                    return Err(ActionError::Disabled);
                }
                if !self.items[i].closable {
                    return Ok(None);
                }
                Arc::make_mut(&mut self.items).remove(i);
                if self.selected == Some(id) {
                    // The item that took its place, else the one before it.
                    self.selected = self.nearest_enabled(i);
                }
                Ok(Some(SegmentedChange::Closed {
                    id,
                    selected: self.selected,
                }))
            }
        }
    }

    /// The enabled flags of the items, for [`step_enabled`].
    pub fn enabled(&self) -> impl Iterator<Item = bool> + '_ {
        self.items.iter().map(|t| !t.disabled)
    }

    /// Resolve a bus target to an id.
    pub fn target(&self, target: &SegmentTarget) -> Result<SegmentId, ActionError> {
        match target {
            SegmentTarget::Id(id) => Ok(*id),
            SegmentTarget::Index(i) => self.id_at(*i).ok_or(ActionError::Invalid("segment index")),
            SegmentTarget::Label(label) => self
                .items
                .iter()
                .find(|t| t.label.as_ref() == label.as_ref())
                .map(|t| t.id)
                .ok_or(ActionError::Invalid("no segment with that label")),
        }
    }
}

/// A model change, by id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentedChangeRequest {
    Select(SegmentId),
    Close(SegmentId),
}

/// Which item a bus action names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SegmentTarget {
    /// A number, or `{ "id": n }`.
    Id(SegmentId),
    /// `{ "index": n }`, or a `set_value` number.
    Index(usize),
    /// A string: the item's label.
    Label(SharedString),
}

/// A user action. On the bus: `select` (an id, `{index}`, `{id}` or a label), `close`
/// (the same), `set_value` (an index), `next` and `previous`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SegmentedAction {
    Select(SegmentTarget),
    Close(SegmentTarget),
    Next,
    Previous,
}

impl SegmentedAction {
    /// Select the item with this id.
    pub fn select(id: impl Into<SegmentId>) -> Self {
        Self::Select(SegmentTarget::Id(id.into()))
    }

    /// Select the item at this position.
    pub fn select_index(index: usize) -> Self {
        Self::Select(SegmentTarget::Index(index))
    }

    /// Close the item with this id.
    pub fn close(id: impl Into<SegmentId>) -> Self {
        Self::Close(SegmentTarget::Id(id.into()))
    }

    /// The erased form.
    pub fn to_action(&self) -> Action {
        let target = |t: &SegmentTarget| match t {
            SegmentTarget::Id(id) => Value::Num(id.0 as f64),
            SegmentTarget::Index(i) => Value::Record(Arc::new(
                [(SharedString::new_static("index"), Value::Num(*i as f64))]
                    .into_iter()
                    .collect(),
            )),
            SegmentTarget::Label(l) => Value::Str(l.clone()),
        };
        let (name, payload) = match self {
            Self::Select(t) => (names::SELECT, target(t)),
            Self::Close(t) => (names::CLOSE, target(t)),
            Self::Next => (names::NEXT, Value::Null),
            Self::Previous => (names::PREVIOUS, Value::Null),
        };
        Action {
            name: SharedString::new_static(name),
            payload,
        }
    }

    pub fn decode(action: &Action) -> Result<Self, ActionError> {
        let whole = |v: Option<f64>| v.and_then(bus_id);
        let target = |p: &Value| -> Result<SegmentTarget, ActionError> {
            if let Some(n) = p.as_f64() {
                return whole(Some(n))
                    .map(|n| SegmentTarget::Id(SegmentId(n)))
                    .ok_or(ActionError::Invalid("segment id"));
            }
            if let Some(s) = p.as_str() {
                return Ok(SegmentTarget::Label(s.to_owned().into()));
            }
            if let Some(i) = whole(p.field(&[SharedString::new_static("index")]).as_f64()) {
                return usize::try_from(i)
                    .map(SegmentTarget::Index)
                    .map_err(|_| ActionError::Invalid("segment index"));
            }
            whole(p.field(&[SharedString::new_static("id")]).as_f64())
                .map(|n| SegmentTarget::Id(SegmentId(n)))
                .ok_or(ActionError::Invalid(
                    "select expects an id, an index or a label",
                ))
        };
        match action.name.as_ref() {
            names::SELECT => Ok(Self::Select(target(&action.payload)?)),
            names::CLOSE => Ok(Self::Close(target(&action.payload)?)),
            names::SET_VALUE => whole(action.payload.as_f64())
                .and_then(|i| usize::try_from(i).ok())
                .map(|i| Self::Select(SegmentTarget::Index(i)))
                .ok_or(ActionError::Invalid("set_value expects an index")),
            names::NEXT => Ok(Self::Next),
            names::PREVIOUS => Ok(Self::Previous),
            _ => Err(ActionError::Unsupported),
        }
    }
}

impl From<SegmentedChange> for Value {
    fn from(c: SegmentedChange) -> Self {
        let field = |k: &'static str, v: Value| (SharedString::new_static(k), v);
        let id = |t: SegmentId| Value::Num(t.0 as f64);
        let fields = match c {
            SegmentedChange::Selected { id: t } => vec![
                field("kind", Value::Str("selected".into())),
                field("id", id(t)),
            ],
            SegmentedChange::Closed { id: t, selected } => vec![
                field("kind", Value::Str("closed".into())),
                field("id", id(t)),
                field("selected", selected.map_or(Value::Null, id)),
            ],
        };
        Value::Record(Arc::new(fields.into_iter().collect()))
    }
}

/// The item a keyboard step moves to: the next (`forward`) or previous enabled item after
/// `from`, or from nothing the first (last) enabled one. `None` when there is nowhere to
/// go; it never wraps.
pub fn step_enabled(enabled: &[bool], from: Option<usize>, forward: bool) -> Option<usize> {
    let n = enabled.len();
    let is_on = |i: &usize| enabled.get(*i).copied().unwrap_or(false);
    match (from, forward) {
        (None, true) => (0..n).find(is_on),
        (None, false) => (0..n).rev().find(is_on),
        (Some(i), true) => (i.saturating_add(1)..n).find(is_on),
        (Some(i), false) => (0..i.min(n)).rev().find(is_on),
    }
}

/// A store for a segmented control's model (no undo: selection is view state for most
/// hosts).
pub fn segmented_store(doc: SegmentedDoc, cx: &mut guiraffe_gpui::App) -> Store<SegmentedDoc> {
    Store::new(doc, cx)
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ApplyChange(pub SegmentedChangeRequest);

impl Event<SegmentedDoc> for ApplyChange {
    fn handle(self, fx: &mut Fx<'_, SegmentedDoc>) {
        if let SegmentedChangeRequest::Select(id) = self.0 {
            if fx.state().item(id).is_some_and(|t| !t.disabled) {
                write_selection(fx, Some(id));
            }
            return;
        }
        let mut next = fx.state().clone();
        if matches!(next.apply(self.0), Ok(Some(_))) {
            fx.set(next);
        }
    }
}

/// Host write: replace the items. Never echoes.
#[derive(Debug, Clone)]
pub struct SetItems(pub Vec<SegmentedItem>);

impl Event<SegmentedDoc> for SetItems {
    fn handle(self, fx: &mut Fx<'_, SegmentedDoc>) {
        let mut next = fx.state().clone();
        if next.set_items(self.0) {
            fx.set(next);
        }
    }
    fn undoable(&self) -> bool {
        false
    }
}

/// Host write: the selection by id, `None` for none (ignored for a missing or disabled
/// item). Never echoes.
#[derive(Debug, Clone, Copy)]
pub struct SetSelected(pub Option<SegmentId>);

/// The store key selection writes publish under (an in-place write: no new state).
const SELECTION_KEY: u64 = 1;

/// Write the selection in place; only valid ids reach here.
fn write_selection(fx: &mut Fx<'_, SegmentedDoc>, id: Option<SegmentId>) {
    fx.set_keyed_field(SELECTION_KEY, id, |d| &d.selected, |d| &mut d.selected);
}

impl Event<SegmentedDoc> for SetSelected {
    fn handle(self, fx: &mut Fx<'_, SegmentedDoc>) {
        let valid = self
            .0
            .is_none_or(|id| fx.state().item(id).is_some_and(|t| !t.disabled));
        if valid {
            write_selection(fx, self.0);
        }
    }
    fn undoable(&self) -> bool {
        false
    }
}

/// Host write: enable or disable one item. Never echoes.
#[derive(Debug, Clone, Copy)]
pub struct SetItemDisabled(pub SegmentId, pub bool);

impl Event<SegmentedDoc> for SetItemDisabled {
    fn handle(self, fx: &mut Fx<'_, SegmentedDoc>) {
        let mut next = fx.state().clone();
        if next.set_disabled(self.0, self.1) {
            fx.set(next);
        }
    }
    fn undoable(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> SegmentedDoc {
        SegmentedDoc::new(vec![
            SegmentedItem::keyed(1, "Mixer").closable(),
            SegmentedItem::keyed(2, "Piano").closable(),
            SegmentedItem::keyed(3, "Off").disabled(true),
            SegmentedItem::keyed(4, "Browser").closable(),
        ])
    }

    fn select(d: &mut SegmentedDoc, id: u64) -> Result<Option<SegmentedChange>, ActionError> {
        d.apply(SegmentedChangeRequest::Select(SegmentId(id)))
    }

    fn close(d: &mut SegmentedDoc, id: u64) -> Result<Option<SegmentedChange>, ActionError> {
        d.apply(SegmentedChangeRequest::Close(SegmentId(id)))
    }

    #[test]
    fn automatic_ids_are_positions_and_never_collide() {
        let d = SegmentedDoc::new(["A", "B", "C"]);
        let ids: Vec<u64> = d.items().iter().map(|t| t.id.0).collect();
        assert_eq!(ids, [0, 1, 2]);
        assert_eq!(
            (d.selected, d.selected_index()),
            (Some(SegmentId(0)), Some(0))
        );
        let mixed = SegmentedDoc::new(vec![
            SegmentedItem::new("auto"),
            SegmentedItem::keyed(1, "one"),
            SegmentedItem::new("auto"),
            SegmentedItem::keyed(0, "zero"),
        ]);
        let ids: Vec<u64> = mixed.items().iter().map(|t| t.id.0).collect();
        assert_eq!(
            ids,
            [2, 1, 3, 0],
            "position when free, else the next free id"
        );
        assert_eq!(SegmentedDoc::new(Vec::<&str>::new()).selected, None);
    }

    #[test]
    fn select_refuses_missing_and_disabled_items() {
        let mut d = doc();
        assert_eq!(d.selected, Some(SegmentId(1)));
        assert_eq!(
            select(&mut d, 2),
            Ok(Some(SegmentedChange::Selected { id: SegmentId(2) }))
        );
        assert_eq!(select(&mut d, 2), Ok(None));
        assert_eq!(select(&mut d, 3), Err(ActionError::Disabled));
        assert!(select(&mut d, 9).is_err(), "missing");
    }

    #[test]
    fn closing_the_selected_item_selects_its_right_then_left_neighbour() {
        let mut d = doc();
        select(&mut d, 2).ok();
        assert_eq!(
            close(&mut d, 2),
            Ok(Some(SegmentedChange::Closed {
                id: SegmentId(2),
                selected: Some(SegmentId(4))
            })),
            "the next enabled item to the right (3 is disabled)"
        );
        assert_eq!(
            close(&mut d, 4),
            Ok(Some(SegmentedChange::Closed {
                id: SegmentId(4),
                selected: Some(SegmentId(1))
            })),
            "the last item: the one to the left"
        );
        assert_eq!(close(&mut d, 3), Err(ActionError::Disabled));
        assert_eq!(
            close(&mut d, 1),
            Ok(Some(SegmentedChange::Closed {
                id: SegmentId(1),
                selected: None
            }))
        );
        let mut plain = SegmentedDoc::new(["A"]);
        assert_eq!(close(&mut plain, 0), Ok(None), "not closable");
    }

    #[test]
    fn closing_another_item_keeps_the_selection() {
        let mut d = doc();
        assert_eq!(
            close(&mut d, 4),
            Ok(Some(SegmentedChange::Closed {
                id: SegmentId(4),
                selected: Some(SegmentId(1))
            }))
        );
    }

    #[test]
    fn set_items_keeps_the_selection_by_id_and_no_selection_stays_none() {
        let mut d = doc();
        select(&mut d, 4).ok();
        let mut items = d.items().to_vec();
        items.reverse();
        assert!(d.set_items(items));
        assert_eq!(d.selected, Some(SegmentId(4)));
        assert!(d.set_items(vec![
            SegmentedItem::keyed(7, "New"),
            SegmentedItem::keyed(7, "Dup")
        ]));
        assert_eq!((d.len(), d.selected), (1, Some(SegmentId(7))));
        // Index-style use: the selection stays in range.
        let mut d = SegmentedDoc::new(["A", "B", "C"]);
        d.set_selected(Some(SegmentId(2)));
        d.set_items(["A", "B"]);
        assert_eq!(d.selected_index(), Some(1), "clamped to the last item");
        d.set_selected(None);
        d.set_items(["X", "Y", "Z"]);
        assert_eq!(d.selected, None, "no selection stays none");
    }

    #[test]
    fn host_selection_ignores_missing_and_disabled_items() {
        let mut d = doc();
        assert!(!d.set_selected(Some(SegmentId(3))));
        assert!(!d.set_selected(Some(SegmentId(9))));
        assert!(d.set_selected(None));
        assert!(d.set_selected(Some(SegmentId(4))));
        assert!(d.set_disabled(SegmentId(4), true));
        assert_eq!(d.selected, Some(SegmentId(4)), "stays selected");
        assert!(!d.set_disabled(SegmentId(4), true));
    }

    #[test]
    fn targets_resolve_by_id_index_and_label() {
        let d = doc();
        assert_eq!(d.target(&SegmentTarget::Id(SegmentId(4))), Ok(SegmentId(4)));
        assert_eq!(d.target(&SegmentTarget::Index(1)), Ok(SegmentId(2)));
        assert_eq!(
            d.target(&SegmentTarget::Label("Browser".into())),
            Ok(SegmentId(4))
        );
        assert!(d.target(&SegmentTarget::Index(9)).is_err());
        assert!(d.target(&SegmentTarget::Label("x".into())).is_err());
    }

    #[test]
    fn erased_actions_round_trip_and_bad_payloads_fail() {
        for a in [
            SegmentedAction::select(3),
            SegmentedAction::select_index(2),
            SegmentedAction::Select(SegmentTarget::Label("Draw".into())),
            SegmentedAction::close(12),
            SegmentedAction::Next,
            SegmentedAction::Previous,
        ] {
            assert_eq!(SegmentedAction::decode(&a.to_action()), Ok(a));
        }
        let set_value = Action {
            name: names::SET_VALUE.into(),
            payload: Value::Num(2.),
        };
        assert_eq!(
            SegmentedAction::decode(&set_value),
            Ok(SegmentedAction::select_index(2))
        );
        for bad in [-1., 0.5, f64::NAN] {
            let a = Action {
                name: names::SELECT.into(),
                payload: Value::Num(bad),
            };
            assert!(SegmentedAction::decode(&a).is_err());
        }
        let other = Action {
            name: names::OPEN.into(),
            payload: Value::Null,
        };
        assert_eq!(
            SegmentedAction::decode(&other),
            Err(ActionError::Unsupported)
        );
    }

    #[test]
    fn steps_skip_disabled_items_and_start_from_no_selection() {
        let on = [true, false, true, true, false];
        assert_eq!(step_enabled(&on, Some(0), true), Some(2), "skips 1");
        assert_eq!(step_enabled(&on, Some(2), false), Some(0), "skips 1 back");
        assert_eq!(
            step_enabled(&on, Some(3), true),
            None,
            "4 is disabled, no wrap"
        );
        assert_eq!(step_enabled(&on, Some(0), false), None);
        assert_eq!(step_enabled(&on, None, true), Some(0), "first enabled");
        assert_eq!(step_enabled(&on, None, false), Some(3), "last enabled");
        assert_eq!(step_enabled(&[false, true], None, true), Some(1));
        assert_eq!(step_enabled(&[], None, true), None);
        assert_eq!(step_enabled(&[false], None, false), None);
        assert_eq!(
            step_enabled(&on, Some(9), false),
            Some(3),
            "stale index steps back"
        );
    }

    #[test]
    fn items_tooltips_and_labels() {
        use guiraffe_icons::IconName;
        let text = SegmentedItem::from("Linear");
        assert!(text.shows_label());
        assert_eq!(text.tooltip_text(false), None);
        assert_eq!(
            text.tooltip_text(true).as_deref(),
            Some("Linear"),
            "truncated"
        );
        let icon = SegmentedItem::new("Draw").icon(IconName::Plus);
        assert!(icon.shows_label(), "icon plus label");
        let only = icon.clone().icon_only();
        assert!(!only.shows_label());
        assert_eq!(only.tooltip_text(false).as_deref(), Some("Draw"));
        let tip = only.tooltip("Draw (P)");
        assert_eq!(tip.tooltip_text(false).as_deref(), Some("Draw (P)"));
        assert!(SegmentedItem::new("X").icon_only().shows_label());
        let named = SegmentedItem::new("Ins").accessibility_label("Instrument");
        assert_eq!(named.accessible_name().as_ref(), "Instrument");
    }
}
