use gpui::{App, Window};

use crate::input::AnyInputState;
use crate::window_state::WindowState;

/// What a window knows about its text inputs.
pub trait InputWindowExt: Sized {
    /// Return the currently focused input state.
    ///
    /// Covers `Input`, `Textarea`, `Editor` and `OtpInput`, use
    /// [`AnyInputState::as_input`] and friends to get the concrete state.
    /// A registration whose focus handle is no longer focused (e.g. the input
    /// was removed from the tree while focused) is treated as `None`.
    fn focused_input(&mut self, cx: &mut App) -> Option<AnyInputState>;
    /// Returns true if there is a focused Input entity.
    fn has_focused_input(&mut self, cx: &mut App) -> bool;
}

impl InputWindowExt for Window {
    #[inline]
    fn has_focused_input(&mut self, cx: &mut App) -> bool {
        self.focused_input(cx).is_some()
    }

    fn focused_input(&mut self, cx: &mut App) -> Option<AnyInputState> {
        let state = WindowState::try_read(self, cx)?.focused_input.clone()?;
        if state.focus_handle(cx).is_focused(self) {
            return Some(state);
        }

        // An input removed from the tree while focused never re-renders to
        // unregister itself; drop the stale registration lazily.
        WindowState::try_update(self, cx, |root, _, cx| {
            if root.focused_input.as_ref() == Some(&state) {
                root.focused_input = None;
                cx.notify();
            }
        });
        None
    }
}

/// Drops the window's focused-input registration, as a modal does when it closes. A focused
/// input registers itself again when it next renders.
#[doc(hidden)]
pub fn forget_focused_input(window: &mut Window, cx: &mut App) {
    WindowState::try_update(window, cx, |state, _, cx| {
        if state.focused_input.take().is_some() {
            cx.notify();
        }
    });
}
