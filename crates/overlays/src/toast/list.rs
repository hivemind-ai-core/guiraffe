//! The mounted toasts of one window, stacked by position.
use super::{
    Toast, ToastId, ToastPosition,
    card::{JobProgress, ToastCard},
    lifecycle::Mounts,
    stack::{ToastStack, ToastStackState},
};
use crate::settings::ToastSettings;
use guiraffe_gpui::StyledExt as _;
use guiraffe_gpui::{
    AppContext as _, Context, ElementId, Entity, FocusHandle, IntoElement, ParentElement as _,
    Render, Styled as _, WeakEntity, Window, div, prelude::FluentBuilder as _, relative,
};
use std::time::Duration;

const TICK: Duration = Duration::from_millis(50);

struct Stack {
    state: ToastStackState,
    focus: FocusHandle,
}

pub(crate) struct ToastList {
    host: WeakEntity<crate::OverlayHost>,
    mounts: Mounts<ToastId, Entity<ToastCard>>,
    /// Made for the positions in use.
    stacks: Vec<(ToastPosition, Stack)>,
    /// Whether the transition clock runs. The loop clears it as it exits.
    ticking: bool,
}

impl ToastList {
    pub fn new(host: WeakEntity<crate::OverlayHost>) -> Self {
        Self {
            host,
            mounts: Mounts::default(),
            stacks: Vec::new(),
            ticking: false,
        }
    }

    /// Whether the keyboard focus is in a stack.
    pub fn is_focused(&self) -> bool {
        self.stacks
            .iter()
            .any(|(_, stack)| stack.state.is_focused())
    }

    /// Mount a toast as the newest. An exiting toast with its id goes at once.
    pub fn push(
        &mut self,
        toast: Toast,
        job: Option<Entity<JobProgress>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<ToastCard> {
        let id = toast.id;
        let host = self.host.clone();
        let card = cx.new(|_| ToastCard::new(toast, job, host));
        self.mounts
            .push(id, card.clone(), cx.background_executor().now());
        self.tick(window, cx);
        cx.notify();
        card
    }

    /// Start a toast's exit transition.
    pub fn close(&mut self, id: ToastId, window: &mut Window, cx: &mut Context<Self>) {
        if self.mounts.dismiss(&id, cx.background_executor().now()) {
            if let Some(card) = self.mounts.get(&id) {
                card.update(cx, |card, cx| card.begin_exit(cx));
            }
            self.tick(window, cx);
            cx.notify();
        }
    }

    /// Run the clock while a toast enters or exits; toasts at rest need none.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ticking {
            return;
        }
        self.ticking = true;
        // Detached rather than kept as a `Task`: the loop ends itself, and a handle on
        // the list would have to be dropped from inside its own future.
        cx.spawn_in(window, async move |list, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let running = list.update(cx, |list, cx| {
                    list.advance(cx);
                    list.ticking = list.mounts.in_transition();
                    list.ticking
                });
                if !matches!(running, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn advance(&mut self, cx: &mut Context<Self>) {
        let changes = self.mounts.advance(cx.background_executor().now());
        if changes.presented.is_empty() && !changes.removed {
            return;
        }
        for id in changes.presented {
            if let Some(card) = self.mounts.get(&id) {
                card.update(cx, |card, cx| card.finish_enter(cx));
            }
        }
        cx.notify();
    }

    fn grouped(&self, cx: &guiraffe_gpui::App) -> Vec<(ToastPosition, Vec<Entity<ToastCard>>)> {
        let mut groups: Vec<(ToastPosition, Vec<_>)> = Vec::new();
        for (_, card, _) in self.mounts.iter() {
            let position = card.read(cx).toast.position;
            match groups.iter_mut().find(|(p, _)| *p == position) {
                Some((_, cards)) => cards.push(card.clone()),
                None => groups.push((position, vec![card.clone()])),
            }
        }
        groups
    }

    /// The element id of a position's stack. It comes from the position, not from the
    /// order of the mounted stacks: a changing id would drop the element state below it
    /// and replay every toast's entrance.
    fn stack_id(position: ToastPosition) -> ElementId {
        ("notification-list", position as usize).into()
    }
}

impl Render for ToastList {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = window.fully_visible_bounds().size.height;
        let settings = ToastSettings::global(cx);
        let (margins, width) = (settings.margins, settings.width);
        let groups = self.grouped(cx);
        self.stacks
            .retain(|(position, _)| groups.iter().any(|(p, _)| p == position));
        let mut stacks = Vec::with_capacity(groups.len());
        for (position, cards) in groups {
            if !self.stacks.iter().any(|(p, _)| *p == position) {
                let stack = Stack {
                    state: ToastStackState::default(),
                    focus: cx.focus_handle().tab_stop(true),
                };
                self.stacks.push((position, stack));
            }
            let Some((_, stack)) = self.stacks.iter().find(|(p, _)| *p == position) else {
                continue;
            };
            let element = cards.into_iter().fold(
                ToastStack::new(Self::stack_id(position), stack.state.clone()),
                |stack, card| {
                    let id = card.read(cx).toast.id;
                    stack.item(("toast", id.0), card)
                },
            );
            use ToastPosition::*;
            stacks.push(
                element
                    .placement(position.anchor())
                    .focus_handle(stack.focus.clone())
                    .v_flex()
                    .w(width)
                    .max_h(height)
                    .absolute()
                    .map(|this| match position {
                        TopLeft | TopCenter | TopRight => this.top(margins.top),
                        BottomLeft | BottomCenter | BottomRight => this.bottom(margins.bottom),
                    })
                    .map(|this| match position {
                        TopLeft | BottomLeft => this.left(margins.left),
                        TopCenter | BottomCenter => this.left(relative(0.5)).ml(-width / 2.),
                        TopRight | BottomRight => this.right(margins.right),
                    }),
            );
        }
        div().size_full().children(stacks)
    }
}

#[cfg(test)]
mod tests {
    use super::super::lifecycle::{ENTER_DURATION, EXIT_DURATION};
    use super::*;
    use guiraffe_gpui::{TestAppContext, VisualTestContext};

    fn list(cx: &mut TestAppContext) -> (Entity<ToastList>, &mut VisualTestContext) {
        cx.update(crate::init);
        cx.add_window_view(|_, _| ToastList::new(WeakEntity::new_invalid()))
    }

    fn push(
        list: &Entity<ToastList>,
        id: u64,
        position: ToastPosition,
        cx: &mut VisualTestContext,
    ) -> Entity<ToastCard> {
        list.update_in(cx, |list, window, cx| {
            let mut toast = Toast::new(ToastId(id), "toast");
            toast.position = position;
            list.push(toast, None, window, cx)
        })
    }

    fn wait(cx: &mut VisualTestContext, time: Duration) {
        cx.background_executor.advance_clock(time);
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn mounted(list: &Entity<ToastList>, cx: &mut VisualTestContext) -> Vec<u64> {
        list.read_with(cx, |list, _| list.mounts.iter().map(|m| m.0.0).collect())
    }

    #[guiraffe_gpui::test]
    fn toasts_stack_by_position(cx: &mut TestAppContext) {
        let (list, cx) = list(cx);
        push(&list, 1, ToastPosition::TopRight, cx);
        push(&list, 2, ToastPosition::BottomLeft, cx);
        wait(cx, Duration::ZERO);
        let positions = |list: &ToastList| list.stacks.iter().map(|s| s.0).collect::<Vec<_>>();
        assert_eq!(
            list.read_with(cx, |list, _| positions(list)),
            [ToastPosition::TopRight, ToastPosition::BottomLeft]
        );
        list.update_in(cx, |list, window, cx| list.close(ToastId(2), window, cx));
        wait(cx, EXIT_DURATION + TICK);
        assert_eq!(
            list.read_with(cx, |list, _| positions(list)),
            [ToastPosition::TopRight],
            "an empty stack goes with its last toast"
        );
    }

    #[guiraffe_gpui::test]
    fn a_closing_toast_leaves_after_its_transition(cx: &mut TestAppContext) {
        let (list, cx) = list(cx);
        push(&list, 1, ToastPosition::TopRight, cx);
        list.update_in(cx, |list, window, cx| list.close(ToastId(1), window, cx));
        wait(cx, EXIT_DURATION - Duration::from_millis(1));
        assert_eq!(mounted(&list, cx), [1]);
        wait(cx, Duration::from_millis(1));
        assert!(mounted(&list, cx).is_empty());
    }

    #[guiraffe_gpui::test]
    fn the_clock_runs_only_during_transitions(cx: &mut TestAppContext) {
        let (list, cx) = list(cx);
        let ticking = |list: &Entity<ToastList>, cx: &mut VisualTestContext| {
            list.read_with(cx, |list, _| list.ticking)
        };
        assert!(!ticking(&list, cx));
        push(&list, 1, ToastPosition::TopRight, cx);
        push(&list, 2, ToastPosition::TopRight, cx);
        assert!(ticking(&list, cx));
        wait(cx, ENTER_DURATION + TICK);
        assert!(!ticking(&list, cx), "toasts at rest need no clock");
        assert_eq!(mounted(&list, cx), [1, 2]);
        list.update_in(cx, |list, window, cx| list.close(ToastId(1), window, cx));
        assert!(ticking(&list, cx));
        wait(cx, EXIT_DURATION + TICK);
        assert_eq!(mounted(&list, cx), [2]);
        assert!(!ticking(&list, cx));
    }
}
