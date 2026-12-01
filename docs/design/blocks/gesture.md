# Block: gestures (#238)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.

| Item | Status |
|---|---|
| `gesture::{Gesture, Gestures, GestureExt, Press, Click, Drag, Wheel, Hover}` | EXISTS |
| `Modifiers` fields as `guiraffe_geometry::Modifiers` | EXISTS |
| Canvas keyboard editing of focused items: `on_item_key`, `ItemNavigation`, `set_arrow_target` (#250) | EXISTS |
| `ItemNavigation::Along`, `nav_index`, BarCurveView keyboard editing (#251) | EXISTS |
| `GestureStep::{offset, position, modifiers}`; every widget on the block; `ClipContentHandler` on steps; `DopeContentHandler`, `DopeHit` (from `HitTest::hit`, #239) | IN PROGRESS (`danielytics/r2-gest`) |

One pointer state machine for every custom-drawn surface: press, click versus drag by a
threshold, click count (double-click), modifiers captured at the press and read live,
pointer capture outside the element, Escape and host cancel, a lost release, and the wheel.
It replaces the private `Drag`/`Gesture` copies in the widgets. Module:
`guiraffe_components::gesture` (re-exported at the crate root).

## Two layers

### Pure: `Gesture<H>`

Plain values in, steps out. No GPUI types beyond `Point` and `MouseButton`; modifiers are `guiraffe_geometry::Modifiers` (GPUI-free, `From<gpui::Modifiers>` at the element edge), so
an app can unit-test its interaction logic, or drive it from any input source.

```rust
pub const DRAG_THRESHOLD: f32 = 4.;

pub struct Gesture<H>;                       // H: the subject under the press (a note id, a handle)
impl<H: Clone> Gesture<H> {
    pub fn new(threshold: f32) -> Self;     // negative or NaN: 0 (press-to-drag)
    pub fn threshold(&self) -> f32;
    pub fn is_active(&self) -> bool;        // a button is down
    pub fn is_dragging(&self) -> bool;
    pub fn drag(&self) -> Option<&Drag<H>>;
    pub fn subject(&self) -> Option<&H>;
    pub fn press(&mut self, item: Option<H>, button: MouseButton, position: Point<Pixels>,
                 modifiers: Modifiers, click_count: usize) -> GestureStep<H>;
    pub fn move_to(&mut self, position: Point<Pixels>, modifiers: Modifiers) -> GestureStep<H>;
    pub fn modifiers(&mut self, modifiers: Modifiers) -> GestureStep<H>;
    pub fn release(&mut self, button: MouseButton, position: Point<Pixels>,
                   modifiers: Modifiers) -> GestureStep<H>;
    pub fn cancel(&mut self) -> GestureStep<H>;
}

impl<H> GestureStep<H> {
    pub fn offset(self, by: Point<Pixels>) -> Self;   // re-base every position (an item's frame)
    pub fn position(&self) -> Option<Point<Pixels>>;  // None for GestureStep::None
    pub fn modifiers(&self) -> Option<Modifiers>;
}

pub enum GestureStep<H> {
    None,
    Press(Press<H>),    // a button went down (before the click or drag it starts)
    Begin(Drag<H>),     // passed the threshold (from the press position)
    Update(Drag<H>),    // pointer or modifiers changed
    End(Drag<H>),       // released after a drag
    Cancel(Drag<H>),    // Escape, a lost release, or the host
    Click(Click<H>),    // released within the threshold
}
pub struct Press<H> { item, button, position, modifiers, click_count }   // + is_double()
pub struct Click<H> { item, button, position, modifiers, click_count }   // + is_double()
pub struct Drag<H>  { item, button, start, position, start_modifiers, modifiers } // + delta()
```

The first button down owns the gesture; other buttons are ignored until it is released. A
cancelled press reports nothing (no click). `Hover<H>` (the item under the pointer, changes
only) lives here too.

### GPUI: `Gestures<H>` + `GestureExt::gestures`

The machine shared (one `Rc`) between a view and the element it drives. Build it once in the
view's constructor, attach it in every render.

```rust
pub struct Gestures<H>;                    // Clone: one Rc
impl<H: Clone + 'static> Gestures<H> {
    pub fn new(threshold: f32) -> Self;    // Default: DRAG_THRESHOLD
    // Builder (at construction):
    pub fn only(self, button: MouseButton) -> Self;        // default: every button
    pub fn focus_on_press(self, handle: FocusHandle) -> Self;
    pub fn live_modifiers(self) -> Self;                   // modifier changes without a move
    pub fn hit(self, f: impl Fn(Point<Pixels>, &App) -> Option<H> + 'static) -> Self;
    pub fn on_step(self, f: impl Fn(GestureStep<H>, &mut Window, &mut App) + 'static) -> Self;
    pub fn on_wheel(self, f: impl Fn(&Wheel, &mut Window, &mut App) + 'static) -> Self;
    // State:
    pub fn set_threshold(&self, px: Option<f32>);  // next press; None: the theme's drag_slop
    // Gestures::themed() (the default) reads GuiraffeTheme::drag_slop (4 px) at each press.
    pub fn is_active(&self) -> bool;  pub fn is_dragging(&self) -> bool;
    pub fn drag(&self) -> Option<Drag<H>>;  pub fn subject(&self) -> Option<H>;
    pub fn bounds(&self) -> Bounds<Pixels>;  pub fn local(&self, p: Point<Pixels>) -> Point<Pixels>;
    // Host control:
    pub fn cancel(&self) -> GestureStep<H>;            // host cancel: no handler call
    pub fn escape(&self, window, cx) -> bool;          // cancel through the handler
    pub fn modifiers_changed(&self, m: Modifiers, window, cx);
    // Low level, for a custom Element that owns its hitbox (Canvas uses this):
    pub fn paint(&self, bounds, hitbox: &Hitbox, hit: Option<GestureHit<H>>, window: &mut Window);
}
pub struct Wheel { pub position: Point<Pixels>, pub delta: ScrollDelta, pub modifiers: Modifiers }  // geometry::Modifiers

pub trait GestureExt: InteractiveElement + ParentElement {
    fn gestures<H: Clone + 'static>(self, g: &Gestures<H>) -> Self;
}   // implemented for every such element (div(), div().id(..), ...)
```

`.gestures(&g)` adds one absolute full-size child that measures the element, inserts a hitbox
and registers the window listeners: presses on the element; once a button is down, moves and
the release anywhere in the window (capture); a move with no button down cancels (the
release happened outside the window); the wheel over the element. Every position the
handler sees is local to the element.

Escape cancels while a button is down whatever has focus: one keystroke interceptor per
`Gestures`, made at its first press. Modifier changes without a pointer move travel the focus
path, so they are opt-in (`live_modifiers()`, which needs focus, e.g. `focus_on_press`), or
the host forwards them with `modifiers_changed` (Canvas does); moves always carry modifiers.

## Composing with a Store and other blocks

One drag is one undo step: `Begin` opens a group, `Update` writes, `End` closes, `Cancel`
closes and undoes (or, the pattern the value controls use: preview locally on `Update` and
dispatch one batch on `End`; `Cancel` drops the preview). The subject `H` is whatever the
hit test (#239's spatial index, or the app's own) returns; snapping (#247) is applied by
the handler to `drag.position` and can read `drag.modifiers` live: `snap.bypass.held(&drag.modifiers)`, where `bypass: Modifier` (one GPUI-free modifiers type, shared with selection and snap).

## Example: a piano roll

```rust
struct PianoRoll { notes: Store<Notes>, gestures: Gestures<NoteId>, focus: FocusHandle, .. }

impl PianoRoll {
    fn new(notes: Store<Notes>, cx: &mut Context<Self>) -> Self {
        let (weak, focus) = (cx.weak_entity(), cx.focus_handle());
        let gestures = Gestures::new(DRAG_THRESHOLD)
            .only(MouseButton::Left)
            .focus_on_press(focus.clone())
            .hit({ let w = weak.clone(); move |p, cx| w.upgrade()?.read(cx).note_at(p) })
            .on_step(move |step, _, cx| {
                let Some(this) = weak.upgrade() else { return };
                this.update(cx, |roll, cx| match step {
                    GestureStep::Begin(_) => roll.notes.begin_undo_group(cx),
                    GestureStep::Update(d) => roll.move_note(d.item, d.delta(), d.modifiers, cx),
                    GestureStep::End(_) => roll.notes.end_undo_group(cx),
                    GestureStep::Cancel(_) => roll.revert(cx),
                    GestureStep::Click(c) if c.is_double() => roll.add_note(c.position, cx),
                    GestureStep::Click(c) => roll.select(c.item, SelectModifiers::default().click_mode(c.modifiers), cx),
                    _ => {}
                })
            });
        Self { notes, gestures, focus, .. }
    }
}
impl Render for PianoRoll {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().track_focus(&self.focus).size_full().child(self.lanes(cx)).gestures(&self.gestures)
    }
}
```

A mixer fader is the same with `Gestures::new(0.)` (press-to-drag): act on `Press`, follow
`Begin`/`Update`, commit on `End` or `Click`.

## Cost model

- Building `Gestures`: one `Rc` and the boxed handlers, once per view.
- A pointer move while idle: nothing (each listener returns on one `RefCell` read). No
  entity update, no re-render; the machine never notifies. Only the host's handler decides
  whether to `cx.notify()`.
- During a drag: one `Drag` clone per changed move (no heap: `H` is usually `Copy`).
- Per paint of the host view, idle: one child element and 2 window listeners (press,
  release; +1 with a wheel handler). While a button is down: +1 move listener (+2 element
  listeners with `live_modifiers`). A press notifies the painting view once so the move
  listener installs. Nothing when the view does not repaint. Proven by the bench gates
  (`bench/tests/knob.rs`, `value_frame.rs`).

## Canvas: keyboard editing of focused items (#250, #251)

The canvas is a tab stop. With a virtual item focused, the host hears each key first, every
press and every OS repeat, and decides what one key is (for a value nudge: one change and one
undo step per press and per repeat). Unhandled keys fall through to navigation and the
defaults (Enter/Space activate, Escape cancels a drag).

```rust
pub enum ItemNavigation {           // components::canvas, re-exported at the crate root
    Arrows,                          // default: arrows move focus in host order; Tab leaves
    Tab,                             // Tab/Shift-Tab move between items, leave at the ends;
                                     // arrows are the host's
    Along(Orientation),              // arrows along the axis move focus; across: the host's
}                                    // Home/End: first/last item in every mode
pub struct ItemKeyEvent<'a> { pub key: &'a str, pub modifiers: Modifiers, pub is_repeat: bool }
pub enum ItemKeyOutcome { Handled, Unhandled }
pub enum Direction { Up, Down, Left, Right }

impl CanvasState<H> {
    pub fn set_item_navigation(&mut self, navigation: ItemNavigation);   // was (bool)
    pub fn item_navigation(&self) -> ItemNavigation;
    pub fn on_item_key(&mut self,
        f: impl Fn(ItemKey, &ItemKeyEvent, &mut Window, &mut App) -> ItemKeyOutcome + 'static);
    /// Arrows ask this instead of host order (a #239 spatial index: the nearest item in that
    /// direction); None keeps focus.
    pub fn set_arrow_target(&mut self,
        f: impl Fn(Option<ItemKey>, Direction, &App) -> Option<ItemKey> + 'static);
}
pub fn nav_step(mode, key, shift, order, focused) -> NavStep;   // the pure rule, unit-tested
pub fn nav_index(mode, key, shift, len, at: Option<usize>) -> NavStep<usize>; // by index, no list
```

BarCurveView (#251) applies `nav_index` with `Along(Horizontal)` to its bars directly, with no
virtual item per bar, so 512 bars add nothing per frame: Up/Down nudge the focused bar one
`BarCurve::nudge_step`, one `BarEvent` (one undo step) per press and per repeat.

```rust
```

Leaving the canvas keeps its focused item, so tabbing back in restores it with its focus ring
and its accessibility snapshot (`focused: true`). On first entry in `Tab` mode with no item
focused, the first Tab focuses the first item. In `Tab` mode the canvas carries the
`GrKeepsTab` key context (`components::canvas::KEEPS_TAB`), so the window root's Tab binding
does not take the key; at the ends the canvas moves focus on itself (`focus_next`/`focus_prev`).
Cost: nothing per frame; the key handler is the one closure the canvas already registers, and
an item key event borrows the key name (no allocation).

## Widgets on the block

Every custom-drawn widget runs its pointer input through `Gestures`; none keeps its own
threshold, capture listeners or Escape interceptor. What a press grabs (a key, a clip edge, a
column) stays domain state in the widget (`Edit`/`Grabbed` enums), driven by the steps.

| Widget | Gestures | Notes |
|---|---|---|
| Canvas, value controls, XyPad, CurveView, BarCurveView, WaveformView | one | (already) |
| TracksView | one, left, threshold 0 | right press and hover stay element listeners; both reach `ClipContentHandler` |
| DopeSheet | body (left + right) and ruler scrub (left) | `DopeContentHandler` hears presses first |
| DopeCurves, GanttView, Flow canvas, DataGrid, Sheet | one, left, threshold 0 | hover moves stay element listeners, skipped while the gesture is active |
| Flow minimap | its own | occludes the canvas's |
| TimeRuler | one, every button | right press on a locator opens its menu; a hovered label wins over the line hit |
| SortableBoard | one on the board, left, `DRAG_THRESHOLD` | the press resolves the card from measured bounds |
| Managed dock | one on the overlay, left, `DRAG_THRESHOLD` | the press resolves a split handle, a dock edge or a draggable tab from measured bounds |

### Item hooks for app content (extendable bases)

An item's handler hears steps in the item's own frame (`GestureStep::offset`):

```rust
pub trait ClipContentHandler: 'static {              // TracksView
    fn step(&self, at: &ClipPointer, step: &GestureStep<()>, window, cx) -> bool;  // clip-local
    fn hover(&self, at: &ClipPointer, modifiers: Modifiers, window, cx) -> bool { false }
}
pub trait DopeContentHandler: 'static {              // DopeSheet
    fn step(&self, at: &DopeHit, step: &GestureStep<()>, window, cx) -> bool;      // body-local
}
```

A press is offered first (left or right); a consumed left press captures the rest of its
gesture, `Cancel` included.

## What stays the same

`Canvas` keeps its API and events (`CanvasEvent::Click`, `DragBegin/Update/End/Cancel`,
`CanvasState::set_threshold`, `drag`, `cancel`); it now runs on `Gestures`. The gesture
types moved from `canvas::gesture` to `gesture` (see CHANGELOG). Widgets keep their public
APIs and events.
