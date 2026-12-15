//! Readers of live values (#244): `PaintView`s that read a [`LiveCell`] or a
//! [`LivePulse`] at paint and repaint when it changes. See
//! `docs/design/blocks/live-value.md`.

use super::paint_view::{PaintView, Painter};
use guiraffe_gpui::{App, Bounds, Entity, Pixels, Window};
use guiraffe_core::live::{LiveCell, LivePulse, LiveValue, PulseFrame};

/// Paints a [`LiveCell`]'s value (see [`live_view`]).
pub struct LivePainter<T: LiveValue, F> {
    cell: LiveCell<T>,
    paint: F,
}

impl<T: LiveValue, F> LivePainter<T, F> {
    /// The cell it reads.
    pub fn cell(&self) -> &LiveCell<T> {
        &self.cell
    }
}

impl<T, F> Painter for LivePainter<T, F>
where
    T: LiveValue,
    F: FnMut(T, Bounds<Pixels>, &mut Window, &mut App) + 'static,
{
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        (self.paint)(self.cell.get(), bounds, window, cx);
    }
}

/// A [`PaintView`] that reads `cell` at paint and repaints alone whenever the
/// cell changes, written from any thread. Place it with
/// [`paint_view`](super::paint_view), or as an overlay:
/// `region(&content).with_overlay(paint_view(&playhead).size_full())`.
pub fn live_view<T, F>(
    cell: &LiveCell<T>,
    paint: F,
    cx: &mut App,
) -> Entity<PaintView<LivePainter<T, F>>>
where
    T: LiveValue,
    F: FnMut(T, Bounds<Pixels>, &mut Window, &mut App) + 'static,
{
    let view = PaintView::new(
        LivePainter {
            cell: cell.clone(),
            paint,
        },
        cx,
    );
    cell.watch(view.entity_id(), cx);
    view
}

/// Paints a [`LivePulse`]'s frame (see [`pulse_view`]).
pub struct PulsePainter<F> {
    pulse: LivePulse,
    paint: F,
}

impl<F> PulsePainter<F> {
    /// The pulse it reads.
    pub fn pulse(&self) -> &LivePulse {
        &self.pulse
    }
}

impl<F> Painter for PulsePainter<F>
where
    F: FnMut(PulseFrame, Bounds<Pixels>, &mut Window, &mut App) + 'static,
{
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        (self.paint)(self.pulse.frame(), bounds, window, cx);
    }
}

/// A [`PaintView`] that reads `pulse.frame()` at paint (a trigger light, the
/// MIDI activity dot) and repaints alone whenever the frame changes.
pub fn pulse_view<F>(
    pulse: &LivePulse,
    paint: F,
    cx: &mut App,
) -> Entity<PaintView<PulsePainter<F>>>
where
    F: FnMut(PulseFrame, Bounds<Pixels>, &mut Window, &mut App) + 'static,
{
    let view = PaintView::new(
        PulsePainter {
            pulse: pulse.clone(),
            paint,
        },
        cx,
    );
    pulse.watch(view.entity_id(), cx);
    view
}
