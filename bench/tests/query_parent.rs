//! A child view building its content through its parent's context while it
//! renders (#286), in the shape of Passage's arrangement: the root owns a
//! header column view, the scroll lives in another entity, and the header
//! column builds its rows through the root's [`Context`] (where the rows'
//! listeners would come from).
//!
//! Built with [`Entity::query`], a scroll renders the header column alone;
//! built with [`Entity::update`], it is a write to the root while the window
//! draws and renders the root every frame. Also an allocation gate: a
//! queried scroll frame allocates no more than one that reads the parent
//! with [`Entity::read`], and less than one that updates it.

use gpui_kit::{
    AnyView, AppContext, Context, Entity, HeadlessAppContext, IntoElement, ParentElement, Render,
    StyleRefinement, Styled, WeakEntity, Window, WindowHandle, div, px, size,
};
use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use std::{cell::Cell, rc::Rc};

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

/// The scroll state another view owns, as the arrangement's tracks view does.
struct Scroll {
    y: f32,
}

/// The root: owns the header column and builds the header rows.
struct Arrangement {
    scroll: Entity<Scroll>,
    headers: Option<Entity<Headers>>,
    tracks: u32,
    renders: Rc<Cell<u32>>,
}

impl Arrangement {
    /// The header rows, shifted by the scroll. Takes the parent's context,
    /// as rows holding the parent's listeners do.
    fn header_rows(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let _listeners_from = cx.entity_id();
        self.rows(self.scroll.read(cx).y)
    }

    fn rows(&self, y: f32) -> gpui_kit::AnyElement {
        div()
            .mt(px(-y))
            .children((0..self.tracks).map(|_| div().h(px(20.)).w(px(80.))))
            .into_any_element()
    }
}

impl Render for Arrangement {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div()
            .flex()
            .size_full()
            .children(self.headers.clone().map(|headers| {
                // A cached view: notifying it renders it alone.
                AnyView::from(headers).cached(StyleRefinement::default().w(px(80.)).h(px(100.)))
            }))
            .child(div().w(px(200.)).h(px(100.)))
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Build {
    /// Through the parent's context with `Entity::query`.
    Query,
    /// Through the parent's context with `Entity::update`.
    Update,
    /// From `Entity::read`, without the parent's context.
    Read,
}

/// The header column: its own view, built from the parent's state.
struct Headers {
    parent: WeakEntity<Arrangement>,
    build: Build,
    renders: Rc<Cell<u32>>,
    last_y: Rc<Cell<f32>>,
}

impl Render for Headers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        let last_y = self.last_y.clone();
        let build = move |parent: &Arrangement, cx: &mut Context<Arrangement>| {
            last_y.set(parent.scroll.read(cx).y);
            parent.header_rows(cx)
        };
        let rows = match self.build {
            Build::Query => self.parent.query(cx, build).ok(),
            Build::Update => self.parent.update(cx, |parent, cx| build(parent, cx)).ok(),
            Build::Read => self.parent.upgrade().map(|parent| {
                let parent = parent.read(cx);
                self.last_y.set(parent.scroll.read(cx).y);
                parent.rows(parent.scroll.read(cx).y)
            }),
        };
        div().w(px(80.)).children(rows)
    }
}

struct Mounted {
    window: WindowHandle<Arrangement>,
    scroll: Entity<Scroll>,
    root: Rc<Cell<u32>>,
    headers: Rc<Cell<u32>>,
    last_y: Rc<Cell<f32>>,
    frames: u32,
}

fn app() -> HeadlessAppContext {
    let text = gpui_kit::platform::current_platform(true).text_system();
    HeadlessAppContext::with_asset_source(text, std::sync::Arc::new(gpui_kit::assets::Assets))
}

fn mount(app: &mut HeadlessAppContext, build: Build) -> Mounted {
    let (root, headers, last_y) = (Rc::default(), Rc::default(), Rc::default());
    let scroll = app.update(|cx| cx.new(|_| Scroll { y: 0. }));
    let window = {
        let (root, headers, last_y, scroll) = (
            Rc::clone(&root),
            Rc::clone(&headers),
            Rc::clone(&last_y),
            scroll.clone(),
        );
        app.open_window(size(px(300.), px(100.)), move |_, cx| {
            cx.new(|cx| {
                let parent = cx.entity().downgrade();
                Arrangement {
                    scroll,
                    headers: Some(cx.new(|_| Headers {
                        parent,
                        build,
                        renders: headers,
                        last_y,
                    })),
                    tracks: 8,
                    renders: root,
                }
            })
        })
        .expect("open window")
    };
    app.run_until_parked();
    Mounted {
        window,
        scroll,
        root,
        headers,
        last_y,
        frames: 0,
    }
}

impl Mounted {
    /// Scrolls once and draws the frame.
    fn scroll_frame(&mut self, app: &mut HeadlessAppContext) {
        self.frames += 1;
        let y = self.frames as f32 * 7.;
        let scroll = self.scroll.clone();
        app.update_window(self.window.into(), |_, _, cx| {
            scroll.update(cx, |scroll, cx| {
                scroll.y = y;
                cx.notify();
            })
        })
        .expect("live window");
        app.run_until_parked();
    }

    /// Scrolls `frames` times; how many times the root and the header
    /// column rendered meanwhile.
    fn scroll_frames(&mut self, app: &mut HeadlessAppContext, frames: u32) -> (u32, u32) {
        let (root, headers) = (self.root.get(), self.headers.get());
        for _ in 0..frames {
            self.scroll_frame(app);
            assert_eq!(
                self.last_y.get(),
                self.frames as f32 * 7.,
                "the header column follows the scroll"
            );
        }
        (self.root.get() - root, self.headers.get() - headers)
    }

    fn close(self, app: &mut HeadlessAppContext) {
        app.update_window(self.window.into(), |_, window, _| window.remove_window())
            .expect("live window");
        app.run_until_parked();
    }
}

const FRAMES: u32 = 20;

#[test]
fn a_header_column_querying_its_parent_does_not_render_the_parent_on_scroll() {
    let mut app = app();
    let mut mounted = mount(&mut app, Build::Query);
    let (root, headers) = mounted.scroll_frames(&mut app, FRAMES);
    assert_eq!(root, 0, "scrolling rendered the root {root} times");
    assert_eq!(headers, FRAMES, "the header column renders once per frame");
    mounted.close(&mut app);
}

/// What `query` is for: built through `update`, the header column writes to
/// the root while the window draws, and every scroll frame renders the root.
#[test]
fn a_header_column_updating_its_parent_renders_the_parent_on_scroll() {
    let mut app = app();
    let mut mounted = mount(&mut app, Build::Update);
    let (root, _) = mounted.scroll_frames(&mut app, FRAMES);
    // The write is seen when the next frame is drawn: every other frame.
    assert!(root >= FRAMES / 2, "rendered the root {root} times");
    mounted.close(&mut app);
}

/// The header column read its parent: a change to the parent renders it.
#[test]
fn a_header_column_querying_its_parent_follows_the_parent() {
    let mut app = app();
    let mounted = mount(&mut app, Build::Query);
    let headers = mounted.headers.get();
    app.update_window(mounted.window.into(), |arrangement, _, cx| {
        let arrangement = arrangement.downcast::<Arrangement>().expect("root");
        arrangement.update(cx, |arrangement, cx| {
            arrangement.tracks = 9;
            cx.notify();
        })
    })
    .expect("live window");
    app.run_until_parked();
    assert!(
        mounted.headers.get() > headers,
        "the header column did not render after its parent changed"
    );
    mounted.close(&mut app);
}

/// Querying an entity while it is being updated would alias the update:
/// it panics, saying so.
#[test]
#[should_panic(expected = "cannot query")]
fn querying_an_entity_inside_its_own_update_panics() {
    let mut app = app();
    let scroll = app.update(|cx| cx.new(|_| Scroll { y: 0. }));
    app.update(|cx| {
        scroll.clone().update(cx, |_, cx| {
            scroll.query(cx, |scroll, _| scroll.y);
        })
    });
}

/// Median allocations of a scroll frame with the header column built `build`.
fn scroll_frame_allocations(app: &mut HeadlessAppContext, build: Build) -> u64 {
    let mut mounted = mount(app, build);
    for _ in 0..8 {
        mounted.scroll_frame(app);
    }
    let mut counts: Vec<u64> = (0..40)
        .map(|_| {
            count_allocations(|| mounted.scroll_frame(app))
                .expect("allocation scope")
                .1
                .allocations
        })
        .collect();
    counts.sort_unstable();
    mounted.close(app);
    counts[counts.len() / 2]
}

/// A queried scroll frame allocates what one reading the parent does (it
/// re-renders the header column alone), and less than one updating it.
#[test]
fn a_queried_scroll_frame_allocates_what_a_read_one_does() {
    let mut app = app();
    let read = scroll_frame_allocations(&mut app, Build::Read);
    let query = scroll_frame_allocations(&mut app, Build::Query);
    let update = scroll_frame_allocations(&mut app, Build::Update);
    println!("scroll frame allocations: read={read} query={query} update={update}");
    assert!(query <= read, "query {query} > read {read}");
    assert!(query < update, "query {query} >= update {update}");
}
