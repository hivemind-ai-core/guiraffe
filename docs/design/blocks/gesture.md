# Block: gestures (#238)

Status legend: **EXISTS** = on main; **IN PROGRESS** = on a named branch; **PLANNED** = not started.

| Item | Status |
|---|---|
| `canvas::gesture::Gesture`, `DRAG_THRESHOLD`, `GestureStep` | EXISTS (as `canvas::gesture`, unused by widgets) |
| `gesture::{Gesture, Gestures, GestureExt, Press, Click, Drag, Wheel, Hover}` | IN PROGRESS (`danielytics/blk-gesture`), still reporting `gpui::Modifiers` |
| `Modifiers` fields as `guiraffe_geometry::Modifiers` | PLANNED (foreman decision 3, 2026-12-01) |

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
    pub fn focus_on_press(self, handle: FocusHandle) -> Self; // so Escape/modifiers reach it
    pub fn hit(self, f: impl Fn(Point<Pixels>, &App) -> Option<H> + 'static) -> Self;
    pub fn on_step(self, f: impl Fn(GestureStep<H>, &mut Window, &mut App) + 'static) -> Self;
    pub fn on_wheel(self, f: impl Fn(&Wheel, &mut Window, &mut App) + 'static) -> Self;
    // State:
    pub fn set_threshold(&self, px: f32);  // next press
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

`.gestures(&g)` adds Escape (`on_key_down`) and live modifiers (`on_modifiers_changed`) to
the element, and one absolute full-size child that measures the element, inserts a hitbox
and registers the window listeners: presses on the element; once a button is down, moves and
the release anywhere in the window (capture); a move with no button down cancels (the
release happened outside the window); the wheel over the element. Every position the
handler sees is local to the element.

Escape and modifier changes travel the focus path, so they reach the element while it or a
child has focus: use `focus_on_press` (or focus in the `Press` handler, as a control that
must not focus when disabled does).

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
- Per paint of the host view: the element listeners (2 boxes) plus 3 window listeners
  (4 with a wheel handler) and one canvas child. Nothing when the view does not repaint.

## What stays the same

`Canvas` keeps its API and events (`CanvasEvent::Click`, `DragBegin/Update/End/Cancel`,
`CanvasState::set_threshold`, `drag`, `cancel`); it now runs on `Gestures`. The gesture
types moved from `canvas::gesture` to `gesture` (see CHANGELOG). Widgets keep their public
APIs and events.
