//! Interaction tests for the command bar (API conventions §12).
use super::*;
use crate::gpui_tests::{open as open_window, open_with_content};
use guiraffe_gpui::test::{TestQueryExt, TestWindowExt};
use guiraffe_gpui::{Entity, FocusHandle, Focusable, TestAppContext, WindowHandle};
use std::cell::RefCell;

type Log = Rc<RefCell<Vec<String>>>;

fn actions() -> Vec<SpotlightAction> {
    vec![
        SpotlightAction::new("open", "Open file")
            .group("File")
            .shortcut("Ctrl+O"),
        SpotlightAction::new("close", "Close file").group("File"),
        SpotlightAction::new("archived", "Archive file")
            .group("File")
            .disabled(true)
            .tooltip("Nothing to archive"),
        SpotlightAction::new("commit", "Commit")
            .group("Git")
            .description("Record staged changes"),
        SpotlightAction::new("push", "Push").group("Git"),
    ]
}

/// A palette whose activations and events are logged.
fn palette(window: &mut Window, cx: &mut App, log: &Log) -> Entity<SpotlightState> {
    let ran = log.clone();
    let state = cx.new(|cx| {
        SpotlightState::new(window, cx)
            .actions(actions())
            .on_activate(move |id, _, _| ran.borrow_mut().push(format!("run {id}")))
    });
    let events = log.clone();
    cx.subscribe(&state, move |_, event: &SpotlightEvent, _| {
        events.borrow_mut().push(match event {
            SpotlightEvent::Opened => "opened".into(),
            SpotlightEvent::Closed => "closed".into(),
            SpotlightEvent::QueryChanged(q) => format!("query {q}"),
            SpotlightEvent::SelectionChanged(id) => {
                format!("select {}", id.as_ref().map_or("-", |s| s.as_ref()))
            }
            SpotlightEvent::Activated(id) => format!("activated {id}"),
        })
    })
    .detach();
    state
}

fn selected(state: &Entity<SpotlightState>, cx: &App) -> Option<String> {
    state.read(cx).selected_action().map(|a| a.id.to_string())
}

fn input_focus(state: &Entity<SpotlightState>, cx: &App) -> FocusHandle {
    state.read(cx).input().read(cx).focus_handle(cx)
}

#[guiraffe_gpui::test]
fn open_type_enter_runs_once_and_restores_focus(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let handle = open_window(cx);
    let log = Log::default();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let before = window.focused(cx);
        let state = palette(window, cx, &log);
        SpotlightState::open(&state, window, cx).expect("open");
        window.render_frame(cx);
        assert!(
            input_focus(&state, cx).is_focused(window),
            "input owns focus"
        );
        window.input("cl", cx);
        window.render_frame(cx);
        window.press("enter", cx);
        assert_eq!(window.focused(cx), before, "focus returns to the opener");
        assert!(!state.read(cx).is_open());
        assert_eq!(state.read(cx).recent_ids()[0].as_ref(), "close");
    })
    .expect("window");
    cx.run_until_parked();
    let log = log.borrow();
    assert_eq!(
        log.iter()
            .filter(|e| e.starts_with("run"))
            .collect::<Vec<_>>(),
        ["run close"],
        "one Enter runs exactly one action"
    );
    let order: Vec<&str> = log
        .iter()
        .map(String::as_str)
        .filter(|e| matches!(*e, "opened" | "closed" | "activated close" | "run close"))
        .collect();
    assert_eq!(order, ["opened", "closed", "activated close", "run close"]);
    assert!(log.iter().any(|e| e == "query cl"));
}

#[guiraffe_gpui::test]
fn escape_closes_and_restores_focus_without_running(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let handle = open_window(cx);
    let log = Log::default();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let before = window.focused(cx);
        let state = palette(window, cx, &log);
        let id = SpotlightState::open(&state, window, cx).expect("open");
        assert_eq!(
            SpotlightState::open(&state, window, cx),
            Ok(id),
            "idempotent"
        );
        window.render_frame(cx);
        window.input("pu", cx);
        window.press("escape", cx);
        window.render_frame(cx);
        assert_eq!(window.focused(cx), before);
        assert!(!state.read(cx).is_open());
        // Reopening starts from an empty query.
        SpotlightState::open(&state, window, cx).expect("reopen");
        window.render_frame(cx);
        assert_eq!(state.read(cx).query(), "");
        assert_eq!(state.read(cx).input().read(cx).value().as_ref(), "");
    })
    .expect("window");
    cx.run_until_parked();
    let log = log.borrow();
    assert!(!log.iter().any(|e| e.starts_with("run")));
    assert_eq!(log.iter().filter(|e| *e == "closed").count(), 1);
}

#[guiraffe_gpui::test]
fn arrows_skip_disabled_tab_cycles_groups(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let handle = open_window(cx);
    let log = Log::default();
    cx.update_window(handle.into(), |_, window, cx| {
        let state = palette(window, cx, &log);
        SpotlightState::open(&state, window, cx).expect("open");
        window.render_frame(cx);
        assert_eq!(selected(&state, cx).as_deref(), Some("open"));
        window.press("down", cx);
        assert_eq!(selected(&state, cx).as_deref(), Some("close"));
        window.press("down", cx);
        assert_eq!(
            selected(&state, cx).as_deref(),
            Some("commit"),
            "disabled skipped"
        );
        window.press("up", cx);
        window.press("tab", cx);
        assert_eq!(
            selected(&state, cx).as_deref(),
            Some("commit"),
            "next group"
        );
        window.press("tab", cx);
        assert_eq!(selected(&state, cx).as_deref(), Some("open"), "wraps");
        window.press("shift-tab", cx);
        assert_eq!(selected(&state, cx).as_deref(), Some("commit"));
        assert!(
            input_focus(&state, cx).is_focused(window),
            "Tab cycles groups instead of moving focus out of the input"
        );
        window.press("ctrl-n", cx);
        assert_eq!(selected(&state, cx).as_deref(), Some("push"));
        window.press("enter", cx);
    })
    .expect("window");
    cx.run_until_parked();
    assert!(log.borrow().iter().any(|e| e == "run push"));
    assert!(log.borrow().iter().any(|e| e == "select close"));
}

#[guiraffe_gpui::test]
fn rows_expose_listbox_semantics(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let handle = open_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        let state = palette(window, cx, &Log::default());
        SpotlightState::open(&state, window, cx).expect("open");
        window.render_frame(cx);
        let options = window.find_all_by_role(guiraffe_gpui::Role::ListBoxOption);
        assert_eq!(options.len(), 5);
        // Rows: 0 "File" header, 1 open, 2 close, 3 archived, 4 "Git", 5 commit, 6 push.
        let row = |window: &Window, i: usize| window.find(("spotlight-row", i));
        assert_eq!(row(window, 1).label(), Some("Open file"));
        assert_eq!(row(window, 1).selected(), Some(true));
        assert_eq!(row(window, 2).selected(), Some(false));
        assert_eq!(row(window, 3).disabled(), Some(true));
        assert_eq!(
            window.find(("spotlight-group", 1_usize)).label(),
            Some("Git")
        );
        assert_eq!(
            window.find("spotlight-results").role(),
            Some(guiraffe_gpui::Role::ListBox)
        );
        window.press("down", cx);
        assert_eq!(row(window, 1).selected(), Some(false));
        assert_eq!(row(window, 2).selected(), Some(true));
    })
    .expect("window");
}

#[guiraffe_gpui::test]
fn pointer_hover_and_click_keep_input_focus(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let handle = open_window(cx);
    let log = Log::default();
    cx.update_window(handle.into(), |_, window, cx| {
        let state = palette(window, cx, &log);
        SpotlightState::open(&state, window, cx).expect("open");
        window.render_frame(cx);
        let input = input_focus(&state, cx);
        window.hover(("spotlight-row", 6_usize), cx);
        window.render_frame(cx);
        assert!(input.is_focused(window), "hover never takes focus");
        assert_eq!(selected(&state, cx).as_deref(), Some("open"), "nor selects");
        // A disabled row ignores clicks and keeps the palette open.
        window.click(("spotlight-row", 3_usize), cx);
        assert!(state.read(cx).is_open());
        assert!(input.is_focused(window));
        window.click(("spotlight-row", 6_usize), cx);
        assert!(!state.read(cx).is_open());
    })
    .expect("window");
    cx.run_until_parked();
    assert_eq!(
        log.borrow()
            .iter()
            .filter(|e| e.starts_with("run"))
            .collect::<Vec<_>>(),
        ["run push"]
    );
}

struct Inline {
    state: Entity<SpotlightState>,
    /// A tab stop after the palette.
    next: FocusHandle,
}
impl Render for Inline {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(Spotlight::new(&self.state))
            .child(div().size(px(10.)).track_focus(&self.next))
    }
}

fn open_inline(
    cx: &mut TestAppContext,
    build: impl FnOnce(SpotlightState) -> SpotlightState + 'static,
) -> (
    WindowHandle<guiraffe_components::kit::base::Root>,
    Entity<SpotlightState>,
) {
    cx.update(crate::init);
    let mut slot = None;
    let handle = cx
        .update(|cx| {
            cx.open_window(guiraffe_gpui::WindowOptions::default(), |window, cx| {
                let state = cx.new(|cx| build(SpotlightState::new(window, cx)));
                slot = Some(state.clone());
                let view = cx.new(|cx| Inline {
                    state,
                    next: cx.focus_handle().tab_stop(true),
                });
                crate::root(view, window, cx)
            })
        })
        .expect("window");
    (handle, slot.expect("state"))
}

#[guiraffe_gpui::test]
fn inline_click_runs_without_moving_focus(cx: &mut TestAppContext) {
    let log = Log::default();
    let ran = log.clone();
    let (handle, state) = open_inline(cx, move |s| {
        s.actions(actions())
            .on_activate(move |id, _, _| ran.borrow_mut().push(id.to_string()))
    });
    cx.update_window(handle.into(), |_, window, cx| {
        let input = input_focus(&state, cx);
        input.focus(window, cx);
        window.render_frame(cx);
        window.click(("spotlight-row", 5_usize), cx);
        assert!(
            input.is_focused(window),
            "a row click keeps the input focused"
        );
        window.press("enter", cx);
    })
    .expect("window");
    cx.run_until_parked();
    // Inline: the click and the Enter on the clicked (now selected) row both run it.
    assert_eq!(*log.borrow(), ["commit", "commit"]);
}

#[guiraffe_gpui::test]
fn inline_tab_moves_focus_instead_of_trapping_it(cx: &mut TestAppContext) {
    let (handle, state) = open_inline(cx, |s| s.actions(actions()));
    cx.update_window(handle.into(), |_, window, cx| {
        let input = input_focus(&state, cx);
        input.focus(window, cx);
        window.render_frame(cx);
        let before = selected(&state, cx);
        window.press("tab", cx);
        assert_eq!(selected(&state, cx), before, "no group cycling inline");
        assert!(!input.is_focused(window), "Tab leaves the inline palette");
    })
    .expect("window");
}

#[guiraffe_gpui::test]
fn empty_no_results_and_loading_states(cx: &mut TestAppContext) {
    let (handle, state) = open_inline(cx, |s| s);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("spotlight-empty").is_some());
        state.update(cx, |s, cx| s.set_actions(actions(), cx));
        window.render_frame(cx);
        assert!(window.try_find("spotlight-empty").is_none());
        state.update(cx, |s, cx| s.set_query("zzz", window, cx));
        window.render_frame(cx);
        assert!(window.try_find("spotlight-no-results").is_some());
        assert_eq!(selected(&state, cx), None);
        state.update(cx, |s, cx| s.set_query("", window, cx));
        state.update(cx, |s, cx| {
            s.load(
                async { vec![SpotlightAction::new("late", "Arrived late")] },
                cx,
            )
        });
        state.update(cx, |s, cx| s.set_actions(Vec::new(), cx));
        window.render_frame(cx);
        assert!(window.try_find("spotlight-loading").is_some());
    })
    .expect("window");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("spotlight-loading").is_none());
        assert_eq!(selected(&state, cx).as_deref(), Some("late"));
    })
    .expect("window");
}

#[guiraffe_gpui::test]
fn typing_prepares_nothing_and_submit_does_not_rescore(cx: &mut TestAppContext) {
    let (handle, state) = open_inline(cx, |s| s.actions(actions()));
    cx.update_window(handle.into(), |_, window, cx| {
        input_focus(&state, cx).focus(window, cx);
        window.render_frame(cx);
    })
    .expect("window");
    let prepared = crate::search::normalizations();
    cx.update_window(handle.into(), |_, window, cx| window.input("co", cx))
        .expect("type");
    // Highlighting prepares only the few visible titles; the index is not rebuilt.
    assert!(crate::search::normalizations() - prepared <= 8);
    let scored = state.read_with(cx, |s, _| s.model().scored);
    cx.update_window(handle.into(), |_, window, cx| window.press("enter", cx))
        .expect("submit");
    assert_eq!(state.read_with(cx, |s, _| s.model().scored), scored);
}

#[guiraffe_gpui::test]
fn searching_rerenders_only_the_palette(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let (handle, content) = open_with_content(cx);
    let state = cx
        .update_window(handle.into(), |_, window, cx| {
            let state = palette(window, cx, &Log::default());
            SpotlightState::open(&state, window, cx).expect("open");
            window.draw(cx).clear(cx);
            state
        })
        .expect("window");
    // Let the open transition settle, then measure incremental frames only.
    cx.background_executor
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))
        .expect("draw");
    let renders = content.read_with(cx, |c, _| c.renders.get());
    // Drive the palette directly: the test harness's simulated key presses refresh the
    // whole window on their own (measured with a plain modal and no handler).
    for query in ["p", "pu", "pus", ""] {
        cx.update_window(handle.into(), |_, window, cx| {
            state.update(cx, |s, cx| s.set_query(query, window, cx));
        })
        .expect("query");
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| window.draw(cx).clear(cx))
            .expect("draw");
    }
    let after = content.read_with(cx, |c, _| c.renders.get());
    assert_eq!(
        after, renders,
        "the page behind the palette never re-renders"
    );
}

#[guiraffe_gpui::test]
fn keyboard_navigation_scrolls_the_virtualised_list(cx: &mut TestAppContext) {
    let many: Vec<_> = (0..500)
        .map(|i| SpotlightAction::new(format!("a{i}"), format!("Action {i:03}")))
        .collect();
    let (handle, state) = open_inline(cx, move |s| s.actions(many));
    cx.update_window(handle.into(), |_, window, cx| {
        input_focus(&state, cx).focus(window, cx);
        window.render_frame(cx);
        let rendered = window
            .find_all_by_role(guiraffe_gpui::Role::ListBoxOption)
            .len();
        assert!(
            rendered < 60,
            "only rows near the viewport mount: {rendered}"
        );
        window.press("up", cx);
        window.render_frame(cx);
        assert_eq!(
            selected(&state, cx).as_deref(),
            Some("a499"),
            "up wraps to the end"
        );
        assert!(window.find(("spotlight-row", 499_usize)).visible());
        window.press("pageup", cx);
        window.render_frame(cx);
        assert_eq!(selected(&state, cx).as_deref(), Some("a491"));
    })
    .expect("window");
}

/// A window with a drop target and an anchored command bar popover.
struct PopHost {
    state: Entity<SpotlightState>,
    focus: FocusHandle,
    dropped: Log,
}

impl Render for PopHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let dropped = self.dropped.clone();
        div()
            .size_full()
            .track_focus(&self.focus)
            .child(
                div()
                    .id("drop-target")
                    .test_support()
                    .absolute()
                    .right_0()
                    .bottom_0()
                    .size(px(160.))
                    .on_drop(move |drag: &SpotlightDrag, _, _| {
                        dropped.borrow_mut().push(drag.id.to_string())
                    }),
            )
            .child(Spotlight::anchored(&self.state))
    }
}

fn popover_window(cx: &mut TestAppContext, log: &Log) -> (WindowHandle<PopHost>, Log) {
    cx.update(crate::init);
    let dropped = Log::default();
    let drops = dropped.clone();
    let log = log.clone();
    let handle = cx
        .update(|cx| {
            cx.open_window(
                guiraffe_gpui::WindowOptions {
                    window_bounds: Some(guiraffe_gpui::WindowBounds::Windowed(
                        guiraffe_gpui::Bounds::new(
                            point(px(0.), px(0.)),
                            guiraffe_gpui::size(px(1000.), px(700.)),
                        ),
                    )),
                    ..Default::default()
                },
                move |window, cx| {
                    let state = palette(window, cx, &log);
                    state.update(cx, |s, cx| {
                        let draggable = actions()
                            .into_iter()
                            .map(|a| {
                                let drag = a.id != "push";
                                a.draggable(drag)
                            })
                            .collect();
                        s.set_actions(draggable, cx)
                    });
                    let focus = cx.focus_handle();
                    focus.focus(window, cx);
                    cx.new(|_| PopHost {
                        state,
                        focus,
                        dropped: drops,
                    })
                },
            )
        })
        .expect("window");
    (handle, dropped)
}

#[guiraffe_gpui::test]
fn anchored_popover_is_non_modal_and_restores_focus(cx: &mut TestAppContext) {
    let log = Log::default();
    let (handle, _) = popover_window(cx, &log);
    cx.update_window(handle.into(), |root, window, cx| {
        let host = root.downcast::<PopHost>().expect("host");
        let (state, focus) = {
            let h = host.read(cx);
            (h.state.clone(), h.focus.clone())
        };
        window.render_frame(cx);
        assert!(window.try_find("spotlight-popover").is_none(), "closed");
        state.update(cx, |s, cx| s.open_at(point(px(40.), px(40.)), window, cx));
        window.render_frame(cx);
        assert!(window.try_find("spotlight-popover").is_some());
        assert!(input_focus(&state, cx).is_focused(window));
        assert!(state.read(cx).is_open());
        // Escape closes and focus goes back.
        window.press("escape", cx);
        assert!(!state.read(cx).is_open());
        assert!(focus.is_focused(window));
        // A press outside closes too; the rest of the window keeps working (no scrim).
        state.update(cx, |s, cx| s.open_at(point(px(40.), px(40.)), window, cx));
        window.render_frame(cx);
        window.click("drop-target", cx);
        assert!(!state.read(cx).is_open());
        // Enter runs the highlighted action and closes.
        state.update(cx, |s, cx| s.open_at(point(px(40.), px(40.)), window, cx));
        window.render_frame(cx);
        window.press("enter", cx);
        assert!(!state.read(cx).is_open());
    })
    .expect("window");
    cx.run_until_parked();
    let log = log.borrow();
    assert_eq!(log.iter().filter(|e| *e == "opened").count(), 3);
    assert_eq!(log.iter().filter(|e| *e == "closed").count(), 3);
    assert!(log.iter().any(|e| e == "run open"));
}

#[guiraffe_gpui::test]
fn draggable_rows_drag_out_with_their_id(cx: &mut TestAppContext) {
    let log = Log::default();
    let (handle, dropped) = popover_window(cx, &log);
    cx.update_window(handle.into(), |root, window, cx| {
        let host = root.downcast::<PopHost>().expect("host");
        let state = host.read(cx).state.clone();
        state.update(cx, |s, cx| s.open_at(point(px(40.), px(40.)), window, cx));
        window.render_frame(cx);
        // Row 1 is "Open file" (row 0 is the File header).
        window.drag_to(("spotlight-row", 1usize), "drop-target", cx);
    })
    .expect("window");
    cx.run_until_parked();
    assert_eq!(*dropped.borrow(), ["open"]);
    assert!(
        !log.borrow().iter().any(|e| e.starts_with("run")),
        "a drag is not an activation"
    );
}

/// Hovers `row`, waits past the tooltip delay and reports whether a row tooltip shows.
fn hover_shows_tooltip(
    cx: &mut TestAppContext,
    handle: guiraffe_gpui::AnyWindowHandle,
    row: usize,
) -> bool {
    cx.update_window(handle, |_, window, cx| {
        window.hover(("spotlight-row", row), cx);
    })
    .expect("window");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(800));
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.try_find("spotlight-row-tooltip").is_some()
    })
    .expect("window")
}

#[guiraffe_gpui::test]
fn hovering_a_row_shows_its_tooltip_even_when_disabled(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let handle = open_window(cx);
    let log = Log::default();
    cx.update_window(handle.into(), |_, window, cx| {
        let state = palette(window, cx, &log);
        SpotlightState::open(&state, window, cx).expect("open");
        window.render_frame(cx);
        // Row 3 is the disabled "Archive file"; its tooltip is also its description.
        let row = window.find(("spotlight-row", 3_usize));
        assert_eq!(row.disabled(), Some(true));
        assert_eq!(row.description(), Some("Nothing to archive"));
    })
    .expect("window");
    assert!(
        hover_shows_tooltip(cx, handle.into(), 3),
        "modal: disabled row"
    );
    assert!(
        !hover_shows_tooltip(cx, handle.into(), 6),
        "a row without a tooltip shows none"
    );
}

#[guiraffe_gpui::test]
fn popover_rows_show_their_tooltip(cx: &mut TestAppContext) {
    let log = Log::default();
    let (handle, _) = popover_window(cx, &log);
    cx.update_window(handle.into(), |root, window, cx| {
        let host = root.downcast::<PopHost>().expect("host");
        let state = host.read(cx).state.clone();
        state.update(cx, |s, cx| s.open_at(point(px(40.), px(40.)), window, cx));
        window.render_frame(cx);
    })
    .expect("window");
    assert!(hover_shows_tooltip(cx, handle.into(), 3), "popover");
}

#[test]
fn only_enabled_draggable_actions_carry_a_drag_payload() {
    let base = SpotlightAction::new("a", "Alpha");
    assert_eq!(base.drag(), None);
    assert_eq!(
        base.clone().draggable(true).drag(),
        Some(SpotlightDrag {
            id: "a".into(),
            title: "Alpha".into()
        })
    );
    assert_eq!(base.draggable(true).disabled(true).drag(), None);
}

struct Presented {
    state: Entity<SpotlightState>,
    presentation: SpotlightPresentation,
}
impl Render for Presented {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(Spotlight::new(&self.state).presentation(self.presentation))
    }
}

fn presented(
    cx: &mut TestAppContext,
    presentation: SpotlightPresentation,
) -> (WindowHandle<Presented>, Entity<SpotlightState>) {
    cx.update(crate::init);
    let log = Log::default();
    let mut slot = None;
    let handle = cx
        .update(|cx| {
            cx.open_window(guiraffe_gpui::WindowOptions::default(), |window, cx| {
                let state = palette(window, cx, &log);
                slot = Some(state.clone());
                cx.new(|_| Presented {
                    state,
                    presentation,
                })
            })
        })
        .expect("window");
    (handle, slot.expect("state"))
}

#[guiraffe_gpui::test]
fn presentation_picks_where_the_panel_renders(cx: &mut TestAppContext) {
    let (inline, _) = presented(cx, SpotlightPresentation::Inline);
    cx.update_window(inline.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("spotlight-results").is_some(), "inline");
        assert!(window.try_find("spotlight-popover").is_none());
    })
    .expect("window");

    let (overlay, _) = presented(cx, SpotlightPresentation::Overlay);
    cx.update_window(overlay.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("spotlight-results").is_none(),
            "the overlay host draws an overlay, not the element"
        );
    })
    .expect("window");

    let (anchored, state) = presented(cx, SpotlightPresentation::Anchored);
    cx.update_window(anchored.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("spotlight-results").is_none(), "closed");
        state.update(cx, |s, cx| s.open_at(point(px(40.), px(40.)), window, cx));
        window.render_frame(cx);
        assert!(
            window.try_find("spotlight-popover").is_some(),
            "anchored open"
        );
        assert!(window.try_find("spotlight-results").is_some());
    })
    .expect("window");
}
