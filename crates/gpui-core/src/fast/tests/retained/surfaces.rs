use super::*;
use crate::{Path, canvas, point};

#[derive(Default, Clone)]
struct Counts(Rc<Cell<usize>>, Rc<Cell<usize>>);
impl Counts {
    fn get(&self) -> (usize, usize) {
        (self.0.get(), self.1.get())
    }
}
struct Surface {
    counts: Counts,
    paths: usize,
    bright: bool,
}
impl Render for Surface {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Counts(r, p) = self.counts.clone();
        r.set(r.get() + 1);
        let n = self.paths;
        let color = if self.bright {
            crate::red()
        } else {
            crate::black()
        };
        div().size_full().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, w, _| {
                    p.set(p.get() + 1);
                    for i in 0..n {
                        let a = bounds.origin
                            + point(px((i % 32) as f32 * 3.), px((i / 32) as f32 * 3.));
                        let mut path = Path::new(a);
                        path.line_to(a + point(px(2.), px(0.)));
                        path.line_to(a + point(px(2.), px(2.)));
                        path.line_to(a);
                        w.paint_path(path, color);
                    }
                },
            )
            .size_full(),
        )
    }
}
struct Stack(Vec<Entity<Surface>>);
impl Render for Stack {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .children(self.0.iter().enumerate().map(|(i, s)| {
                div().absolute().left(px(i as f32 * 5.)).child(
                    s.clone()
                        .cached(StyleRefinement::default().w(px(100.)).h(px(100.))),
                )
            }))
    }
}
#[test]
fn path_slots_match_a_full_draw() {
    for vary in [false, true] {
        for enabled in [false, true] {
            let mut cx = TestAppContext::single();
            let counts = [Counts::default(), Counts::default()];
            let surfaces = counts.clone().map(|counts| {
                cx.new(|_| Surface {
                    counts,
                    paths: 512,
                    bright: false,
                })
            });
            let live = surfaces[1].clone();
            let (window, _) = shell(&mut cx, move |cx| cx.new(|_| Stack(surfaces.into())).into());
            cx.update_window(window.into(), |_, w, _| {
                w.retained_state.patch.enabled = enabled
            })
            .unwrap();
            draw_shell(&mut cx, window);
            draw_shell(&mut cx, window);
            let before = counts.each_ref().map(Counts::get);
            let patches = |cx: &mut TestAppContext| {
                cx.update_window(window.into(), |_, w, _| w.frame_patch_stats().patched)
                    .unwrap()
            };
            let base = patches(&mut cx);
            let start = std::time::Instant::now();
            for i in 0..41 {
                cx.update(|cx| {
                    live.update(cx, |v, cx| {
                        v.bright = i % 2 == 0;
                        v.paths = 512 + usize::from(vary && v.bright);
                        cx.notify()
                    })
                });
            }
            eprintln!(
                "vary={vary} patch={enabled} {:?} patches={}",
                start.elapsed() / 41,
                patches(&mut cx) - base
            );
            assert_eq!(patches(&mut cx)-base,if enabled {41} else {0});
            assert_eq!(before[0], counts[0].get());
            assert_eq!((before[1].0 + 41, before[1].1 + 41), counts[1].get());
            let changed = describe_shell(&mut cx, window);
            cx.update_window(window.into(), |_, w, _| w.set_view_retention(false))
                .unwrap();
            assert_eq!(changed, draw_shell(&mut cx, window));
        }
    }
}
