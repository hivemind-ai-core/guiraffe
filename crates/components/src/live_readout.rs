//! Live readouts (#283): a tooltip that shows a live value, on hover or keyboard focus, on
//! any element, and follows the value while shown without rendering the host.
//!
//! A [`LiveReadout`] is one small view: a *probe* reads the value (a [`LiveCell`], or a
//! painter's displayed state) and a *formatter* turns it into text. The view watches the
//! sources it is given ([`LiveReadout::watch`]) and re-renders alone when they are written;
//! the formatter runs only when the probed value changes. One readout can serve many
//! targets: point the probe at the hovered one (a bank of meters shares one).
//!
//! ```ignore
//! let readout = LiveReadout::cell(&gain, |db: f32| format!("{db:.1} dB").into(), cx);
//! div().id("gain").readout(&readout)                          // hover
//!     .children(readout.when_focused(&focus, window));        // keyboard focus
//! ```
//!
//! Targets that are not elements (an edge on a canvas, a region of a plot) use a hit zone:
//! [`readout_zone`] places a transparent box over the region that shows the readout on
//! hover. [`AnyReadout`] is a readout of any value type, for APIs that hold readouts of
//! several types (a canvas asking its host for the tooltip of whatever is hovered).

use crate::live_layer::{LiveSource, Watched};
use guiraffe_gpui::{
    AnyElement, AnyView, App, AppContext, Bounds, Context, ElementId, Entity, FocusHandle,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, anchored, deferred, div, px,
};
use guiraffe_core::{
    GuiraffeTheme,
    live::{LiveCell, LiveValue},
};

/// A probe's reading: the value and whether it is still moving (a release the readout should
/// follow frame by frame while shown).
pub struct Probe<V> {
    pub value: V,
    pub moving: bool,
}

type ProbeFn<V> = dyn FnMut(&App) -> Probe<V>;
type FormatFn<V> = dyn Fn(&V) -> SharedString;

/// The readout's view.
pub(crate) struct ReadoutView<V> {
    probe: Box<ProbeFn<V>>,
    format: Box<FormatFn<V>>,
    shown: Option<V>,
    text: SharedString,
}

impl<V: PartialEq + Clone + 'static> ReadoutView<V> {
    /// Probe, and format only if the value changed. Returns whether it is still moving.
    fn refresh(&mut self, cx: &App) -> bool {
        let Probe { value, moving } = (self.probe)(cx);
        if self.shown.as_ref() != Some(&value) {
            self.text = (self.format)(&value);
            self.shown = Some(value);
        }
        moving
    }
}

impl<V: PartialEq + Clone + 'static> Render for ReadoutView<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.refresh(cx) && !cx.reduce_motion() {
            window.request_animation_frame();
        }
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .debug_selector(|| "live-readout".into())
            .px(px(6.))
            .py(px(2.))
            .rounded(px(4.))
            .border_1()
            .border_color(s.border.to_hsla())
            .bg(s.raised.to_hsla())
            .text_color(s.text.to_hsla())
            .text_size(px(11.))
            .child(self.text.clone())
    }
}

/// A live value tooltip (see the [module docs](self)). Cheap to clone.
pub struct LiveReadout<V: 'static> {
    view: Entity<ReadoutView<V>>,
    watched: Watched,
}

impl<V> Clone for LiveReadout<V> {
    fn clone(&self) -> Self {
        Self {
            view: self.view.clone(),
            watched: self.watched.clone(),
        }
    }
}

impl<V: PartialEq + Clone + 'static> LiveReadout<V> {
    /// A readout of whatever `probe` reads, as `format` writes it.
    pub fn new(
        probe: impl FnMut(&App) -> Probe<V> + 'static,
        format: impl Fn(&V) -> SharedString + 'static,
        cx: &mut App,
    ) -> Self {
        let view = cx.new(|_| ReadoutView {
            probe: Box::new(probe),
            format: Box::new(format),
            shown: None,
            text: SharedString::default(),
        });
        let watched = Watched::for_view(&view, cx);
        Self { view, watched }
    }

    /// Re-render when `source` is written (while shown).
    /// Stops watching when the view is released.
    pub fn watch(self, source: &impl LiveSource, cx: &mut App) -> Self {
        self.watched.add(source, self.view.entity_id(), cx);
        self
    }

    /// Re-render now: its probe's state changed outside a live source.
    pub fn wake(&self, cx: &mut App) {
        cx.notify(self.view.entity_id());
    }

    /// Replace the formatter (the text updates at the next render).
    pub fn set_format(&self, format: impl Fn(&V) -> SharedString + 'static, cx: &mut App) {
        self.view.update(cx, |v, cx| {
            v.format = Box::new(format);
            v.shown = None;
            cx.notify();
        });
    }

    /// The text as last rendered (probing afresh: for tests and accessibility).
    pub fn text(&self, cx: &mut App) -> SharedString {
        self.view.update(cx, |v, cx| {
            v.refresh(cx);
            v.text.clone()
        })
    }

    /// The tooltip view, for elements that place tooltips themselves.
    pub fn view(&self) -> AnyView {
        self.view.clone().into()
    }

    /// The readout anchored at the focused element, while `focus` has keyboard focus: add it
    /// as a child of the element (`.children(readout.when_focused(&focus, window))`).
    pub fn when_focused(&self, focus: &FocusHandle, window: &Window) -> Option<AnyElement> {
        focus.is_focused(window).then(|| {
            deferred(anchored().child(div().mt(px(4.)).child(self.view.clone())))
                .with_priority(1)
                .into_any_element()
        })
    }
}

impl<T: LiveValue + PartialEq> LiveReadout<T> {
    /// A readout of `cell`'s value, re-rendered when it is written.
    pub fn cell(
        cell: &LiveCell<T>,
        format: impl Fn(T) -> SharedString + 'static,
        cx: &mut App,
    ) -> Self {
        let read = cell.clone();
        Self::new(
            move |_| Probe {
                value: read.get(),
                moving: false,
            },
            move |v: &T| format(*v),
            cx,
        )
        .watch(cell, cx)
    }
}

/// A [`LiveReadout`] of any value type (cheap to clone): what a component asks its host
/// for when the host picks the readout per target.
#[derive(Clone)]
pub struct AnyReadout {
    view: AnyView,
}

impl AnyReadout {
    /// The tooltip view.
    pub fn view(&self) -> AnyView {
        self.view.clone()
    }
}

impl<V: PartialEq + Clone + 'static> From<&LiveReadout<V>> for AnyReadout {
    fn from(readout: &LiveReadout<V>) -> Self {
        Self {
            view: readout.view(),
        }
    }
}

impl<V: PartialEq + Clone + 'static> From<LiveReadout<V>> for AnyReadout {
    fn from(readout: LiveReadout<V>) -> Self {
        Self::from(&readout)
    }
}

/// Anything shown as a live tooltip: a [`LiveReadout`] or an [`AnyReadout`].
pub trait Readout {
    fn readout_view(&self) -> AnyView;
}

impl<V: PartialEq + Clone + 'static> Readout for LiveReadout<V> {
    fn readout_view(&self) -> AnyView {
        self.view()
    }
}

impl Readout for AnyReadout {
    fn readout_view(&self) -> AnyView {
        self.view()
    }
}

/// Show a [`LiveReadout`] as the hover tooltip of any element with an id.
pub trait LiveReadoutExt: StatefulInteractiveElement + Sized {
    fn readout(self, readout: &impl Readout) -> Self {
        let view = readout.readout_view();
        self.tooltip(move |_, _| view.clone())
    }
}

/// A hit zone for a readout: a transparent box at `bounds` (relative to the positioned
/// parent it is a child of) that shows `readout` on hover, for targets that are not
/// elements (an edge or a region painted on a canvas). The parent still takes the pointer's
/// clicks and drags. Place it where the pointer is over the target and move it as the
/// target changes; the readout follows its value without rendering the parent.
pub fn readout_zone(
    id: impl Into<ElementId>,
    bounds: Bounds<Pixels>,
    readout: &impl Readout,
) -> Stateful<guiraffe_gpui::Div> {
    div()
        .id(id)
        .absolute()
        .left(bounds.origin.x)
        .top(bounds.origin.y)
        .w(bounds.size.width)
        .h(bounds.size.height)
        .readout(readout)
}

impl<E: StatefulInteractiveElement + Sized> LiveReadoutExt for E {}
