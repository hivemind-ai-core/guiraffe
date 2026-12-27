# Extending the bases: TracksView, DopeSheet, TimeRuler

GUIraffe owns the extendable bases ([building blocks](../design/building-blocks.md)):
`TracksView` for scheduling and sequencing, `DopeSheet` for any animation editor, and
`TimeRuler` rows for their time headers. An app builds its domain editor on their hooks and
keeps its domain behaviour (what a clip means, how a key looks, what trim-under does) in its
own code. Every hook costs nothing while unset; set ones are gated for frame allocations in
`bench/tests/timeline_hooks.rs`.

## A sequencer arrangement on TracksView

| Need | Hook |
|---|---|
| Clip content (notes, a waveform thumbnail, the clip name) | `set_clip_painter(Rc<dyn ClipPainter>)`: paints inside each visible clip |
| Per-row background (automation lanes, a waveform underlay, a muted tint) | `set_lane_painter(Rc<dyn LanePainter>)`: paints each visible row behind its clips, over the grid |
| Editing inside a clip (draw notes in a clip) | `set_clip_content_handler(Rc<dyn ClipContentHandler>)`: first refusal on presses and hover inside clips ([guide](tracks-clip-content.md)) |
| Handles (fade-in and fade-out corners, a gain line, a repeat edge) | `set_clip_zones(Rc<dyn ClipZones>)` |
| Clicks never nudge clips | the theme's `drag_slop` (4 px), or `set_drag_slop(Some(px))` per view |
| Wider or narrower trim edges | `set_edge_grab(px, cx)` (default `EDGE_GRAB`, 6 px) |
| Drop over clips and trim under | `set_overlap_policy(OverlapPolicy::Allow, cx)` |
| Live content over the rows (a loop region being recorded, a level per lane) | `add_live_layer(layer, cx)`: a [live layer](live-blocks.md) whose frame has the `axis()`, the visible `lanes()` and the `x(time)` |
| Rows with their own clocks (launched clips, free-running loops) | `set_row_playheads([(track, cell), ..], cx)` |
| A ruler stack | `set_time_rulers(vec![sections, loop_row, bars], cx)` (see below) |
| Anything else over the rows (a marquee of the app's own, loop shading, cue markers) | compose with `Decorate`/`Layers` over the view, placed with `body_bounds`, `row_bounds`, `clip_bounds`, `hit_test` and `transform()` |

**Zones.** `ClipZones::zone_at(&ZoneQuery, local)` answers a hit test in clip space (from
the clip's top-left corner; `ZoneQuery::size` is the painted size) with a `ClipZone { kind,
cursor, target }`. Keep it a few rectangle compares: it runs on every hover move. The `cursor` is a
`guiraffe_core::cursor::Cursor`: a `CursorStyle`, a `BuiltinCursor` such as `Loop`, or your own
`CustomCursor` (build it once and clone it; a clone is one reference count), all with `.into()`. Zones beat
the view's move and trim and a content handler; a row's bottom resize edge keeps priority.
`ZoneTarget::Host` sends the gesture to `ClipZones::step` (press, then every later step,
positions clip-local), with no selection or bus action from the view: edit through your own
store actions, one undo group per gesture. `ZoneTarget::Move` and `Trim(edge)` use the view's
own move or trim (a repeat edge can be a `Trim(Edge::End)` zone the full clip height). The
hovered zone is `hovered_zone()`; moving within one zone costs nothing (no render, no
allocation), crossing into another renders the TracksView once for its cursor, never an
ancestor.

```rust
struct Fades;
impl ClipZones for Fades {
    fn zone_at(&self, clip: &ZoneQuery<'_>, p: Point<Pixels>) -> Option<ClipZone> {
        let corner = px(8.);
        let kind = if p.y > corner { return None }
            else if p.x < corner { FADE_IN }
            else if p.x > clip.size.width - corner { FADE_OUT }
            else { GAIN };
        Some(ClipZone { kind, cursor: CursorStyle::ResizeUpDown.into(), target: ZoneTarget::Host })
    }
    fn step(&self, zone: &ClipZone, at: &ClipPointer, step: &GestureStep<()>, _: &mut Window, cx: &mut App) {
        // Begin: begin_undo_group; Update: write the fade length from at.time; End: end group.
    }
}
view.update(cx, |v, cx| v.set_clip_zones(Some(Rc::new(Fades)), cx));
```

**Overlap (trim under).** Under `OverlapPolicy::Allow`, moves, trims and cross-track or
multi-clip transfers run over other clips instead of clamping or being refused (locks, the
drop filter, the time floor and the track range still refuse). While dragging,
`overlap_preview()` lists each `Overlap { clip, track, span, under, overlapped }` (a reused
buffer): draw the covered parts in your overlay. The release applies nothing when anything is
covered: it emits `TracksEvent::OverlapEdit { action, overlaps, source }`, the same overlaps
the preview showed. Trim the clips underneath (`TrimClip`, or remove a covered clip), then
apply `action` with `perform` or the bus; it now fits. A release that covers nothing applies
as usual. The view never edits the clips underneath.

## An animation dope sheet on DopeSheet

| Need | Hook |
|---|---|
| Custom key shapes (a keyframe type, a breakdown, a held key) | `set_key_painter(Rc<dyn DopeKeyPainter>)`: each visible key with its centre, radius, shape, hold end, ink and state; return `false` for the sheet's own shape |
| Per-row content behind keys (an audio strip, a state band) | `set_row_painter(Rc<dyn DopeRowPainter>)`: given a `PaintContext`; keep it cheap |
| Live per-row content (a meter, a mini-plot that updates alone) | `set_row_overlay(DopeRowSlot)`: an element per visible row, as its own view |
| Header controls (mute, solo, lock, colour) | `set_row_header(width, DopeRowSlot)` |
| Your own items' interaction (drag a clip of keys, a range) | `set_content_handler(Rc<dyn DopeContentHandler>)`: first refusal on presses over rows, with `DopeHit` |
| Geometry for overlays | `row_rect`, `HitTest::hit`, `transform()` |
| Expanded curve lanes that match playback (your own easing, the plug's units and range) | `set_curve_lane(channel, Some(CurveLane))` or `set_default_curve_lane(CurveLane)`: `segments: Rc<dyn SegmentCurve>`, `axis: Rc<dyn ValueAxis>` (mapping plus label formatter), `range: (lo, hi)` |

A `SegmentCurve` returns a segment's value at a time (`value(a, b, t)`, with `a.interp` as
the mode) and how many samples to draw it with; fall back to `BuiltinEase` for the modes you
don't override. The lane samples it into a cached polyline when the keys or the spec change,
never per frame, and its hit tests and drag previews go through it too. Without an axis the
lane labels values in the channel's `NumberFormat` (or the sheet's `ValueFormatter`). The
same evaluator works on a standalone `CurveView` (`set_segment_curve`).

A key painter turns off the sheet's batched and strip fast paths (each key goes through the
painter), so keep it to a few path or quad calls per key. Hit testing stays the sheet's (keys
grab within the standard radius); a different hit shape belongs in a content handler.

## A ruler stack on TimeRuler

A track view's header is several rows on one time viewport, each with only its own content:

```rust
let store = ruler_store(model, RulerHistory::Host, cx);
let playhead = LiveCell::new(0.0, cx); // the transport writes it
let rows = [RulerStyle::SECTIONS, RulerStyle::LOOP, RulerStyle::BARS].map(|style| {
    let row = TimeRuler::new(store.clone(), axis, cx);
    row.update(cx, |r, cx| {
        r.set_style(style, cx);
        r.set_playhead_cell(playhead.clone(), cx);
    });
    row
});
tracks.update(cx, |v, cx| v.set_time_rulers(rows.to_vec(), cx));
```

`RulerStyle` layers: `ticks`, `numbers`, `playhead`, `seek`, `loop_range`, `time_selection`
and `locators` (`Hidden`, `Markers`, `Sections`), plus `height`; gestures follow the layers.
The sections row shows section blocks (drag to move a section start, double-click and
right-click as `LocatorEvent`s, click to jump), the loop row the loop range above the time
selection (`TimeSelectionEvent`), the bars row numbers and the playhead. Rows share one
transform: `TracksView` passes its axis to each, or call `set_transform` with your
`Viewport`'s. The playhead is a render-only `LiveCell` overlay: playback writes the cell and
no ruler row renders.

## One playhead for every editor

`TracksView`, `DopeSheet`, `DopeCurves`, `WaveformView` and `TimeRuler` each read their playhead
from a live cell. Make one, give it to all of them, and let the transport write it from its own
thread:

```rust
let playhead = LiveCell::new(0.0, cx);
tracks.update(cx, |v, cx| v.set_playhead_cell(playhead.clone(), cx));
sheet.update(cx, |v, cx| v.set_playhead_cell(playhead.clone(), cx));   // `DopeCurves::for_sheet` shares it
playhead.set(position);                                                // per block or per frame
```

A write repaints the playhead line in each editor and nothing else: no row, clip, lane, key or
header is rendered or painted (`crates/timeline/tests/live_playhead.rs`,
`bench/tests/playhead_tick.rs`). The line stays above the clips. Without a cell of yours each
editor has one of its own, `playhead_cell()`.

- **Seeking.** `TracksAction::Seek`, a ruler click and `SetPlayhead` through the store all move
  the cell, and `playhead()` and the control protocol report the live position. Listen to the
  editor's seek event to move your transport. Playback does not write the store, so it costs no
  undo step, and an undo never moves the playhead.
  Every seek moves the playhead, also one to the time of the last seek: `SetPlayhead(0.0)`
  rewinds after a playback that began at 0. Editors on one store and one cell write it once.
- **Following.** `Follow::Page` and `Follow::Center` (`set_follow_playhead` on the sheet) act on
  the live position. The page turns when the playhead leaves the view, and only that frame
  renders the editor; `Center` moves the view, so it renders on every tick. While the playhead
  rests the user can scroll anywhere.
- **`WaveformView`** counts sample frames: its cell is a `LiveCell<Option<u64>>`, `None` for no
  playhead. A click moves it and emits `WaveformEvent::Seek`.
- **Rows with their own clocks.** `TracksView::set_row_playheads([(track, cell), ..], cx)` draws a
  line across each of those rows at its own cell's time.
