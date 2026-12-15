//! DataUi adapter: the `segmented-control` and `tabs` document kinds, both the one
//! [`SegmentedControl`], styled by their `preset` prop (`segmented` and `tabs` by default).

use guiraffe_gpui::{
    App, ElementId, Entity, IntoElement, RenderOnce, SharedString, Subscription, Window,
};
use guiraffe_core::{
    FocusOpt, Size,
    widget_catalog::{EventHandler, WidgetNode, WidgetRegistration, WidgetRegistry},
    widget_value::Value,
};

use super::{SegmentedControl, SegmentedEvent, SegmentedStyle};
use crate::widget_specs;

pub(crate) fn register(cx: &mut App) {
    WidgetRegistry::install(
        cx,
        &[
            WidgetRegistration {
                spec: &widget_specs::SEGMENTED,
                schema: guiraffe_core::widget_schema!(&widget_specs::SEGMENTED),
                render: |node, _, _, _| {
                    SegmentedDocument::new(node, SegmentedStyle::SEGMENTED).into_any_element()
                },
            },
            WidgetRegistration {
                spec: &widget_specs::TABS,
                schema: guiraffe_core::widget_schema!(&widget_specs::TABS),
                render: |node, _, _, _| {
                    SegmentedDocument::new(node, SegmentedStyle::TABS).into_any_element()
                },
            },
        ],
    );
}

fn items(values: &Value) -> impl Iterator<Item = SharedString> + '_ {
    (0..values.list_len().unwrap_or_default())
        .filter_map(|index| values.list_get(index).and_then(Value::as_str))
        .map(|item| item.to_owned().into())
}

#[derive(IntoElement)]
struct SegmentedDocument {
    key: ElementId,
    items: Value,
    selection: Option<usize>,
    style: SegmentedStyle,
    disabled: bool,
    handler: Option<EventHandler>,
}

impl SegmentedDocument {
    fn new(node: &dyn WidgetNode, default: SegmentedStyle) -> Self {
        let preset = node
            .prop(6)
            .as_str()
            .and_then(SegmentedStyle::preset)
            .unwrap_or(default);
        let focusable = node.prop(5).as_bool();
        let size: Option<Size> = node.size(2);
        Self {
            key: node.state_id(),
            items: node.prop(0).clone(),
            selection: node
                .prop(1)
                .as_f64()
                .filter(|i| (0.0..=f64::from(u32::MAX)).contains(i) && i.fract() == 0.0)
                .map(|i| i as usize),
            style: SegmentedStyle {
                size: size.or(preset.size),
                full_width: node.prop(3).as_bool().unwrap_or_default(),
                focus: preset
                    .focus
                    .tab(focusable.map_or(FocusOpt::Inherit, FocusOpt::from)),
                ..preset
            },
            disabled: node.prop(4).as_bool().unwrap_or_default(),
            handler: node.handler(0),
        }
    }
}

struct SegmentedState {
    control: Entity<SegmentedControl>,
    items: Value,
    handler: Option<EventHandler>,
    _subscription: Subscription,
}

impl RenderOnce for SegmentedDocument {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.key, cx, |window, cx| {
            let control = SegmentedControl::new(items(&self.items), cx);
            let subscription = cx.subscribe_in(
                &control,
                window,
                |state: &mut SegmentedState, _, event, window, cx| {
                    if let SegmentedEvent::Selected { index, .. } = *event
                        && let Some(handler) = &state.handler
                    {
                        handler(Value::Num(index as f64), window, cx);
                    }
                },
            );
            SegmentedState {
                control,
                items: self.items.clone(),
                handler: None,
                _subscription: subscription,
            }
        });
        state.update(cx, |state, cx| {
            state.handler = self.handler;
            state.control.update(cx, |control, cx| {
                if self.items != state.items {
                    state.items = self.items;
                    control.set_items(items(&state.items), cx);
                }
                if let Some(selection) = self.selection {
                    control.set_selected_index(Some(selection), cx);
                }
                control.set_style(self.style, cx);
                control.set_disabled(self.disabled, cx);
            });
            state.control.clone()
        })
    }
}
