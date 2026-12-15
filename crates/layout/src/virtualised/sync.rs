//! Shared scroll state between panes.

use guiraffe_gpui::{App, AppContext as _, Context, Entity, EventEmitter, Subscription, Task};
use guiraffe_core::Orientation;
use guiraffe_geometry::extent::{Kinetic, Scroll, ScrollPhysics};
use std::ops::Range;
use std::time::{Duration, Instant};

/// What moved a [`ScrollSync`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// A mouse wheel or trackpad.
    Wheel,
    /// A fling's momentum ([`ScrollSync::fling`]).
    Kinetic,
    /// A drag: a scrollbar thumb, a pan gesture.
    Drag,
    /// An [`Overview`](super::Overview): its window dragged or a click to jump.
    Overview,
    /// The application.
    Program,
    /// A pane resized or the content changed size, and the offset was clamped.
    Resize,
}

/// A change of a [`ScrollSync`]: both axes after it, and which moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollChange {
    /// The horizontal axis.
    pub x: Scroll,
    /// The vertical axis.
    pub y: Scroll,
    /// Whether `x.offset` moved.
    pub moved_x: bool,
    /// Whether `y.offset` moved.
    pub moved_y: bool,
    /// What moved it.
    pub source: Source,
}

impl ScrollChange {
    /// Whether the offset along `orientation`'s main axis moved (`Vertical`: y).
    pub fn moved(&self, orientation: Orientation) -> bool {
        match orientation {
            Orientation::Horizontal => self.moved_x,
            Orientation::Vertical => self.moved_y,
        }
    }
}

/// The entity behind a [`ScrollSync`].
pub struct ScrollState {
    x: Scroll,
    y: Scroll,
    physics: ScrollPhysics,
    kinetic: [Kinetic; 2],
    fling: Option<Task<()>>,
}

impl EventEmitter<ScrollChange> for ScrollState {}

impl ScrollState {
    fn apply(
        &mut self,
        x: impl FnOnce(&mut Scroll) -> bool,
        y: impl FnOnce(&mut Scroll) -> bool,
        source: Source,
        cx: &mut Context<Self>,
    ) -> bool {
        let moved_x = x(&mut self.x);
        let moved_y = y(&mut self.y);
        if moved_x || moved_y {
            cx.emit(ScrollChange {
                x: self.x,
                y: self.y,
                moved_x,
                moved_y,
                source,
            });
        }
        moved_x || moved_y
    }
}

/// Shared scroll state on two axes. Cloning shares it: panes that hold the
/// same `ScrollSync` scroll together (track headers and lanes share `y`; the
/// ruler and the lanes share `x`).
///
/// A change emits a [`ScrollChange`] and notifies nothing: each
/// [`VirtualList`](super::VirtualList) and [`VirtualGrid`](super::VirtualGrid)
/// subscribes and re-renders itself only when an axis it reads moved, so the
/// views around it are never rendered for a scroll.
///
/// The panes write each axis's viewport and total as they lay out; panes
/// sharing an axis should show content of the same size along it.
#[derive(Clone)]
pub struct ScrollSync {
    state: Entity<ScrollState>,
}

impl ScrollSync {
    /// New shared scroll state, at the origin.
    pub fn new(cx: &mut App) -> Self {
        Self {
            state: cx.new(|_| ScrollState {
                x: Scroll::default(),
                y: Scroll::default(),
                physics: ScrollPhysics::default(),
                kinetic: [Kinetic::default(); 2],
                fling: None,
            }),
        }
    }

    /// The entity, to subscribe to with a view's context.
    pub fn entity(&self) -> &Entity<ScrollState> {
        &self.state
    }

    /// The horizontal axis.
    pub fn x(&self, cx: &App) -> Scroll {
        self.state.read(cx).x
    }

    /// The vertical axis.
    pub fn y(&self, cx: &App) -> Scroll {
        self.state.read(cx).y
    }

    /// The axis along `orientation`.
    pub fn axis(&self, orientation: Orientation, cx: &App) -> Scroll {
        match orientation {
            Orientation::Horizontal => self.x(cx),
            Orientation::Vertical => self.y(cx),
        }
    }

    /// The wheel line size and fling friction.
    pub fn physics(&self, cx: &App) -> ScrollPhysics {
        self.state.read(cx).physics
    }

    /// Sets the wheel line size and fling friction.
    pub fn set_physics(&self, physics: ScrollPhysics, cx: &mut App) {
        self.state.update(cx, |s, _| s.physics = physics);
    }

    /// Scrolls by `(dx, dy)`, clamped. True when anything moved.
    pub fn scroll_by(&self, dx: f64, dy: f64, source: Source, cx: &mut App) -> bool {
        self.state.update(cx, |s, cx| {
            s.apply(
                |x| dx != 0.0 && x.by(dx),
                |y| dy != 0.0 && y.by(dy),
                source,
                cx,
            )
        })
    }

    /// Scrolls the given axes to an offset, clamped. True when anything moved.
    pub fn scroll_to(&self, x: Option<f64>, y: Option<f64>, source: Source, cx: &mut App) -> bool {
        self.state.update(cx, |s, cx| {
            s.apply(
                |a| x.is_some_and(|x| a.to(x)),
                |a| y.is_some_and(|y| a.to(y)),
                source,
                cx,
            )
        })
    }

    /// The smallest scroll that shows the given content spans.
    pub fn reveal(&self, x: Option<Range<f64>>, y: Option<Range<f64>>, cx: &mut App) -> bool {
        self.state.update(cx, |s, cx| {
            s.apply(
                |a| x.is_some_and(|r| a.reveal(r.start, r.end)),
                |a| y.is_some_and(|r| a.reveal(r.start, r.end)),
                Source::Program,
                cx,
            )
        })
    }

    /// Scrolls by `delta` along `orientation`'s axis.
    pub fn scroll_axis_by(
        &self,
        orientation: Orientation,
        delta: f64,
        source: Source,
        cx: &mut App,
    ) -> bool {
        match orientation {
            Orientation::Horizontal => self.scroll_by(delta, 0.0, source, cx),
            Orientation::Vertical => self.scroll_by(0.0, delta, source, cx),
        }
    }

    /// Scrolls `orientation`'s axis to `offset`.
    pub fn scroll_axis_to(
        &self,
        orientation: Orientation,
        offset: f64,
        source: Source,
        cx: &mut App,
    ) -> bool {
        match orientation {
            Orientation::Horizontal => self.scroll_to(Some(offset), None, source, cx),
            Orientation::Vertical => self.scroll_to(None, Some(offset), source, cx),
        }
    }

    /// Sets an axis's viewport and total (a pane laid out). Emits a
    /// [`Source::Resize`] change when that clamped the offset.
    pub fn resize_axis(&self, orientation: Orientation, viewport: f64, total: f64, cx: &mut App) {
        self.state.update(cx, |s, cx| {
            let axis = match orientation {
                Orientation::Horizontal => &mut s.x,
                Orientation::Vertical => &mut s.y,
            };
            let before = axis.offset;
            if axis.resize(viewport, total) && axis.offset != before {
                let (moved_x, moved_y) = match orientation {
                    Orientation::Horizontal => (true, false),
                    Orientation::Vertical => (false, true),
                };
                cx.emit(ScrollChange {
                    x: s.x,
                    y: s.y,
                    moved_x,
                    moved_y,
                    source: Source::Resize,
                });
            }
        });
    }

    /// Starts a fling at `(vx, vy)` pixels per second that decays by the
    /// physics' friction. A new fling, or [`ScrollSync::stop`], replaces it.
    pub fn fling(&self, vx: f64, vy: f64, cx: &mut App) {
        let weak = self.state.downgrade();
        self.state.update(cx, |s, cx| {
            s.kinetic = [Kinetic { velocity: vx }, Kinetic { velocity: vy }];
            let tick = Duration::from_millis(8);
            s.fling = Some(cx.spawn(async move |_, cx| {
                let mut last = Instant::now();
                loop {
                    cx.background_executor().timer(tick).await;
                    let now = Instant::now();
                    let dt = now.duration_since(last).as_secs_f64();
                    last = now;
                    let moving = weak.update(cx, |s, cx| {
                        let physics = s.physics;
                        let dx = s.kinetic[0].step(dt, &physics);
                        let dy = s.kinetic[1].step(dt, &physics);
                        let moved = s.apply(|x| x.by(dx), |y| y.by(dy), Source::Kinetic, cx);
                        if !moved {
                            s.kinetic = [Kinetic::default(); 2];
                        }
                        s.kinetic.iter().any(Kinetic::moving)
                    });
                    if !matches!(moving, Ok(true)) {
                        break;
                    }
                }
            }));
        });
    }

    /// Stops a fling.
    pub fn stop(&self, cx: &mut App) {
        self.state.update(cx, |s, _| {
            s.kinetic = [Kinetic::default(); 2];
            s.fling = None;
        });
    }

    /// Whether a fling is moving.
    pub fn is_flinging(&self, cx: &App) -> bool {
        self.state.read(cx).kinetic.iter().any(Kinetic::moving)
    }

    /// Calls `f` on every change. Drop the subscription to stop.
    pub fn subscribe(
        &self,
        f: impl Fn(&ScrollChange, &mut App) + 'static,
        cx: &mut App,
    ) -> Subscription {
        cx.subscribe(&self.state, move |_, change, cx| f(change, cx))
    }
}
