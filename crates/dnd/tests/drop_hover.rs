//! `DropTarget::attach_with_move`: the hover position while an accepted drag is over the
//! target, and exactly one `None` when the hover ends: leaving, a refused payload, a drop
//! (before the drop handler) or Escape, also when the target re-renders mid-hover.

use std::{cell::RefCell, rc::Rc};

use guiraffe_gpui::{
    AppContext, Context, InteractiveElement, IntoElement, Modifiers, MouseButton, ParentElement,
    Pixels, Point, Render, Styled, TestAppContext, TestSupportExt, VisualTestContext, Window, div,
    point, px, test::TestWindowExt,
};
use guiraffe_dnd::{DragSource, DropHover, DropTarget};

#[derive(Debug, Clone, PartialEq)]
enum Seen {
    Hover(u32, Point<Pixels>),
    Left,
    Dropped(u32),
}

type Log = Rc<RefCell<Vec<Seen>>>;

struct Ghost;
impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(8.))
    }
}

/// Two sources (payloads 1 and 2) above a target that refuses payload 2.
struct Host {
    hover: DropHover,
    log: Log,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let source = |payload: u32| {
            DragSource::new(payload).attach(
                div()
                    .id(("source", payload as usize))
                    .test_support()
                    .size(px(40.)),
                |_, _, cx| cx.new(|_| Ghost),
            )
        };
        let (hover_log, drop_log) = (self.log.clone(), self.log.clone());
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex().child(source(1)).child(source(2)))
            .child(DropTarget::attach_with_move(
                div().id("target").test_support().w(px(200.)).h(px(100.)),
                &self.hover,
                |payload: &u32, _, _| *payload == 1,
                |style, _, _| style,
                move |hovered, _| {
                    hover_log.borrow_mut().push(match hovered {
                        Some((payload, position)) => Seen::Hover(*payload, position),
                        None => Seen::Left,
                    })
                },
                move |payload, _, _, _| drop_log.borrow_mut().push(Seen::Dropped(*payload)),
            ))
    }
}

fn open(cx: &mut TestAppContext) -> (guiraffe_gpui::Entity<Host>, Log, &mut VisualTestContext) {
    cx.update(guiraffe_dnd::init);
    let log = Log::default();
    let (host, vcx) = cx.add_window_view(|_, _| Host {
        hover: DropHover::new(),
        log: log.clone(),
    });
    vcx.run_until_parked();
    (host, log, vcx)
}

fn centre(vcx: &mut VisualTestContext, id: impl Into<guiraffe_gpui::ElementId>) -> Point<Pixels> {
    let id = id.into();
    vcx.update(|window, _| window.find(id).bounds().center())
}

fn pick_up(vcx: &mut VisualTestContext, payload: usize) {
    let from = centre(vcx, ("source", payload));
    vcx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    move_to(vcx, from + point(px(10.), px(0.)));
}

fn move_to(vcx: &mut VisualTestContext, to: Point<Pixels>) {
    vcx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    vcx.run_until_parked();
}

fn take(log: &Log) -> Vec<Seen> {
    std::mem::take(&mut *log.borrow_mut())
}

#[guiraffe_gpui::test]
fn the_hover_follows_the_pointer_and_ends_once_on_leave_and_drop(cx: &mut TestAppContext) {
    let (host, log, vcx) = open(cx);
    let target = centre(vcx, "target");
    let inside = target + point(px(20.), px(5.));
    pick_up(vcx, 1);
    assert!(take(&log).is_empty(), "nothing before the target");
    move_to(vcx, target);
    // A re-render of the target mid-hover keeps its hover state.
    host.update(vcx, |_, cx| cx.notify());
    vcx.run_until_parked();
    move_to(vcx, inside);
    assert_eq!(take(&log), [Seen::Hover(1, target), Seen::Hover(1, inside)]);
    assert!(host.read_with(vcx, |host, _| host.hover.is_hovered()));

    let outside = centre(vcx, ("source", 2usize));
    move_to(vcx, outside);
    move_to(vcx, outside + point(px(1.), px(0.)));
    assert_eq!(take(&log), [Seen::Left], "one None on leaving");

    move_to(vcx, target);
    vcx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert_eq!(
        take(&log),
        [Seen::Hover(1, target), Seen::Left, Seen::Dropped(1)],
        "None comes before the drop, and not again when the drag ends"
    );
    assert!(!host.read_with(vcx, |host, _| host.hover.is_hovered()));
}

#[guiraffe_gpui::test]
fn escape_ends_the_hover_and_refused_payloads_never_hover(cx: &mut TestAppContext) {
    let (host, log, vcx) = open(cx);
    let target = centre(vcx, "target");
    pick_up(vcx, 1);
    move_to(vcx, target);
    host.update(vcx, |_, cx| cx.notify());
    vcx.run_until_parked();
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert_eq!(take(&log), [Seen::Hover(1, target), Seen::Left]);

    vcx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
    pick_up(vcx, 2);
    move_to(vcx, target);
    vcx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();
    assert!(
        take(&log).is_empty(),
        "a refused payload neither hovers nor drops"
    );
}
