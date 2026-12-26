//! Passage's Curves-mode requests (#181–#186): the Tab opt-out, framing, the value axis,
//! the dope-curves graph with handles, and the draw and erase tools.
use std::{cell::Cell, rc::Rc};

use guiraffe_core::apply;
use guiraffe_gpui::{
    AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyBinding,
    ParentElement, Render, Styled, TestAppContext, VisualTestContext, Window, div, px, size,
};

use guiraffe_geometry::axis::TimeFormat;
use guiraffe_timeline::{
    Interp,
    dope_sheet::{DopeChannel, DopeDoc, DopeKey, DopeSheet, ValueBounds, dope_store},
};

guiraffe_gpui::actions!(curves_mode_test, [ToggleCurves]);

fn doc() -> DopeDoc {
    DopeDoc::new(vec![DopeChannel::value(
        10,
        "Cutoff",
        vec![
            DopeKey::new(1, 0.0, 0.0, Interp::Linear),
            DopeKey::new(2, 1.0, 10.0, Interp::Linear),
        ],
        ValueBounds::new(0.0, 10.0),
    )])
}

/// The sheet beside a focusable sibling, inside a host key context that binds Tab.
struct Host {
    sheet: Entity<DopeSheet>,
    sibling: FocusHandle,
    toggles: Rc<Cell<usize>>,
}
impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let toggles = self.toggles.clone();
        div()
            .key_context("PassageDopesheet")
            .on_action(move |_: &ToggleCurves, _, _| toggles.set(toggles.get() + 1))
            .size_full()
            .flex()
            .child(div().size(px(600.)).child(self.sheet.clone()))
            .child(
                div()
                    .id("sibling")
                    .track_focus(&self.sibling.clone().tab_stop(true))
                    .size(px(40.)),
            )
    }
}

struct Mounted<'a> {
    sheet: Entity<DopeSheet>,
    sibling: FocusHandle,
    toggles: Rc<Cell<usize>>,
    vcx: &'a mut VisualTestContext,
}

fn mount(cx: &mut TestAppContext, host_binds_tab: bool) -> Mounted<'_> {
    cx.update(|cx| {
        guiraffe_components::init(cx);
        apply(Default::default(), cx);
        guiraffe_timeline::init(cx);
        if host_binds_tab {
            let os = cx.platform_info().os;
            cx.bind_default_keys([KeyBinding::new(
                "tab",
                ToggleCurves,
                Some("PassageDopesheet"),
                os,
            )]);
        }
    });
    let toggles = Rc::new(Cell::new(0));
    let mut parts = None;
    let (_, vcx) = cx.add_window_view(|window, cx| {
        let store = dope_store(doc(), 50, cx);
        let sheet = DopeSheet::with_store(store, TimeFormat::Frames(10.), 4.0, cx);
        sheet.update(cx, |s, cx| s.set_focusable(true, cx));
        let host = cx.new(|cx| Host {
            sheet: sheet.clone(),
            sibling: cx.focus_handle(),
            toggles: toggles.clone(),
        });
        parts = Some((sheet, host.read(cx).sibling.clone()));
        guiraffe_core::root::Root::new(host, window, cx)
    });
    vcx.simulate_resize(size(px(800.), px(400.)));
    vcx.run_until_parked();
    let (sheet, sibling) = parts.expect("mounted");
    Mounted {
        sheet,
        sibling,
        toggles,
        vcx,
    }
}

impl Mounted<'_> {
    fn focus_sheet(&mut self) {
        self.vcx.update(|window, cx| {
            let handle = guiraffe_gpui::Focusable::focus_handle(self.sheet.read(cx), cx);
            handle.focus(window, cx);
        });
        self.vcx.run_until_parked();
    }
    fn sheet_focused(&mut self) -> bool {
        self.vcx.update(|window, cx| {
            guiraffe_gpui::Focusable::focus_handle(self.sheet.read(cx), cx).is_focused(window)
        })
    }
}

#[guiraffe_gpui::test]
fn tab_leaves_the_sheet_by_default(cx: &mut TestAppContext) {
    let mut m = mount(cx, false);
    m.focus_sheet();
    assert!(m.sheet_focused());
    m.vcx.simulate_keystrokes("tab");
    let sibling = m.sibling.clone();
    assert!(
        m.vcx.update(|window, _| sibling.is_focused(window)),
        "the root's Tab moved focus on"
    );
}

#[guiraffe_gpui::test]
fn tab_opt_out_keeps_focus_and_reaches_the_host_binding(cx: &mut TestAppContext) {
    let mut m = mount(cx, true);
    m.vcx
        .update(|_, cx| m.sheet.update(cx, |s, cx| s.set_tab_navigation(false, cx)));
    m.focus_sheet();
    m.vcx.simulate_keystrokes("tab");
    assert!(m.sheet_focused(), "Tab no longer leaves the sheet");
    assert_eq!(m.toggles.get(), 1, "the host's Tab action ran");
    m.vcx.simulate_keystrokes("shift-tab");
    assert!(m.sheet_focused(), "nor does Shift-Tab");
    // Back on: a host binding around the sheet is deeper than the root's, so it still wins
    // (the opt-out only removes the root's binding).
    m.vcx
        .update(|_, cx| m.sheet.update(cx, |s, cx| s.set_tab_navigation(true, cx)));
    m.vcx.run_until_parked();
    m.vcx.simulate_keystrokes("tab");
    assert_eq!(
        m.toggles.get(),
        2,
        "the host binding is deeper than the root's"
    );
}

#[guiraffe_gpui::test]
fn tab_opt_out_without_a_host_binding_stays_in_the_sheet(cx: &mut TestAppContext) {
    let mut m = mount(cx, false);
    m.vcx
        .update(|_, cx| m.sheet.update(cx, |s, cx| s.set_tab_navigation(false, cx)));
    m.focus_sheet();
    m.vcx.simulate_keystrokes("tab");
    assert!(m.sheet_focused());
}
