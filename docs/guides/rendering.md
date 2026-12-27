# What redraws, and when

GUIraffe does work in proportion to what changed. This page says what each kind of change costs
and which tool to use for it.

| What changed | Use | What runs |
|---|---|---|
| A value, many times a second (meter, playhead, clock) | [`LiveCell` and a live layer](live-blocks.md) | That layer's painter |
| App state a few controls show | [A store and a binding](stores.md) | The controls whose selected value changed |
| A view's own state | `cx.notify()` | That view's `render` |
| Theme, window size or scale | nothing | Every view in the window |

## Rules

- **A notified view renders, and its cached siblings do not.** Its parents run layout only when
  its size changes.
- **An overlay or underlay is its own surface.** When it repaints, what lies under or over it
  keeps its paint, also where they overlap. This holds for live layers, popovers, tooltips, drag
  previews and playheads.
- **Content that changes without changing size needs no layout.** Paint it in a live layer, or
  use `LiveText` in a box wide enough for the longest text.
- **A store write renders by value.** A control bound to `song.gain` does not render when
  `song.title` changes, nor when `gain` is written with the value it already has.
- **A press, hover, focus change or drag** renders the views that show it.
- **An idle window draws nothing.** A live layer that returns `Motion::Settled` asks for no
  frames.

## Avoid

- **`window.refresh()`**: it renders every view. Notify the view that changed: `cx.notify()`.
- **Notifying in every frame** to move something. Write a `LiveCell`.
- **Writing during render or prepaint** without comparing first. Each write notifies.
- **One view for everything.** Give a part that changes often its own entity, or show it with
  `guiraffe_layout::region`, which renders it apart from its host.
- **Long unvirtualised lists.** Use `VirtualList`, which builds only the visible rows.

## Where more is redrawn

- Rows of a virtual list are rebuilt with their list. The visible rows are what it costs.
- A view that changes its number of elements or letters is built twice in that frame, once to try
  a patch.
- `Follow::Center` moves the whole timeline view on each tick, so it renders on each tick.

## Check it

`guiraffe-devtools` shows which views rendered in a frame. In a test, count your view's renders:
write the value, run until parked, and assert that the count did not move.
