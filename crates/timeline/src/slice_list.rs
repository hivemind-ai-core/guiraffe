//! [`SliceList`]: the slices the slice markers of a [`WaveformMarkers`] cut the region into,
//! one row each (colour, name, start and end), kept in step with the markers by
//! [`SliceList::set_markers`]. Clicking a row or pressing Enter emits
//! [`SliceListEvent::Activated`] so the host can select, audition or zoom to the slice;
//! names and colours are the host's ([`SliceList::set_label`]).

use std::ops::Range;

use guiraffe_core::{ColorName, GuiraffeTheme, protocol::Source};
use guiraffe_gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, MouseButton, Render,
    SharedString, TestSupportExt, Window, div, prelude::*, px,
};

use crate::{
    TimeFormat,
    plot::Ink,
    waveform::{MarkerId, Slice, WaveformMarkers},
};

/// Colours new slices cycle through.
const CYCLE: [ColorName; 6] = [
    ColorName::Blue,
    ColorName::Teal,
    ColorName::Lime,
    ColorName::Orange,
    ColorName::Grape,
    ColorName::Cyan,
];

/// One row: the slice and its label.
#[derive(Debug, Clone, PartialEq)]
pub struct SliceRow {
    pub slice: Slice,
    pub name: SharedString,
    pub color: ColorName,
}

/// What the user did in the list.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SliceListEvent {
    /// A row was clicked or Enter pressed on it.
    Activated {
        index: usize,
        range: Range<u64>,
        start_marker: Option<MarkerId>,
        source: Source,
    },
}

/// The slice list. See the [module docs](self).
pub struct SliceList {
    rows: Vec<SliceRow>,
    selected: Option<usize>,
    sample_rate: f64,
    focus: FocusHandle,
}

impl EventEmitter<SliceListEvent> for SliceList {}

impl Focusable for SliceList {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Rebuild rows for `slices`, keeping the name and colour of each slice whose start marker
/// is unchanged; new slices are named "Slice n" and take the next cycle colour.
pub fn sync_rows(old: &[SliceRow], slices: Vec<Slice>) -> Vec<SliceRow> {
    slices
        .into_iter()
        .enumerate()
        .map(|(i, slice)| {
            match old
                .iter()
                .find(|r| r.slice.start_marker == slice.start_marker)
            {
                Some(r) => SliceRow {
                    slice,
                    name: r.name.clone(),
                    color: r.color,
                },
                None => SliceRow {
                    name: format!("Slice {}", i + 1).into(),
                    color: CYCLE[i % CYCLE.len()],
                    slice,
                },
            }
        })
        .collect()
}

impl SliceList {
    /// An empty list; times read in seconds at `sample_rate` (frames when not positive).
    pub fn new(sample_rate: f64, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            rows: Vec::new(),
            selected: None,
            sample_rate,
            focus: cx.focus_handle(),
        })
    }

    /// Follow the markers: the rows become `markers.slices(frames)`.
    pub fn set_markers(&mut self, markers: &WaveformMarkers, frames: u64, cx: &mut Context<Self>) {
        let rows = sync_rows(&self.rows, markers.slices(frames));
        if rows != self.rows {
            self.rows = rows;
            if self.selected.is_some_and(|i| i >= self.rows.len()) {
                self.selected = None;
            }
            cx.notify();
        }
    }

    /// Name and colour the slice that starts at `start_marker` (`None`: the first slice).
    pub fn set_label(
        &mut self,
        start_marker: Option<MarkerId>,
        name: impl Into<SharedString>,
        color: ColorName,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(row) = self
            .rows
            .iter_mut()
            .find(|r| r.slice.start_marker == start_marker)
        else {
            return false;
        };
        row.name = name.into();
        row.color = color;
        cx.notify();
        true
    }

    pub fn rows(&self) -> &[SliceRow] {
        &self.rows
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Highlight a row silently (no event).
    pub fn set_selected(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let index = index.filter(|i| *i < self.rows.len());
        if self.selected != index {
            self.selected = index;
            cx.notify();
        }
    }

    fn activate(&mut self, index: usize, source: Source, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let event = SliceListEvent::Activated {
            index,
            range: row.slice.range.clone(),
            start_marker: row.slice.start_marker,
            source,
        };
        self.selected = Some(index);
        cx.notify();
        cx.emit(event);
    }

    fn time(&self, frame: u64) -> SharedString {
        if self.sample_rate > 0.0 && self.sample_rate.is_finite() {
            crate::axis::label(frame as f64 / self.sample_rate, TimeFormat::Seconds).into()
        } else {
            frame.to_string().into()
        }
    }
}

impl Render for SliceList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = GuiraffeTheme::global(cx).clone();
        let body = theme.surfaces().body;
        // The accent tint with an accent edge keeps the text and swatch readable.
        let selection = crate::SelectionStyle::themed(&theme);
        let hover = theme.surfaces().hover.to_hsla();
        let dimmed = theme.surfaces().dimmed.to_hsla();
        let rows = self.rows.iter().enumerate().map(|(i, row)| {
            let swatch = Ink::Color(row.color).resolve(&theme, body).to_hsla();
            let label = format!(
                "{} {}–{}",
                row.name,
                self.time(row.slice.range.start),
                self.time(row.slice.range.end)
            );
            div()
                .id(("slice-row", i))
                .debug_selector(move || format!("slice-row-{i}"))
                .role(guiraffe_gpui::Role::ListItem)
                .aria_label(label)
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(6.))
                .h(px(22.))
                .border_l_2()
                .border_color(guiraffe_gpui::transparent_black())
                .when(self.selected == Some(i), |el| {
                    el.bg(selection.fill).border_color(selection.border)
                })
                .hover(move |s| s.bg(hover))
                .child(div().flex_none().size(px(10.)).rounded(px(2.)).bg(swatch))
                .child(div().flex_1().truncate().child(row.name.clone()))
                .child(div().flex_none().text_color(dimmed).child(format!(
                    "{} – {}",
                    self.time(row.slice.range.start),
                    self.time(row.slice.range.end)
                )))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |v, _, window, cx| {
                        v.focus.focus(window, cx);
                        v.activate(i, Source::Pointer, cx);
                    }),
                )
        });
        div()
            .id("slice-list")
            .test_support()
            .debug_selector(|| "slice-list".into())
            .role(guiraffe_gpui::Role::List)
            .aria_label("Slices")
            .track_focus(&self.focus.clone().tab_stop(true))
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .bg(body.to_hsla())
            .text_color(theme.surfaces().text.to_hsla())
            .text_size(px(12.))
            .children(rows)
            .on_key_down(cx.listener(|v, e: &guiraffe_gpui::KeyDownEvent, _, cx| {
                let n = v.rows.len();
                if n == 0 || e.keystroke.modifiers != Default::default() {
                    return;
                }
                match e.keystroke.key.as_str() {
                    "up" => v.selected = Some(v.selected.map_or(n - 1, |i| i.saturating_sub(1))),
                    "down" => v.selected = Some(v.selected.map_or(0, |i| (i + 1).min(n - 1))),
                    "enter" => {
                        if let Some(i) = v.selected {
                            v.activate(i, Source::Keyboard, cx);
                        }
                    }
                    _ => return,
                }
                cx.notify();
                cx.stop_propagation();
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::waveform::{Marker, MarkerKind};

    #[test]
    fn rows_keep_labels_by_start_marker() {
        let mut m = WaveformMarkers::new(vec![
            Marker::new(1, MarkerKind::Slice, 100),
            Marker::new(2, MarkerKind::Slice, 200),
        ]);
        let mut rows = sync_rows(&[], m.slices(300));
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1].name.as_ref(), "Slice 2");
        rows[2].name = "Snare".into();
        rows[2].color = ColorName::Red;
        // Moving a slice marker and adding one keeps the named slice's label.
        m.markers[1].frame = 250;
        m.markers.push(Marker::new(3, MarkerKind::Slice, 50));
        let rows = sync_rows(&rows, m.slices(300));
        assert_eq!(rows.len(), 4);
        let snare = rows
            .iter()
            .find(|r| r.slice.start_marker == Some(MarkerId(2)))
            .expect("slice 2");
        assert_eq!(
            (snare.name.as_ref(), snare.color),
            ("Snare", ColorName::Red)
        );
        assert_eq!(snare.slice.range, 250..300);
    }
}
