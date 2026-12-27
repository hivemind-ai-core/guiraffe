# Editing inside arrangement clips

`TracksView` draws clips and moves and trims them. A DAW also wants to show and edit what is
inside a clip, such as the notes of a MIDI clip. Two hooks do this. A `ClipPainter` draws the
content. A `ClipContentHandler` edits it.

## Paint the content

```rust,ignore
struct Notes(Store<Song>);

impl ClipPainter for Notes {
    fn paint(&self, clip: &ClipPaint<'_>, p: &mut PaintContext<'_>) {
        // clip.bounds is the painted rectangle; clip.axis maps time to x like the ruler.
        for note in self.0.state(p.app()).notes_in(clip.row.id, clip.clip.id) {
            let x = clip.axis.x(clip.clip.start + note.start) as f32;
            // ... paint a quad per note, or shape and paint the clip's name.
        }
    }
}

view.update(cx, |v, cx| v.set_clip_painter(Some(Rc::new(Notes(store.clone()))), cx));
```

The painter runs for visible clips of rows below overview density, after the clip background
and before the selection outline. It gets a [`PaintContext`](live-blocks.md#painting-paintcontext), which draws and reads and can change nothing. `p.bounds()` is
`clip.bounds`. A playhead that moves over the clips does not run it.

## Edit the content

```rust,ignore
struct NoteEditor(Store<Song>);

impl ClipContentHandler for NoteEditor {
    fn mouse_down(&self, at: &ClipPointer, e: &MouseDownEvent, _: &mut Window, cx: &mut App) -> bool {
        // Refuse Shift/Ctrl clicks so multi-selection keeps working.
        if e.modifiers.shift || e.modifiers.control {
            return false;
        }
        match self.note_at(at, cx) {
            Some(note) => { self.0.dispatch(StartNoteDrag(note, at.time), cx); true }
            // Empty space inside the clip: let the view move the clip.
            None => false,
        }
    }
    fn mouse_move(&self, at: &ClipPointer, _: &MouseMoveEvent, _: &mut Window, cx: &mut App) -> bool {
        self.0.dispatch(DragNoteTo(at.time), cx);
        true
    }
    fn mouse_up(&self, _: &ClipPointer, _: &MouseUpEvent, _: &mut Window, cx: &mut App) -> bool {
        self.0.dispatch(EndNoteDrag, cx);
        true
    }
}

view.update(cx, |v, cx| v.set_clip_content_handler(Some(Rc::new(NoteEditor(store))), cx));
```

`ClipPointer` names the clip by its stable `ClipRef` (track key and clip id). It also gives the
point relative to the clip's top-left corner, the clip's window rectangle, the time under the
pointer and the axis.

The rules:

- **First refusal.** A press inside a clip's painted body goes to the handler first. Returning
  `true` consumes it. The view then starts no move, trim, selection or marquee and sends no bus
  action. Returning `false` lets the view handle the press as usual.
- **Capture.** After a consumed left press, every move over the body and the release go to the
  handler until the button comes up, even when the pointer leaves the clip or the body. The
  return values no longer matter. `content_captured()` reports the clip while this lasts.
- **Hover.** With no gesture in progress, moves over a clip are offered too. A consumed hover
  clears the view's move/trim cursor.
- **Right press.** A consumed right press suppresses the clip's selection and its
  `TracksEvent::ContextMenu`.
- **Priority.** A row's bottom resize edge (when tracks are resizable) and a clip edge that can
  be trimmed go to the view first. The trim zone is `EDGE_GRAB` (6 px) on each side of an edge,
  capped at a third of the clip's width. Locked clips, a non-editable view or `ResizeEdges::None`
  have no trim zone, so the whole body goes to the handler.
- **Overview rows.** Rows dense enough to be drawn as an overview strip show no content and are
  not offered.
- **Cost.** With no handler set, a pointer move does no extra work.

## Moving clips between tracks and adding clips

`set_cross_track_drag(true, cx)` lets the user drag a clip onto another track. Holding Alt or
Ctrl while dragging copies it instead. Press first, then hold the modifier: a Ctrl press toggles
the selection. Pressing a clip that is part of a multi-selection keeps the selection and drags
all of it: every clip keeps its row offset and its timing relative to the grabbed clip, which
snaps. A dashed ghost per clip previews the drop (all painted in one pass;
`transfer_preview()` lists them).

The drop is one `TracksAction::TransferClips { clips, rows, dt, copy }` and emits one
`TracksEvent::ClipsTransferred { clips, copy, source }`, where each `ClipTransfer` has the
original `from`, the new clip `to` and its `span`. The new clips become the selection. Apply the
same moves or copies to your own document as one undo group and write the tracks back with
`SetTracks` as usual. The drop is all or nothing: if any clip would leave the rows, overlap a
clip, is locked, or is refused by `set_drop_filter` (asked once per clip), nothing happens.
`TracksModel::plan_transfer` runs the same check without changing anything.

Snap to your own targets with `set_snap_targets(SnapTargets)` (clip edges, markers, the
playhead) and `Snap { targets: true, radius_px: 8.0, .. }`: within the reach a target beats the
grid, and the bypass (Shift) turns all snapping off. A dragged group snaps as one, by the
smallest correction that puts any moving clip's start or end on a target. Set the targets
when they change rather than per frame. `drag_snapped()` reports the time and source that won,
so an indicator you draw lines up with the ghost; the drop lands exactly where the ghost was.

A double-click on empty track space emits `TracksEvent::EmptyDoubleClick { track, row, time,
source }`. Add a clip at `time` there in your document. The view does not create clips itself.

## Hit testing in window coordinates

Overlays, drop targets and window-level listeners can ask the view instead of subtracting the
ruler height themselves:

- `hit_test(position, cx)` returns a `TracksHit` with the row, its `TrackId`, the time, the clip
  whose body is under the point and what a left press would grab.
- `body_bounds()`, `row_bounds(row)` and `clip_bounds(clip, cx)` return window rectangles as of
  the last paint.
