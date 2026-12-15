//! Drag ghosts: a translucent live re-render of the dragged element, with a status chip
//! under it that the host updates while dragging ("Move here", "Blocked: feedback loop").
//!
//! GPUI draws a drag preview from a separate view, so a ghost renders the same element the
//! source draws, from a closure the host gives [`DragSource::attach_ghost`]. It is drawn
//! where the source was grabbed: the pointer keeps its place on it.

use std::{cell::RefCell, rc::Rc};

use guiraffe_gpui::{
    AnyElement, App, Context, IntoElement, ParentElement, Pixels, Point, Render, SharedString,
    Styled, Window, div, px,
};
use guiraffe_core::{ColorName, GuiraffeTheme, Variant};

/// How a ghost's status chip reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GhostTone {
    /// A plain note, such as where the item will land.
    #[default]
    Neutral,
    /// The drop would work, with a caveat.
    Warning,
    /// The drop is refused here.
    Blocked,
}

impl GhostTone {
    fn color(self) -> Option<ColorName> {
        match self {
            GhostTone::Neutral => None,
            GhostTone::Warning => Some(ColorName::Yellow),
            GhostTone::Blocked => Some(ColorName::Red),
        }
    }
}

/// The text under a ghost. Clone it into the drop targets' handlers and set it as the
/// pointer moves; the ghost shows the latest value on its next frame.
#[derive(Clone, Default)]
pub struct GhostStatus(Rc<RefCell<Option<(SharedString, GhostTone)>>>);

impl std::fmt::Debug for GhostStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("GhostStatus").field(&self.get()).finish()
    }
}

impl GhostStatus {
    pub fn new() -> Self {
        Self::default()
    }

    /// Show `text` in `tone`.
    pub fn set(&self, text: impl Into<SharedString>, tone: GhostTone) {
        *self.0.borrow_mut() = Some((text.into(), tone));
    }

    /// Hide the chip.
    pub fn clear(&self) {
        self.0.borrow_mut().take();
    }

    /// What the chip shows.
    pub fn get(&self) -> Option<(SharedString, GhostTone)> {
        self.0.borrow().clone()
    }
}

/// How a ghost looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GhostStyle {
    /// Opacity of the re-rendered element.
    pub opacity: f32,
}

impl Default for GhostStyle {
    fn default() -> Self {
        Self { opacity: 0.8 }
    }
}

type RenderGhost = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// The view GPUI draws under the pointer while a ghosted drag is active.
pub(crate) struct Ghost {
    pub(crate) render: RenderGhost,
    pub(crate) status: GhostStatus,
    pub(crate) style: GhostStyle,
    /// Where the pointer grabbed the source, from its top-left corner.
    pub(crate) grab: Point<Pixels>,
}

impl Render for Ghost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let element = (self.render)(window, cx);
        let theme = GuiraffeTheme::global(cx);
        let chip = self.status.get().map(|(text, tone)| {
            let (background, foreground, border) = match tone.color() {
                None => {
                    let s = theme.surfaces();
                    (s.raised, s.text, s.border)
                }
                Some(color) => {
                    let v = theme.variant(Some(color), Variant::Light);
                    (v.background, v.foreground, v.border)
                }
            };
            div()
                .mt(px(6.))
                .px(px(8.))
                .py(px(2.))
                .rounded_full()
                .border_1()
                .border_color(border.to_hsla())
                .bg(background.to_hsla())
                .text_color(foreground.to_hsla())
                .text_xs()
                .child(text)
        });
        div()
            .relative()
            .left(-self.grab.x)
            .top(-self.grab.y)
            .flex()
            .flex_col()
            .items_start()
            .child(
                div()
                    .opacity(self.style.opacity.clamp(0.1, 1.))
                    .shadow_lg()
                    .child(element),
            )
            .children(chip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_is_shared_by_its_clones() {
        let status = GhostStatus::new();
        let target = status.clone();
        assert_eq!(status.get(), None);
        target.set("Blocked: feedback loop", GhostTone::Blocked);
        assert_eq!(
            status.get(),
            Some(("Blocked: feedback loop".into(), GhostTone::Blocked))
        );
        target.clear();
        assert_eq!(status.get(), None);
    }

    #[test]
    fn tones_use_theme_hues() {
        assert_eq!(GhostTone::Neutral.color(), None);
        assert_eq!(GhostTone::Warning.color(), Some(ColorName::Yellow));
        assert_eq!(GhostTone::Blocked.color(), Some(ColorName::Red));
    }
}
