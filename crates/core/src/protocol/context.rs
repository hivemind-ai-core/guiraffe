//! What an action is applied with.
use super::{ActionError, Source};
use guiraffe_gpui::{AnyWindowHandle, Context, Window};

/// Forward [`guiraffe_gpui::AppContext`] to a wrapped context, so `entity.update(cx, ..)`
/// works with the wrapper as it does with a plain context.
#[doc(hidden)]
#[macro_export]
macro_rules! forward_app_context {
    ([$($generics:tt)*] $ty:ty, $field:tt) => {
        impl<$($generics)*> $crate::__gpui::AppContext for $ty {
            fn new<U: 'static>(
                &mut self,
                build: impl FnOnce(&mut $crate::__gpui::Context<U>) -> U,
            ) -> $crate::__gpui::Entity<U> {
                $crate::__gpui::AppContext::new(&mut *self.$field, build)
            }
            fn reserve_entity<U: 'static>(&mut self) -> $crate::__gpui::Reservation<U> {
                $crate::__gpui::AppContext::reserve_entity(&mut *self.$field)
            }
            fn insert_entity<U: 'static>(
                &mut self,
                reservation: $crate::__gpui::Reservation<U>,
                build: impl FnOnce(&mut $crate::__gpui::Context<U>) -> U,
            ) -> $crate::__gpui::Entity<U> {
                $crate::__gpui::AppContext::insert_entity(&mut *self.$field, reservation, build)
            }
            fn update_entity<U: 'static, R>(
                &mut self,
                handle: &$crate::__gpui::Entity<U>,
                update: impl FnOnce(&mut U, &mut $crate::__gpui::Context<U>) -> R,
            ) -> R {
                $crate::__gpui::AppContext::update_entity(&mut *self.$field, handle, update)
            }
            fn as_mut<'x, U: 'static>(
                &'x mut self,
                handle: &$crate::__gpui::Entity<U>,
            ) -> $crate::__gpui::GpuiBorrow<'x, U> {
                $crate::__gpui::AppContext::as_mut(&mut *self.$field, handle)
            }
            fn read_entity<U: 'static, R>(
                &self,
                handle: &$crate::__gpui::Entity<U>,
                read: impl FnOnce(&U, &$crate::__gpui::App) -> R,
            ) -> R {
                $crate::__gpui::AppContext::read_entity(&*self.$field, handle, read)
            }
            fn update_window<R, F>(
                &mut self,
                window: $crate::__gpui::AnyWindowHandle,
                update: F,
            ) -> $crate::__gpui::Result<R>
            where
                F: FnOnce(
                    $crate::__gpui::AnyView,
                    &mut $crate::__gpui::Window,
                    &mut $crate::__gpui::App,
                ) -> R,
            {
                $crate::__gpui::AppContext::update_window(&mut *self.$field, window, update)
            }
            fn with_window<R>(
                &mut self,
                entity: $crate::__gpui::EntityId,
                f: impl FnOnce(&mut $crate::__gpui::Window, &mut $crate::__gpui::App) -> R,
            ) -> Option<R> {
                $crate::__gpui::AppContext::with_window(&mut *self.$field, entity, f)
            }
            fn read_window<U: 'static, R>(
                &self,
                window: &$crate::__gpui::WindowHandle<U>,
                read: impl FnOnce($crate::__gpui::Entity<U>, &$crate::__gpui::App) -> R,
            ) -> $crate::__gpui::Result<R> {
                $crate::__gpui::AppContext::read_window(&*self.$field, window, read)
            }
            fn background_spawn<R: Send + 'static>(
                &self,
                future: impl ::core::future::Future<Output = R> + Send + 'static,
            ) -> $crate::__gpui::Task<R> {
                $crate::__gpui::AppContext::background_spawn(&*self.$field, future)
            }
            fn read_global<G: $crate::__gpui::Global, R>(
                &self,
                callback: impl FnOnce(&G, &$crate::__gpui::App) -> R,
            ) -> R {
                $crate::__gpui::AppContext::read_global(&*self.$field, callback)
            }
        }
    };
}

/// What [`super::Drive::apply`] runs with: the control's [`Context`] (this derefs to it),
/// where the action came from, and the window when there is one.
///
/// An action needs no window to change state, so scripts, tests and MCP clients can apply it
/// to an app without one. Ask for the window only for what lives in it, such as focus, with
/// [`ActionContext::require_window`].
pub struct ActionContext<'a, T: 'static> {
    cx: Context<'a, T>,
    window: Option<&'a mut Window>,
    handle: Option<AnyWindowHandle>,
    source: Source,
}

impl<'a, T: 'static> ActionContext<'a, T> {
    /// A context for a host that applies an action to its own control directly, without
    /// the bus.
    pub fn new(source: Source, window: Option<&'a mut Window>, cx: &'a mut Context<'_, T>) -> Self {
        let handle = window.as_ref().map(|window| window.window_handle());
        Self::with_handle(source, window, handle, cx)
    }

    pub(crate) fn with_handle(
        source: Source,
        window: Option<&'a mut Window>,
        handle: Option<AnyWindowHandle>,
        cx: &'a mut Context<'_, T>,
    ) -> Self {
        Self {
            cx: cx.reborrow(),
            window,
            handle,
            source,
        }
    }

    /// Where the action came from.
    pub fn source(&self) -> Source {
        self.source
    }

    /// The window the action is applied in. `None` for a control registered without a
    /// window, and for an action dispatched without naming the window while that window is
    /// itself being updated.
    pub fn window(&mut self) -> Option<&mut Window> {
        self.window.as_deref_mut()
    }

    /// The window and the control's context, for work that lives in a window, or
    /// [`ActionError::NeedsWindow`].
    pub fn require_window(&mut self) -> Result<(&mut Window, &mut Context<'a, T>), ActionError> {
        match &mut self.window {
            Some(window) => Ok((window, &mut self.cx)),
            None => Err(ActionError::NeedsWindow),
        }
    }

    /// The window the control is registered in, also while that window is being updated and
    /// [`ActionContext::window`] is `None`: work can be deferred to it.
    pub fn window_handle(&self) -> Option<AnyWindowHandle> {
        self.handle
    }
}

impl<'a, T: 'static> std::ops::Deref for ActionContext<'a, T> {
    type Target = Context<'a, T>;
    fn deref(&self) -> &Self::Target {
        &self.cx
    }
}

impl<T: 'static> std::ops::DerefMut for ActionContext<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.cx
    }
}

// `&mut *self.cx` is the `App` behind the context.
crate::forward_app_context!([T: 'static] ActionContext<'_, T>, cx);
