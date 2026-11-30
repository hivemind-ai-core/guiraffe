//! TreeList features for browser panels: rows dragged out to other views as typed
//! `guiraffe_dnd` payloads, a row context-menu event and a filter supplied by the host.

use std::rc::Rc;

use gpui_kit::{
    App, Context, Div, IntoElement, ParentElement, Pixels, Point, SharedString, Stateful, Styled,
    div, px,
};
use guiraffe_core::{GuiraffeTheme, protocol::Source};
use guiraffe_dnd::{DragSource, GhostStatus, GhostStyle};

use super::{TreeEvent, TreeView};
use crate::NodeId;

/// A filter supplied by the host (search text, filter chips): `true` keeps the node. Every
/// loaded node is tested, including those inside collapsed branches; a kept node's ancestors
/// stay listed as its path. It runs in bounded steps on the UI thread, so keep it cheap.
pub type RowFilter = Rc<dyn Fn(NodeId) -> bool>;

type Row = gpui_kit::base::ObservedElement<Stateful<Div>>;
type AttachDrag = dyn Fn(Row, NodeId, SharedString, &App) -> Row;

/// The erased row drag: attaches a `DragSource<T>` to a row element.
pub(super) struct RowDrag {
    pub(super) attach: Rc<AttachDrag>,
    status: GhostStatus,
}

impl<const P: bool> TreeView<P> {
    /// Let TreeList rows start a typed drag that other views receive through
    /// `guiraffe_dnd::DropTarget`. `payload` gives the dragged value for a row, or `None` for
    /// a row that cannot be dragged. It runs for each visible row on every render, so return
    /// something cheap (an ID, an `Rc`). The ghost shows the row's label with the status chip
    /// from [`Self::row_drag_status`]. Dropping on another row of the same parent still
    /// emits [`TreeEvent::Reorder`]. Property grids ignore it.
    pub fn row_drag<T: 'static>(
        mut self,
        payload: impl Fn(NodeId, &App) -> Option<T> + 'static,
    ) -> Self {
        self.row_drag = Some(row_drag(payload));
        self
    }

    /// Runtime form of [`Self::row_drag`].
    pub fn set_row_drag<T: 'static>(
        &mut self,
        payload: impl Fn(NodeId, &App) -> Option<T> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.row_drag = Some(row_drag(payload));
        cx.notify();
    }

    /// Stop rows starting typed drags.
    pub fn clear_row_drag(&mut self, cx: &mut Context<Self>) {
        if self.row_drag.take().is_some() {
            cx.notify();
        }
    }

    /// The status chip under a row-drag ghost. Drop targets set it as the pointer moves
    /// ("Add to track 2", "Not here").
    pub fn row_drag_status(&self) -> Option<GhostStatus> {
        self.row_drag.as_ref().map(|drag| drag.status.clone())
    }

    /// Filter the rows with a host predicate, alone or together with the search box. With
    /// `reveal`, collapsed branches that contain kept nodes open when the scan completes;
    /// without it they stay closed and listed as the path to their hidden matches. `None`
    /// removes the filter. Call again (or [`Self::replace_source`]) when the predicate's
    /// answers change.
    pub fn set_filter(&mut self, filter: Option<RowFilter>, reveal: bool, cx: &mut Context<Self>) {
        if filter.is_none() && self.external_filter.is_none() {
            return;
        }
        self.external_filter = filter;
        self.expand_task = None;
        let query = self
            .filter
            .as_ref()
            .map_or_else(String::new, |filter| filter.query.clone());
        self.filter_rows(query, reveal, cx);
    }

    /// Whether a host filter is set.
    pub fn has_filter(&self) -> bool {
        self.external_filter.is_some()
    }

    /// A right-click, Shift+F10 or the Menu key on a row: select it unless it already is,
    /// then ask the host for a menu.
    pub(super) fn row_context_menu(
        &mut self,
        id: NodeId,
        position: Point<Pixels>,
        source: Source,
        cx: &mut Context<Self>,
    ) {
        if !self.model.selected(id) {
            self.model.select(id, false);
            cx.emit(TreeEvent::Selected(id));
            cx.notify();
        }
        cx.emit(TreeEvent::ContextMenu {
            node: id,
            position,
            source,
        });
    }

    /// Where a keyboard-opened menu for row `id` goes: under its label, in window
    /// coordinates as of the last paint.
    pub(super) fn menu_anchor(&self, id: NodeId) -> Point<Pixels> {
        let depth = self
            .model
            .row_index(id)
            .and_then(|rank| self.model.row(rank))
            .map_or(0, |row| row.depth.min(45));
        let bottom = self
            .display_rank(id)
            .map_or(0., |rank| self.row_top(rank + 1) - self.scroll);
        self.origin.get() + gpui_kit::point(px((depth * 16 + 32) as f32), px(bottom as f32))
    }
}

fn row_drag<T: 'static>(payload: impl Fn(NodeId, &App) -> Option<T> + 'static) -> RowDrag {
    let status = GhostStatus::new();
    let ghost_status = status.clone();
    RowDrag {
        attach: Rc::new(move |element, id, label, cx| {
            let Some(value) = payload(id, cx) else {
                return element;
            };
            DragSource::new(value).attach_ghost(
                element,
                ghost_status.clone(),
                GhostStyle::default(),
                move |_, _, cx| {
                    let surfaces = GuiraffeTheme::global(cx).surfaces();
                    div()
                        .px(px(8.))
                        .py(px(4.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(surfaces.border.to_hsla())
                        .bg(surfaces.raised.to_hsla())
                        .text_color(surfaces.text.to_hsla())
                        .child(label.clone())
                        .into_any_element()
                },
            )
        }),
        status,
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, time::Duration};

    use gpui_kit::{
        AppContext, Entity, InteractiveElement, Modifiers, MouseButton, Render, TestAppContext,
        TestSupportExt, VisualTestContext, Window, point, test::TestWindowExt,
    };
    use guiraffe_dnd::DropTarget;

    use super::*;
    use crate::{Children, TreeData, TreeList, TreeSource};

    /// 0 "Samples" ─┬─ 1 "kick.wav"
    ///              └─ 2 "snare.wav"
    /// 3 "Presets" ─── 4 "pad"
    struct Library;
    impl TreeSource for Library {
        fn roots(&self) -> &[NodeId] {
            &[0, 3]
        }
        fn children(&self, id: NodeId) -> Children<'_> {
            match id {
                0 => Children::Ready(&[1, 2]),
                3 => Children::Ready(&[4]),
                _ => Children::Ready(&[]),
            }
        }
        fn label(&self, id: NodeId) -> &str {
            ["Samples", "kick.wav", "snare.wav", "Presets", "pad"]
                .get(id as usize)
                .copied()
                .unwrap_or_default()
        }
    }
    impl TreeData for Library {
        fn trailing_element(&self, id: NodeId) -> Option<gpui_kit::AnyElement> {
            (id == 1).then(|| {
                div()
                    .id("missing-kick")
                    .test_support()
                    .child("!")
                    .into_any_element()
            })
        }
    }

    /// The tree beside a drop target that records dropped node IDs.
    struct Panel {
        tree: Entity<TreeList>,
        dropped: Rc<RefCell<Vec<NodeId>>>,
    }
    impl Render for Panel {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let dropped = self.dropped.clone();
            div()
                .flex()
                .size_full()
                .child(div().w(px(300.)).child(self.tree.clone()))
                .child(DropTarget::attach::<NodeId, _>(
                    div().id("arrange").test_support().w(px(200.)).h(px(200.)),
                    |_, _, _| true,
                    |style, _, _| style,
                    move |id, _, _, _| dropped.borrow_mut().push(*id),
                ))
        }
    }

    type Log<T> = Rc<RefCell<Vec<T>>>;

    fn open(
        cx: &mut TestAppContext,
        tree: impl FnOnce(TreeList) -> TreeList,
    ) -> (
        Entity<TreeList>,
        Log<TreeEvent>,
        Log<NodeId>,
        &mut VisualTestContext,
    ) {
        cx.update(|cx| {
            gpui_kit::base::init(cx);
            gpui_kit::component::init(cx);
            guiraffe_core::apply(Default::default(), cx);
            guiraffe_dnd::init(cx);
        });
        let view = cx.new(|cx| {
            let mut list = tree(TreeList::new(Rc::new(Library), cx));
            list.set_expanded(0, true, cx);
            list.set_expanded(3, true, cx);
            list
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let dropped = Rc::new(RefCell::new(Vec::new()));
        let (_, window) = cx.add_window_view(|window, cx| {
            let events = events.clone();
            cx.subscribe(&view, move |_, _, event: &TreeEvent, _| {
                events.borrow_mut().push(event.clone())
            })
            .detach();
            let panel = cx.new(|_| Panel {
                tree: view.clone(),
                dropped: dropped.clone(),
            });
            gpui_kit::base::Root::new(panel, window, cx)
        });
        window.run_until_parked();
        (view, events, dropped, window)
    }

    fn row(window: &mut VisualTestContext, id: NodeId) -> Point<Pixels> {
        window.update(|window, _| window.find(("tree-row", id as usize)).bounds().center())
    }

    #[gpui_kit::test]
    fn rows_drag_typed_payloads_to_other_views(cx: &mut TestAppContext) {
        let (view, _, dropped, window) =
            open(cx, |tree| tree.row_drag(|id, _| (id != 0).then_some(id)));
        assert!(view.read_with(window, |view, _| view.row_drag_status().is_some()));
        let target = window.update(|window, _| window.find("arrange").bounds().center());
        for id in [1, 0] {
            let from = row(window, id);
            window.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
            window.simulate_mouse_move(
                from + point(px(10.), px(0.)),
                Some(MouseButton::Left),
                Modifiers::default(),
            );
            window.simulate_mouse_move(target, Some(MouseButton::Left), Modifiers::default());
            window.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
            window.run_until_parked();
        }
        // The folder has no payload, so only the sample arrived.
        assert_eq!(*dropped.borrow(), [1]);
    }

    #[gpui_kit::test]
    fn enter_double_click_and_right_click_report_their_source(cx: &mut TestAppContext) {
        let (view, events, _, window) = open(cx, |tree| tree.focusable(true));
        window.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        window.simulate_keystrokes("home down enter shift-enter");
        window.run_until_parked();
        let keyboard = Source::Keyboard;
        assert_eq!(
            events.borrow()[..],
            [
                TreeEvent::CursorMoved { node: 0 },
                TreeEvent::CursorMoved { node: 1 },
                TreeEvent::Selected(1),
                TreeEvent::Activated {
                    node: 1,
                    source: keyboard
                },
                TreeEvent::Secondary {
                    node: 1,
                    source: keyboard
                },
            ]
        );
        events.borrow_mut().clear();

        let pad = row(window, 4);
        window.simulate_click(pad, Modifiers::default());
        // The second press of a double-click.
        window.simulate_event(gpui_kit::MouseDownEvent {
            button: MouseButton::Left,
            position: pad,
            modifiers: Modifiers::default(),
            click_count: 2,
            first_mouse: false,
        });
        window.simulate_event(gpui_kit::MouseUpEvent {
            button: MouseButton::Left,
            position: pad,
            modifiers: Modifiers::default(),
            click_count: 2,
        });
        window.run_until_parked();
        assert_eq!(
            events.borrow()[..],
            [
                TreeEvent::Selected(4),
                TreeEvent::Activated {
                    node: 4,
                    source: Source::Pointer
                },
            ]
        );
        events.borrow_mut().clear();

        let snare = row(window, 2);
        window.simulate_mouse_down(snare, MouseButton::Right, Modifiers::default());
        window.simulate_mouse_up(snare, MouseButton::Right, Modifiers::default());
        window.run_until_parked();
        assert_eq!(
            events.borrow()[..],
            [
                TreeEvent::Selected(2),
                TreeEvent::ContextMenu {
                    node: 2,
                    position: snare,
                    source: Source::Pointer
                },
            ]
        );
        assert!(view.read_with(window, |view, _| view.model.selected(2)));
        events.borrow_mut().clear();

        // Shift+F10 and the Menu key open the cursor row's menu just under its label.
        window.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        window.simulate_keystrokes("down shift-f10 menu");
        window.run_until_parked();
        let presets = window.update(|window, _| window.find(("tree-row", 3usize)).bounds());
        let events = events.borrow();
        let [
            TreeEvent::CursorMoved { node: 3 },
            TreeEvent::Selected(3),
            TreeEvent::ContextMenu {
                node: 3,
                position,
                source: Source::Keyboard,
            },
            TreeEvent::ContextMenu {
                node: 3,
                position: again,
                source: Source::Keyboard,
            },
        ] = events[..]
        else {
            panic!("{:?}", *events);
        };
        assert_eq!(position, again);
        assert!(
            (position.y - presets.bottom()).abs() < px(1.)
                && position.x > presets.left()
                && position.x < presets.right(),
            "{position:?} vs {presets:?}"
        );
    }

    #[gpui_kit::test]
    fn trailing_elements_sit_in_their_row(cx: &mut TestAppContext) {
        let (_, _, _, window) = open(cx, |tree| tree);
        window.update(|window, _| {
            let marker = window.find("missing-kick").bounds();
            let row = window.find(("tree-row", 1usize)).bounds();
            assert!(row.contains(&marker.center()), "{marker:?} outside {row:?}");
            assert!(marker.origin.x > row.center().x, "trailing edge");
        });
    }

    fn visible(view: &Entity<TreeList>, window: &mut VisualTestContext) -> Vec<NodeId> {
        view.read_with(window, |view, _| {
            (0..view.row_count())
                .filter_map(|rank| view.model_rank(rank))
                .filter_map(|rank| view.model.row(rank))
                .map(|row| row.id)
                .collect()
        })
    }

    fn settle(window: &mut VisualTestContext) {
        for _ in 0..4 {
            window.executor().advance_clock(Duration::from_millis(5));
            window.run_until_parked();
        }
    }

    #[gpui_kit::test]
    fn a_host_filter_keeps_matches_with_their_paths(cx: &mut TestAppContext) {
        let (view, _, _, window) = open(cx, |tree| tree);
        view.update(window, |view, cx| view.set_expanded(3, false, cx));
        let wav: RowFilter = Rc::new(|id| matches!(id, 1 | 2));
        view.update(window, |view, cx| view.set_filter(Some(wav), false, cx));
        settle(window);
        assert!(view.read_with(window, |view, _| view.has_filter()));
        assert_eq!(visible(&view, window), [0, 1, 2]);

        // Without reveal a collapsed branch stays shut and lists as the path to its match.
        let pad: RowFilter = Rc::new(|id| id == 4);
        view.update(window, |view, cx| {
            view.set_filter(Some(pad.clone()), false, cx)
        });
        settle(window);
        assert_eq!(visible(&view, window), [3]);
        view.update(window, |view, cx| view.set_filter(Some(pad), true, cx));
        settle(window);
        assert_eq!(visible(&view, window), [3, 4]);

        view.update(window, |view, cx| view.set_filter(None, false, cx));
        settle(window);
        assert_eq!(visible(&view, window), [0, 1, 2, 3, 4]);
    }

    #[gpui_kit::test]
    fn left_folds_a_filtered_group_and_right_shows_its_matches_again(cx: &mut TestAppContext) {
        let (view, _, _, window) = open(cx, |tree| tree.focusable(true));
        window.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
        });
        let wav: RowFilter = Rc::new(|id| matches!(id, 1 | 2 | 4));
        view.update(window, |view, cx| view.set_filter(Some(wav), false, cx));
        settle(window);
        assert_eq!(visible(&view, window), [0, 1, 2, 3, 4]);

        // On the group, Left folds it: its matching children leave the list, the group stays.
        window.simulate_keystrokes("home left");
        settle(window);
        assert_eq!(visible(&view, window), [0, 3, 4]);
        assert!(!view.read_with(window, |view, _| view.model.expanded(0)));

        // Right unfolds it, then moves to its first listed child.
        window.simulate_keystrokes("right");
        settle(window);
        assert_eq!(visible(&view, window), [0, 1, 2, 3, 4]);
        window.simulate_keystrokes("right");
        assert_eq!(
            view.read_with(window, |view, _| view.model.cursor()),
            Some(1)
        );

        // On a child, Left moves to the parent; a second Left folds it.
        window.simulate_keystrokes("left left");
        settle(window);
        assert_eq!(
            view.read_with(window, |view, _| view.model.cursor()),
            Some(0)
        );
        assert_eq!(visible(&view, window), [0, 3, 4]);
    }
}
