# Musical timelines and loop editing

Use `TimeFormat::Musical { ticks_per_beat: 480, beats_per_bar: 4 }` for beat-native tracks, keyframes and ruler positions. At beat 3.5 the label is `1:4:240`. The host converts playback seconds to beats with its own tempo map. Tracks, dope-sheet and curve-editor documents accept `time-format: "musical"`, `ticks-per-beat` and `beats-per-bar`.

Create a `RulerModel` with the editable time bounds and format, then call `ruler_store(model, undo_limit, cx)`. Pass this store and the viewport axis to `TimeRuler::new`. Mount the entity above a piano roll and call `set_axis` when the viewport changes, or pass the entity to `TracksView::set_time_ruler` to follow the tracks automatically. `RulerOverlay` exposes the loop shading and playhead as a plot layer for custom content.

Drag empty space to create a loop, drag an edge to resize, or drag inside the range to move it. Click to seek. Drag a named marker to move it. With a locator selected, the arrow keys nudge it by one tick in musical time. Press L to apply the time selection supplied by `set_selection`. Each completed drag commits one undoable edit. A host updates the store with `SetRuler(action)` without emitting a user event.

Register the entity at a unique path in its window. The root accepts the actions in `ruler_model::action_names` and `seek`. The child at `<path>/range` accepts `set_value` with numeric `start` and `end`. Each `<path>/locators/<id>` child accepts a numeric time via `set_value`. Locator IDs in action payloads are decimal strings to preserve all 64 bits. Subscribe to `RulerEvent` for the applied change and its source.
