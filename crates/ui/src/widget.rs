//! The dynamic widget interface and registry (the `dyn` side of static + dynamic UI).
//!
//! Widgets declare a [`Schema`]; the compiler stores each node's props and events in schema
//! order, so rendering can address them by name or position, and unknown
//! props/events in a document are reported as diagnostics.

use std::{collections::HashMap, rc::Rc, sync::Arc};

use guiraffe_core::{ColorName, GuiraffeTheme, Size};
use guiraffe_gpui::{
    AnyElement, App, IntoElement, ParentElement, SharedString, Styled, Window, div, px,
};

use crate::{
    slots::SlotTable,
    template::{EventId, NodeSpec, Prop},
    value::Value,
};

/// Delivers an event to the host, stamped with the template generation it was wired for.
pub(crate) type InputEmit = Rc<dyn Fn(crate::payload::InputRequest, &mut App)>;
pub type Emit = Rc<dyn Fn(EventId, Value, u64, u32, &mut Window, &mut App)>;

pub use crate::catalog::Schema;

/// Everything a widget needs to render one node.
pub struct NodeView<'a> {
    pub spec: &'a NodeSpec,
    pub slots: &'a SlotTable,
    pub emit: &'a Emit,
    pub(crate) widget_namespace: u64,
    pub generation: u32,
    pub index: u32,
    pub item: Option<&'a Value>,
    pub(crate) input_emit: &'a InputEmit,
    pub(crate) controls: &'a crate::controls::ControlCache,
    pub(crate) scope: u64,
    pub(crate) reader: &'a crate::controls::PropsRead,
    #[cfg(feature = "test-support")]
    pub(crate) item_key: Option<Value>,
    pub(crate) active: Option<Rc<std::cell::Cell<bool>>>,
}

static NULL: Value = Value::Null;

impl NodeView<'_> {
    pub(crate) fn prop_index(&self, name: &str) -> usize {
        self.spec
            .widget
            .schema()
            .prop_index(name)
            .unwrap_or(usize::MAX)
    }

    pub(crate) fn event_index(&self, name: &str) -> usize {
        self.spec
            .widget
            .schema()
            .events
            .iter()
            .position(|event| *event == name)
            .unwrap_or(usize::MAX)
    }

    /// Prop at schema position `i` (literal, or the current value of its bound slot).
    pub fn prop(&self, i: usize) -> &Value {
        match self.spec.props.get(i) {
            Some(Prop::Lit(v)) => v,
            Some(Prop::Slot(id)) => self.slots.get(*id),
            Some(Prop::Item(path)) => self.item.map(|v| v.field(path)).unwrap_or(&NULL),
            Some(Prop::Size(_) | Prop::Color(_) | Prop::Unset) | None => &NULL,
        }
    }
    pub fn text(&self, i: usize) -> SharedString {
        self.prop(i).display()
    }
    pub fn bool(&self, i: usize) -> bool {
        self.prop(i).as_bool().unwrap_or(false)
    }
    pub fn num(&self, i: usize) -> Option<f64> {
        self.prop(i).as_f64()
    }
    pub fn size(&self, i: usize) -> Option<Size> {
        match self.spec.props.get(i) {
            Some(Prop::Size(value)) => Some(*value),
            Some(Prop::Slot(id)) => self.slots.size(*id),
            _ => self.prop(i).as_str().and_then(crate::template::parse_size),
        }
    }
    pub fn color(&self, i: usize) -> Option<ColorName> {
        match self.spec.props.get(i) {
            Some(Prop::Color(value)) => Some(*value),
            Some(Prop::Slot(id)) => self.slots.color(*id),
            _ => self.prop(i).as_str().and_then(ColorName::from_name),
        }
    }
    /// Handler for the widget's event at schema position `i`, if the document wires it.
    pub fn handler(&self, i: usize) -> Option<impl Fn(Value, &mut Window, &mut App) + 'static> {
        let id = (*self.spec.events.get(i)?)?;
        let change = self
            .spec
            .change
            .clone()
            .filter(|(_, event)| *event == id)
            .map(|(target, _)| (self.input_emit.clone(), target));
        let active = self.active.clone();
        let (emit, generation, scope) = (self.emit.clone(), self.generation, self.scope);
        Some(move |payload: Value, w: &mut Window, cx: &mut App| {
            if active.as_ref().is_none_or(|alive| alive.get()) {
                if let Some((input, target)) = &change {
                    input(
                        crate::payload::InputRequest {
                            event: Some(id),
                            target: Some(target.clone()),
                            scope,
                            payload: crate::Payload::Value(payload),
                            generation,
                        },
                        cx,
                    );
                } else {
                    emit(id, payload, scope, generation, w, cx);
                }
            }
        })
    }
    pub(crate) fn change_handler(&self) -> crate::controls::Change {
        let emit = self.input_emit.clone();
        let generation = self.generation;
        let (target, event) = self
            .spec
            .change
            .clone()
            .map(|(target, event)| (Some(target), Some(event)))
            .unwrap_or((None, self.spec.events.first().copied().flatten()));
        let scope = self.scope;
        let active = self.active.clone();
        Rc::new(move |payload, _, cx| {
            if active.as_ref().is_none_or(|alive| alive.get()) {
                emit(
                    crate::payload::InputRequest {
                        event,
                        target: target.clone(),
                        scope,
                        payload,
                        generation,
                    },
                    cx,
                )
            }
        })
    }
    #[cfg(feature = "test-support")]
    pub(crate) fn selector(&self) -> Option<SharedString> {
        self.spec.id.as_ref().map(|id| {
            self.item_key
                .as_ref()
                .map(|key| format!("{id}[{}]", key.display()).into())
                .unwrap_or_else(|| id.clone())
        })
    }
    pub fn element_id(&self) -> guiraffe_gpui::ElementId {
        match &self.spec.id {
            Some(id) => guiraffe_gpui::ElementId::Name(id.clone()),
            None => guiraffe_gpui::ElementId::Integer(self.index as u64),
        }
    }
}

/// A widget kind usable from documents. Created once per kind and shared; `Send + Sync` so
/// templates can be compiled off the UI thread.
pub trait Widget: Send + Sync + 'static {
    /// Opt-in proof that this leaf's height is bounded by Size::Xl.control_height().
    /// The compiler otherwise uses natural layout, including for overridden kinds.
    fn uniform_row(&self, _props: &[Prop]) -> bool {
        false
    }
    fn schema(&self) -> &'static Schema;
    fn render(
        &self,
        node: &NodeView<'_>,
        children: Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement;
}

type RenderFn =
    dyn Fn(&NodeView<'_>, Vec<AnyElement>, &mut Window, &mut App) -> AnyElement + Send + Sync;

/// A widget from a schema and a render function.
pub struct FnWidget {
    schema: &'static Schema,
    render: Box<RenderFn>,
    row_proof: Option<fn(&[Prop]) -> bool>,
}

pub fn widget(
    schema: &'static Schema,
    render: impl Fn(&NodeView<'_>, Vec<AnyElement>, &mut Window, &mut App) -> AnyElement
    + Send
    + Sync
    + 'static,
) -> FnWidget {
    FnWidget {
        schema,
        render: Box::new(render),
        row_proof: None,
    }
}

impl FnWidget {
    /// Declare a leaf's bounded-height contract for a compile-time prop recipe.
    pub fn uniform_rows_if(mut self, proof: fn(&[Prop]) -> bool) -> Self {
        self.row_proof = Some(proof);
        self
    }
}
impl Widget for FnWidget {
    fn uniform_row(&self, props: &[Prop]) -> bool {
        self.row_proof.is_some_and(|proof| proof(props))
    }
    fn schema(&self) -> &'static Schema {
        self.schema
    }
    fn render(
        &self,
        node: &NodeView<'_>,
        children: Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        (self.render)(node, children, window, cx)
    }
}

/// Rendered for unknown kinds: visible, never a panic.
pub struct Placeholder;

impl Widget for Placeholder {
    fn schema(&self) -> &'static Schema {
        &Schema::EMPTY
    }
    fn render(
        &self,
        node: &NodeView<'_>,
        children: Vec<AnyElement>,
        _: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .border_1()
            .border_dashed()
            .border_color(ColorName::Red.shade(5).to_hsla())
            .p(px(Size::Xs.spacing()))
            .text_color(s.dimmed.to_hsla())
            .child(format!("unknown widget `{}`", node.spec.kind))
            .children(children)
            .into_any_element()
    }
}

#[derive(Clone, Default)]
pub struct Registry {
    widgets: HashMap<SharedString, Arc<dyn Widget>>,
    specs: HashMap<SharedString, &'static crate::catalog::WidgetSpec>,
}

impl Registry {
    pub fn empty() -> Self {
        Self::default()
    }
    /// The built-in GUIraffe widgets (see [`crate::builtins`]).
    pub fn with_builtins() -> Self {
        let mut r = Self::empty();
        crate::builtins::register(&mut r);
        r.specs.extend(
            crate::catalog::WIDGETS
                .iter()
                .map(|spec| (spec.id.into(), *spec)),
        );
        r
    }
    /// Load builtins and the widget registrations installed by the application's crates.
    pub fn for_app(cx: &App) -> Self {
        use guiraffe_core::widget_catalog::WidgetRegistry;

        let mut registry = Self::with_builtins();
        if let Some(installed) = cx.try_global::<WidgetRegistry>() {
            for registration in installed.registrations() {
                registry.register(
                    registration.spec.id,
                    widget(registration.schema, move |node, children, window, cx| {
                        (registration.render)(node, children, window, cx)
                    }),
                );
                registry
                    .specs
                    .insert(registration.spec.id.into(), registration.spec);
            }
        }
        registry
    }

    pub fn register(&mut self, kind: impl Into<SharedString>, widget: impl Widget) -> &mut Self {
        let kind = kind.into();
        self.specs.remove(&kind);
        self.widgets.insert(kind, Arc::new(widget));
        self
    }
    pub(crate) fn descriptor(&self, kind: &str) -> Option<&'static crate::catalog::WidgetSpec> {
        self.specs.get(kind).copied()
    }

    /// Metadata for widgets available to this host.
    pub fn specs(&self) -> impl Iterator<Item = &'static crate::catalog::WidgetSpec> + '_ {
        self.specs.values().copied()
    }

    pub fn get(&self, kind: &str) -> Option<Arc<dyn Widget>> {
        self.widgets.get(kind).cloned()
    }
    pub fn kinds(&self) -> impl Iterator<Item = &str> {
        self.widgets.keys().map(|k| k.as_ref())
    }
}

impl guiraffe_core::widget_catalog::WidgetNode for NodeView<'_> {
    fn prop(&self, index: usize) -> &Value {
        self.prop(index)
    }

    fn is_set(&self, index: usize) -> bool {
        self.spec
            .props
            .get(index)
            .is_some_and(|prop| !matches!(prop, Prop::Unset))
    }

    fn size(&self, index: usize) -> Option<Size> {
        self.size(index)
    }

    fn color(&self, index: usize) -> Option<ColorName> {
        self.color(index)
    }

    fn handler(&self, index: usize) -> Option<guiraffe_core::widget_catalog::EventHandler> {
        self.handler(index)
            .map(|handler| Rc::new(handler) as guiraffe_core::widget_catalog::EventHandler)
    }

    fn element_id(&self) -> guiraffe_gpui::ElementId {
        self.element_id()
    }

    fn state_id(&self) -> guiraffe_gpui::ElementId {
        let mut id = [0; 20];
        id[..8].copy_from_slice(&self.widget_namespace.to_le_bytes());
        id[8..16].copy_from_slice(&self.scope.to_le_bytes());
        id[16..].copy_from_slice(&self.index.to_le_bytes());
        guiraffe_gpui::ElementId::OpaqueId(id)
    }
}
