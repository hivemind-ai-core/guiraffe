//! A shared ring of recent samples that a host writes and signal views read while they paint.
//!
//! The host keeps a [`SampleBuffer`], writes into it without a context and without allocating
//! ([`SampleBuffer::push_interleaved`] for audio, [`SampleBuffer::replace`] for a frame of FFT
//! magnitudes), then calls [`SampleBuffer::publish`] once per block. Publishing notifies only
//! the trace views attached to the buffer ([`Scope`](crate::scope::Scope),
//! [`Spectrum`](crate::spectrum::Spectrum)); their parents, grids and labels are not rendered
//! again.
//!
//! ```
//! use guiraffe_timeline::signal::SampleBuffer;
//! let buffer = SampleBuffer::new(2, 8);
//! buffer.push_interleaved(&[0.1, -0.1, 0.2, -0.2, 0.3, -0.3]);
//! let mut right = [0.0; 4];
//! assert_eq!(buffer.copy_latest(1, &mut right), 3);
//! assert_eq!(&right[..3], &[-0.1, -0.2, -0.3]);
//! ```

use gpui_kit::{
    App, Bounds, Edges, Element, ElementId, EntityId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, Length, Pixels, Position, Style, Window, px, relative, size,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

struct Inner {
    channels: usize,
    capacity: usize,
    /// Channel-major: channel `c` owns `c * capacity .. (c + 1) * capacity`.
    data: RefCell<Vec<f32>>,
    /// Where the next frame goes.
    head: Cell<usize>,
    /// Frames held, up to `capacity`.
    len: Cell<usize>,
    version: Cell<u64>,
    /// The views [`SampleBuffer::publish`] notifies.
    views: RefCell<Vec<EntityId>>,
}

/// A fixed-capacity ring of the most recent frames of `channels` channels. Cloning shares it.
#[derive(Clone)]
pub struct SampleBuffer(Rc<Inner>);

impl std::fmt::Debug for SampleBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SampleBuffer")
            .field("channels", &self.0.channels)
            .field("capacity", &self.0.capacity)
            .field("len", &self.0.len.get())
            .field("version", &self.0.version.get())
            .finish()
    }
}

impl SampleBuffer {
    /// A buffer of `capacity` frames (at least 1) of `channels` channels (1 to 16). Its storage
    /// is allocated here, once.
    pub fn new(channels: usize, capacity: usize) -> Self {
        debug_assert!(
            (1..=16).contains(&channels) && capacity > 0,
            "SampleBuffer::new({channels}, {capacity})"
        );
        let channels = channels.clamp(1, 16);
        let capacity = capacity.max(1);
        Self(Rc::new(Inner {
            channels,
            capacity,
            data: RefCell::new(vec![0.0; channels * capacity]),
            head: Cell::new(0),
            len: Cell::new(0),
            version: Cell::new(0),
            views: RefCell::new(Vec::new()),
        }))
    }

    pub fn channels(&self) -> usize {
        self.0.channels
    }

    pub fn capacity(&self) -> usize {
        self.0.capacity
    }

    /// Frames held (at most [`SampleBuffer::capacity`]).
    pub fn len(&self) -> usize {
        self.0.len.get()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Changes with every write, so a reader can tell new data from a repaint.
    pub fn version(&self) -> u64 {
        self.0.version.get()
    }

    /// Append interleaved frames (`channels` samples each; a trailing partial frame is
    /// ignored). When more frames arrive than the buffer holds, the oldest are dropped.
    pub fn push_interleaved(&self, samples: &[f32]) {
        let inner = &*self.0;
        let Ok(mut data) = inner.data.try_borrow_mut() else {
            debug_assert!(false, "SampleBuffer written while it is being read");
            return;
        };
        let (channels, capacity) = (inner.channels, inner.capacity);
        let frames = samples.len() / channels;
        if frames == 0 {
            return;
        }
        let skip = frames.saturating_sub(capacity);
        let mut head = inner.head.get();
        for frame in samples.chunks_exact(channels).skip(skip) {
            for (channel, sample) in frame.iter().enumerate() {
                if let Some(slot) = data.get_mut(channel * capacity + head) {
                    *slot = *sample;
                }
            }
            head += 1;
            if head == capacity {
                head = 0;
            }
        }
        inner.head.set(head);
        inner
            .len
            .set((inner.len.get() + frames - skip).min(capacity));
        inner.version.set(inner.version.get().wrapping_add(1));
    }

    /// Replace the contents with `samples` (interleaved): a spectrum's magnitude bins, or a
    /// scope frame the host has already windowed.
    pub fn replace(&self, samples: &[f32]) {
        self.0.head.set(0);
        self.0.len.set(0);
        self.push_interleaved(samples);
        // An empty frame is still a write.
        if samples.len() < self.0.channels {
            self.0.version.set(self.0.version.get().wrapping_add(1));
        }
    }

    /// Drop every frame.
    pub fn clear(&self) {
        self.replace(&[]);
    }

    /// Copy channel `channel`'s newest `n = min(len, out.len())` samples into `out[..n]`, oldest
    /// first, and return `n` (0 for a channel the buffer does not have).
    pub fn copy_latest(&self, channel: usize, out: &mut [f32]) -> usize {
        let inner = &*self.0;
        if channel >= inner.channels {
            return 0;
        }
        let Ok(data) = inner.data.try_borrow() else {
            return 0;
        };
        let capacity = inner.capacity;
        let Some(ring) = data.get(channel * capacity..(channel + 1) * capacity) else {
            return 0;
        };
        let n = inner.len.get().min(out.len());
        let head = inner.head.get();
        // The newest `n` samples end just before `head`, wrapping at the end of the ring.
        let start = (head + capacity - n) % capacity;
        let (first, second) = if start + n <= capacity {
            (ring.get(start..start + n).unwrap_or(&[]), &[][..])
        } else {
            (
                ring.get(start..).unwrap_or(&[]),
                ring.get(..start + n - capacity).unwrap_or(&[]),
            )
        };
        let (a, b) = out.split_at_mut(first.len().min(n));
        a.copy_from_slice(first);
        if let Some(b) = b.get_mut(..second.len()) {
            b.copy_from_slice(second);
        }
        n
    }

    /// Repaint every view that shows this buffer, and nothing else. Call once per block.
    pub fn publish(&self, cx: &mut App) {
        let Ok(views) = self.0.views.try_borrow() else {
            return;
        };
        for view in views.iter() {
            cx.notify(*view);
        }
    }

    /// Views attached to the buffer (for tests and diagnostics).
    pub fn viewers(&self) -> usize {
        self.0.views.try_borrow().map_or(0, |views| views.len())
    }

    pub(crate) fn attach(&self, view: EntityId) {
        if let Ok(mut views) = self.0.views.try_borrow_mut()
            && !views.contains(&view)
        {
            views.push(view);
        }
    }

    pub(crate) fn detach(&self, view: EntityId) {
        if let Ok(mut views) = self.0.views.try_borrow_mut() {
            views.retain(|v| *v != view);
        }
    }

    /// Whether two handles share one buffer.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Repaint another view from inside a `Context` (`Context::notify` notifies only itself).
pub(crate) fn notify_view(cx: &mut App, view: EntityId) {
    cx.notify(view);
}

/// An element that fills its parent (absolutely positioned) and runs `paint` with its bounds.
/// The closure lives inline in the element: building one costs no allocation of its own.
pub(crate) struct Painter<F>(Option<F>);

impl<F> Painter<F> {
    pub(crate) fn new(paint: F) -> Self {
        Self(Some(paint))
    }
}

impl<F: FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static> IntoElement for Painter<F> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<F: FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static> Element for Painter<F> {
    type RequestLayoutState = ();
    type PrepaintState = ();
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            inset: Edges::all(Length::from(px(0.))),
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(paint) = self.0.take() {
            paint(bounds, window, cx);
        }
    }
}

/// A one-value-per-column trace as vertical runs: column `c` spans from the previous column's
/// `y` to its own, so the trace has no gaps; a non-finite value breaks it. `emit(column, top,
/// height)` gets heights of at least one pixel.
pub(crate) fn line_runs(
    values: &[f32],
    y: impl Fn(f32) -> f32,
    mut emit: impl FnMut(usize, f32, f32),
) {
    let mut prev: Option<f32> = None;
    for (column, value) in values.iter().enumerate() {
        if !value.is_finite() {
            prev = None;
            continue;
        }
        let at = y(*value);
        let (top, bottom) = match prev {
            Some(p) => (p.min(at), p.max(at)),
            None => (at, at),
        };
        emit(column, top, (bottom - top).max(1.));
        prev = Some(at);
    }
}

#[cfg(test)]
mod tests {
    use super::SampleBuffer;

    #[test]
    fn line_runs_join_columns_and_break_at_gaps() {
        let mut runs = Vec::new();
        super::line_runs(
            &[0., 4., f32::NAN, 2., 2.],
            |v| v * 10.,
            |c, t, h| runs.push((c, t, h)),
        );
        assert_eq!(
            runs,
            [(0, 0., 1.), (1, 0., 40.), (3, 20., 1.), (4, 20., 1.)]
        );
    }

    fn latest(buffer: &SampleBuffer, channel: usize, n: usize) -> Vec<f32> {
        let mut out = vec![f32::NAN; n];
        let got = buffer.copy_latest(channel, &mut out);
        out.truncate(got);
        out
    }

    #[test]
    fn frames_wrap_and_the_newest_are_kept() {
        let b = SampleBuffer::new(1, 4);
        assert!(b.is_empty());
        b.push_interleaved(&[1., 2., 3.]);
        assert_eq!(latest(&b, 0, 8), [1., 2., 3.]);
        b.push_interleaved(&[4., 5., 6.]);
        assert_eq!(b.len(), 4);
        assert_eq!(latest(&b, 0, 8), [3., 4., 5., 6.]);
        assert_eq!(latest(&b, 0, 2), [5., 6.]);
        // More frames than fit: only the newest four land.
        b.push_interleaved(&[7., 8., 9., 10., 11., 12.]);
        assert_eq!(latest(&b, 0, 4), [9., 10., 11., 12.]);
    }

    #[test]
    fn interleaved_channels_stay_aligned() {
        let b = SampleBuffer::new(2, 3);
        b.push_interleaved(&[1., -1., 2., -2., 3., -3., 4., -4., 9.]);
        assert_eq!(latest(&b, 0, 3), [2., 3., 4.]);
        assert_eq!(latest(&b, 1, 3), [-2., -3., -4.]);
        assert_eq!(latest(&b, 2, 3), Vec::<f32>::new(), "no third channel");
    }

    #[test]
    fn replace_and_clear_bump_the_version() {
        let b = SampleBuffer::new(1, 4);
        let v0 = b.version();
        b.replace(&[1., 2.]);
        assert_eq!(latest(&b, 0, 4), [1., 2.]);
        assert!(b.version() > v0);
        let v1 = b.version();
        b.clear();
        assert!(b.is_empty());
        assert!(b.version() > v1);
        // An empty push is not a write.
        let v2 = b.version();
        b.push_interleaved(&[]);
        assert_eq!(b.version(), v2);
    }
}
