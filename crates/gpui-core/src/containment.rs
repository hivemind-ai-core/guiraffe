// Added for GUIraffe.
//! What happens when code the app hands to GPUI panics.
//!
//! Every place GPUI calls a listener, an observer, a deferred closure or a foreground task
//! goes through [`App::contain`] (or its window counterpart). The failed callback is dropped,
//! the ones after it still run, and [`App::on_contained_panic`] observers hear about it.
//!
//! This is sound only because the state GPUI moves onto the stack around such a call goes back
//! when it unwinds: entity and window leases, global leases, the update depth and the taken
//! subscriber lists. An entity a callback was updating is put back as the callback left it;
//! GPUI cannot undo a half-finished edit of a view's own fields.
//!
//! A panic that unwinds a draw is never contained. The draw has by then moved the input
//! handler and retained layers out of the last frame and consumed the dirty flags, so there is
//! no frame to go on from: it carries on to the event loop and ends the app.

use std::{
    any::Any,
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
};

use crate::{App, SharedString, Subscription, Window};

/// Whether a panic in a callback is contained or goes on to the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PanicPolicy {
    /// Drop the failed callback, report it and keep the app running. The default for apps.
    Contain,
    /// Let it unwind, so that an assertion in a callback fails the test. The default for
    /// test apps.
    Propagate,
}

/// A panic GPUI or a toolkit on it caught, as [`App::on_contained_panic`] observers see it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContainedPanic {
    /// The kind of callback that failed, such as `"listener"` or `"observer"`.
    pub boundary: &'static str,
    /// The panic message, or a placeholder when the payload was not text.
    pub message: SharedString,
}

/// What a caught panic carried.
#[doc(hidden)]
pub struct PanicPayload(Box<dyn Any + Send>);

impl PanicPayload {
    pub fn message(&self) -> SharedString {
        if let Some(message) = self.0.downcast_ref::<&'static str>() {
            SharedString::new_static(message)
        } else if let Some(message) = self.0.downcast_ref::<String>() {
            message.clone().into()
        } else {
            SharedString::new_static("panic with a payload that is not text")
        }
    }

    /// Go on unwinding, without running the panic hook again.
    pub fn resume(self) -> ! {
        resume_unwind(self.0)
    }

    fn discard(self) {
        // A payload may itself panic when it is dropped.
        if let Err(second) = catch_unwind(AssertUnwindSafe(move || drop(self.0))) {
            std::mem::forget(second);
        }
    }
}

thread_local! {
    static DRAWS_UNWOUND: Cell<usize> = const { Cell::new(0) };
}

/// A draw on this thread is being unwound by a panic.
#[cold]
pub(crate) fn note_unwound_draw() {
    DRAWS_UNWOUND.set(DRAWS_UNWOUND.get().wrapping_add(1));
}

/// Run `f` and catch its panic, unless the panic unwound a draw. The caller restores its own
/// state, then hands the payload to [`App::report_panic`].
#[doc(hidden)]
#[inline]
pub fn catch_panic<R>(f: impl FnOnce() -> R) -> Result<R, PanicPayload> {
    let draws = DRAWS_UNWOUND.get();
    catch_unwind(AssertUnwindSafe(f)).map_err(|payload| {
        if DRAWS_UNWOUND.get() != draws {
            resume_unwind(payload);
        }
        PanicPayload(payload)
    })
}

/// [`catch_panic`] for a future. A foreground task draws nothing itself: a draw it causes runs
/// from the frame loop.
pub(crate) async fn catch_task<R>(task: impl Future<Output = R>) -> Result<R, PanicPayload> {
    use futures::FutureExt as _;
    AssertUnwindSafe(task)
        .catch_unwind()
        .await
        .map_err(PanicPayload)
}

/// Run `f`, then `restore` whether or not `f` panicked. It is a drop guard, so the path
/// without a panic costs nothing.
#[inline(always)]
pub(crate) fn restoring<T, R>(
    state: &mut T,
    f: impl FnOnce(&mut T) -> R,
    restore: impl FnMut(&mut T),
) -> R {
    struct Restore<'a, T, F: FnMut(&mut T)>(&'a mut T, F);
    impl<T, F: FnMut(&mut T)> Drop for Restore<'_, T, F> {
        #[inline(always)]
        fn drop(&mut self) {
            (self.1)(self.0);
        }
    }
    let guard = Restore(state, restore);
    f(guard.0)
}

impl App {
    /// What happens to a panic in a listener, observer, deferred closure or foreground task.
    pub fn panic_policy(&self) -> PanicPolicy {
        self.panic_policy.unwrap_or(if self.mode.is_test() {
            PanicPolicy::Propagate
        } else {
            PanicPolicy::Contain
        })
    }

    /// Replace the default policy: [`PanicPolicy::Contain`] in an app and
    /// [`PanicPolicy::Propagate`] in a test app.
    pub fn set_panic_policy(&mut self, policy: PanicPolicy) {
        self.panic_policy = Some(policy);
    }

    /// Call `f` after each contained panic, once the update it happened in is done. The panic
    /// hook has already run by then.
    pub fn on_contained_panic(
        &self,
        mut f: impl FnMut(&ContainedPanic, &mut App) + 'static,
    ) -> Subscription {
        self.contained_panic_observers
            .insert(Box::new(move |panic, cx| f(panic, cx)))
    }

    /// Run a callback, containing its panic as the policy says. `None` if it panicked.
    #[doc(hidden)]
    #[inline]
    pub fn contain<R>(
        &mut self,
        boundary: &'static str,
        f: impl FnOnce(&mut App) -> R,
    ) -> Option<R> {
        match catch_panic(|| f(self)) {
            Ok(result) => Some(result),
            Err(payload) => {
                self.report_panic(boundary, payload);
                None
            }
        }
    }

    /// Tell the observers about a caught panic, or go on unwinding if the policy says so.
    #[doc(hidden)]
    #[cold]
    pub fn report_panic(&mut self, boundary: &'static str, payload: PanicPayload) {
        if self.panic_policy() == PanicPolicy::Propagate {
            payload.resume();
        }
        let panic = ContainedPanic {
            boundary,
            message: payload.message(),
        };
        payload.discard();
        log::error!("contained a panic in a {boundary}: {}", panic.message);
        self.defer(move |cx| {
            cx.contained_panic_observers.clone().retain(|observer| {
                // A failing observer is logged only: reporting it would call it again.
                if let Err(payload) = catch_panic(|| observer(&panic, cx)) {
                    log::error!("a contained-panic observer panicked: {}", payload.message());
                    payload.discard();
                }
                true
            });
        });
    }
}

impl Window {
    /// [`App::contain`] for a callback that takes the window.
    #[inline]
    pub(crate) fn contain<R>(
        &mut self,
        cx: &mut App,
        boundary: &'static str,
        f: impl FnOnce(&mut Window, &mut App) -> R,
    ) -> Option<R> {
        match catch_panic(|| f(self, cx)) {
            Ok(result) => Some(result),
            Err(payload) => {
                cx.report_panic(boundary, payload);
                None
            }
        }
    }

    /// Run input listeners. If one panics the event counts as handled, so that listeners
    /// behind the one that failed do not act on it instead.
    #[inline]
    pub(crate) fn contain_listeners(
        &mut self,
        cx: &mut App,
        f: impl FnOnce(&mut Window, &mut App),
    ) {
        if self.contain(cx, "listener", f).is_none() {
            cx.propagate_event = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        self as gpui, AppContext, BorrowAppContext, Context, Entity, EventEmitter, Global,
        InteractiveElement, IntoElement, KeyBinding, Modifiers, MouseButton, ParentElement, Render,
        StatefulInteractiveElement, Styled, TestAppContext, VisualTestContext, div, point, px,
    };
    use std::{cell::RefCell, rc::Rc};

    crate::actions!(containment_tests, [Fail, Work]);

    type Seen = Rc<RefCell<Vec<ContainedPanic>>>;

    fn contain(cx: &mut TestAppContext) -> Seen {
        let seen = Seen::default();
        cx.update(|cx| {
            cx.set_panic_policy(PanicPolicy::Contain);
            let seen = seen.clone();
            cx.on_contained_panic(move |panic, _| seen.borrow_mut().push(panic.clone()))
                .detach();
        });
        seen
    }

    fn taken(seen: &Seen) -> Vec<(&'static str, String)> {
        seen.take()
            .into_iter()
            .map(|panic| (panic.boundary, panic.message.to_string()))
            .collect()
    }

    /// The top half counts clicks, the bottom half panics while the view is leased.
    struct Halves {
        clicks: usize,
        outer: usize,
        fail_render: bool,
        focus: crate::FocusHandle,
    }
    impl Render for Halves {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            assert!(!self.fail_render, "render failed");
            div()
                .id("outer")
                .size_full()
                .track_focus(&self.focus)
                .on_action(cx.listener(|_, _: &Fail, _, _| panic!("action failed")))
                .on_action(cx.listener(|this, _: &Work, _, _| this.clicks += 1))
                .on_click(cx.listener(|this, _, _, _| this.outer += 1))
                .child(div().id("good").h(px(50.)).on_click(cx.listener(
                    |this, _, _, cx: &mut Context<Self>| {
                        this.clicks += 1;
                        cx.stop_propagation();
                        cx.notify();
                    },
                )))
                .child(div().id("bad").h(px(50.)).on_click(cx.listener(
                    |this, _, _, _: &mut Context<Self>| {
                        this.clicks += 100;
                        panic!("click {} failed", this.clicks)
                    },
                )))
        }
    }

    fn halves(cx: &mut TestAppContext) -> (Entity<Halves>, &mut VisualTestContext) {
        cx.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            Halves {
                clicks: 0,
                outer: 0,
                fail_render: false,
                focus,
            }
        })
    }

    fn click(cx: &mut VisualTestContext, y: f32) {
        cx.simulate_mouse_down(point(px(5.), px(y)), MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(point(px(5.), px(y)), MouseButton::Left, Modifiers::none());
    }

    #[gpui::test]
    fn a_panicking_listener_leaves_the_window_and_its_view_working(cx: &mut TestAppContext) {
        let seen = contain(cx);
        let (view, cx) = halves(cx);
        for round in 1..=3 {
            click(cx, 75.);
            assert_eq!(taken(&seen).len(), 1);
            click(cx, 25.);
            assert_eq!(view.read_with(cx, |v, _| v.clicks), round * 101);
        }
        // The failed click counts as handled: the element behind it does not act on it.
        assert_eq!(view.read_with(cx, |v, _| v.outer), 0);
        click(cx, 75.);
        assert_eq!(taken(&seen), [("listener", "click 403 failed".to_owned())]);
        cx.update(|_, cx| {
            assert_eq!(cx.pending_updates, 1, "only this update is open");
            assert_eq!(cx.window_update_stack.len(), 1);
        });
    }

    #[gpui::test]
    fn a_panicking_action_handler_leaves_the_keymap_working(cx: &mut TestAppContext) {
        let seen = contain(cx);
        cx.update(|cx| {
            let os = cx.platform_info().os;
            cx.bind_keys([
                KeyBinding::new("f", Fail, None, os).expect("valid"),
                KeyBinding::new("w", Work, None, os).expect("valid"),
            ]);
            cx.on_action(|_: &Fail, _| panic!("not reached: the view's handler took it"));
        });
        let (view, cx) = halves(cx);
        cx.simulate_keystrokes("f w f w");
        assert_eq!(view.read_with(cx, |v, _| v.clicks), 2);
        assert_eq!(
            taken(&seen),
            vec![("listener", "action failed".to_owned()); 2]
        );
    }

    #[gpui::test]
    fn a_panicking_global_action_handler_stays_registered(cx: &mut TestAppContext) {
        let seen = contain(cx);
        cx.update(|cx| {
            cx.on_action(|_: &Fail, _| panic!("global failed"));
            cx.dispatch_action(&Fail);
            cx.dispatch_action(&Fail);
        });
        assert_eq!(taken(&seen).len(), 2);
    }

    struct Source;
    impl EventEmitter<u32> for Source {}
    struct Count(usize);
    impl Global for Count {}

    #[gpui::test]
    fn one_failing_observer_does_not_stop_the_others_or_unsubscribe(cx: &mut TestAppContext) {
        let seen = contain(cx);
        let hits = Rc::new(Cell::new(0));
        let source = cx.update(|cx| {
            let source = cx.new(|_| Source);
            cx.set_global(Count(0));
            for fails in [true, false] {
                let on = |what: &'static str| {
                    let hits = hits.clone();
                    move || {
                        hits.set(hits.get() + 1);
                        assert!(!fails, "{what}");
                    }
                };
                let f = on("notify");
                cx.observe(&source, move |_, _| f()).detach();
                let f = on("emit");
                cx.subscribe(&source, move |_, _: &u32, _| f()).detach();
                let f = on("global");
                cx.observe_global::<Count>(move |_| f()).detach();
            }
            source
        });
        for _ in 0..2 {
            hits.set(0);
            cx.update(|cx| {
                source.update(cx, |_, cx| {
                    cx.notify();
                    cx.emit(1);
                });
                cx.update_global::<Count, _>(|count, _| count.0 += 1);
            });
            assert_eq!(hits.get(), 6);
            assert_eq!(
                taken(&seen),
                [
                    ("observer", "notify".to_owned()),
                    ("subscriber", "emit".to_owned()),
                    ("observer", "global".to_owned())
                ]
            );
        }
    }

    #[gpui::test]
    fn leases_go_back_when_an_update_unwinds(cx: &mut TestAppContext) {
        let seen = contain(cx);
        let (view, cx) = halves(cx);
        let handle = cx.windows()[0];
        cx.update(|_, cx| cx.set_global(Count(0)));
        cx.cx.update(|cx| {
            let view = view.clone();
            cx.defer(move |cx| {
                handle
                    .update(cx, |_, _, cx| {
                        cx.update_global::<Count, _>(|count, cx| {
                            count.0 = 7;
                            view.update(cx, |view, cx| {
                                view.clicks = 9;
                                cx.notify();
                                let mut inner = cx.new(|_| Source);
                                let other = cx.as_mut(&mut inner);
                                drop(other);
                                panic!("deep")
                            })
                        })
                    })
                    .ok();
            });
            cx.defer(|cx| cx.global_mut::<Count>().0 += 1);
        });
        assert_eq!(taken(&seen), [("deferred callback", "deep".to_owned())]);
        assert_eq!(view.read_with(cx, |v, _| v.clicks), 9);
        assert_eq!(cx.update(|_, cx| cx.global::<Count>().0), 8);
        click(cx, 25.);
        assert_eq!(view.read_with(cx, |v, _| v.clicks), 10);
    }

    #[gpui::test]
    fn a_panicking_task_is_reported_and_never_completes(cx: &mut TestAppContext) {
        let seen = contain(cx);
        let entity = cx.new(|_| Count(0));
        let resumed = Rc::new(Cell::new(false));
        cx.update(|cx| {
            let entity = entity.clone();
            let task = cx.spawn(async move |cx| {
                entity.update(cx, |count, _| {
                    count.0 = 1;
                    panic!("task failed")
                })
            });
            let resumed = resumed.clone();
            cx.spawn(async move |_| {
                let () = task.await;
                resumed.set(true);
            })
            .detach();
        });
        cx.run_until_parked();
        assert_eq!(taken(&seen), [("task", "task failed".to_owned())]);
        assert!(!resumed.get());
        assert_eq!(cx.read(|cx| entity.read(cx).0), 1);
    }

    #[gpui::test]
    fn a_panicking_window_builder_leaves_no_window(cx: &mut TestAppContext) {
        let seen = contain(cx);
        cx.update(|cx| {
            cx.defer(|cx| {
                cx.open_window(Default::default(), |_, _| -> Entity<Halves> {
                    panic!("no root")
                })
                .ok();
            });
        });
        assert_eq!(taken(&seen).len(), 1);
        cx.update(|cx| {
            assert!(cx.windows.is_empty());
            assert!(cx.window_update_stack.is_empty());
        });
    }

    #[gpui::test]
    fn a_panic_that_unwinds_a_draw_is_never_contained(cx: &mut TestAppContext) {
        let seen = contain(cx);
        let (view, cx) = halves(cx);
        let handle = cx.windows()[0];
        let result = catch_unwind(AssertUnwindSafe(|| {
            cx.cx.update(|cx| {
                view.update(cx, |view, _| view.fail_render = true);
                cx.defer(move |cx| {
                    handle
                        .update(cx, |_, window, cx| {
                            window.refresh();
                            window.draw(cx).clear(cx)
                        })
                        .ok();
                });
            })
        }));
        assert!(result.is_err());
        assert!(seen.borrow().is_empty());
    }

    #[gpui::test]
    fn a_failing_panic_observer_is_not_called_for_its_own_panic(cx: &mut TestAppContext) {
        let seen = contain(cx);
        cx.update(|cx| {
            cx.on_contained_panic(|_, _| panic!("observer failed too"))
                .detach();
            cx.defer(|_| panic!("first"));
        });
        assert_eq!(taken(&seen).len(), 1);
    }

    #[gpui::test]
    fn test_apps_propagate_by_default(cx: &mut TestAppContext) {
        let result = catch_unwind(AssertUnwindSafe(|| {
            cx.update(|cx| cx.defer(|_| panic!("seen by the test")))
        }));
        assert!(result.is_err());
        cx.update(|cx| {
            assert_eq!(cx.panic_policy(), PanicPolicy::Propagate);
            cx.mode = crate::app::GpuiMode::Production;
            assert_eq!(cx.panic_policy(), PanicPolicy::Contain);
            cx.mode = crate::app::GpuiMode::test();
            assert_eq!(cx.pending_updates, 1);
        });
    }
}
