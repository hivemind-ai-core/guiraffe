//! GUIraffe timeline: time-based editors on one shared axis.
//!
//! A Rust `ui!` example. Create shared entities before rendering when the host owns their state.
//!
//! ```ignore
//! ui! { div { {TracksView::new(tracks, TimeFormat::Seconds, 10.0, cx)} } }
//! ```

fn document_time_format(
    node: &dyn guiraffe_core::widget_catalog::WidgetNode,
    format: usize,
    fps: usize,
    resolution: usize,
) -> TimeFormat {
    let positive = |i, default| {
        node.prop(i)
            .as_f64()
            .unwrap_or(default)
            .clamp(1., f64::from(u32::MAX)) as u32
    };
    match node.prop(format).as_str() {
        Some("frames") => {
            TimeFormat::Frames(node.prop(fps).as_f64().unwrap_or(30.).clamp(1., 240.))
        }
        Some("days") => TimeFormat::Days,
        Some("musical") => TimeFormat::Musical {
            ticks_per_beat: positive(resolution, 480.),
            beats_per_bar: positive(resolution + 1, 4.),
        },
        _ => TimeFormat::Seconds,
    }
}

pub mod clips;
pub mod curve_view;
pub mod curves;
pub mod dope_sheet;
pub mod edit;
pub mod gantt;
pub mod gantt_view;
mod live_playhead;
mod measure;
pub mod segment_curve;

/// The sub-slice of a time-sorted, non-overlapping slice that intersects the axis view.
/// `start`/`end` give each item's extent; cost is O(log n).
pub(crate) fn visible<'a, T>(
    items: &'a [T],
    axis: &Axis,
    start: impl Fn(&T) -> f64,
    end: impl Fn(&T) -> f64,
) -> &'a [T] {
    let lo = items.partition_point(|i| end(i) < axis.start);
    let hi = items.partition_point(|i| start(i) <= axis.end());
    items.get(lo..hi.max(lo)).unwrap_or(&[])
}
pub mod ruler_layers;
pub mod ruler_model;
pub mod ruler_view;
pub mod scope;
pub mod scrollbar;
pub use scrollbar::{
    RangeScrollbar, ScrollGeometry, ScrollGrip, ScrollOrientation, ScrollPart, ScrollbarState,
    ScrollbarStyle,
};
mod signal;
pub mod spectrum;
pub use ruler_layers::{LocatorLayer, RulerLane, RulerStyle};
pub use ruler_view::{LocatorEvent, LocatorGesture, RulerEvent, TimeRuler, TimeSelectionEvent};
mod thumbnails;
pub mod tracks_model;
pub mod tracks_view;
pub use thumbnails::{
    NoteThumbnail, ThumbNote, WaveformThumbnail, note_frame, note_rects, waveform_columns,
};

// The axis maths lives in `guiraffe_geometry::axis` (#245); imported here for the crate.
pub use clips::{Clip, Edge, Track};
pub use curve_view::{CurveEvent, CurveHit, CurveView};
pub use curves::{Curve, DEFAULT_TENSION, Interp, Key, ease};
pub use dope_sheet::{
    Channel, CurveLane, DopeContentHandler, DopeEvent, DopeHit, DopeKeyPaint, DopeKeyPainter,
    DopeRowPaint, DopeRowPainter, DopeSheet,
};
pub use gantt::{ScheduleError, Scheduled, Task, schedule};
pub use gantt_view::{GanttEvent, GanttView};
use guiraffe_geometry::axis::{self, Axis, TimeFormat, ValueRange};
pub use segment_curve::{
    BuiltinEase, MAX_SEGMENT_SAMPLES, SegmentCurve, TRACE_SPACING_PX, TraceWindow, eval_with,
    trace_into,
};
pub use tracks_view::{
    ClipContentHandler, ClipDrop, ClipPaint, ClipPainter, ClipPointer, ClipZone, ClipZones,
    DropFilter, ExternalDropAt, ExternalDropPreview, GhostStyle, HeaderMode, HeaderRow, LanePaint,
    LanePainter, OverlapPolicy, SelectionStyle, TrackLane, TracksEvent, TracksFrame, TracksHit,
    TracksView, TransferPreview, TrimPreview, ZoneQuery, ZoneTarget,
};

pub use edit::ResizeEdges;
pub use scope::{Scope, ScopeEvent, ScopeLayer, ScopeOptions, Trigger};
pub use spectrum::{
    LiveSpectrumLayer, Spectrum, SpectrumEvent, SpectrumFill, SpectrumLayer, SpectrumOptions,
};

/// Register the keyboard bindings of the editable views (see [`edit::init`]).
pub fn init(cx: &mut guiraffe_gpui::App) {
    if !cx.has_global::<guiraffe_core::Theme>() {
        guiraffe_components::init(cx);
    }
    tracks_view::document::register(cx);
    gantt_view::document::register(cx);
    dope_sheet::document::register(cx);
    bar_view::document::register(cx);
    curve_view::document::register(cx);
    event_view::document::register(cx);
    edit::init(cx);
    event_view::init(cx);
    keys::init(cx);
}

pub mod framing;
pub mod keys;

#[cfg(test)]
mod visible_tests {
    use super::*;

    #[test]
    fn visible_is_the_intersecting_window() {
        let a = Axis::new(10.0, 20.0, 100.0);
        let iv = [
            (0.0, 5.0),
            (8.0, 11.0),
            (12.0, 13.0),
            (19.5, 25.0),
            (30.0, 31.0),
        ];
        let v = visible(&iv, &a, |i| i.0, |i| i.1);
        assert_eq!(v, &iv[1..4]);
        assert!(visible(&iv[..1], &a, |i| i.0, |i| i.1).is_empty());
        let none: [(f64, f64); 0] = [];
        assert!(visible(&none, &a, |i| i.0, |i| i.1).is_empty());
    }
}

pub mod plot;
pub mod plot_handles;
pub use plot::{
    BackgroundBands, FrequencyGrid, GridMarks, Gridlines, Ink, Layer, LivePlacement, Markers,
    Playhead, PlotFrame, PlotSurface, Primitive, Ruler, SelectionBox, VRule, Zebra,
};
pub use plot_handles::{PlotHandle, PlotHandleEvent, PlotHandlesState};

mod locks;
pub use locks::LockStyle;

pub mod dope_model;
pub mod dope_store;
pub use dope_model::{ChannelRow, DopeModel};
pub use dope_sheet::KeyShape;

pub mod bar_view;
pub mod bars;
pub use bar_view::{BarCurveView, BarEvent};
pub use bars::BarCurve;

pub use curves::TangentMode;

pub use curve_view::CurveSeries;

pub mod channels;

pub mod event_layout;
pub mod event_view;
pub use event_layout::{
    EventLink, EventModel, EventModelError, EventTrack, LinkKind, TimelineEvent,
};
pub use event_view::{EventOrientation, EventTimeline, EventTimelineEvent, EventTimelineState};
pub mod dope_curves;
pub mod stroke;
pub use dope_curves::{CurveTool, DopeCurves, DopeCurvesEvent, DopeCurvesHit};
use guiraffe_core::widget_specs::timeline as widget_specs;

pub mod slice_list;
pub mod waveform;
pub mod waveform_view;
pub use slice_list::{SliceList, SliceListEvent, SliceRow};
pub use waveform::{
    Fade, FadeCurve, FadeEdge, FadeHandle, FadeShape, Marker, MarkerId, MarkerKind, Peak,
    PeakLevel, WAVEFORM_SNAP, WaveformMarkers, WaveformPeaks,
};
pub use waveform_view::{WaveHit, WaveformEvent, WaveformView};
