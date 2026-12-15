//! Small previews for browser rows and clip lists: [`WaveformThumbnail`] draws an audio
//! file's peaks, [`NoteThumbnail`] a MIDI clip's notes. Both are stateless components that
//! paint in one canvas without allocating, so a virtualised list can show one per row.
//!
//! ```
//! use guiraffe_timeline::{NoteThumbnail, ThumbNote, WaveformThumbnail};
//!
//! let audio = WaveformThumbnail::new(vec![(-0.5, 0.6), (-0.2, 0.3), (-0.9, 0.8)]);
//! let midi = NoteThumbnail::new(vec![
//!     ThumbNote { start: 0.0, len: 1.0, pitch: 60 },
//!     ThumbNote { start: 1.0, len: 0.5, pitch: 64 },
//! ]);
//! # let _ = (audio, midi);
//! ```

use std::{ops::Range, sync::Arc};

use guiraffe_gpui::{
    App, Bounds, IntoElement, ParentElement, Refineable, RenderOnce, StyleRefinement, Styled,
    Window, canvas, div, fill, point, px, size,
};
use guiraffe_core::{ColorName, GuiraffeTheme, readable_shade};

/// Default thumbnail size, in pixels; style the component to change it.
const WIDTH: f32 = 64.0;
const HEIGHT: f32 = 20.0;
/// Ink contrast against the body surface (WCAG 1.4.11 for graphics).
const INK_CONTRAST: f32 = 3.0;

/// `(min, max)` per column for `columns` columns from any number of `(min, max)` peak
/// pairs (each in -1..=1, clamped). A column spanning several peaks takes their extremes; with
/// fewer peaks than columns each peak covers several columns. Allocates nothing.
pub fn waveform_columns(
    peaks: &[(f32, f32)],
    columns: usize,
) -> impl Iterator<Item = (f32, f32)> + '_ {
    let n = peaks.len();
    (0..if n == 0 { 0 } else { columns }).map(move |column| {
        let start = (column * n / columns).min(n - 1);
        let end = ((column + 1) * n / columns).clamp(start + 1, n);
        peaks.get(start..end).unwrap_or_default().iter().fold(
            (1.0_f32, -1.0_f32),
            |(lo, hi), &(min, max)| {
                let (min, max) = (min.min(max), max.max(min));
                (lo.min(min.clamp(-1.0, 1.0)), hi.max(max.clamp(-1.0, 1.0)))
            },
        )
    })
}

/// One note of a [`NoteThumbnail`]: start and length in any time unit, and a MIDI pitch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThumbNote {
    pub start: f64,
    pub len: f64,
    pub pitch: u8,
}

/// The time span and pitch range that frame `notes`, or `None` when there are none.
pub fn note_frame(notes: &[ThumbNote]) -> Option<(Range<f64>, Range<u8>)> {
    let first = notes.first()?;
    let mut span = first.start..first.start + first.len.max(0.0);
    let mut pitches = first.pitch..first.pitch;
    for note in notes {
        span.start = span.start.min(note.start);
        span.end = span.end.max(note.start + note.len.max(0.0));
        pitches.start = pitches.start.min(note.pitch);
        pitches.end = pitches.end.max(note.pitch);
    }
    Some((span, pitches))
}

/// Each note's rectangle `(x, y, width, height)` in a `width` × `height` box: time runs over
/// `span`, pitches `pitches` (inclusive, highest at the top) share the height. Notes are at
/// least a pixel wide and tall. Allocates nothing.
pub fn note_rects(
    notes: &[ThumbNote],
    span: Range<f64>,
    pitches: Range<u8>,
    width: f32,
    height: f32,
) -> impl Iterator<Item = (f32, f32, f32, f32)> + '_ {
    let length = (span.end - span.start).max(f64::EPSILON);
    let rows = f32::from(pitches.end.saturating_sub(pitches.start)) + 1.0;
    let row = height / rows;
    notes.iter().map(move |note| {
        let x = ((note.start - span.start) / length) as f32 * width;
        let w = (note.len.max(0.0) / length) as f32 * width;
        let pitch = note
            .pitch
            .clamp(pitches.start, pitches.end.max(pitches.start));
        let y = f32::from(pitches.end.saturating_sub(pitch)) * row;
        (x.clamp(0.0, width), y, w.max(1.0), row.max(1.0))
    })
}

/// The ink colour: the given family (else primary), readable on the body surface.
fn ink(color: Option<ColorName>, cx: &App) -> guiraffe_gpui::Hsla {
    let theme = GuiraffeTheme::global(cx);
    let preferred = theme.resolve_ctx().filled_shade();
    let color = color.unwrap_or(theme.primary);
    readable_shade(color, preferred, theme.surfaces().body, INK_CONTRAST).to_hsla()
}

/// An audio file's peaks drawn as a centred waveform, one column per pixel.
#[derive(IntoElement)]
pub struct WaveformThumbnail {
    peaks: Arc<[(f32, f32)]>,
    color: Option<ColorName>,
    style: StyleRefinement,
}

impl WaveformThumbnail {
    /// `peaks` are `(min, max)` pairs in -1..=1, any count; they are fitted to the width.
    pub fn new(peaks: impl Into<Arc<[(f32, f32)]>>) -> Self {
        Self {
            peaks: peaks.into(),
            color: None,
            style: StyleRefinement::default(),
        }
    }

    /// The ink's colour family (primary by default); a readable shade is chosen.
    pub fn color(mut self, color: ColorName) -> Self {
        self.color = Some(color);
        self
    }
}

impl Styled for WaveformThumbnail {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for WaveformThumbnail {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ink = ink(self.color, cx);
        let peaks = self.peaks;
        let mut root = div().flex_none().w(px(WIDTH)).h(px(HEIGHT)).child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<guiraffe_gpui::Pixels>, _, window, _| {
                    let width = f32::from(bounds.size.width).floor().max(0.0) as usize;
                    let half = f32::from(bounds.size.height) / 2.0;
                    let mid = bounds.origin.y + px(half);
                    for (column, (min, max)) in waveform_columns(&peaks, width).enumerate() {
                        let top = mid - px(max * half);
                        let tall = px(((max - min) * half).max(1.0));
                        let x = bounds.origin.x + px(column as f32);
                        window
                            .paint_quad(fill(Bounds::new(point(x, top), size(px(1.0), tall)), ink));
                    }
                },
            )
            .size_full(),
        );
        root.style().refine(&self.style);
        root
    }
}

/// A MIDI clip's notes as a miniature piano roll, fitted to the box.
#[derive(IntoElement)]
pub struct NoteThumbnail {
    notes: Arc<[ThumbNote]>,
    span: Option<Range<f64>>,
    color: Option<ColorName>,
    style: StyleRefinement,
}

impl NoteThumbnail {
    pub fn new(notes: impl Into<Arc<[ThumbNote]>>) -> Self {
        Self {
            notes: notes.into(),
            span: None,
            color: None,
            style: StyleRefinement::default(),
        }
    }

    /// The time span to show (the clip's length), instead of the notes' own extent.
    pub fn span(mut self, span: Range<f64>) -> Self {
        self.span = (span.end > span.start).then_some(span);
        self
    }

    /// The ink's colour family (primary by default); a readable shade is chosen.
    pub fn color(mut self, color: ColorName) -> Self {
        self.color = Some(color);
        self
    }
}

impl Styled for NoteThumbnail {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for NoteThumbnail {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ink = ink(self.color, cx);
        let frame = note_frame(&self.notes)
            .map(|(span, pitches)| (self.span.clone().unwrap_or(span), pitches));
        let notes = self.notes;
        let mut root = div().flex_none().w(px(WIDTH)).h(px(HEIGHT)).child(
            canvas(
                |_, _, _| (),
                move |bounds: Bounds<guiraffe_gpui::Pixels>, _, window, _| {
                    let Some((span, pitches)) = frame.clone() else {
                        return;
                    };
                    let (width, height) =
                        (f32::from(bounds.size.width), f32::from(bounds.size.height));
                    for (x, y, w, h) in note_rects(&notes, span, pitches, width, height) {
                        let origin = bounds.origin + point(px(x), px(y));
                        window.paint_quad(fill(Bounds::new(origin, size(px(w), px(h))), ink));
                    }
                },
            )
            .size_full(),
        );
        root.style().refine(&self.style);
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_take_the_extremes_of_the_peaks_they_cover() {
        let peaks = [(-0.1, 0.2), (-0.8, 0.1), (0.0, 0.5), (-0.3, 0.9)];
        let two: Vec<_> = waveform_columns(&peaks, 2).collect();
        assert_eq!(two, [(-0.8, 0.2), (-0.3, 0.9)]);
        // More columns than peaks: each peak covers whole columns, nothing is skipped.
        let eight: Vec<_> = waveform_columns(&peaks, 8).collect();
        assert_eq!(eight.len(), 8);
        assert_eq!(eight[0], peaks[0]);
        assert_eq!(eight[7], peaks[3]);
        assert_eq!(waveform_columns(&[], 8).count(), 0);
        assert_eq!(waveform_columns(&peaks, 0).count(), 0);
    }

    #[test]
    fn columns_clamp_and_order_bad_peaks() {
        let wild = [(2.0, -3.0)];
        assert_eq!(
            waveform_columns(&wild, 1).collect::<Vec<_>>(),
            [(-1.0, 1.0)]
        );
    }

    #[test]
    fn notes_fill_the_box_highest_pitch_on_top() {
        let notes = [
            ThumbNote {
                start: 0.0,
                len: 1.0,
                pitch: 60,
            },
            ThumbNote {
                start: 1.0,
                len: 1.0,
                pitch: 63,
            },
        ];
        let (span, pitches) = note_frame(&notes).expect("notes");
        assert_eq!((span.clone(), pitches.clone()), (0.0..2.0, 60..63));
        let rects: Vec<_> = note_rects(&notes, span, pitches, 100.0, 40.0).collect();
        // Four pitch rows of 10 px: 63 at the top, 60 at the bottom.
        assert_eq!(rects, [(0.0, 30.0, 50.0, 10.0), (50.0, 0.0, 50.0, 10.0)]);
        assert_eq!(note_frame(&[]), None);
    }

    #[test]
    fn tiny_notes_stay_visible_and_a_single_pitch_fills_the_height() {
        let notes = [ThumbNote {
            start: 5.0,
            len: 0.0,
            pitch: 40,
        }];
        let rects: Vec<_> = note_rects(&notes, 0.0..10.0, 40..40, 100.0, 20.0).collect();
        assert_eq!(rects, [(50.0, 0.0, 1.0, 20.0)]);
    }
}
