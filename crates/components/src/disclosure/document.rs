//! DataUi adapters for the disclosure document kinds: `accordion` maps to
//! [`DisclosureStyle::ACCORDION`] and `expanding-list` to [`DisclosureStyle::EXPANDING_LIST`].

use guiraffe_gpui::{App, ElementId, Entity, IntoElement, RenderOnce, Subscription, Window};
use guiraffe_core::{
    widget_catalog::{EventHandler, WidgetNode, WidgetRegistration, WidgetRegistry},
    widget_value::Value,
};

use super::{
    BodyHeight, ChevronPosition, Disclosure, DisclosureChange, DisclosureStyle, DisclosureVariant,
};
use crate::{disclosure_data, widget_specs};

pub(crate) fn register(cx: &mut App) {
    WidgetRegistry::install(
        cx,
        &[
            WidgetRegistration {
                spec: widget_specs::WIDGETS[2],
                schema: guiraffe_core::widget_schema!(widget_specs::WIDGETS[2]),
                render: |node, _, _, _| DisclosureDocument::accordion(node).into_any_element(),
            },
            WidgetRegistration {
                spec: widget_specs::WIDGETS[3],
                schema: guiraffe_core::widget_schema!(widget_specs::WIDGETS[3]),
                render: |node, _, _, _| DisclosureDocument::expanding_list(node).into_any_element(),
            },
        ],
    );
}

/// How a document's `value` drives the control.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Binding {
    /// `accordion`: a set value is authoritative and gestures emit requests; the change
    /// payload is the open index list.
    Controlled,
    /// `expanding-list`: a set value moves the open item without emitting and gestures
    /// still open items; the change payload is one index or null.
    Single,
}

#[derive(IntoElement)]
struct DisclosureDocument {
    key: ElementId,
    items: Value,
    value: Option<Vec<usize>>,
    default_open: Vec<usize>,
    style: DisclosureStyle,
    binding: Binding,
    on_change: Option<EventHandler>,
}

impl DisclosureDocument {
    fn accordion(node: &dyn WidgetNode) -> Self {
        Self {
            key: node.state_id(),
            items: node.prop(0).clone(),
            value: node
                .prop(1)
                .list_len()
                .map(|_| disclosure_data::indices(node.prop(1))),
            default_open: disclosure_data::indices(node.prop(2)),
            style: DisclosureStyle {
                variant: match node.prop(3).as_str() {
                    Some("separated") => DisclosureVariant::Separated,
                    Some("filled") => DisclosureVariant::Filled,
                    _ => DisclosureVariant::Contained,
                },
                chevron: if node.prop(4).as_str() == Some("start") {
                    ChevronPosition::Start
                } else {
                    ChevronPosition::End
                },
                multiple: node.prop(5).as_bool().unwrap_or_default(),
                focusable: node.prop(6).as_bool(),
                ..DisclosureStyle::ACCORDION
            },
            binding: Binding::Controlled,
            on_change: node.handler(0),
        }
    }

    fn expanding_list(node: &dyn WidgetNode) -> Self {
        let height = node
            .prop(2)
            .as_f64()
            .unwrap_or(100.)
            .clamp(0., f64::from(f32::MAX));
        Self {
            key: node.state_id(),
            items: node.prop(0).clone(),
            value: node
                .is_set(1)
                .then(|| disclosure_data::index(node.prop(1)).into_iter().collect()),
            default_open: Vec::new(),
            style: DisclosureStyle {
                body: BodyHeight::Reserved(height as f32),
                focusable: node.prop(3).as_bool(),
                ..DisclosureStyle::EXPANDING_LIST
            },
            binding: Binding::Single,
            on_change: node.handler(0),
        }
    }
}

struct DisclosureState {
    control: Entity<Disclosure>,
    items: Value,
    value: Option<Vec<usize>>,
    binding: Binding,
    handler: Option<EventHandler>,
    _subscription: Subscription,
}

fn payload(binding: Binding, open: &[usize]) -> Value {
    match binding {
        Binding::Controlled => Value::List(
            open.iter()
                .map(|index| Value::Num(*index as f64))
                .collect::<Vec<_>>()
                .into(),
        ),
        Binding::Single => open
            .first()
            .map_or(Value::Null, |index| Value::Num(*index as f64)),
    }
}

impl RenderOnce for DisclosureDocument {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.key, cx, |window, cx| {
            let initial = self.value.clone().unwrap_or(self.default_open.clone());
            let control =
                Disclosure::new(disclosure_data::items(&self.items), self.style, initial, cx);
            let subscription = cx.subscribe_in(
                &control,
                window,
                |state: &mut DisclosureState, _, event: &DisclosureChange, window, cx| {
                    if let Some(handler) = &state.handler {
                        handler(payload(state.binding, &event.0), window, cx);
                    }
                },
            );
            DisclosureState {
                control,
                items: self.items.clone(),
                value: None,
                binding: self.binding,
                handler: None,
                _subscription: subscription,
            }
        });
        state.update(cx, |state, cx| {
            state.handler = self.on_change;
            let items_changed = state.items != self.items;
            state.control.update(cx, |control, cx| {
                if items_changed {
                    state.items = self.items;
                    control.set_items(disclosure_data::items(&state.items), cx);
                }
                if control.style() != self.style {
                    control.set_style(self.style, cx);
                }
                if self.value != state.value || items_changed {
                    match self.binding {
                        Binding::Controlled => control.set_controlled(self.value.clone(), cx),
                        Binding::Single => {
                            if let Some(value) = &self.value {
                                control.set_controlled(Some(value.clone()), cx);
                                control.set_controlled(None, cx);
                            }
                        }
                    }
                    state.value = self.value;
                }
            });
            state.control.clone()
        })
    }
}
