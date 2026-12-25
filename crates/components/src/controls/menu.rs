use super::*;

/// Emitted when a [`MenuControl`] item is activated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuEvent {
    Activated(usize, Source),
}

/// Builder for [`MenuControl`].
#[derive(Default)]
pub struct MenuBuilder {
    items: Vec<(SharedString, bool)>,
    path: Option<SharedString>,
    name: Option<SharedString>,
}

impl MenuBuilder {
    pub fn item(mut self, label: impl Into<SharedString>) -> Self {
        self.items.push((label.into(), false));
        self
    }
    pub fn disabled_item(mut self, label: impl Into<SharedString>) -> Self {
        self.items.push((label.into(), true));
        self
    }
    /// Register on the window's action bus under this inspect path.
    pub fn path(mut self, path: impl Into<SharedString>) -> Self {
        self.path = Some(path.into());
        self
    }
    /// Element id. Without it, the path (if any) names the element; with both, this wins.
    pub fn element_id(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }
    /// Build the control, registering its path (if any) in `window`.
    pub fn build(self, window: &mut Window, cx: &mut App) -> Entity<MenuControl> {
        self.build_with(Some(window), cx)
    }
    /// Build the control without a window. A path is reserved now and registers in the
    /// window the control first renders in, following it to another window; until then,
    /// the bus answers queries for it with `ActionError::NotMounted`.
    pub fn build_later(self, cx: &mut App) -> Entity<MenuControl> {
        self.build_with(None, cx)
    }
    fn build_with(self, window: Option<&mut Window>, cx: &mut App) -> Entity<MenuControl> {
        build(
            "menu",
            Capabilities::ACTIVATE,
            self.path,
            self.name,
            window,
            cx,
            |identity, _, _| MenuControl {
                identity,
                items: self.items.into(),
            },
        )
    }
}

/// A list of menu items. Actions: `activate` (index). Outcome: the item index.
pub struct MenuControl {
    identity: Identity,
    items: Rc<[(SharedString, bool)]>,
}

impl MenuControl {
    #[allow(clippy::new_ret_no_self)]
    pub fn new() -> MenuBuilder {
        MenuBuilder::default()
    }
    /// The element id of item `index`.
    pub fn item_id(&self, index: usize) -> ElementId {
        self.identity.child(index)
    }
}

impl EventEmitter<MenuEvent> for MenuControl {}

impl Observe for MenuControl {
    type Snapshot = ControlSnapshot;
    fn snapshot(&self, _: &App) -> ControlSnapshot {
        ControlSnapshot::default()
    }
}

impl Drive for MenuControl {
    type Action = usize;
    type Output = Outcome;
    fn decode(action: &Action) -> Result<usize, ActionError> {
        if action.name != names::ACTIVATE {
            return Err(ActionError::Unsupported);
        }
        index_payload(action, usize::MAX)
    }
    fn apply(
        &mut self,
        index: usize,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Outcome, ActionError> {
        let (_, disabled) = self
            .items
            .get(index)
            .ok_or(ActionError::Invalid("index out of range"))?;
        enabled(*disabled)?;
        cx.emit(MenuEvent::Activated(index, self.identity.source(cx)));
        Ok(Outcome(Value::Num(index as f64)))
    }
}

impl Render for MenuControl {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        mount(self, window, cx);
        let this = cx.entity().downgrade();
        let identity = &self.identity;
        div()
            .id(identity.element())
            .flex()
            .flex_col()
            .children(self.items.iter().enumerate().map(|(i, (label, disabled))| {
                let this = this.clone();
                Button::new(identity.child(i))
                    .with_size(crate::kit::Size::Medium)
                    .variant(crate::button::Variant::Subtle)
                    .label(label.clone())
                    .disabled(*disabled)
                    .on_click(move |_, window, cx| {
                        route(
                            &this,
                            action(names::ACTIVATE, Value::Num(i as f64)),
                            Source::Pointer,
                            window,
                            cx,
                        )
                        .ok();
                    })
            }))
    }
}

identified!(MenuControl);
