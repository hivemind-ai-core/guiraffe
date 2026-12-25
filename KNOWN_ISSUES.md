# Known issues

## Platforms

- Only Linux is tested, mainly Wayland. The macOS and Windows code for notifications and the tray
  has never been compiled.
- No component has been checked with a screen reader.
- Custom cursor images (`CustomCursor`, the Loop cursor) show only on Linux X11 and Wayland. macOS
  and Windows show the fallback `CursorStyle`: their GPUI backends are unpatched crates.io builds
  (`docs/guides/custom-cursors.md`).
- The crates aren't published yet. Apps use git or path dependencies.

## Sizes

- `Size::Xl` maps to the same Kit control size as `Size::Lg` (`guiraffe_core::props`), so Kit
  controls draw `Xl` as `Lg`. Giving it its own step needs a new size across Kit's size matches
  and changes the showcase goldens that use `Xl` (#299).

## Leftovers from upstream GPUI

`guiraffe_flamegraph::init` and the chart's and flame graph's root-overlay paths
(`window_overlay`, `TooltipLayer`) served only upstream GPUI, which is gone (docs/gpui-fork.md),
and are inert; they can be removed.

## Ignored upstream tests in the forked crates

The fold made the forked crates workspace members, so their own tests run in `cargo test
--workspace` for the first time. These fail and are `#[ignore]`d with a reason, not yet
investigated (`cargo test -p <crate> -- --ignored` runs them):

- 28 tests that came with GPUI Kit: `guiraffe-text` 13 (input, text selection, text view),
  `guiraffe-layout` 7 (scrollbar, scroll bounce, virtual list), and 2 each in `guiraffe-core`
  (popup), `guiraffe-components` (tooltip, context menu), `guiraffe-overlays` (toast stack),
  `guiraffe-dnd` (dock tab group) and `guiraffe-gpui` (integration). Upstream already recorded five
  of them failing on GPUI Fast 0.1.15 (docs/gpui-fork.md). Phase 2 of #299 goes through them as it
  merges each control.
- `guiraffe-gpui-core`: `a_cached_view_inside_a_deferred_draw_repaints_alone` (the host renders
  twice).
- `guiraffe-gpui-wgpu`: `gpu_written_textures_are_owned_clipped_and_context_local` (two contexts
  share one device on this machine's adapter).
- `guiraffe-mermaid-renderer`: the upstream correctness, determinism, invariant and semantic
  fixture suites fail their strict flowchart geometry checks (whether GUIraffe's routing changes
  cause it is not yet investigated).

## Relaxed clippy in the forked crates

The forked GPUI, Kit, Taffy and Mermaid crates allow the clippy style, complexity and perf groups
(docs/gpui-fork.md, Lints and tests). Tightening them is #129.

## Dependency advisories

`cargo deny` excepts these advisories, which have no fixed release. Any other advisory fails CI.

- [RUSTSEC-2026-0543](https://rustsec.org/advisories/RUSTSEC-2026-0543) and
  [RUSTSEC-2026-0555](https://rustsec.org/advisories/RUSTSEC-2026-0555): `chrono` and `chrono-tz`,
  used by the calendar and date inputs, are unmaintained.
- [RUSTSEC-2024-0384](https://rustsec.org/advisories/RUSTSEC-2024-0384),
  [RUSTSEC-2024-0436](https://rustsec.org/advisories/RUSTSEC-2024-0436) and
  [RUSTSEC-2026-0192](https://rustsec.org/advisories/RUSTSEC-2026-0192): `instant`, `paste` and
  `ttf-parser` are unmaintained. The forked GPUI core and Kit crates depend on them directly, so
  cargo-deny reports them now that those crates are workspace members (docs/gpui-fork.md).

Miri passes on the focused tests of every `imbl` consumer. A full Miri run is not clean yet:
`guiraffe-core` reports leaks after its assertions pass, the sheet proptests call `getcwd` under
isolation, and the full sheet and UI runs did not finish.

## Patched frames

gpui-fast patches a frame in place when one cached view is built again in the same shape (see
`docs/gpui-fork.md`). A patched view's re-render allocates what an unchanged redraw of it does
(8 to 76 per view, broken down in `docs/performance.md`). A label edit through a keyed Store
selection adds 6 to that: the Store's event and deferred flush, and the changed label's
measurement and layout. Allocation-free re-render is #4.

On fallback (another shape, such as a label shaped to another number of glyphs), the view is
built once for the patch attempt and again for the splice (#128).

Rows of a `uniform_list` are never patched. They have no rebuild handle (they cannot be built on
their own, outside the list's layout), so the splice cannot build them alone either. A frame
without any patchable view skips the attempt, so virtualized edits cost what they did before
(0.24 ms, 395 allocations at 1k to 10k). Patching inside lists is a follow-up: it needs list rows
that can be built on their own, at their place in the list's layout.

A window that shows a flow canvas is not patched: gpui-fast draws it in full, and a full frame
builds cached views again even when they were not notified. A flow `CableLayer` there draws its
cables again on every frame, at a cost proportional to their number (#153).

## Command ribbon

Implemented in `guiraffe-commands::ribbon` (ROADMAP 0.3 #13). Not yet done:

- Placement (top/bottom) and open/close animation props from the design are not implemented; the
  host places `CommandRibbon` in its layout.
- `ui!`'s `ribbon: "format/b"` is not wired, and a DataUi `command-ribbon` mounts over the
  application registry with an empty layout: documents cannot describe ribbon layouts yet.
  `control_menus` builds entries from a window's action bus registrations instead.
- Shortcut and chord overrides persist through `ribbon::OverrideFile`; there is no keybinding
  editor page yet.
- Spotlight cannot prompt for parameters, so commands with parameters run only from the ribbon
  or `Commands::execute_with`.

## Performance

- Movable cached views (#242, `ViewElement::movable`, `Region::movable`): a row moved by a
  scroll is drawn from a copy, so a listener closure that captured a position, or element state
  that keeps one, is not moved with it; such rows must not be movable. Rows containing a
  nested retained view (a `region` inside a row) are built again when they move.

The budgets and test conditions are in [performance](docs/performance.md). Open in 0.2:

| Issue | Measured | Budget |
|---|---|---|
| Flame graph at middle sizes | p99 about 18 ms at 262k frames | 8 ms |
| Tracks at middle sizes | p99 17 ms at 6.4k clips, 32 at 12.8k | 8 ms |
| Dope sheet in the mixed soak | frames up to 10.5 ms | 8 ms |
| Calendar year view | p99 12-16 ms. Month and week can exceed 8 ms on a busy machine | 8 ms |
| Mermaid mount at 64 nodes | 278-281 ms | 200 ms |
| Sheet memory, 100k formulas (fixed in 0.3) | 119-123 MiB over an empty window | about 68 MiB |
| CodeViewer loading 10M lines (fixed in 0.3 for streaming loads) | 379 MiB peak, 192 MiB afterwards | 302 MiB |
| Chat, 100k messages | one 22 ms frame while warming up | 16 ms |
| Process memory over a 30-minute soak | +5.7 % | 2 % |
| Unchanged repaint allocations | DataUi 132, `ui!` 42, command menu 735, devtools 615, router, state and motion 6-18 | 0 |
| Label edit among 3,000 live rows | 19-46 ms | work independent of row count |

- **A view re-render costs about 61 allocations, even for a view that only
  paints.** A `MeterBank` repaints per frame through its bars view alone (the parent never
  renders and an idle frame allocates nothing), but each fed bank still costs that per-view
  overhead, because GPUI has no way to repaint a retained element without rendering its view
  again. Mixers should put their meters in one bank, so the cost is one view's per frame.
  The fix is a paint-only repaint (a retained element repainted without re-rendering its view):
  ROADMAP 0.5 item 5, sinks that skip the view tree, in our GPUI fork. `MeterBank` is its first client.
  `MeterBank::cells` places a bank's meters in separate host containers at the same one-view
  cost. Its limits: when a host moves a cell (scroll, resize) while the bank is
  idle, the meter is drawn at its old place for one frame (a fed bank paints it in place the
  same frame), and the bank's view must come after the hosts and outside any clip of theirs.
- **Mixed-soak RSS growth is predominantly retained allocator space** (measured on the former
  upstream backend). At peak, the default run gained 4,604 KiB RSS, including 4,600 KiB in
  the process heap. Glibc reported 4,777 KiB more free space and 245 KiB less in-use
  space in its arenas. A single trimmed arena still grew, with both free and in-use
  space contributing. See the [30-minute measurements](docs/performance.md#mixed-soak-rss-attribution).
- **Markdown replacement looks slow in the soak log (about 70 ms)** because the soak runs
  background parsing on the timed thread. With real threads one run peaked at 4.7 ms.
- **GPUI frame buffers** grow to the largest frame a window draws (6-10 MB at 10,000 live elements,
  64-99 MiB at 100,000). They shrink back after 8 frames of much smaller use
  (`docs/performance.md`, "Frame buffers after a large frame"). Virtualized components stay far below this.
- **gpui-fast rebuilds its scene for rounded overflow clips** on every changed frame. Clip
  rectangularly inside rounded shapes where it matters.

## Store binding (provisional)

- A bound control's parent re-render always re-renders the bound control in the same frame,
  because its unbound props may have changed.
- Stateful component ids must be unique per window: the bus rejects duplicates in debug builds.

## GPUI behavior

- **An invalid key-binding string panics** inside GPUI, and `secondary-` isn't resolved. Use
  `guiraffe_core::keys::{binding, bind_keys}`, which return errors.
- **Native drag refreshes the whole window** on pointer movement. `SortableBoard` and `new_dock`
  use their own overlays. Prefer them to `new_native_dock`.

## Components

- `guiraffe-goldens` zooms images with GPUI's linear sampling, so magnified goldens blur; the pixel readout stays exact. GPUI's `img` has no nearest-neighbour option. Add one in our GPUI fork (0.4).

### Value controls and focus policy

- Knob modulation rings past the first two (at the default 40 px) paint outside the knob's box
  without reserving layout space; leave room around heavily modulated knobs. Arc hit-testing
  uses the rings' own geometry, so an overlay drawn over a ring does not block arc presses.
- Arc events name an arc by its index in `set_modulation_arcs`; look up `ModArc::id` for the route.
- Only `StepGrid` adopts `FocusPolicy` so far; `ValueControl` still takes focus on press.
- A number field draws its modulation range as an underline but its arcs take no presses;
  arc drags and context menus work on knobs and sliders.
### Theme and meters

- No yellow shade clears 3:1 on a light surface (yellow 9 is 2.3:1 on the gray 3 well), so the
  meter's default middle zone is orange. A yellow meter zone or plot ink in the light scheme
  stays below 3:1; pick another family or an exact `Rgb`.

### Tabs

- Sizes cover the Xs/Sm/Md scale (Lg and Xl clamp to Md).
- Overflowed tabs are not in the accessibility tree while hidden; the "…" button (named
  "More tabs") is, and arrowing to a hidden tab swaps it into the row. The "…" menu lists
  what was hidden when it opened; a resize while it is open does not update it.

### Overflow rows and SegmentedControl

- `OverflowRow` lays out every item at its natural size and paints only those that fit,
  so a row of thousands of items still lays them all out; it is meant for tab, segment and
  toolbar rows, not lists (virtualise those).
- `SegmentedControl::min_width` is measured from the labels' shaped widths at the first
  frame, so it is `None` before the control has painted once.
- `SegmentedControl::select` still emits `SegmentedEvent::Changed` for programmatic
  selection, as in 0.2; `set_selected` is the non-echoing host write.

### Canvas

- `Canvas` lives in `guiraffe-components` for now (the foreman may move it to layout).
- Modifier changes mid-drag reach the canvas through its focus (a press focuses it); a drag
  started while another element keeps focus sees modifier changes only on the next move.
- Every virtual item is one bus endpoint entity and one accessibility node in the element
  tree; 10k items register in one frame (the test prints the cost) but are laid out on
  every render of the host view. Nothing pages the accessibility nodes yet.
- No existing hand-rolled gesture (timeline locks, Flow pan) was ported to `Canvas`: those
  crates belong to other workers.
- `TabsEvent::Reselected` comes from pointer and keyboard activation only; a bus `select`
  of the selected tab changes nothing, so it emits nothing.

### Spotlight popover

- The anchored popover is not in the overlay stack: it handles Escape and outside presses
  itself, so with a modal open on top, Escape closes the topmost of the two in render order
  rather than strictly the newest. It stays open while a row is dragged out; close it from
  the drop handler if the host wants that.
- `SpotlightDrag` carries the action id and title only; hosts map the id to their payload.

### Drag and drop

- A drag ghost re-renders the source from a closure: GPUI cannot snapshot an element, and it has
  no transforms, so the ghost is translucent and shadowed but not scaled. Give the closure the
  source's size if the element sizes from its parent.
- Escape cancels a drag only after `guiraffe_dnd::init` (or a first `DragSource` drag) installed
  the handler.

### Flow

- A ring port shows whether it is connected for a node's first 64 ports; later ports stay hollow
  until hovered.
- Edge, port and cable colours keep 3:1 against the canvas in both schemes, but there is no
  separate high-contrast mode, and hues are told apart by colour alone (pair them with a stroke
  pattern or a tooltip where that matters).
- A node with `NodeFrame::None` shows no selection unless its renderer draws it.

### Chat

- A drag selection clears when one end scrolls out of the rendered rows, so you can't select
  across virtualized history in one drag.

### Calendar

- Date pickers: with the popover open, each month change after the first redraws the view that
  hosts the picker once. Moving the day cursor redraws only the popover.
- Edits emit `CalendarEvent::Announcement`. GPUI has no live region, so the host must announce.
- Hidden virtualized hours aren't exposed to assistive technology.
- Chips are reached with the roving cursor rather than Tab, and resize handles show only on the
  selected event.
- Edge auto-scroll steps once per pointer move. Losing pointer capture doesn't cancel a drag.
- A repeated daylight-saving hour is shown in lanes, not as two rows.
- Multi-day items have no continuation cue, density only changes the toolbar, and `set_locale`
  doesn't relabel the view switcher.

### Notifications and tray

- freedesktop reports no close reason after an action.
- GNOME has no layer shell, so it decides where notification windows go. Prefer system
  notifications there.
- Notification windows are pointer-only, clamp their body to two lines, and on X11 may flicker
  when a bottom-corner stack resizes.
- A tray double-click also delivers its first click as `Click`.
- Minimize-to-tray closes and later reopens the window, because Wayland has no hidden state.
  Provide a Quit item.

## StepGrid

- Undo covers the rows only. Undoing `apply_ghosts` restores the cells but not the ghost
  layer, and `SetColumns` and `SetGhosts` are host writes outside history.
- The keyboard toggles and inspects. Emphasis, micro-timing and flams have no keys yet; use the
  pointer gestures or the bus actions.
- The press hook (`StepGridOptions::on_press`) sees left presses only, and only on a cell.
  Shift-click and Ctrl-drag act on lit cells; on an off cell they toggle it like a plain click.
