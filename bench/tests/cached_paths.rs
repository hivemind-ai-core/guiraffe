use guiraffe_bench::allocator::{CountingAllocator, Counts, count_allocations};
use guiraffe_gpui::{
    App, AppContext, Context, Entity, IntoElement, Path, Render, StyleRefinement, Styled,
    TestAppContext, VisualTestContext, Window, canvas, point, px, rgb,
};
use std::{cell::Cell, rc::Rc};

const PATH_COUNT: usize = 1000;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

struct Paths(Rc<Cell<usize>>);

impl Render for Paths {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let paints = self.0.clone();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                paints.set(paints.get() + 1);
                for index in 0..PATH_COUNT {
                    let origin = bounds.origin
                        + point(px((index % 40) as f32 * 4.), px((index / 40) as f32 * 4.));
                    let mut path = Path::new(origin);
                    path.push_triangle(
                        (
                            origin,
                            origin + point(px(3.), px(0.)),
                            origin + point(px(0.), px(3.)),
                        ),
                        (point(0., 0.), point(0., 0.), point(0., 0.)),
                    );
                    window.paint_path(path, rgb(0x0055aa));
                }
            },
        )
        .size_full()
    }
}

struct Root(Entity<Paths>);

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0
            .clone()
            .cached(StyleRefinement::default().w(px(180.)).h(px(120.)))
    }
}

// Keep a named boundary for Callgrind and samply after window warm-up.
#[inline(never)]
fn draw_cached_paths_frame(window: &mut Window, cx: &mut App) {
    window.draw(cx).clear(cx);
}

#[guiraffe_gpui::test]
fn cached_paths_repaint_without_allocating(cx: &mut TestAppContext) {
    let paints = Rc::new(Cell::new(0));
    let (_, window) = cx.add_window_view(|_, cx| Root(cx.new(|_| Paths(paints.clone()))));
    window.run_until_parked();
    window.update(|window, cx| {
        for _ in 0..8 {
            window.draw(cx).clear(cx);
        }
        let initial_paints = paints.get();
        assert!(initial_paints > 0);
        assert_eq!(window.painted_path_count(), PATH_COUNT);
        let frames = std::env::var("GUIRAFFE_CACHED_PATH_FRAMES")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(8)
            .max(1);
        let (_, counts) = count_allocations(|| {
            for _ in 0..frames {
                draw_cached_paths_frame(window, cx);
            }
        })
        .expect("count cached repaints");
        assert_eq!(window.painted_path_count(), PATH_COUNT);
        assert_eq!(
            paints.get(),
            initial_paints,
            "the cached view repainted its canvas"
        );
        assert_eq!(counts, Counts::default());
    });
}

#[guiraffe_gpui::test]
fn kit_root_replays_until_child_notification_or_refresh(cx: &mut TestAppContext) {
    let paints = Rc::new(Cell::new(0));
    let (handle, child) = cx
        .update(|cx| {
            guiraffe_components::kit::base::init(cx);
            guiraffe_components::kit::base::open_window(Default::default(), cx, |_, cx| {
                cx.new(|_| Paths(paints.clone()))
            })
        })
        .expect("open Kit window");
    let mut window = VisualTestContext::from_window(handle, cx);
    window.run_until_parked();

    window.update(|window, cx| {
        for _ in 0..8 {
            draw_cached_paths_frame(window, cx);
        }
        assert_eq!(window.painted_path_count(), PATH_COUNT);
        let before = paints.get();
        assert!(before > 0);
        draw_cached_paths_frame(window, cx);
        assert_eq!(paints.get(), before);
    });

    let before = paints.get();
    window.update(|_, cx| cx.notify(child.entity_id()));
    window.update(draw_cached_paths_frame);
    assert!(paints.get() > before, "child notification did not repaint");

    let before = paints.get();
    window.update(|window, cx| {
        window.refresh();
        draw_cached_paths_frame(window, cx);
    });
    assert!(paints.get() > before, "refresh did not repaint");
}

#[test]
fn path_clones_share_vertices_until_mutated() {
    let origin = point(px(0.), px(0.));
    let mut path = Path::new(origin);
    path.push_triangle(
        (origin, point(px(3.), px(0.)), point(px(0.), px(3.))),
        (point(0., 0.), point(0., 0.), point(0., 0.)),
    );
    let original = path.scale(2.);
    let mut copy = original.clone();
    assert_eq!(copy.vertices.as_ptr(), original.vertices.as_ptr());

    copy.vertices[0].xy_position.x = original.vertices[1].xy_position.x;
    assert_ne!(copy.vertices.as_ptr(), original.vertices.as_ptr());
    assert_ne!(
        copy.vertices[0].xy_position,
        original.vertices[0].xy_position
    );
}
