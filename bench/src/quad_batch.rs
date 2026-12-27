//! A piano roll's overlapping quads (#277): about 10,000 rectangles (grid lines, notes that
//! overlap their neighbours, velocity stems) in one canvas, painted one by one with
//! `paint_quad` or as one [`RetainedQuads`] batch. Each step changes what is drawn as a
//! piano roll does and draws the frame: a click recolours one note, a zoom rescales every
//! quad, a marquee grows or shrinks the selection. Every step rebuilds the batch; what the
//! batch saves is the bounds tree insertion and draw-order sort of each quad.
//!
//! The fixture is per thread and per mode, warmed before timing: setup and the first frames
//! are not measured.
use guiraffe_components::RetainedQuads;
use guiraffe_core::PaintContext;
use guiraffe_gpui::{
    AppContext, Bounds, Context, Entity, HeadlessAppContext, Hsla, IntoElement, ParentElement,
    Pixels, Render, Styled, Window, WindowHandle, canvas, div, fill, hsla, point, px, size,
};
use std::{cell::RefCell, mem::ManuallyDrop, rc::Rc, sync::Arc};

/// How the roll paints its quads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// `Window::paint_quad` per quad.
    OneByOne,
    /// One [`RetainedQuads`] batch.
    Batched,
}

/// What a step changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// Recolours one note.
    Click,
    /// Rescales the roll horizontally by 10 percent and back.
    Zoom,
    /// Grows or shrinks the selection by 1,500 notes.
    Marquee,
    /// Nothing: the roll is drawn again unchanged (another view re-rendered).
    Steady,
}

const NOTES: usize = 9_000;
const NOTES_PER_ROW: usize = 150;
const STEMS: usize = 800;
const VERTICAL_LINES: usize = 160;
const HORIZONTAL_LINES: usize = 60;
/// Quads per frame: grid lines, notes and stems.
pub const QUADS: usize = VERTICAL_LINES + HORIZONTAL_LINES + NOTES + STEMS;

const WIDTH: f32 = 1600.;
const HEIGHT: f32 = 900.;

#[derive(Clone)]
struct RollState {
    zoom: f32,
    clicked: usize,
    click_on: bool,
    selected: usize,
}

struct Roll {
    mode: Mode,
    state: Rc<RefCell<RollState>>,
    quads: Rc<RefCell<RetainedQuads>>,
}

fn note_color(i: usize, state: &RollState) -> Hsla {
    if state.click_on && i == state.clicked {
        hsla(0.1, 0.9, 0.6, 1.)
    } else if i < state.selected {
        hsla(0.55, 0.8, 0.6, 0.9)
    } else {
        hsla(0.6, 0.5, 0.35 + (i % 7) as f32 * 0.03, 0.9)
    }
}

/// Every quad of the roll, in drawing order, as `paint` receives them.
fn for_each_quad(
    state: &RollState,
    origin: guiraffe_gpui::Point<Pixels>,
    mut paint: impl FnMut(Bounds<Pixels>, Hsla),
) {
    let column = 10. * state.zoom;
    let row = HEIGHT / HORIZONTAL_LINES as f32;
    let at = |x: f32, y: f32, w: f32, h: f32| {
        Bounds::new(origin + point(px(x), px(y)), size(px(w), px(h)))
    };
    let line = hsla(0., 0., 0.25, 1.);
    for i in 0..VERTICAL_LINES {
        paint(at(i as f32 * column, 0., 1., HEIGHT), line);
    }
    for i in 0..HORIZONTAL_LINES {
        paint(at(0., i as f32 * row, WIDTH, 1.), line);
    }
    // Each note spans two and a half columns, so it overlaps the next two and the lines.
    for i in 0..NOTES {
        let x = (i % NOTES_PER_ROW) as f32 * column;
        let y = (i / NOTES_PER_ROW) as f32 * row;
        paint(at(x, y + 1., column * 2.5, row - 2.), note_color(i, state));
    }
    // Velocity stems along the bottom, over the notes there.
    for i in 0..STEMS {
        let x = i as f32 * column * 0.2;
        let h = 20. + (i % 13) as f32 * 4.;
        paint(at(x, HEIGHT - h, 2., h), hsla(0.3, 0.7, 0.5, 1.));
    }
}

impl Render for Roll {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (mode, state, quads) = (self.mode, self.state.clone(), self.quads.clone());
        div().size_full().child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    let p = &mut PaintContext::new(bounds, window, cx);
                    let state = state.borrow();
                    match mode {
                        Mode::OneByOne => {
                            for_each_quad(&state, bounds.origin, |b, c| p.paint_quad(fill(b, c)))
                        }
                        Mode::Batched => {
                            quads.borrow_mut().paint(p, bounds.origin, |batch| {
                                for_each_quad(&state, bounds.origin, |b, c| batch.fill(b, c))
                            });
                        }
                    }
                },
            )
            .size_full(),
        )
    }
}

/// A headless window drawing the roll.
pub struct Fixture {
    cx: HeadlessAppContext,
    window: WindowHandle<Roll>,
    roll: Entity<Roll>,
    turn: bool,
}

impl Fixture {
    /// Opens the roll in `mode` and draws it twice.
    pub fn new(mode: Mode) -> anyhow::Result<Self> {
        let text = guiraffe_gpui::platform::current_platform(true).text_system();
        let mut cx = HeadlessAppContext::with_platform(
            text,
            Arc::new(guiraffe_icons::GuiraffeAssets::COMPONENT),
            guiraffe_gpui::platform::current_headless_renderer,
        );
        cx.update(guiraffe_components::init);
        let mut roll = None;
        let window = cx.open_window(size(px(WIDTH), px(HEIGHT)), |_, cx| {
            let entity = cx.new(|_| Roll {
                mode,
                state: Rc::new(RefCell::new(RollState {
                    zoom: 1.,
                    clicked: NOTES / 2,
                    click_on: false,
                    selected: 0,
                })),
                quads: Rc::new(RefCell::new(RetainedQuads::new())),
            });
            roll = Some(entity.clone());
            entity
        })?;
        let roll = roll.ok_or_else(|| anyhow::anyhow!("the roll was not opened"))?;
        let mut fixture = Fixture {
            cx,
            window,
            roll,
            turn: false,
        };
        fixture.draw()?;
        fixture.draw()?;
        Ok(fixture)
    }

    fn draw(&mut self) -> anyhow::Result<()> {
        self.cx.update_window(self.window.into(), |_, window, cx| {
            window.draw(cx).clear(cx);
        })?;
        Ok(())
    }

    /// Makes the change `step` stands for and draws the frame.
    pub fn step(&mut self, step: Step) -> anyhow::Result<()> {
        self.turn = !self.turn;
        let turn = self.turn;
        self.cx.update(|cx| {
            self.roll.update(cx, |roll, cx| {
                {
                    let mut state = roll.state.borrow_mut();
                    match step {
                        Step::Click => state.click_on = turn,
                        Step::Zoom => state.zoom = if turn { 1.1 } else { 1. },
                        Step::Marquee => state.selected = if turn { 3_000 } else { 1_500 },
                        Step::Steady => {}
                    }
                }
                if step != Step::Steady {
                    roll.quads.borrow_mut().invalidate();
                }
                cx.notify();
            })
        });
        self.draw()
    }

    /// How many quads the last frame drew.
    pub fn painted_quads(&mut self) -> anyhow::Result<usize> {
        self.cx.update_window(self.window.into(), |_, window, _| {
            window.painted_quad_count()
        })
    }

    /// How many scene entries (paint operations) the last frame recorded.
    pub fn scene_entries(&mut self) -> anyhow::Result<usize> {
        self.cx.update_window(self.window.into(), |_, window, _| {
            window.painted_scene_entries()
        })
    }
}

thread_local! {
    // Never dropped: tearing a window down while thread-locals are destroyed reaches
    // GPUI's own, already gone.
    static FIXTURES: RefCell<[Option<ManuallyDrop<Fixture>>; 2]> = const { RefCell::new([None, None]) };
}

/// Runs `step` on this thread's roll painted in `mode`, opening it first if needed.
pub fn run(mode: Mode, step: Step) {
    FIXTURES.with(|fixtures| {
        let mut fixtures = fixtures.borrow_mut();
        let slot = &mut fixtures[mode as usize];
        if slot.is_none() {
            match Fixture::new(mode) {
                Ok(fixture) => *slot = Some(ManuallyDrop::new(fixture)),
                Err(error) => panic!("quad batch benchmark setup failed: {error:#}"),
            }
        }
        if let Some(fixture) = slot.as_mut()
            && let Err(error) = fixture.step(step)
        {
            panic!("quad batch benchmark step failed: {error:#}");
        }
    });
}

/// Opens both rolls and takes every step once, outside measurement.
pub fn prepare() {
    for mode in [Mode::OneByOne, Mode::Batched] {
        for step in [Step::Click, Step::Zoom, Step::Marquee, Step::Steady] {
            run(mode, step);
            run(mode, step);
        }
    }
}
