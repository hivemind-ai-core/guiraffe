use crate::chrome::{DropOutline, IndicatorStyle, Preview, set_indicators};
use crate::dock::{
    DockArea, DockAreaRenderer, DockContext, DockPlacement, DropPlaceholderBounds, InsertTarget,
    NodeId, PaneNode, PaneRef, PanelHandle, PanelId, TabGroupContext, TabGroupRenderer,
};
use guiraffe_components::ActionIcon;
use guiraffe_components::gesture::{Drag as GestureDrag, GestureExt, GestureStep, Gestures};
use guiraffe_core::{
    ColorName, GuiraffeTheme, RING_WIDTH, Size, StateKind, Variant, keyed_focus, ring_visible,
};
use guiraffe_gpui::prelude::FluentBuilder;
use guiraffe_gpui::{
    AnyElement, App, AppContext, Axis, Bounds, ClickEvent, Context, CursorStyle, Entity,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Point,
    Render, Role, SharedString, Stateful, StatefulInteractiveElement, Styled, WeakEntity, Window,
    canvas, div, point, px, size,
};
use guiraffe_gpui::{ElementExt, Placement, TestSupportExt};
use guiraffe_icons::IconName;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum ZoneKind {
    Tab(NodeId, usize),
    Content(NodeId),
    Frame(NodeId),
}

struct Zone {
    kind: ZoneKind,
    bounds: Cell<Bounds<Pixels>>,
}

type Zones = Rc<RefCell<HashMap<ZoneKind, Rc<Zone>>>>;

/// What a left press can grab besides split handles: a draggable tab or a dock's edge.
#[derive(Clone)]
enum Grab {
    Tab {
        panel: PanelId,
        source: NodeId,
        index: usize,
        label: SharedString,
    },
    Side(DockContext),
}

/// The grab areas painted this frame (window bounds as of the last prepaint), topmost last.
type Grabs = Rc<RefCell<Vec<(Rc<Cell<Bounds<Pixels>>>, Grab)>>>;

#[derive(Clone)]
struct SplitResize {
    node: NodeId,
    axis: Axis,
    before: usize,
    sizes: Vec<Pixels>,
    handle: Bounds<Pixels>,
}

impl SplitResize {
    fn displacement(&self, delta: Point<Pixels>) -> Pixels {
        let amount = match self.axis {
            Axis::Horizontal => delta.x,
            Axis::Vertical => delta.y,
        };
        // The two slots keep their total size and a usable minimum.
        let minimum = px(48.).min(self.sizes[self.before].min(self.sizes[self.before + 1]));
        amount.clamp(
            minimum - self.sizes[self.before],
            self.sizes[self.before + 1] - minimum,
        )
    }

    fn sizes_at(&self, delta: Point<Pixels>) -> Vec<Pixels> {
        let amount = self.displacement(delta);
        let mut sizes = self.sizes.clone();
        sizes[self.before] += amount;
        sizes[self.before + 1] -= amount;
        sizes
    }

    fn outline_at(&self, delta: Point<Pixels>) -> Bounds<Pixels> {
        let amount = self.displacement(delta);
        let offset = match self.axis {
            Axis::Horizontal => point(amount, px(0.)),
            Axis::Vertical => point(px(0.), amount),
        };
        Bounds::new(self.handle.origin + offset, self.handle.size)
    }
}

/// The edit a left press started.
enum Edit {
    Tab {
        panel: PanelId,
        source: NodeId,
        index: usize,
        active: bool,
        preview: Entity<Preview>,
    },
    Split {
        resize: SplitResize,
    },
    Side {
        dock: DockContext,
        outline: Bounds<Pixels>,
    },
}

/// Mount beside the cached dock host, covering it (absolute, top-left, full size): its
/// gesture takes the dock's presses. Pointer moves update only the preview and outline.
pub struct DockDragOverlay {
    area: WeakEntity<DockArea>,
    zones: Zones,
    grabs: Grabs,
    gesture: Option<Edit>,
    /// The left-button pointer gesture: tab moves, split and dock-edge resizes.
    gestures: Gestures<()>,
    outline: Entity<DropOutline>,
    origin: Rc<Cell<Point<Pixels>>>,
    keyboard_panel: Option<PanelId>,
}

impl DockDragOverlay {
    fn outline(
        &self,
        indicator: Option<(Bounds<Pixels>, IndicatorStyle)>,
        cursor: Option<CursorStyle>,
        cx: &mut App,
    ) {
        set_indicators(&self.outline, indicator.into_iter().collect(), cursor, cx);
    }

    /// Re-render the dock when a tab drag starts or ends: it drops the tabs' hover and
    /// pressed styles for the drag, so pointer moves never re-render it (or its host).
    fn notify_area(&self, cx: &mut App) {
        if let Some(area) = self.area.upgrade() {
            App::notify(cx, area.entity_id());
        }
    }

    /// Whether a tab is being dragged.
    fn is_dragging_tab(&self) -> bool {
        matches!(self.gesture, Some(Edit::Tab { active: true, .. }))
    }

    fn begin(&mut self, gesture: Edit) {
        self.keyboard_panel = None;
        self.gesture = Some(gesture);
    }

    /// One step of the pointer gesture (positions local to the overlay).
    fn step(&mut self, step: GestureStep<()>, window: &mut Window, cx: &mut Context<Self>) {
        let origin = self.gestures.bounds().origin;
        match step {
            GestureStep::Press(p) => self.press(origin + p.position, cx),
            GestureStep::Begin(d) | GestureStep::Update(d) => {
                self.moved(origin + d.start, origin + d.position, cx)
            }
            GestureStep::End(GestureDrag {
                start, position, ..
            }) => self.released(origin + start, origin + position, window, cx),
            GestureStep::Click(c) => {
                self.released(origin + c.position, origin + c.position, window, cx)
            }
            GestureStep::Cancel(_) => {
                self.cancel(cx);
            }
            // A press that never became a drag left nothing to undo.
            GestureStep::None | GestureStep::PressCancel(_) => {}
        }
    }

    /// A left press at window point `position`: a split handle, a dock edge or a tab.
    fn press(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(resize) = self.split_handle(position, cx) {
            self.begin(Edit::Split { resize });
            cx.stop_propagation();
            return;
        }
        let grab = self
            .grabs
            .borrow()
            .iter()
            .rev()
            .find(|(bounds, _)| bounds.get().contains(&position))
            .map(|(bounds, grab)| (bounds.get(), grab.clone()));
        match grab {
            Some((outline, Grab::Side(dock))) => {
                self.begin(Edit::Side { dock, outline });
                cx.stop_propagation();
            }
            Some((
                _,
                Grab::Tab {
                    panel,
                    source,
                    index,
                    label,
                },
            )) => {
                let preview = cx.new(|_| Preview {
                    label,
                    position,
                    origin: self.origin.clone(),
                });
                self.begin(Edit::Tab {
                    panel,
                    source,
                    index,
                    active: false,
                    preview,
                });
            }
            None => {}
        }
    }

    fn cancel(&mut self, cx: &mut Context<Self>) -> Option<Edit> {
        let finished = self.gesture.take()?;
        self.outline(None, None, cx);
        cx.notify();
        if matches!(finished, Edit::Tab { active: true, .. }) {
            self.notify_area(cx);
        }
        Some(finished)
    }

    fn resolve(
        &self,
        pointer: Point<Pixels>,
        source: NodeId,
    ) -> Option<(InsertTarget, Bounds<Pixels>)> {
        self.zones.borrow().values().find_map(|zone| {
            let bounds = zone.bounds.get();
            if bounds.size.width <= px(0.)
                || bounds.size.height <= px(0.)
                || !bounds.contains(&pointer)
            {
                return None;
            }
            match zone.kind {
                ZoneKind::Tab(node, index) => {
                    let after = pointer.x >= bounds.center().x;
                    let edge = if after { bounds.right() } else { bounds.left() };
                    let marker = Bounds::new(
                        point(edge - px(1.), bounds.top()),
                        size(px(2.), bounds.size.height),
                    );
                    Some((
                        InsertTarget::Tabs {
                            node,
                            ix: Some(index + usize::from(after)),
                            activate: true,
                        },
                        marker,
                    ))
                }
                ZoneKind::Content(node) => {
                    let placement = split_edge(bounds, pointer);
                    let target = match placement {
                        Some(placement) => InsertTarget::Split {
                            node,
                            placement,
                            size: None,
                        },
                        None if source == node => return None,
                        None => InsertTarget::Tabs {
                            node,
                            ix: None,
                            activate: true,
                        },
                    };
                    let placeholder = DropPlaceholderBounds::for_placement(bounds, placement);
                    Some((
                        target,
                        Bounds::new(bounds.origin + placeholder.origin(), placeholder.size()),
                    ))
                }
                ZoneKind::Frame(_) => None,
            }
        })
    }

    fn frame_bounds(&self, node: NodeId) -> Option<Bounds<Pixels>> {
        self.zones.borrow().values().find_map(|zone| {
            matches!(zone.kind, ZoneKind::Frame(id) if id == node).then(|| zone.bounds.get())
        })
    }

    fn split_handle(&self, pointer: Point<Pixels>, cx: &App) -> Option<SplitResize> {
        let area = self.area.upgrade()?;
        let area = area.read(cx);
        if area.is_locked() {
            return None;
        }
        for location in [
            DockPlacement::Center,
            DockPlacement::Left,
            DockPlacement::Right,
            DockPlacement::Bottom,
        ] {
            let Some(tree) = area.layout(location) else {
                continue;
            };
            let mut result = None;
            tree.root().walk(&mut |node| {
                if let Some(handle) = self.node_handle(node, pointer) {
                    result = Some(handle);
                }
            });
            if result.is_some() {
                return result;
            }
        }
        None
    }

    fn node_handle(&self, node: &PaneNode, pointer: Point<Pixels>) -> Option<SplitResize> {
        let PaneRef::Split { axis, children, .. } = node.kind() else {
            return None;
        };
        let frame = self.frame_bounds(node.id())?;
        if !frame.contains(&pointer) {
            return None;
        }
        let children = children
            .iter()
            .map(|child| self.frame_bounds(child.id()))
            .collect::<Option<Vec<_>>>()?;
        let sizes: Vec<_> = children
            .iter()
            .map(|child| match axis {
                Axis::Horizontal => child.size.width,
                Axis::Vertical => child.size.height,
            })
            .collect();
        let (before, handle) = children
            .iter()
            .take(children.len().saturating_sub(1))
            .enumerate()
            .find_map(|(index, child)| {
                let handle = match axis {
                    Axis::Horizontal => Bounds::new(
                        point(child.right() - px(5.), frame.top()),
                        size(px(10.), frame.size.height),
                    ),
                    Axis::Vertical => Bounds::new(
                        point(frame.left(), child.bottom() - px(5.)),
                        size(frame.size.width, px(10.)),
                    ),
                };
                handle.contains(&pointer).then_some((index, handle))
            })?;
        Some(SplitResize {
            node: node.id(),
            axis,
            before,
            sizes,
            handle,
        })
    }

    /// The pointer moved from the press at `origin` to `position` (window points), past the
    /// drag threshold.
    fn moved(&mut self, origin: Point<Pixels>, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(gesture) = self.gesture.take() else {
            return;
        };
        let next = match gesture {
            Edit::Tab {
                panel,
                source,
                index,
                active,
                preview,
            } => {
                let started = !active;
                preview.update(cx, |preview, cx| {
                    preview.position = position;
                    cx.notify();
                });
                self.outline(
                    self.resolve(position, source)
                        .map(|(target, bounds)| (bounds, indicator_style(&target))),
                    Some(CursorStyle::ClosedHand),
                    cx,
                );
                if started {
                    cx.notify();
                    self.notify_area(cx);
                }
                cx.stop_propagation();
                Edit::Tab {
                    panel,
                    source,
                    index,
                    active: true,
                    preview,
                }
            }
            Edit::Split { resize } => {
                self.outline(
                    Some((
                        guide(resize.outline_at(position - origin), resize.axis),
                        IndicatorStyle::Line,
                    )),
                    Some(resize_cursor(resize.axis)),
                    cx,
                );
                cx.stop_propagation();
                Edit::Split { resize }
            }
            Edit::Side { dock, outline } => {
                let delta = position - origin;
                let delta = match dock.placement().axis() {
                    Axis::Horizontal => point(delta.x, px(0.)),
                    Axis::Vertical => point(px(0.), delta.y),
                };
                self.outline(
                    Some((
                        guide(
                            Bounds::new(outline.origin + delta, outline.size),
                            dock.placement().axis(),
                        ),
                        IndicatorStyle::Line,
                    )),
                    Some(resize_cursor(dock.placement().axis())),
                    cx,
                );
                cx.stop_propagation();
                Edit::Side { dock, outline }
            }
        };
        self.gesture = Some(next);
    }

    /// The button came up at `position` after a press at `origin` (window points).
    fn released(
        &mut self,
        origin: Point<Pixels>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(gesture) = self.cancel(cx) else {
            return;
        };
        match gesture {
            Edit::Tab {
                panel,
                source,
                index,
                active,
                ..
            } => {
                if !active {
                    return;
                }
                if let Some((target, _)) = self.resolve(position, source)
                    && let Some(area) = self.area.upgrade()
                {
                    let target = match target {
                        InsertTarget::Tabs {
                            node,
                            ix: Some(slot),
                            activate,
                        } if node == source => {
                            let destination = slot - usize::from(slot > index);
                            if destination == index {
                                return;
                            }
                            InsertTarget::Tabs {
                                node,
                                ix: Some(destination),
                                activate,
                            }
                        }
                        target => target,
                    };
                    area.update(cx, |area, cx| area.move_panel(panel, target, window, cx));
                }
            }
            Edit::Split { resize } => {
                if let Some(area) = self.area.upgrade()
                    && origin != position
                {
                    area.update(cx, |area, cx| {
                        area.set_split_sizes(
                            resize.node,
                            resize.sizes_at(position - origin),
                            window,
                            cx,
                        )
                    });
                }
            }
            Edit::Side { dock, .. } => {
                dock.resize_to(position, window, cx);
                dock.end_resize(window, cx);
            }
        }
        cx.stop_propagation();
    }
}

/// Insertion between tabs draws a line; merging or splitting highlights the region.
fn indicator_style(target: &InsertTarget) -> IndicatorStyle {
    match target {
        InsertTarget::Tabs { ix: Some(_), .. } => IndicatorStyle::Line,
        _ => IndicatorStyle::Zone,
    }
}

/// A 2px resize guide centred in a split or dock-edge handle. `axis` is the direction the
/// handle moves in.
fn guide(handle: Bounds<Pixels>, axis: Axis) -> Bounds<Pixels> {
    let thickness = px(2.);
    let centre = handle.center();
    match axis {
        Axis::Horizontal => Bounds::new(
            point(centre.x - thickness / 2., handle.top()),
            size(thickness, handle.size.height),
        ),
        Axis::Vertical => Bounds::new(
            point(handle.left(), centre.y - thickness / 2.),
            size(handle.size.width, thickness),
        ),
    }
}

/// The resize cursor for a handle that moves along `axis`.
fn resize_cursor(axis: Axis) -> CursorStyle {
    match axis {
        Axis::Horizontal => CursorStyle::ResizeLeftRight,
        Axis::Vertical => CursorStyle::ResizeUpDown,
    }
}

fn split_edge(bounds: Bounds<Pixels>, pointer: Point<Pixels>) -> Option<Placement> {
    if pointer.x < bounds.left() + bounds.size.width * 0.25 {
        Some(Placement::Left)
    } else if pointer.x > bounds.right() - bounds.size.width * 0.25 {
        Some(Placement::Right)
    } else if pointer.y < bounds.top() + bounds.size.height * 0.25 {
        Some(Placement::Top)
    } else if pointer.y > bounds.bottom() - bounds.size.height * 0.25 {
        Some(Placement::Bottom)
    } else {
        None
    }
}

impl Render for DockDragOverlay {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let origin = self.origin.clone();
        let preview = match &self.gesture {
            Some(Edit::Tab {
                preview,
                active: true,
                ..
            }) => Some(preview.clone()),
            _ => None,
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(
                canvas(
                    move |bounds, _, _| origin.set(bounds.origin),
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .gestures(&self.gestures)
            .child(self.outline.clone())
            .children(preview)
    }
}

#[derive(Clone)]
struct Renderer {
    overlay: WeakEntity<DockDragOverlay>,
    area: WeakEntity<DockArea>,
    zones: Zones,
    grabs: Grabs,
}

impl Renderer {
    fn zone(&self, kind: ZoneKind) -> Rc<Zone> {
        let zone = Rc::new(Zone {
            kind,
            bounds: Cell::default(),
        });
        let mut zones = self.zones.borrow_mut();
        zones.insert(kind, zone.clone());
        zone
    }
}

fn measure(zone: Rc<Zone>) -> impl FnOnce(Bounds<Pixels>, &mut Window, &mut App) {
    move |bounds, window, _| {
        zone.bounds
            .set(bounds.intersect(&window.content_mask().bounds))
    }
}

impl DockAreaRenderer for Renderer {
    fn frame(&self, _: &mut Window, _: &mut App) -> Stateful<guiraffe_gpui::Div> {
        self.zones.borrow_mut().clear();
        self.grabs.borrow_mut().clear();
        div().id("managed-dock")
    }

    fn split_frame(
        &self,
        node: NodeId,
        _: Axis,
        _: &mut Window,
        _: &mut App,
    ) -> Stateful<guiraffe_gpui::Div> {
        div()
            .id(("dock-split", node.as_u64()))
            .on_prepaint(measure(self.zone(ZoneKind::Frame(node))))
    }

    fn render_dock(
        &self,
        dock: &DockContext,
        content: AnyElement,
        _: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let border = GuiraffeTheme::global(cx).surfaces().border.to_hsla();
        let dock = dock.clone();
        let placement = dock.placement();
        let bounds = Rc::new(Cell::new(Bounds::default()));
        if dock.is_open() {
            self.grabs
                .borrow_mut()
                .push((bounds.clone(), Grab::Side(dock.clone())));
        }
        let grip = div()
            .id(("dock-side-resize", placement as usize))
            .absolute()
            .when(placement == DockPlacement::Left, |el| {
                el.right_0()
                    .top_0()
                    .h_full()
                    .w(px(4.))
                    .cursor(CursorStyle::ResizeLeftRight)
            })
            .when(placement == DockPlacement::Right, |el| {
                el.left_0()
                    .top_0()
                    .h_full()
                    .w(px(4.))
                    .cursor(CursorStyle::ResizeLeftRight)
            })
            .when(placement == DockPlacement::Bottom, |el| {
                el.left_0()
                    .top_0()
                    .w_full()
                    .h(px(4.))
                    .cursor(CursorStyle::ResizeUpDown)
            })
            .on_prepaint({
                let bounds = bounds.clone();
                move |value, _, _| bounds.set(value)
            });
        div()
            .size_full()
            .relative()
            .border_1()
            .border_color(border)
            .child(content)
            .children(dock.is_open().then_some(grip))
            .into_any_element()
    }

    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(self.clone())
    }
}

impl TabGroupRenderer for Renderer {
    fn frame(
        &self,
        group: &TabGroupContext,
        _: &mut Window,
        _: &mut App,
    ) -> Stateful<guiraffe_gpui::Div> {
        div()
            .id(("dock-group", group.node().as_u64()))
            .on_prepaint(measure(self.zone(ZoneKind::Frame(group.node()))))
    }

    fn content_frame(
        &self,
        group: &TabGroupContext,
        _: &mut Window,
        _: &mut App,
    ) -> Stateful<guiraffe_gpui::Div> {
        div()
            .id(("dock-content", group.node().as_u64()))
            .when(group.is_droppable(), |el| {
                el.on_prepaint(measure(self.zone(ZoneKind::Content(group.node()))))
            })
    }

    fn render_tab_bar(
        &self,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let theme = GuiraffeTheme::global(cx).clone();
        let surfaces = theme.surfaces();
        let fill = surfaces.surface.to_hsla();
        let border = surfaces.border.to_hsla();
        let tab_colors = theme.press_colors(Variant::Subtle, Some(ColorName::Gray));
        let (hover, pressed) = (
            tab_colors.hover.background.over(surfaces.surface).to_hsla(),
            tab_colors.pressed.background.to_hsla(),
        );
        let ring = theme
            .state(StateKind::FocusRing, Variant::Default, None)
            .border;
        let primary = theme.primary_color().to_hsla();
        let area = self.area.upgrade();
        let dragging = self
            .overlay
            .upgrade()
            .is_some_and(|overlay| overlay.read(cx).is_dragging_tab());
        let bottom_collapsed = area.as_ref().is_some_and(|area| {
            let area = area.read(cx);
            !area.is_dock_open(DockPlacement::Bottom)
                && area
                    .layout(DockPlacement::Bottom)
                    .is_some_and(|tree| tree.find_node(group.node()).is_some())
        });
        let center_controls = area.as_ref().is_some_and(|area| {
            area.read(cx)
                .layout(DockPlacement::Center)
                .is_some_and(|tree| {
                    tree.panels()
                        .next()
                        .and_then(|panel| tree.find_panel_node(panel))
                        == Some(group.node())
                })
        });
        let tabs = group
            .panels()
            .iter()
            .enumerate()
            .filter(|(_, panel)| panel.visible(cx))
            .collect::<Vec<_>>();
        let mut bar = div()
            .flex()
            .items_center()
            .h(px(30.))
            .flex_shrink_0()
            .overflow_hidden()
            .bg(fill)
            .border_b_1()
            .border_color(border);
        for (index, panel) in tabs {
            let id = panel.panel_id(cx);
            let label = PanelHandle::of(panel)
                .and_then(|panel| panel.tab_name(cx))
                .unwrap_or_else(|| panel.panel_name(cx).into());
            let active = group
                .active_panel()
                .is_some_and(|panel| panel.panel_id(cx) == id);
            let node = group.node();
            let focus = keyed_focus(("dock-tab-focus", id.as_u64()), window, cx);
            let ring_shown = ring_visible(&focus, window);
            let tab = div().id(("dock-tab", id.as_u64())).test_support().role(Role::Tab)
                .aria_label(label.clone()).aria_selected(active).track_focus(&focus).tab_stop(true)
                .aria_keyshortcuts("Control+Space Escape Alt+ArrowLeft Alt+ArrowRight Alt+Shift+ArrowLeft Alt+Shift+ArrowRight Alt+Shift+ArrowUp Alt+Shift+ArrowDown")
                .h_full().px_3().flex().items_center().border_r_1().border_color(border)
                .when(active, |el| {
                    // Selected: raised fill, full-contrast text and a primary underline
                    // (a shape cue, not color alone), drawn as an overlay so it never
                    // changes the tab's size.
                    el.bg(surfaces.raised.to_hsla())
                        .text_color(surfaces.text.to_hsla())
                        .child(div().absolute().left_0().right_0().bottom_0().h(px(2.)).bg(primary))
                })
                .when(!active, |el| el.text_color(surfaces.dimmed.to_hsla()))
                .when(!active && !dragging, |el| {
                    el.hover(move |style| style.bg(hover))
                        .active(move |style| style.bg(pressed))
                })
                .child(label.clone())
                // The tab bar clips overflow, so the focus ring is drawn inset: same color and
                // width as the shared ring, never part of layout.
                .when(ring_shown, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .border(px(RING_WIDTH))
                            .border_color(ring.to_hsla()),
                    )
                });
            let mut tab = tab.relative();
            let tab_bounds = Rc::new(Cell::new(Bounds::default()));
            if group.is_draggable() {
                self.grabs.borrow_mut().push((
                    tab_bounds.clone(),
                    Grab::Tab {
                        panel: id,
                        source: node,
                        index,
                        label: label.clone(),
                    },
                ));
            }
            let zone = group
                .is_droppable()
                .then(|| self.zone(ZoneKind::Tab(node, index)));
            tab = tab.on_prepaint(move |bounds, window, _| {
                let bounds = bounds.intersect(&window.content_mask().bounds);
                tab_bounds.set(bounds);
                if let Some(zone) = zone {
                    zone.bounds.set(bounds);
                }
            });
            if group.is_draggable() {
                let overlay = self.overlay.clone();
                let keyboard = overlay.clone();
                let area = self.area.clone();
                let count = group.panels().len();
                tab = tab.cursor(CursorStyle::OpenHand).on_key_down(
                    move |event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            if keyboard
                                .update(cx, |overlay, _| overlay.keyboard_panel.take().is_some())
                                .unwrap_or(false)
                            {
                                cx.stop_propagation();
                            }
                            return;
                        }
                        if event.keystroke.key == "space" && event.keystroke.modifiers.control {
                            let picked = keyboard
                                .update(cx, |overlay, _| match overlay.keyboard_panel.take() {
                                    Some(picked) => (picked != id).then_some(picked),
                                    None => {
                                        overlay.keyboard_panel = Some(id);
                                        None
                                    }
                                })
                                .ok()
                                .flatten();
                            if let Some(picked) = picked {
                                let _ = area.update(cx, |area, cx| {
                                    area.move_panel(
                                        picked,
                                        InsertTarget::Tabs {
                                            node,
                                            ix: None,
                                            activate: true,
                                        },
                                        window,
                                        cx,
                                    );
                                });
                            }
                            cx.stop_propagation();
                            return;
                        }
                        if !event.keystroke.modifiers.alt {
                            return;
                        }
                        let placement = match event.keystroke.key.as_str() {
                            "left" => Placement::Left,
                            "right" => Placement::Right,
                            "up" => Placement::Top,
                            "down" => Placement::Bottom,
                            _ => return,
                        };
                        let target = if event.keystroke.modifiers.shift {
                            InsertTarget::Split {
                                node,
                                placement,
                                size: None,
                            }
                        } else {
                            let ix = match placement {
                                Placement::Left if index > 0 => index - 1,
                                Placement::Right if index + 1 < count => index + 1,
                                _ => return,
                            };
                            InsertTarget::Tabs {
                                node,
                                ix: Some(ix),
                                activate: true,
                            }
                        };
                        let _ = area.update(cx, |area, cx| area.move_panel(id, target, window, cx));
                        cx.stop_propagation();
                    },
                );
            }
            let group = group.clone();
            let weak_area = self.area.clone();
            bar = bar.child(tab.on_click(move |_: &ClickEvent, window, cx| {
                if bottom_collapsed {
                    let _ = weak_area.update(cx, |area, cx| {
                        area.toggle_dock(DockPlacement::Bottom, window, cx)
                    });
                }
                group.select_tab(index, window, cx);
            }));
        }
        if center_controls && let Some(area) = area {
            let active = area.read(cx);
            // Toggle buttons (pressed = dock open) with a tooltip; a click never takes focus
            // from the editor (API conventions §12.3), but they stay in the Tab order.
            let controls = [
                (DockPlacement::Left, IconName::PanelLeft, "Left panel"),
                (DockPlacement::Bottom, IconName::PanelBottom, "Bottom panel"),
                (DockPlacement::Right, IconName::PanelRight, "Right panel"),
            ]
            .into_iter()
            .filter(|(side, _, _)| active.has_dock(*side) && active.is_dock_collapsible(*side))
            .map(|(side, icon, label)| {
                let area = area.downgrade();
                let open = active.is_dock_open(side);
                // The name stays put; the pressed state says whether the dock is open and the
                // tooltip (also the accessible description) states the action.
                ActionIcon::new(("dock-toggle", side as usize), icon)
                    .size(Size::Sm)
                    .variant(Variant::Subtle)
                    .when(!open, |button| button.color(ColorName::Gray))
                    .label(label)
                    .tooltip(if open {
                        format!("Hide {}", label.to_lowercase())
                    } else {
                        format!("Show {}", label.to_lowercase())
                    })
                    .toggled(open)
                    .focusable(true)
                    .on_click(move |_, window, cx| {
                        let _ = area.update(cx, |area, cx| area.toggle_dock(side, window, cx));
                    })
            });
            let controls = div()
                .flex()
                .items_center()
                .gap_1()
                .px_1()
                .children(controls);
            bar = bar.child(div().flex_1()).child(controls);
        }
        bar.into_any_element()
    }
}

pub(super) fn new(
    id: SharedString,
    version: usize,
    window: &mut Window,
    cx: &mut App,
) -> (Entity<DockArea>, Entity<DockDragOverlay>) {
    let zones = Zones::default();
    let grabs = Grabs::default();
    let origin = Rc::new(Cell::new(Point::default()));
    let outline = cx.new(|_| DropOutline::new(origin.clone()));
    let overlay = cx.new(|_| DockDragOverlay {
        area: WeakEntity::new_invalid(),
        zones: zones.clone(),
        grabs: grabs.clone(),
        gesture: None,
        gestures: Gestures::default(),
        outline,
        origin,
        keyboard_panel: None,
    });
    overlay.update(cx, |overlay, cx| {
        let view = cx.weak_entity();
        overlay.gestures =
            Gestures::themed()
                .only(MouseButton::Left)
                .on_step(move |step, window, cx| {
                    if let Some(view) = view.upgrade() {
                        view.update(cx, |overlay, cx| overlay.step(step, window, cx));
                    }
                });
    });
    let area = cx.new(|cx| {
        let renderer = Rc::new(Renderer {
            overlay: overlay.downgrade(),
            area: cx.weak_entity(),
            zones,
            grabs,
        });
        DockArea::new(id, Some(version), window, cx).with_renderer(renderer)
    });
    overlay.update(cx, |overlay, _| overlay.area = area.downgrade());
    (area, overlay)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dock::{BasePanel, DockLayout, Panel, PanelEvent, panel_handle};
    use guiraffe_gpui::{
        EventEmitter, FocusHandle, Focusable, StyleRefinement, TestAppContext, test::TestWindowExt,
    };

    struct TestPanel(FocusHandle, &'static str);
    impl BasePanel for TestPanel {
        fn panel_name(&self) -> &'static str {
            self.1
        }
    }
    impl Panel for TestPanel {}
    impl EventEmitter<PanelEvent> for TestPanel {}
    impl Focusable for TestPanel {
        fn focus_handle(&self, _: &App) -> FocusHandle {
            self.0.clone()
        }
    }
    impl Render for TestPanel {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.1)
        }
    }

    struct Host(Entity<DockArea>, Rc<Cell<usize>>);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.1.set(self.1.get() + 1);
            div().size_full().child(self.0.clone())
        }
    }

    struct Root {
        area: Entity<DockArea>,
        host: Entity<Host>,
        overlay: Entity<DockDragOverlay>,
        panels: [PanelId; 3],
    }

    impl Render for Root {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(
                    self.host
                        .clone()
                        .cached(StyleRefinement::default().w(px(720.)).h(px(420.))),
                )
                .child(
                    self.overlay.clone().cached(
                        StyleRefinement::default()
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                    ),
                )
        }
    }

    fn fixture(window: &mut Window, cx: &mut Context<Root>, renders: Rc<Cell<usize>>) -> Root {
        let (area, overlay) = crate::dock::new_dock("test-dock", 1, window, cx);
        let views = ["Alpha", "Bravo", "Charlie"]
            .map(|name| cx.new(|cx| TestPanel(cx.focus_handle(), name)));
        let panels = views.each_ref().map(|view| PanelId::from(view.entity_id()));
        area.update(cx, |area, cx| {
            let tabs = views.into_iter().fold(DockLayout::tabs(), |tabs, panel| {
                tabs.panel_view(panel_handle(panel), cx)
            });
            area.set_center(tabs, window, cx);
        });
        let host = cx.new(|_| Host(area.clone(), renders));
        Root {
            area,
            host,
            overlay,
            panels,
        }
    }

    // Exercise both dock skins with the same cached host and mouse trace.
    // Time is diagnostic only. Render counts stay deterministic on busy hosts.
    #[guiraffe_gpui::test]
    fn native_and_overlay_drags_leave_the_cached_host_alone(cx: &mut TestAppContext) {
        struct Bench {
            host: Entity<Host>,
            overlay: Option<Entity<DockDragOverlay>>,
            first: PanelId,
        }
        impl Render for Bench {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .child(
                        self.host
                            .clone()
                            .cached(StyleRefinement::default().w(px(720.)).h(px(420.))),
                    )
                    .children(self.overlay.iter().map(|overlay| {
                        overlay.clone().cached(
                            StyleRefinement::default()
                                .absolute()
                                .top_0()
                                .left_0()
                                .size_full(),
                        )
                    }))
            }
        }
        for native in [false, true] {
            let renders = Rc::new(Cell::new(0));
            let (root, window) = cx.add_window_view(|window, cx| {
                let (area, overlay) = if native {
                    let (area, skin) = crate::dock::new_native_dock("native", 1, window, cx);
                    skin.set_panel_style(crate::dock::PanelStyle::TabBar, cx);
                    (area, None)
                } else {
                    let (area, overlay) = crate::dock::new_dock("overlay", 1, window, cx);
                    (area, Some(overlay))
                };
                let views = ["Alpha", "Bravo", "Charlie"]
                    .map(|name| cx.new(|cx| TestPanel(cx.focus_handle(), name)));
                let first = PanelId::from(views[0].entity_id());
                area.update(cx, |area, cx| {
                    let tabs = views.into_iter().fold(DockLayout::tabs(), |tabs, panel| {
                        tabs.panel_view(panel_handle(panel), cx)
                    });
                    area.set_center(tabs, window, cx);
                });
                Bench {
                    host: cx.new(|_| Host(area, renders.clone())),
                    overlay,
                    first,
                }
            });
            let from = window.update(|window, cx| {
                window.render_frame(cx);
                if native {
                    window.within("tab-bar").find(0usize).bounds().center()
                } else {
                    window
                        .find(("dock-tab", root.read(cx).first.as_u64()))
                        .bounds()
                        .center()
                }
            });
            window.simulate_mouse_move(from, None, Default::default());
            window.simulate_mouse_down(from, MouseButton::Left, Default::default());
            window.simulate_mouse_move(
                from + point(px(10.), px(0.)),
                MouseButton::Left,
                Default::default(),
            );
            let position = |i| point(px(300. + (i % 40) as f32), px(200.));
            for i in 0..8 {
                window.simulate_mouse_move(position(i), MouseButton::Left, Default::default());
            }
            window.update(|_, cx| {
                if let Some(overlay) = &root.read(cx).overlay {
                    assert!(overlay.read(cx).is_dragging_tab());
                } else {
                    assert!(cx.has_active_drag());
                }
            });
            let before = renders.get();
            let start = std::time::Instant::now();
            for i in 1..=120 {
                window.simulate_mouse_move(position(i), MouseButton::Left, Default::default());
            }
            eprintln!(
                "native={native} {:?}/move, {} host renders",
                start.elapsed() / 120,
                renders.get() - before
            );
            assert_eq!(renders.get(), before);
            if native {
                for point in [
                    point(px(5.), px(200.)),
                    point(px(-5.), px(200.)),
                    position(120),
                ] {
                    let before = renders.get();
                    window.simulate_mouse_move(point, MouseButton::Left, Default::default());
                    assert!(renders.get() > before, "zone transition at {point:?}");
                }
            }
            let before = renders.get();
            window.simulate_mouse_up(position(120), MouseButton::Left, Default::default());
            if native {
                assert!(renders.get() > before, "drop");
            }
        }
    }

    #[guiraffe_gpui::test]
    #[allow(
        clippy::unwrap_used,
        reason = "guiraffe_gpui::test bodies are tests; clippy does not see them as such"
    )]
    fn detached_panel_restores_and_docks_back_with_same_entity(cx: &mut TestAppContext) {
        let (root, host) = cx.add_window_view(|window, cx| fixture(window, cx, Rc::default()));
        let saved = host.update(|window, cx| {
            let area = root.read(cx).area.clone();
            let panel = cx.new(|cx| TestPanel(cx.focus_handle(), "Detached"));
            let focus = panel.read(cx).0.clone();
            let id = PanelId::from(panel.entity_id());
            area.update(cx, |area, cx| {
                area.add_panel_view(
                    panel_handle(panel.clone()),
                    DockPlacement::Right,
                    None,
                    window,
                    cx,
                );
            });
            let commands =
                crate::dock::DockablePanel::new("test/panel", area.clone(), panel, window, cx);
            let before = cx.windows().len();
            assert!(matches!(commands.pop_out(window, cx), Ok(true)));
            assert_eq!(cx.windows().len(), before + 1);
            assert!(area.read(cx).panel(id).is_none());
            assert!(matches!(commands.pop_out(window, cx), Ok(false)));
            let stored = cx
                .global::<guiraffe_layout::LayoutStore>()
                .persist()
                .load(commands.key())
                .unwrap();
            let child_key = guiraffe_windows::WindowKey::instance("dock-panel", "test/panel");
            let child = guiraffe_windows::WindowManager::find(&child_key, cx).unwrap();
            let veto = Rc::new(Cell::new(true));
            let guard = veto.clone();
            child
                .update(cx, |view, window, cx| {
                    assert_eq!(PanelId::from(view.entity_id()), id);
                    guiraffe_windows::WindowManager::add_close_guard(window, cx, move |_, _| {
                        if guard.get() {
                            guiraffe_windows::CloseDecision::Veto
                        } else {
                            guiraffe_windows::CloseDecision::Allow
                        }
                    });
                })
                .unwrap();
            assert!(matches!(commands.dock_back(window, cx), Ok(false)));
            assert!(area.read(cx).panel(id).is_none());
            veto.set(false);
            assert!(matches!(commands.dock_back(window, cx), Ok(true)));
            assert!(focus.is_focused(window));
            assert!(
                area.read(cx)
                    .layout(DockPlacement::Right)
                    .unwrap()
                    .find_panel_node(id)
                    .is_some()
            );
            assert!(matches!(commands.restore(window, cx), Ok(false)));
            stored
        });

        // Fresh dock, panel entity and control scope, as on relaunch.
        let (root, host) = cx.add_window_view(|window, cx| fixture(window, cx, Rc::default()));
        host.update(|window, cx| {
            let area = root.read(cx).area.clone();
            let panel = cx.new(|cx| TestPanel(cx.focus_handle(), "Detached"));
            let id = PanelId::from(panel.entity_id());
            let commands =
                crate::dock::DockablePanel::new("test/panel", area.clone(), panel, window, cx);
            cx.global::<guiraffe_layout::LayoutStore>()
                .persist()
                .save(commands.key(), &saved);
            assert!(matches!(commands.restore(window, cx), Ok(true)));
            assert!(matches!(commands.dock_back(window, cx), Ok(true)));
            assert!(
                area.read(cx)
                    .layout(DockPlacement::Right)
                    .unwrap()
                    .find_panel_node(id)
                    .is_some()
            );
        });
    }

    #[guiraffe_gpui::test]
    #[allow(
        clippy::unwrap_used,
        reason = "guiraffe_gpui::test bodies are tests; clippy does not see them as such"
    )]
    fn detached_window_drives_dock_back_and_drop_never_orphans(cx: &mut TestAppContext) {
        use guiraffe_core::protocol::{Action, ActionBus, Source, names};
        use guiraffe_windows::{WindowKey, WindowManager};
        let (root, host) = cx.add_window_view(|window, cx| fixture(window, cx, Rc::default()));
        let area = host.update(|_, cx| root.read(cx).area.clone());
        let panel = host.update(|_, cx| cx.new(|cx| TestPanel(cx.focus_handle(), "Detached")));
        let id = PanelId::from(panel.entity_id());
        let commands = host.update(|window, cx| {
            area.update(cx, |area, cx| {
                area.add_panel_view(
                    panel_handle(panel.clone()),
                    DockPlacement::Right,
                    None,
                    window,
                    cx,
                );
            });
            crate::dock::DockablePanel::new("test/panel", area.clone(), panel.clone(), window, cx)
        });
        let control = commands.control_id().unwrap();
        let action = |name: &str| Action {
            name: name.to_owned().into(),
            payload: guiraffe_core::widget_value::Value::Null,
        };
        let child_key = WindowKey::instance("dock-panel", "test/panel");
        let docked = |cx: &mut guiraffe_gpui::VisualTestContext| {
            cx.update(|_, cx| {
                area.read(cx)
                    .layout(DockPlacement::Right)
                    .and_then(|tree| tree.find_panel_node(id))
                    .is_some()
            })
        };

        // Pop out through the bus in the home window; the control follows the panel.
        host.update(|window, cx| {
            ActionBus::dispatch_in(control, &action(names::OPEN), Source::Ribbon, window, cx)
                .unwrap();
        });
        host.run_until_parked();
        assert!(commands.is_detached());
        let child = host
            .update(|_, cx| WindowManager::find(&child_key, cx))
            .unwrap();
        host.update(|window, cx| assert!(ActionBus::describe_in(control, window, cx).is_err()));
        child
            .update(host, |_, window, cx| {
                assert!(ActionBus::describe_in(control, window, cx).is_ok());
                // A button inside the detached window docks it back via the home window.
                assert!(matches!(commands.dock_back(window, cx), Ok(true)));
            })
            .unwrap();
        host.run_until_parked();
        assert!(!commands.is_detached());
        assert!(docked(host));
        host.update(|window, cx| assert!(ActionBus::describe_in(control, window, cx).is_ok()));

        // Same again, driven by a bus action dispatched in the detached window.
        host.update(|window, cx| assert!(matches!(commands.pop_out(window, cx), Ok(true))));
        host.run_until_parked();
        let child = host
            .update(|_, cx| WindowManager::find(&child_key, cx))
            .unwrap();
        child
            .update(host, |_, window, cx| {
                ActionBus::dispatch_in(
                    control,
                    &action(names::CLOSE),
                    Source::Shortcut,
                    window,
                    cx,
                )
                .unwrap();
            })
            .unwrap();
        host.run_until_parked();
        assert!(!commands.is_detached());
        assert!(docked(host));
        assert!(
            host.update(|_, cx| WindowManager::find(&child_key, cx))
                .is_none()
        );

        // Dropping the controller while detached docks the panel back and closes the window.
        host.update(|window, cx| assert!(matches!(commands.pop_out(window, cx), Ok(true))));
        host.run_until_parked();
        assert!(
            host.update(|_, cx| WindowManager::find(&child_key, cx))
                .is_some()
        );
        let windows = host.update(|_, cx| cx.windows().len());
        drop(commands);
        // Entity release runs on the next effect flush.
        host.update(|_, _| {});
        host.run_until_parked();
        assert!(
            host.update(|_, cx| WindowManager::find(&child_key, cx))
                .is_none()
        );
        assert_eq!(host.update(|_, cx| cx.windows().len()), windows - 1);
        assert!(docked(host));
        let stored = host.update(|_, cx| {
            cx.global::<guiraffe_layout::LayoutStore>()
                .persist()
                .load("test/panel")
        });
        assert_eq!(stored.as_deref(), Some("docked"));
    }

    #[test]
    fn resolves_every_split_edge_and_the_center() {
        let bounds = Bounds::new(point(px(10.), px(20.)), size(px(200.), px(100.)));
        for (x, y, expected) in [
            (20., 70., Some(Placement::Left)),
            (200., 70., Some(Placement::Right)),
            (110., 24., Some(Placement::Top)),
            (110., 116., Some(Placement::Bottom)),
            (110., 70., None),
        ] {
            assert_eq!(split_edge(bounds, point(px(x), px(y))), expected);
        }
    }

    #[guiraffe_gpui::test]
    fn tabs_split_resize_merge_and_keep_the_cached_host(cx: &mut TestAppContext) {
        let renders = Rc::new(Cell::new(0));
        let counter = renders.clone();
        let (root, window) = cx.add_window_view(|window, cx| fixture(window, cx, counter));
        let (from, to, source) = window.update(|window, cx| {
            window.render_frame(cx);
            let root = root.read(cx);
            let from = window
                .find(("dock-tab", root.panels[0].as_u64()))
                .bounds()
                .center();
            let tree = root
                .area
                .read(cx)
                .layout(DockPlacement::Center)
                .expect("center");
            let source = tree.find_panel_node(root.panels[0]).expect("group");
            let bounds = root.overlay.read(cx).frame_bounds(source).expect("frame");
            (
                from,
                point(bounds.right() - px(12.), bounds.center().y),
                source,
            )
        });
        window.simulate_mouse_move(from, None, Default::default());
        window.simulate_mouse_down(from, MouseButton::Left, Default::default());
        let start = from + point(px(8.), px(0.));
        window.simulate_mouse_move(start, Some(MouseButton::Left), Default::default());
        window.run_until_parked();
        let before = renders.get();
        window.simulate_mouse_move(to, Some(MouseButton::Left), Default::default());
        window.run_until_parked();
        assert_eq!(renders.get(), before);
        window.update(|_, cx| {
            let overlay = root.read(cx).overlay.read(cx);
            assert!(matches!(
                overlay.resolve(to, source),
                Some((
                    InsertTarget::Split {
                        placement: Placement::Right,
                        ..
                    },
                    _
                ))
            ));
            assert!(!overlay.outline.read(cx).indicators.is_empty());
            assert!(!cx.has_active_drag());
        });
        window.simulate_mouse_up(to, MouseButton::Left, Default::default());
        window.run_until_parked();
        let (split, grip, first_width, destination, source_tab) = window.update(|window, cx| {
            window.render_frame(cx);
            let root = root.read(cx);
            let tree = root
                .area
                .read(cx)
                .layout(DockPlacement::Center)
                .expect("center");
            let split = tree.root();
            let PaneRef::Split { children, .. } = split.kind() else {
                panic!("expected split")
            };
            assert_eq!(children.len(), 2);
            let overlay = root.overlay.read(cx);
            let left = overlay.frame_bounds(children[0].id()).expect("left group");
            let right = overlay.frame_bounds(children[1].id()).expect("right group");
            assert_eq!(tree.find_panel_node(root.panels[0]), Some(children[1].id()));
            let tab = window
                .find(("dock-tab", root.panels[0].as_u64()))
                .bounds()
                .center();
            let grip = point(right.left(), right.center().y);
            (split.id(), grip, left.size.width, left.center(), tab)
        });
        window.simulate_mouse_down(grip, MouseButton::Left, Default::default());
        let end = grip + point(px(32.), px(0.));
        let before = renders.get();
        window.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
        window.run_until_parked();
        assert_eq!(renders.get(), before);
        window.update(|_, cx| {
            let root = root.read(cx);
            assert!(matches!(
                root.overlay.read(cx).gesture,
                Some(Edit::Split { .. })
            ));
            assert!(!cx.has_active_drag());
        });
        window.simulate_mouse_up(end, MouseButton::Left, Default::default());
        window.run_until_parked();
        let (source_tab, destination) = window.update(|window, cx| {
            window.render_frame(cx);
            let root = root.read(cx);
            let tree = root
                .area
                .read(cx)
                .layout(DockPlacement::Center)
                .expect("center");
            let PaneRef::Split {
                children, sizes, ..
            } = tree.find_node(split).expect("split").kind()
            else {
                panic!("expected split")
            };
            assert!(sizes[0].is_some_and(|width| width > first_width));
            let left = root
                .overlay
                .read(cx)
                .frame_bounds(children[0].id())
                .expect("left group");
            let tab = window
                .find(("dock-tab", root.panels[0].as_u64()))
                .bounds()
                .center();
            assert!(left.contains(&destination));
            assert!(source_tab.y == tab.y);
            (tab, left.center())
        });
        window.simulate_mouse_down(source_tab, MouseButton::Left, Default::default());
        window.simulate_mouse_move(destination, Some(MouseButton::Left), Default::default());
        window.simulate_mouse_up(destination, MouseButton::Left, Default::default());
        window.run_until_parked();
        window.update(|_, cx| {
            let root = root.read(cx);
            let tree = root
                .area
                .read(cx)
                .layout(DockPlacement::Center)
                .expect("center");
            assert_eq!(
                tree.find_panel_node(root.panels[0]),
                tree.find_panel_node(root.panels[1])
            );
        });
    }

    /// The center group's dock toggles are ActionIcon toggle buttons: pressed while the dock
    /// is open, named and described for assistive technology, and a click flips the dock
    /// without taking focus from the panel the user is working in (API conventions §12).
    #[guiraffe_gpui::test]
    fn dock_toggles_are_pressed_buttons_that_keep_focus(cx: &mut TestAppContext) {
        cx.update(guiraffe_components::init);
        let (root, window) = cx.add_window_view(|window, cx| {
            let root = fixture(window, cx, Rc::default());
            let side = cx.new(|cx| TestPanel(cx.focus_handle(), "Delta"));
            root.area.update(cx, |area, cx| {
                area.set_dock(
                    DockPlacement::Left,
                    DockLayout::tabs().panel_view(panel_handle(side), cx),
                    window,
                    cx,
                );
            });
            root
        });
        let toggle = ("dock-toggle", DockPlacement::Left as usize);
        let editor = window.update(|window, cx| {
            window.render_frame(cx);
            let left = window.find(toggle);
            assert_eq!(left.role(), Some(Role::Button));
            assert_eq!(left.label(), Some("Left panel"));
            assert_eq!(left.description(), Some("Hide left panel"));
            assert_eq!(left.checked(), Some(true), "open dock = pressed");
            assert!(
                window
                    .try_find(("dock-toggle", DockPlacement::Right as usize))
                    .is_none(),
                "no toggle for a dock that does not exist"
            );
            let editor = cx.focus_handle();
            window.focus(&editor, cx);
            editor
        });
        let center = window.update(|window, _| window.find(toggle).bounds().center());
        window.simulate_click(center, Default::default());
        window.run_until_parked();
        window.update(|window, cx| {
            window.render_frame(cx);
            assert!(editor.is_focused(window), "toggle click stole focus");
            assert!(
                !root
                    .read(cx)
                    .area
                    .read(cx)
                    .is_dock_open(DockPlacement::Left)
            );
            let left = window.find(toggle);
            assert_eq!(left.checked(), Some(false));
            assert_eq!(left.description(), Some("Show left panel"));
        });
    }

    #[guiraffe_gpui::test]
    fn focused_tab_reorders_from_the_keyboard(cx: &mut TestAppContext) {
        let (root, window) = cx.add_window_view(|window, cx| fixture(window, cx, Rc::default()));
        let first = window.update(|window, cx| {
            window.render_frame(cx);
            window
                .find(("dock-tab", root.read(cx).panels[0].as_u64()))
                .bounds()
                .center()
        });
        window.simulate_click(first, Default::default());
        window.simulate_keystrokes("alt-right");
        window.run_until_parked();
        window.update(|_, cx| {
            let root = root.read(cx);
            let tree = root
                .area
                .read(cx)
                .layout(DockPlacement::Center)
                .expect("center");
            assert_eq!(
                tree.panels().collect::<Vec<_>>(),
                [root.panels[1], root.panels[0], root.panels[2]]
            );
        });
    }

    #[guiraffe_gpui::test]
    fn tabs_reorder_and_escape_keeps_the_layout(cx: &mut TestAppContext) {
        let (root, window) = cx.add_window_view(|window, cx| fixture(window, cx, Rc::default()));
        let (first, last) = window.update(|window, cx| {
            window.render_frame(cx);
            let root = root.read(cx);
            let first = window.find(("dock-tab", root.panels[0].as_u64())).bounds();
            let last = window.find(("dock-tab", root.panels[2].as_u64())).bounds();
            (
                first.center(),
                point(last.right() - px(2.), last.center().y),
            )
        });
        for cancel in [true, false] {
            window.simulate_mouse_down(first, MouseButton::Left, Default::default());
            window.simulate_mouse_move(last, Some(MouseButton::Left), Default::default());
            if cancel {
                window.simulate_keystrokes("escape");
            }
            window.simulate_mouse_up(last, MouseButton::Left, Default::default());
            window.run_until_parked();
            window.update(|_, cx| {
                let root = root.read(cx);
                let tree = root
                    .area
                    .read(cx)
                    .layout(DockPlacement::Center)
                    .expect("center");
                let panels: Vec<_> = tree.panels().collect();
                assert_eq!(panels[usize::from(!cancel) * 2], root.panels[0]);
            });
        }
    }
}
