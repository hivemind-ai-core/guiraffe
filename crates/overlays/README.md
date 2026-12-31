# guiraffe-overlays

Window-local overlays on `guiraffe-gpui`. Call `init(cx)` before opening windows.
For managed windows, return the idempotent `root(content, window, cx)` helper from
`WindowManager::open`; it also caches application content during leaf updates.

- `modals::{open, confirm, close, close_all, register_context, open_context}`:
  stacked modals, context factories and awaitable confirms. `close` removes any layer by ID,
  whatever is above it, and focus goes back to where it was.
- `Modal` is the builder: title, content, footer, `alert` for a message that needs an answer.
  Build the surface from `ModalHeader`, `ModalTitle`, `ModalDescription`, `ModalContent` and
  `ModalFooter`; `ModalAction` confirms and `ModalClose` cancels the modal they sit in, even
  when focus is elsewhere. A modal answers once.
- `Drawer`: a modal panel on any of the four sides. One per window; open it before modals.
  It can then be removed by ID from beneath them.
- `notifications::{show, update, hide, clean, set_limit}`: toasts in six positions, with
  severity, an action button, progress and hover pause. Toasts over the limit (and over the
  theme's `NotificationSettings::max_items`) queue without using up their time. An update
  keeps the card and its place. Timers stop when every timed toast is paused.
  For a running job, call `notifications::show_progress(window, cx, toast, 0.)` and
  `notifications::set_progress(window, cx, id, percent)` with percentages from 0 to 100.
  Only the accessible progress bar updates. The toast stays until dismissed or replaced.
  Finish with `notifications::update` and a normal toast of the same ID.
- `spotlight::{SpotlightState, Spotlight, SpotlightPresentation}`: the command bar. `SpotlightState` (Control)
  holds `SpotlightAction`s (title, description, group, keywords, icon, shortcut chips,
  disabled), pinned ids and recents, an optional filter override and labels; it emits
  `SpotlightEvent::{Opened, Closed, QueryChanged, SelectionChanged, Activated}`.
  `SpotlightState::open` shows it over the theme scrim in the upper third (Pop
  transition, instant with reduced motion) and restores focus on close; `Spotlight::new`
  embeds the same panel inline, `Spotlight::anchored` shows it as a popover after
  `open_at` (`SpotlightPresentation`). Fuzzy matches are highlighted (color, weight,
  underline). The result list is virtualised with exact row offsets; the pure
  `SpotlightModel` prepares text once, narrows on extending queries and allocates
  nothing per keystroke (10k actions: ~22 ms mount, ≤ 6.5 ms worst keystroke in
  release, gated by `tests/spotlight_scale.rs`). `load(future)` installs an async
  source and prepares its index on a background thread. Keys: ↑/↓, Ctrl+N/P,
  PageUp/PageDown, Tab/Shift+Tab (groups), Enter; Escape and outside press close.
- `search`: the shared fuzzy scorer (`fuzzy_score`, `match_ranges`, `SearchIndex`),
  property-tested against an exhaustive reference.
- `FloatingTooltip`: controlled, measured popup using the pure flip/shift/arrow
  solver. Shift adjusts only the cross axis, retaining the main-axis anchor gap.
  `Tooltip`, `Popover`, `HoverCard` and menu exports keep Controls' native behavior.
- `LoadingOverlay`: pointer occlusion plus a window-scoped keyboard interceptor.
  Its element state survives cached frames and releases the interceptor on unmount;
  background focus is retained so input resumes when the overlay disappears.
- `Affix`: six token-spaced anchors, with caller style overrides.
- `desktop::DesktopNotification` (`desktop` feature): use `show_async(cx)` and await
  the returned task. Blocking `show` remains an explicit compatibility boundary.

In a `Dialog`, Enter activates the focused button when it has its own click handler.
A plain button inside `ModalClose` cancels. Otherwise Enter runs the default action,
including on the standard OK button.
Escape still cancels when a button has focus. The default Enter binding uses
`Dialog && !GrButtonActivation && !GrModalClose` so the button can receive both key-down and key-up.

Other key contexts include `GrModalEscapeDisabled > Sheet`, `GrSpotlight`, and
`GrSpotlight > Input`. Applications may override their bindings.

Text selection stays inside the topmost modal or drawer. Prefer WeakEntity captures in context
factories; closing the window also breaks accidental strong Root/host cycles.

```sh
cargo run -p guiraffe-overlays --example overlays
cargo run -p guiraffe-overlays --example floating_tooltip
rustc --edition=2024 -O crates/overlays/examples/search_bench.rs -o target/search-bench
target/search-bench
```
