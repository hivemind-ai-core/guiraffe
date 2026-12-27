//! The playhead the editors share: a [`LiveCell`] painted by a live layer, so a moving
//! playhead repaints one line and renders nothing.
//!
//! The store's playhead is where the last seek put it; the cell is where the playhead is. A
//! change in the store moves the cell, and playback writes the cell alone, from any thread.

use crate::plot::{Playhead, PlotFrame, Primitive};
use crate::{PlotSurface, TimeFormat, tracks_model::Follow};
use guiraffe_core::PaintContext;
use guiraffe_core::live::{LiveCell, LiveValue};
use guiraffe_gpui::{App, SharedString};
use guiraffe_layout::{LiveFrame, LiveHandle, LiveLayer, Motion, Sources};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// A playhead cell, and the store value last copied into it. Clones share both.
#[derive(Clone)]
pub(crate) struct LivePlayhead(Rc<Shared>);

struct Shared {
    cell: RefCell<LiveCell<f64>>,
    synced: Cell<f64>,
}

impl LivePlayhead {
    pub fn new(at: f64, cx: &mut App) -> Self {
        Self(Rc::new(Shared {
            cell: RefCell::new(LiveCell::new(at, cx)),
            synced: Cell::new(at),
        }))
    }

    pub fn cell(&self) -> LiveCell<f64> {
        self.0.cell.borrow().clone()
    }

    pub fn get(&self) -> f64 {
        self.0.cell.borrow().get()
    }

    /// A seek: the playhead is at `time` now.
    pub fn set(&self, time: f64) {
        self.0.cell.borrow().set(time);
    }

    /// Reads the playhead from `cell` from now on.
    pub fn replace(&self, cell: LiveCell<f64>) -> LiveCell<f64> {
        self.0.cell.replace(cell)
    }

    /// The store's playhead: when it changed, the live one follows. Returns whether it did.
    pub fn sync(&self, stored: f64) -> bool {
        let moved = stored.to_bits() != self.0.synced.get().to_bits();
        if moved {
            self.0.synced.set(stored);
            self.set(stored);
        }
        moved
    }
}

/// Keeps the playhead in sight while the cell moves it.
#[derive(Clone)]
pub(crate) struct Follower {
    pub mode: Rc<Cell<Follow>>,
    /// The playhead moved out of the view (or anywhere, for a centred one): page to it. Runs
    /// before the next frame.
    pub moved: Rc<Moved>,
}

type Moved = dyn Fn(f64, &mut App);
type Label = Rc<dyn Fn(f64) -> SharedString>;

/// Paints the playhead over a plot: the line and, in a header, its badge.
pub(crate) struct PlayheadLayer {
    playhead: LivePlayhead,
    format: TimeFormat,
    label: Option<Label>,
    follow: Option<Follower>,
    /// Where the playhead was when it was last followed: a playhead at rest leaves the user
    /// free to scroll away.
    followed: f64,
    scratch: Vec<Primitive>,
}

pub(crate) type PlayheadHandle = LiveHandle<PlayheadLayer, PlotFrame>;

impl PlayheadLayer {
    pub fn new(playhead: &LivePlayhead, format: TimeFormat) -> Self {
        Self {
            playhead: playhead.clone(),
            format,
            label: None,
            follow: None,
            followed: playhead.get(),
            scratch: Vec::new(),
        }
    }

    pub fn following(mut self, follow: Follower) -> Self {
        self.follow = Some(follow);
        self
    }

    pub fn set_label(&mut self, label: Label) {
        self.label = Some(label);
    }
}

impl LiveLayer<PlotFrame> for PlayheadLayer {
    fn watch(&self, sources: &mut Sources<'_>) {
        sources.add(&self.playhead.cell());
    }

    fn paint(&mut self, f: &LiveFrame<'_, PlotFrame>, p: &mut PaintContext<'_>) -> Motion {
        let time = self.playhead.get();
        let plot = f.plot();
        let playhead = Playhead {
            time,
            format: self.format,
        };
        self.scratch.clear();
        playhead.paint(&plot, &mut self.scratch, || match &self.label {
            Some(label) => label(time),
            None => crate::axis::label(time, self.format).into(),
        });
        f.primitives(&self.scratch, p);
        if let Some(follow) = &self.follow
            && time.to_bits() != self.followed.to_bits()
        {
            self.followed = time;
            let out = time < plot.x.start || time >= plot.x.end();
            let moved = match follow.mode.get() {
                Follow::Off => false,
                Follow::Page => out,
                Follow::Center => true,
            };
            if moved {
                let page = follow.moved.clone();
                p.before_next_frame(move |cx| page(time, cx));
            }
        }
        Motion::Settled
    }
}

/// A plot holding nothing but the playhead, to place over an editor's content.
pub(crate) fn playhead_plot(
    axis: crate::Axis,
    layer: PlayheadLayer,
    cx: &mut App,
) -> (PlotSurface, PlayheadHandle) {
    let mut plot = PlotSurface::new(axis);
    let handle = plot.add_live_layer(layer, cx);
    (plot, handle)
}

/// Points `handle` at `new` instead of `old`.
pub(crate) fn rewatch<L: 'static, C: guiraffe_layout::LiveContext, T: LiveValue>(
    handle: &LiveHandle<L, C>,
    old: &LiveCell<T>,
    new: &LiveCell<T>,
    cx: &mut App,
) {
    handle.unwatch(old, cx);
    handle.watch(new, cx);
    handle.wake(cx);
}
