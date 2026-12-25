//! A child view building its content through its parent's context while it
//! renders (#286), in the shape of Passage's arrangement: the root owns a
//! header column view, the scroll lives in another entity, and the header
//! column builds its rows, with the root's click listeners, through the
//! root's [`Context`].
//!
//! Built with [`Entity::query`], a scroll renders the header column alone;
//! built with [`Entity::update`], it is a write to the root while the window
//! draws and renders the root every frame. Also an allocation gate: a
//! queried scroll frame allocates no more than one that reads the parent
//! with [`Entity::read`], and less than one that updates it.

use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_gpui::{
    AnyView, AppContext, ClickEvent, Context, Entity, HeadlessAppContext, InteractiveElement,
    IntoElement, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, PlatformInput, Render, StatefulInteractiveElement, StyleRefinement, Styled,
    WeakEntity, Window, WindowHandle, div, point, px, rgb, size,
};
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
    strip: Option<Entity<Strip>>,
    tracks: u32,
    /// The track whose header was clicked last, and how many clicks.
    selected: Option<u32>,
    clicks: u32,
    /// Whether the header rows carry the parent's click listeners.
    clickable: bool,
    renders: Rc<Cell<u32>>,
}

impl Arrangement {
    /// The header rows, shifted by the scroll. Takes the parent's context,
    /// as rows holding the parent's listeners do.
    fn header_rows(&self, cx: &mut Context<Self>) -> guiraffe_gpui::AnyElement {
        div()
            .mt(px(-self.scroll.read(cx).y))
            .children((0..self.tracks).map(|track| {
                let row = div().h(px(20.)).w(px(80.));
                if !self.clickable {
                    // Unpainted rows: see the note on
                    // `header_rows_built_inside_query_carry_the_parents_listeners`.
                    return row.into_any_element();
                }
                let row = row
                    .bg(self.row_color(track))
                    .id(("track", track as usize))
                    .child(format!("Track {track}"));
                row.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.selected = Some(track);
                    this.clicks += 1;
                    cx.notify();
                }))
                .into_any_element()
            }))
            .into_any_element()
    }

    /// The same rows read without the parent's context, so without its
    /// listeners.
    fn rows(&self, y: f32) -> guiraffe_gpui::AnyElement {
        div()
            .mt(px(-y))
            .children(
                (0..self.tracks).map(|track| div().h(px(20.)).w(px(80.)).bg(self.row_color(track))),
            )
            .into_any_element()
    }

    fn row_color(&self, track: u32) -> guiraffe_gpui::Rgba {
        if self.selected == Some(track) {
            rgb(0x3366ff)
        } else {
            rgb(0x222222)
        }
    }
}

impl Render for Arrangement {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div()
            .flex()
            .size_full()
            // A view of its own drawn before the header column, and a
            // painted sibling after it, around which a patch moves the
            // scene's indices.
            .children(self.strip.clone().map(|strip| {
                AnyView::from(strip).cached(StyleRefinement::default().w(px(4.)).h(px(100.)))
            }))
            .children(self.headers.clone().map(|headers| {
                // A cached view: notifying it renders it alone.
                AnyView::from(headers).cached(StyleRefinement::default().w(px(80.)).h(px(100.)))
            }))
            .child(div().w(px(200.)).h(px(100.)).bg(rgb(0x101010)))
    }
}

/// A painted strip drawn before the header column, as a view of its own.
struct Strip {
    color: u32,
}

impl Render for Strip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(4.)).h(px(100.)).bg(rgb(self.color))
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
    let text = guiraffe_gpui::platform::current_platform(true).text_system();
    HeadlessAppContext::with_asset_source(
        text,
        std::sync::Arc::new(guiraffe_icons::GuiraffeAssets::COMPONENT),
    )
}

fn mount(app: &mut HeadlessAppContext, build: Build, clickable: bool) -> Mounted {
    mount_with(app, build, clickable, true)
}

/// [`mount`], with or without the strip drawn before the header column.
fn mount_with(app: &mut HeadlessAppContext, build: Build, clickable: bool, strip: bool) -> Mounted {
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
                    tracks: 40,
                    strip: strip.then(|| cx.new(|_| Strip { color: 0x404040 })),
                    selected: None,
                    clickable,
                    clicks: 0,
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

    /// Scrolls to `y` and draws the frame.
    fn set_scroll(&mut self, app: &mut HeadlessAppContext, y: f32) {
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

    /// The rendered frame as text.
    fn fingerprint(&self, app: &mut HeadlessAppContext) -> String {
        app.update_window(self.window.into(), |_, window, _| {
            window.frame_fingerprint()
        })
        .expect("live window")
    }

    /// The frame drawn again in full, as text.
    fn redrawn_in_full(&self, app: &mut HeadlessAppContext) -> String {
        app.update_window(self.window.into(), |_, window, _| window.refresh())
            .expect("live window");
        app.run_until_parked();
        self.fingerprint(app)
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
    let mut mounted = mount(&mut app, Build::Query, false);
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
    let mut mounted = mount(&mut app, Build::Update, false);
    let (root, _) = mounted.scroll_frames(&mut app, FRAMES);
    // The write is seen when the next frame is drawn: every other frame.
    assert!(root >= FRAMES / 2, "rendered the root {root} times");
    mounted.close(&mut app);
}

/// The header column read its parent: a change to the parent renders it.
#[test]
fn a_header_column_querying_its_parent_follows_the_parent() {
    let mut app = app();
    let mounted = mount(&mut app, Build::Query, false);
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

impl Mounted {
    /// Clicks the header of `track`, where the scroll has put it, and draws.
    fn click_track(&self, app: &mut HeadlessAppContext, track: u32) {
        self.click_at(app, track as f32 * 20. + 10. - self.frames as f32 * 7.);
    }

    /// Clicks the header column `y` down, and draws.
    fn click_at(&self, app: &mut HeadlessAppContext, y: f32) {
        let position = point(px(40.), px(y));
        for event in [
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }),
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
            }),
        ] {
            self.input(app, event);
        }
    }

    /// Moves the pointer to `(x, y)`, and draws.
    fn move_pointer(&self, app: &mut HeadlessAppContext, x: f32, y: f32) {
        self.input(
            app,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: point(px(x), px(y)),
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
        );
    }

    fn input(&self, app: &mut HeadlessAppContext, event: PlatformInput) {
        app.update_window(self.window.into(), |_, window, cx| {
            window.dispatch_event(event, cx);
        })
        .expect("live window");
        app.run_until_parked();
    }

    /// Frames patched and refused so far.
    fn patch_stats(&self, app: &mut HeadlessAppContext) -> guiraffe_gpui::PatchStats {
        app.update_window(self.window.into(), |_, window, _| {
            window.frame_patch_stats()
        })
        .expect("live window")
    }

    /// Notifies the header column alone and draws.
    fn notify_headers(&self, app: &mut HeadlessAppContext) {
        app.update_window(self.window.into(), |root, _, cx| {
            let root = root.downcast::<Arrangement>().expect("root");
            if let Some(headers) = root.read(cx).headers.clone() {
                cx.notify(headers.entity_id());
            }
        })
        .expect("live window");
        app.run_until_parked();
    }

    /// The parent's selected track and click count.
    fn selection(&self, app: &mut HeadlessAppContext) -> (Option<u32>, u32) {
        app.update_window(self.window.into(), |root, _, cx| {
            let root = root.downcast::<Arrangement>().expect("root");
            let root = root.read(cx);
            (root.selected, root.clicks)
        })
        .expect("live window")
    }
}

/// Passage's shape in full: the header rows, painted and labelled, built
/// inside `query`, carry click handlers made with the parent's
/// `cx.listener`. A click updates the parent and renders the header column
/// again, and still lands after a frame that rendered the header column
/// alone and after a scroll.
#[test]
fn header_rows_built_inside_query_carry_the_parents_listeners() {
    let mut app = app();
    let mut mounted = mount(&mut app, Build::Query, true);

    let headers = mounted.headers.get();
    mounted.click_track(&mut app, 2);
    assert_eq!(mounted.selection(&mut app), (Some(2), 1));
    assert!(
        mounted.headers.get() > headers,
        "the header column did not render the selection"
    );

    // A frame that renders the header column alone, rebuilding the rows and
    // their listeners through `query`.
    let (root, headers) = (mounted.root.get(), mounted.headers.get());
    mounted.notify_headers(&mut app);
    assert_eq!(
        mounted.root.get(),
        root,
        "notifying the header column rendered the root"
    );
    assert_eq!(mounted.headers.get(), headers + 1);

    mounted.click_track(&mut app, 3);
    assert_eq!(mounted.selection(&mut app), (Some(3), 2));

    // After a scroll the listeners land on the rows where they moved to.
    mounted.scroll_frames(&mut app, 3);
    mounted.click_track(&mut app, 1);
    assert_eq!(mounted.selection(&mut app), (Some(1), 3));
    mounted.close(&mut app);
}

/// Passage's shape in full, scrolled 20 frames with the pointer elsewhere:
/// the rows' hitboxes move and rows come into and go out of view, and the
/// frame patch still draws the header column alone (#287).
#[test]
fn painted_clickable_header_rows_scroll_without_rendering_the_root() {
    let mut app = app();
    let mut mounted = mount(&mut app, Build::Query, true);
    mounted.move_pointer(&mut app, 250., 90.);
    let before = mounted.patch_stats(&mut app);
    let (root, headers) = mounted.scroll_frames(&mut app, FRAMES);
    let after = mounted.patch_stats(&mut app);
    assert_eq!(root, 0, "scrolling rendered the root {root} times");
    assert_eq!(headers, FRAMES);
    assert_eq!(after.refused, before.refused, "{before:?} -> {after:?}");
    // The first frame after the pointer moved is not tried as a patch (the
    // pointer is part of what a patch compares against) and draws the
    // header column through the splice; every other one is patched.
    assert!(
        after.patched - before.patched >= u64::from(FRAMES - 1),
        "{before:?} -> {after:?}"
    );

    // Clicks land on the rows where the scroll put them, those that came
    // into view among them.
    mounted.click_track(&mut app, 8);
    assert_eq!(mounted.selection(&mut app), (Some(8), 1));
    mounted.click_track(&mut app, 11);
    assert_eq!(mounted.selection(&mut app), (Some(11), 2));
    mounted.close(&mut app);
}

/// With the pointer resting on the header column, rows the scroll moves
/// under it take the hover from the one that moved away: a click without
/// moving the pointer lands on the row now under it.
#[test]
fn a_click_after_rows_scrolled_under_a_resting_pointer_lands_on_the_row_under_it() {
    let mut app = app();
    let mut mounted = mount(&mut app, Build::Query, true);
    mounted.move_pointer(&mut app, 40., 55.);
    mounted.scroll_frames(&mut app, 10);
    // 55 px down, scrolled by 70: track 6.
    mounted.click_at(&mut app, 55.);
    assert_eq!(mounted.selection(&mut app), (Some(6), 1));
    mounted.scroll_frames(&mut app, 1);
    // Scrolled by 77: still track 6.
    mounted.click_at(&mut app, 55.);
    assert_eq!(mounted.selection(&mut app), (Some(6), 2));
    mounted.scroll_frames(&mut app, 2);
    // Scrolled by 91: track 7.
    mounted.click_at(&mut app, 55.);
    assert_eq!(mounted.selection(&mut app), (Some(7), 3));
    mounted.close(&mut app);
}

/// Scrolls every row of the header column out (it then draws nothing) and
/// back in, which is patched with the scene put together again; returns the
/// patched frame and the frame drawn again in full.
fn scroll_rows_back_in(app: &mut HeadlessAppContext, mounted: &mut Mounted) -> (String, String) {
    mounted.set_scroll(app, 2000.);
    mounted.set_scroll(app, 2000.5);
    let before = mounted.patch_stats(app);
    let root = mounted.root.get();
    mounted.set_scroll(app, 30.);
    assert_eq!(mounted.patch_stats(app).patched, before.patched + 1);
    assert_eq!(
        mounted.root.get(),
        root,
        "scrolling rows in rendered the root"
    );
    (mounted.fingerprint(app), mounted.redrawn_in_full(app))
}

/// A header column that drew nothing begins where the view drawn before it
/// ends: rows scrolled back in leave that view's primitives where they were.
/// The patched frame is a full redraw's, and so is a later patch of the view
/// before it, which finds its primitives by its own range.
#[test]
fn rows_scrolled_into_an_empty_column_leave_the_view_before_it_alone() {
    let mut app = app();
    let mut mounted = mount_with(&mut app, Build::Query, true, true);
    mounted.move_pointer(&mut app, 250., 90.);
    let (patched, full) = scroll_rows_back_in(&mut app, &mut mounted);
    assert_eq!(patched, full);

    // Again, then the view before the column changes on its own.
    mounted.set_scroll(&mut app, 2000.);
    mounted.set_scroll(&mut app, 2000.5);
    mounted.set_scroll(&mut app, 30.);
    let strip = app
        .update_window(mounted.window.into(), |root, _, cx| {
            let root = root.downcast::<Arrangement>().expect("root");
            root.read(cx).strip.clone()
        })
        .expect("live window")
        .expect("strip");
    let before = mounted.patch_stats(&mut app);
    app.update_window(mounted.window.into(), |_, _, cx| {
        strip.update(cx, |strip, cx| {
            strip.color = 0x808080;
            cx.notify();
        })
    })
    .expect("live window");
    app.run_until_parked();
    assert_eq!(mounted.patch_stats(&mut app).patched, before.patched + 1);
    let patched = mounted.fingerprint(&mut app);
    assert_eq!(patched, mounted.redrawn_in_full(&mut app));
    mounted.close(&mut app);
}

/// A header column that drew nothing, first in its parent, begins where the
/// parent begins: rows scrolled back in leave the parent's start alone. The
/// patched frame is a full redraw's, and so is a later frame drawn through
/// the splice, which reuses the parent's paint around the column.
#[test]
fn rows_scrolled_into_an_empty_column_leave_its_parents_start_alone() {
    let mut app = app();
    let mut mounted = mount_with(&mut app, Build::Query, true, false);
    mounted.move_pointer(&mut app, 250., 90.);
    let (patched, full) = scroll_rows_back_in(&mut app, &mut mounted);
    assert_eq!(patched, full);

    mounted.set_scroll(&mut app, 2000.);
    mounted.set_scroll(&mut app, 2000.5);
    mounted.set_scroll(&mut app, 30.);
    // The pointer moved, which a patch does not take: drawn through the
    // splice.
    mounted.move_pointer(&mut app, 260., 95.);
    mounted.set_scroll(&mut app, 31.);
    let spliced = mounted.fingerprint(&mut app);
    assert_eq!(spliced, mounted.redrawn_in_full(&mut app));
    mounted.close(&mut app);
}

/// A view that queries itself from its own render, where it is being
/// updated.
struct SelfQuery;

impl Render for SelfQuery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        this.query(cx, |_, _| ());
        div()
    }
}

/// Querying an entity from its own render panics, saying so.
#[test]
#[should_panic(expected = "cannot query")]
fn querying_an_entity_from_its_own_render_panics() {
    let mut app = app();
    let _ = app.open_window(size(px(100.), px(100.)), |_, cx| cx.new(|_| SelfQuery));
    app.run_until_parked();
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
    let mut mounted = mount(app, build, false);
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
