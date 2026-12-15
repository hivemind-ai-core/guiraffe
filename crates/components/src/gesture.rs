//! The gesture block: one pointer state machine for every custom-drawn surface.
//!
//! Press, click versus drag by a threshold ([`DRAG_THRESHOLD`] by default), click counts
//! (double-click), modifiers ([`Modifiers`], GPUI-free) captured at the press and read live
//! during a drag (bypass keys), and cancel (Escape or the host). Two layers:
//!
//! - [`Gesture`] (pure): pointer inputs in, [`GestureStep`]s out. No GPUI types beyond plain
//!   values, so it is unit-tested on its own and an app can drive it from any input.
//! - [`Gestures`] (GPUI): attach the machine to any element with [`GestureExt::gestures`].
//!   It adds pointer capture (moves and the release are followed anywhere in the window once
//!   a button is down), Escape, live modifier changes, a lost release (the button came up
//!   outside the window: the drag cancels) and the wheel, all in element-local coordinates.
//!
//! [`Canvas`](crate::Canvas) is built on it, as are the timeline views and the value
//! controls. A host typically wraps one drag in one undo step: open a group on
//! [`GestureStep::Begin`], write on `Update`, close it on `End`, and close and undo it on
//! `Cancel`. A press-to-drag control (a slider that jumps to the pointer) uses a threshold
//! of 0 and acts on [`GestureStep::Press`].

mod attach;

pub use attach::{GestureExt, GestureHit, Gestures, Wheel};

pub use guiraffe_core::{Modifier, Modifiers};
use guiraffe_gpui::{MouseButton, Pixels, Point};

/// The default distance (in pixels) a press must travel before it is a drag.
pub const DRAG_THRESHOLD: f32 = 4.;

/// A drag in progress or just finished. Positions are local to the canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct Drag<H> {
    /// The item under the press (the drag's subject), if any.
    pub item: Option<H>,
    pub button: MouseButton,
    pub start: Point<Pixels>,
    pub position: Point<Pixels>,
    /// The modifiers held when the button went down.
    pub start_modifiers: Modifiers,
    /// The modifiers held now.
    pub modifiers: Modifiers,
}

impl<H> Drag<H> {
    /// From the press to now.
    pub fn delta(&self) -> Point<Pixels> {
        self.position - self.start
    }
}

/// A button went down: the subject under it and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Press<H> {
    pub item: Option<H>,
    pub button: MouseButton,
    pub position: Point<Pixels>,
    pub modifiers: Modifiers,
    /// 2 for a double-click (the platform's count; see [`Press::is_double`]).
    pub click_count: usize,
}

impl<H> Press<H> {
    /// The second (or later) press of a double-click.
    pub fn is_double(&self) -> bool {
        self.click_count >= 2
    }
}

/// A press released without passing the threshold.
#[derive(Debug, Clone, PartialEq)]
pub struct Click<H> {
    pub item: Option<H>,
    pub button: MouseButton,
    pub position: Point<Pixels>,
    pub modifiers: Modifiers,
    pub click_count: usize,
}

impl<H> Click<H> {
    /// The release of a double-click's second press.
    pub fn is_double(&self) -> bool {
        self.click_count >= 2
    }
}

/// What a pointer input did to the gesture.
#[derive(Debug, Clone, PartialEq)]
pub enum GestureStep<H> {
    /// Nothing the host needs to hear about.
    None,
    /// A button went down (always before the click or the drag it starts).
    Press(Press<H>),
    /// The press passed the threshold: the drag starts (from the press position).
    Begin(Drag<H>),
    /// The pointer or the modifiers changed during a drag.
    Update(Drag<H>),
    /// The button was released after a drag.
    End(Drag<H>),
    /// Escape, a lost capture or the host cancelled a drag.
    Cancel(Drag<H>),
    /// Escape, a lost capture or the host cancelled a press that had not become a drag: the
    /// press ends with neither a click nor a drag. Every [`GestureStep::Press`] ends in
    /// exactly one `Click`, `Begin`…`End`/`Cancel`, or `PressCancel`.
    PressCancel(Press<H>),
    Click(Click<H>),
}

impl<H> GestureStep<H> {
    /// The same step with every position moved by `by` (`start` too): re-base element-local
    /// positions into another frame, such as one item's own (`by` = element origin minus
    /// item origin).
    pub fn offset(self, by: Point<Pixels>) -> Self {
        let drag = |mut d: Drag<H>| {
            d.start += by;
            d.position += by;
            d
        };
        match self {
            Self::None => Self::None,
            Self::Press(mut p) => {
                p.position += by;
                Self::Press(p)
            }
            Self::PressCancel(mut p) => {
                p.position += by;
                Self::PressCancel(p)
            }
            Self::Begin(d) => Self::Begin(drag(d)),
            Self::Update(d) => Self::Update(drag(d)),
            Self::End(d) => Self::End(drag(d)),
            Self::Cancel(d) => Self::Cancel(drag(d)),
            Self::Click(mut c) => {
                c.position += by;
                Self::Click(c)
            }
        }
    }

    /// Where the pointer is in this step (`None` for [`GestureStep::None`]).
    pub fn position(&self) -> Option<Point<Pixels>> {
        match self {
            Self::None => None,
            Self::Press(p) | Self::PressCancel(p) => Some(p.position),
            Self::Begin(d) | Self::Update(d) | Self::End(d) | Self::Cancel(d) => Some(d.position),
            Self::Click(c) => Some(c.position),
        }
    }

    /// The modifiers held at this step (`None` for [`GestureStep::None`]).
    pub fn modifiers(&self) -> Option<Modifiers> {
        match self {
            Self::None => None,
            Self::Press(p) | Self::PressCancel(p) => Some(p.modifiers),
            Self::Begin(d) | Self::Update(d) | Self::End(d) | Self::Cancel(d) => Some(d.modifiers),
            Self::Click(c) => Some(c.modifiers),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Phase<H> {
    Idle,
    Pressed {
        item: Option<H>,
        button: MouseButton,
        start: Point<Pixels>,
        start_modifiers: Modifiers,
        click_count: usize,
    },
    Dragging(Drag<H>),
}

/// Press, move, release and cancel in; [`GestureStep`]s out.
#[derive(Debug, Clone, PartialEq)]
pub struct Gesture<H> {
    threshold: f32,
    phase: Phase<H>,
}

impl<H: Clone> Default for Gesture<H> {
    fn default() -> Self {
        Self::new(DRAG_THRESHOLD)
    }
}

fn distance(a: Point<Pixels>, b: Point<Pixels>) -> f32 {
    let d = a - b;
    f32::from(d.x).hypot(f32::from(d.y))
}

impl<H: Clone> Gesture<H> {
    /// A gesture whose drags start after `threshold` pixels (negative or NaN: 0).
    pub fn new(threshold: f32) -> Self {
        Self {
            threshold: if threshold.is_finite() {
                threshold.max(0.)
            } else {
                0.
            },
            phase: Phase::Idle,
        }
    }

    pub fn threshold(&self) -> f32 {
        self.threshold
    }

    /// Whether a button is down (pressed or dragging): the canvas has pointer capture.
    pub fn is_active(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    pub fn is_dragging(&self) -> bool {
        matches!(self.phase, Phase::Dragging(_))
    }

    /// The drag in progress.
    pub fn drag(&self) -> Option<&Drag<H>> {
        match &self.phase {
            Phase::Dragging(drag) => Some(drag),
            _ => None,
        }
    }

    /// The subject of the press or drag in progress.
    pub fn subject(&self) -> Option<&H> {
        match &self.phase {
            Phase::Idle => None,
            Phase::Pressed { item, .. } => item.as_ref(),
            Phase::Dragging(drag) => drag.item.as_ref(),
        }
    }

    /// A button went down on `item` at `position`: [`GestureStep::Press`]. A press during
    /// another press is ignored (the first button owns the gesture).
    pub fn press(
        &mut self,
        item: Option<H>,
        button: MouseButton,
        position: Point<Pixels>,
        modifiers: Modifiers,
        click_count: usize,
    ) -> GestureStep<H> {
        if self.is_active() {
            return GestureStep::None;
        }
        self.phase = Phase::Pressed {
            item: item.clone(),
            button,
            start: position,
            start_modifiers: modifiers,
            click_count,
        };
        GestureStep::Press(Press {
            item,
            button,
            position,
            modifiers,
            click_count,
        })
    }

    /// The pointer moved. Past the threshold a press becomes a drag; a drag updates when
    /// the position or the modifiers changed.
    pub fn move_to(&mut self, position: Point<Pixels>, modifiers: Modifiers) -> GestureStep<H> {
        match &mut self.phase {
            Phase::Idle => GestureStep::None,
            Phase::Pressed {
                item,
                button,
                start,
                start_modifiers,
                ..
            } => {
                if distance(position, *start) < self.threshold
                    || self.threshold == 0. && position == *start
                {
                    return GestureStep::None;
                }
                let drag = Drag {
                    item: item.take(),
                    button: *button,
                    start: *start,
                    position,
                    start_modifiers: *start_modifiers,
                    modifiers,
                };
                self.phase = Phase::Dragging(drag.clone());
                GestureStep::Begin(drag)
            }
            Phase::Dragging(drag) => {
                if drag.position == position && drag.modifiers == modifiers {
                    return GestureStep::None;
                }
                drag.position = position;
                drag.modifiers = modifiers;
                GestureStep::Update(drag.clone())
            }
        }
    }

    /// The modifiers changed without the pointer moving.
    pub fn modifiers(&mut self, modifiers: Modifiers) -> GestureStep<H> {
        match &self.phase {
            Phase::Dragging(drag) => {
                let position = drag.position;
                self.move_to(position, modifiers)
            }
            _ => GestureStep::None,
        }
    }

    /// `button` was released at `position`: a click without a drag, else the drag's end.
    /// Other buttons are ignored.
    pub fn release(
        &mut self,
        button: MouseButton,
        position: Point<Pixels>,
        modifiers: Modifiers,
    ) -> GestureStep<H> {
        match &self.phase {
            Phase::Pressed { button: b, .. } | Phase::Dragging(Drag { button: b, .. })
                if *b != button =>
            {
                return GestureStep::None;
            }
            _ => {}
        }
        match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Idle => GestureStep::None,
            Phase::Pressed {
                item, click_count, ..
            } => GestureStep::Click(Click {
                item,
                button,
                position,
                modifiers,
                click_count,
            }),
            Phase::Dragging(mut drag) => {
                drag.position = position;
                drag.modifiers = modifiers;
                GestureStep::End(drag)
            }
        }
    }

    /// Cancel whatever is in progress: a drag reports [`GestureStep::Cancel`], a press that
    /// has not become a drag [`GestureStep::PressCancel`] (no click).
    pub fn cancel(&mut self) -> GestureStep<H> {
        match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Dragging(drag) => GestureStep::Cancel(drag),
            Phase::Pressed {
                item,
                button,
                start,
                start_modifiers,
                click_count,
            } => GestureStep::PressCancel(Press {
                item,
                button,
                position: start,
                modifiers: start_modifiers,
                click_count,
            }),
            Phase::Idle => GestureStep::None,
        }
    }
}

/// A hover change: the item left and the item entered (either may be `None`).
#[derive(Debug, Clone, PartialEq)]
pub struct HoverChange<H> {
    pub left: Option<H>,
    pub entered: Option<H>,
}

/// The item under the pointer; reports only changes.
#[derive(Debug, Clone, PartialEq)]
pub struct Hover<H> {
    item: Option<H>,
}

impl<H> Default for Hover<H> {
    fn default() -> Self {
        Self { item: None }
    }
}

impl<H: Clone + PartialEq> Hover<H> {
    pub fn item(&self) -> Option<&H> {
        self.item.as_ref()
    }

    /// The pointer is over `item` now; `None` when that is the item it was over.
    pub fn update(&mut self, item: Option<H>) -> Option<HoverChange<H>> {
        if self.item == item {
            return None;
        }
        let left = std::mem::replace(&mut self.item, item.clone());
        Some(HoverChange {
            left,
            entered: item,
        })
    }
}

/// `position` in window space, made local to a canvas at `origin`.
pub fn local(position: Point<Pixels>, origin: Point<Pixels>) -> Point<Pixels> {
    position - origin
}

#[cfg(test)]
mod tests {
    #[test]
    fn offset_moves_every_position_of_a_step() {
        use guiraffe_gpui::{point, px};
        let by = point(px(-10.), px(5.));
        let mut g = Gesture::<u8>::new(0.);
        let p = g.press(
            Some(1),
            MouseButton::Left,
            point(px(20.), px(20.)),
            Modifiers::NONE,
            1,
        );
        assert_eq!(
            p.clone().offset(by).position(),
            Some(point(px(10.), px(25.)))
        );
        let GestureStep::Begin(d) = g
            .move_to(point(px(30.), px(20.)), Modifiers::NONE)
            .offset(by)
        else {
            panic!("a drag begins at threshold 0")
        };
        assert_eq!(
            (d.start, d.position),
            (point(px(10.), px(25.)), point(px(20.), px(25.)))
        );
        assert_eq!(GestureStep::<u8>::None.offset(by), GestureStep::None);
    }

    use super::*;
    use guiraffe_gpui::px;

    fn p(x: f32, y: f32) -> Point<Pixels> {
        Point::new(px(x), px(y))
    }
    const NONE: Modifiers = Modifiers {
        control: false,
        alt: false,
        shift: false,
        platform: false,
        function: false,
    };
    fn shift() -> Modifiers {
        Modifiers {
            shift: true,
            ..NONE
        }
    }

    #[test]
    fn a_press_released_inside_the_threshold_is_a_click() {
        let mut g = Gesture::<u32>::new(4.);
        let GestureStep::Press(press) = g.press(Some(7), MouseButton::Left, p(10., 10.), NONE, 2)
        else {
            panic!("a press reports itself");
        };
        assert_eq!((press.item, press.position), (Some(7), p(10., 10.)));
        assert!(press.is_double());
        assert_eq!(
            g.move_to(p(12., 12.), NONE),
            GestureStep::None,
            "2.8 px < 4"
        );
        assert!(!g.is_dragging());
        let GestureStep::Click(click) = g.release(MouseButton::Left, p(12., 12.), NONE) else {
            panic!("a click");
        };
        assert_eq!((click.item, click.click_count), (Some(7), 2));
        assert!(click.is_double());
        assert!(!g.is_active());
    }

    #[test]
    fn passing_the_threshold_begins_a_drag_from_the_press() {
        let mut g = Gesture::<u32>::new(4.);
        g.press(Some(1), MouseButton::Left, p(0., 0.), NONE, 1);
        let GestureStep::Begin(drag) = g.move_to(p(4., 0.), NONE) else {
            panic!("exactly the threshold starts a drag");
        };
        assert_eq!(
            (drag.start, drag.position, drag.item),
            (p(0., 0.), p(4., 0.), Some(1))
        );
        let GestureStep::Update(drag) = g.move_to(p(10., 5.), NONE) else {
            panic!("update");
        };
        assert_eq!(drag.delta(), p(10., 5.));
        assert_eq!(
            g.move_to(p(10., 5.), NONE),
            GestureStep::None,
            "no change, no update"
        );
        let GestureStep::End(drag) = g.release(MouseButton::Left, p(11., 5.), NONE) else {
            panic!("end, not a click");
        };
        assert_eq!(drag.position, p(11., 5.));
        assert!(!g.is_active());
    }

    #[test]
    fn modifiers_are_captured_at_the_start_and_tracked_live() {
        let mut g = Gesture::<u32>::new(2.);
        g.press(None, MouseButton::Left, p(0., 0.), shift(), 1);
        g.move_to(p(5., 0.), shift());
        let GestureStep::Update(drag) = g.modifiers(NONE) else {
            panic!("a modifier change updates the drag");
        };
        assert_eq!((drag.start_modifiers, drag.modifiers), (shift(), NONE));
        assert_eq!(g.modifiers(NONE), GestureStep::None);
        // Before the threshold, modifier changes change nothing.
        let mut g = Gesture::<u32>::new(2.);
        g.press(None, MouseButton::Left, p(0., 0.), NONE, 1);
        assert_eq!(g.modifiers(shift()), GestureStep::None);
    }

    #[test]
    fn cancel_reports_a_drag_and_ends_a_press() {
        let mut g = Gesture::<u32>::new(2.);
        g.press(Some(3), MouseButton::Left, p(0., 0.), NONE, 1);
        assert!(
            matches!(
                g.cancel(),
                GestureStep::PressCancel(Press { item: Some(3), .. })
            ),
            "a press ends in a PressCancel"
        );
        assert_eq!(g.cancel(), GestureStep::None, "once");
        assert_eq!(
            g.release(MouseButton::Left, p(0., 0.), NONE),
            GestureStep::None,
            "no click after cancel"
        );
        g.press(Some(3), MouseButton::Left, p(0., 0.), NONE, 1);
        g.move_to(p(9., 0.), NONE);
        let GestureStep::Cancel(drag) = g.cancel() else {
            panic!("cancel");
        };
        assert_eq!(drag.item, Some(3));
        assert_eq!(
            g.release(MouseButton::Left, p(9., 0.), NONE),
            GestureStep::None
        );
    }

    #[test]
    fn the_first_button_owns_the_gesture() {
        let mut g = Gesture::<u32>::new(2.);
        g.press(Some(1), MouseButton::Left, p(0., 0.), NONE, 1);
        assert_eq!(
            g.press(Some(2), MouseButton::Right, p(5., 5.), NONE, 1),
            GestureStep::None
        );
        assert_eq!(g.subject(), Some(&1));
        assert_eq!(
            g.release(MouseButton::Right, p(5., 5.), NONE),
            GestureStep::None
        );
        assert!(matches!(
            g.release(MouseButton::Left, p(0., 0.), NONE),
            GestureStep::Click(_)
        ));
    }

    #[test]
    fn a_zero_threshold_drags_on_any_move_and_bad_thresholds_are_zero() {
        let mut g = Gesture::<u32>::new(f32::NAN);
        assert_eq!(g.threshold(), 0.);
        g.press(None, MouseButton::Left, p(0., 0.), NONE, 1);
        assert_eq!(g.move_to(p(0., 0.), NONE), GestureStep::None);
        assert!(matches!(g.move_to(p(0.5, 0.), NONE), GestureStep::Begin(_)));
        assert_eq!(Gesture::<u32>::new(-3.).threshold(), 0.);
    }

    #[test]
    fn hover_reports_only_changes() {
        let mut h = Hover::<u32>::default();
        assert_eq!(h.update(None), None);
        assert_eq!(
            h.update(Some(1)),
            Some(HoverChange {
                left: None,
                entered: Some(1)
            })
        );
        assert_eq!(h.update(Some(1)), None, "moving within an item");
        assert_eq!(
            h.update(Some(2)),
            Some(HoverChange {
                left: Some(1),
                entered: Some(2)
            })
        );
        assert_eq!(
            h.update(None),
            Some(HoverChange {
                left: Some(2),
                entered: None
            })
        );
        assert_eq!(local(p(15., 20.), p(10., 10.)), p(5., 10.));
    }
}
