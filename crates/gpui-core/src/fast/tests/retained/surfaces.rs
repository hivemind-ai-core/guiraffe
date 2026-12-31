use super::*;
use crate::prelude::*;
use crate::{Path, canvas, point};

#[derive(Default, Clone)]
struct Counts(Rc<Cell<usize>>, Rc<Cell<usize>>, Rc<Cell<Option<bool>>>);
impl Counts {
    fn get(&self) -> (usize, usize) {
        (self.0.get(), self.1.get())
    }
}
struct Surface {
    counts: Counts,
    paths: usize,
    bright: bool,
    semantic: bool,
}
impl Render for Surface {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Counts(r, p, clicked) = self.counts.clone();
        let bright = self.bright;
        let semantic = self.semantic;
        r.set(r.get() + 1);
        let n = self.paths;
        let color = if self.bright {
            crate::red()
        } else {
            crate::black()
        };
        div()
            .size_full()
            .when(semantic, |element| {
                element.child(
                    div()
                        .id("status")
                        .role(accesskit::Role::Label)
                        .aria_label(if bright { "On" } else { "Off" })
                        .absolute()
                        .size(px(5.)),
                )
            })
            .on_mouse_down(crate::MouseButton::Left, move |_, _, _| {
                clicked.set(Some(bright))
            })
            .child(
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
                    semantic: false,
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
            assert_eq!(patches(&mut cx) - base, if enabled { 41 } else { 0 });
            assert_eq!(before[0], counts[0].get());
            assert_eq!((before[1].0 + 41, before[1].1 + 41), counts[1].get());
            let changed = describe_shell(&mut cx, window);
            cx.update_window(window.into(), |_, w, _| w.set_view_retention(false))
                .unwrap();
            assert_eq!(changed, draw_shell(&mut cx, window));
        }
    }
}

#[test]
fn disjoint_live_surfaces_patch_together() {
    let mut cx = TestAppContext::single();
    let counts: [Counts; 4] = Default::default();
    let surfaces = counts.clone().map(|counts| {
        cx.new(|_| Surface {
            counts,
            paths: 2,
            bright: false,
            semantic: false,
        })
    });
    let live = surfaces.clone();
    let (window, _) = shell(&mut cx, move |cx| cx.new(|_| Stack(surfaces.into())).into());
    draw_shell(&mut cx, window);
    draw_shell(&mut cx, window);
    let before = counts.each_ref().map(Counts::get);
    let patches = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, w, _| w.frame_patch_stats().patched)
            .unwrap()
    };
    let base = patches(&mut cx);
    cx.update(|cx| {
        for (i, view) in live[1..].iter().enumerate() {
            view.update(cx, |v, cx| {
                v.bright = true;
                v.paths = i * 3;
                cx.notify()
            });
        }
    });
    assert_eq!(patches(&mut cx), base + 1);
    for (i, c) in counts.iter().enumerate() {
        let n = usize::from(i > 0);
        assert_eq!(c.get(), (before[i].0 + n, before[i].1 + n));
    }
    let changed = describe_shell(&mut cx, window);
    cx.update_window(window.into(), |_, w, _| w.set_view_retention(false))
        .unwrap();
    assert_eq!(changed, draw_shell(&mut cx, window));
}

#[test]
fn a_refused_second_gap_keeps_the_first_listener_working() {
    let mut cx = TestAppContext::single();
    let counts: [Counts; 2] = Default::default();
    let surfaces = counts.clone().map(|counts| {
        cx.new(|_| Surface {
            counts,
            paths: 2,
            bright: false,
            semantic: false,
        })
    });
    let live = surfaces.clone();
    let (window, _) = shell(&mut cx, move |cx| cx.new(|_| Stack(surfaces.into())).into());
    draw_shell(&mut cx, window);
    draw_shell(&mut cx, window);
    let patches = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, w, _| w.frame_patch_stats().patched)
            .unwrap()
    };
    cx.update_window(window.into(), |_, w, cx| {
        w.simulate_mouse_move(point(px(2.), px(50.)), cx)
    })
    .unwrap();
    draw_shell(&mut cx, window);
    let base = patches(&mut cx);
    for bright in [true, false] {
        cx.update(|cx| {
            for (i, view) in live.iter().enumerate() {
                view.update(cx, |v, cx| {
                    v.bright = bright;
                    v.semantic = i == 1;
                    cx.notify()
                });
            }
        });
        assert_eq!(patches(&mut cx), base + u64::from(!bright));
        cx.update_window(window.into(), |_, w, cx| {
            w.dispatch_event(
                crate::PlatformInput::MouseDown(crate::MouseDownEvent {
                    button: crate::MouseButton::Left,
                    position: point(px(2.), px(50.)),
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
        })
        .unwrap();
        assert_eq!(counts[0].2.take(), Some(bright));
    }
    let changed = describe_shell(&mut cx, window);
    cx.update_window(window.into(), |_, w, _| w.set_view_retention(false))
        .unwrap();
    assert_eq!(changed, draw_shell(&mut cx, window));
}

#[test]
fn active_tree_keeps_visual_patches_and_publishes_new_labels() {
    let mut cx = TestAppContext::single();
    let counts: [Counts; 2] = Default::default();
    let surfaces = counts.clone().map(|counts| {
        cx.new(|_| Surface {
            counts,
            paths: 2,
            bright: false,
            semantic: false,
        })
    });
    let live = surfaces[1].clone();
    let (window, _) = shell(&mut cx, move |cx| cx.new(|_| Stack(surfaces.into())).into());
    cx.update_window(window.into(), |_, w, _| w.set_a11y_active_for_tests(true))
        .unwrap();
    draw_shell(&mut cx, window);
    draw_shell(&mut cx, window);
    let read = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, w, _| {
            (
                w.frame_patch_stats().patched,
                format!("{:?}", crate::fast::tests::a11y::a11y_snapshot(w)),
            )
        })
        .unwrap()
    };
    let (base, tree) = read(&mut cx);
    let before = counts.each_ref().map(Counts::get);
    for (bright, semantic) in [(true, false), (true, true), (false, true), (false, false)] {
        cx.update(|cx| {
            live.update(cx, |v, cx| {
                v.bright = bright;
                v.semantic = semantic;
                cx.notify()
            })
        });
        let (patches, next) = read(&mut cx);
        assert_eq!(patches, base + 1);
        if semantic {
            assert!(next.contains(if bright { "On" } else { "Off" }));
        } else {
            assert_eq!(next, tree);
        }
        if bright && !semantic {
            assert_eq!(before[0], counts[0].get());
            assert_eq!((before[1].0 + 1, before[1].1 + 1), counts[1].get());
        }
    }
    let changed = describe_shell(&mut cx, window);
    cx.update_window(window.into(), |_, w, _| w.set_view_retention(false))
        .unwrap();
    assert_eq!(changed, draw_shell(&mut cx, window));
    assert_eq!(read(&mut cx).1, tree);
}

struct Panel(Entity<Surface>, Counts);
impl Render for Panel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Counts(r, p, _) = self.1.clone();
        r.set(r.get() + 1);
        div()
            .size_full()
            .bg(crate::white())
            .child(
                div()
                    .id("panel")
                    .w(px(150.))
                    .h(px(100.))
                    .overflow_y_scroll()
                    .child(
                        canvas(|_, _, _| (), move |_, _, _, _| p.set(p.get() + 1))
                            .h(px(20.))
                            .w(px(50.)),
                    )
                    .children((0..40).map(|_| div().h(px(20.)).bg(crate::black()))),
            )
            .child(
                div().absolute().left(px(200.)).child(
                    self.0
                        .clone()
                        .cached(StyleRefinement::default().w(px(100.)).h(px(100.))),
                ),
            )
    }
}
#[test]
fn a_live_sibling_preserves_a_composited_panel() {
    use crate::fast::layers::{COMPILED, policy::Decision};
    if !COMPILED {
        return;
    }
    let mut cx = TestAppContext::single();
    let counts = Counts::default();
    let panel = Counts::default();
    let live = cx.new(|_| Surface {
        counts: counts.clone(),
        paths: 3,
        bright: false,
        semantic: false,
    });
    let window = cx.add_window(|_, _| Panel(live.clone(), panel.clone()));
    let repaint = |cx: &mut TestAppContext| {
        window
            .update(cx, |v, w, cx| {
                w.fast_layers.forced_decision = Some(Decision::Repaint);
                v.0.update(cx, |_, cx| cx.notify());
                cx.notify();
            })
            .unwrap()
    };
    repaint(&mut cx);
    repaint(&mut cx);
    let read = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, w, _| {
            let layers = &w.rendered_frame.scene.layers.frames;
            assert_eq!(layers.len(), 1);
            (
                w.frame_patch_stats().patched,
                w.describe_rendered_frame(),
                layers[0].generation,
            )
        })
        .unwrap()
    };
    let (base, _, generation) = read(&mut cx);
    let before = (counts.get(), panel.get());
    for i in 0..5 {
        cx.update(|cx| {
            live.update(cx, |v, cx| {
                v.bright = i % 2 == 0;
                cx.notify()
            })
        });
    }
    let (patched, scene, after) = read(&mut cx);
    assert_eq!(patched, base + 5);
    assert_eq!(generation, after);
    assert_eq!(counts.get(), (before.0.0 + 5, before.0.1 + 5));
    assert_eq!(panel.get(), before.1);
    repaint(&mut cx);
    assert_eq!(scene, read(&mut cx).1);
}

#[derive(Clone, Copy)]
enum Part {
    Underlay,
    Clip,
    Playhead,
    Meter,
    Curve,
    Popover,
}
struct TrackSurface(Part, Counts, usize);
impl Render for TrackSurface {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Counts(r, p, _) = self.1.clone();
        r.set(r.get() + 1);
        let part = self.0;
        let value = self.2 as f32;
        canvas(
            |_, _, _| (),
            move |mut bounds, _, w, _| {
                p.set(p.get() + 1);
                let color = match part {
                    Part::Underlay => crate::black(),
                    Part::Clip => crate::blue(),
                    Part::Popover => crate::white(),
                    Part::Playhead => {
                        bounds.origin.x += px(value);
                        bounds.size.width = px(2.);
                        crate::red()
                    }
                    Part::Meter => {
                        bounds.size.height = px(value);
                        crate::green()
                    }
                    Part::Curve => {
                        let a = bounds.origin;
                        let mut path = Path::new(a);
                        path.line_to(a + point(px(40.), px(value)));
                        path.line_to(a + point(px(90.), px(10.)));
                        path.line_to(a);
                        w.paint_path(path, crate::red());
                        return;
                    }
                };
                w.paint_quad(crate::fill(bounds, color));
            },
        )
        .size_full()
    }
}
struct Arrangement([Entity<TrackSurface>; 9]);
impl Render for Arrangement {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let surface = |i: usize, x: f32, y: f32, width: f32, height: f32| {
            div().absolute().left(px(x)).top(px(y)).child(
                self.0[i]
                    .clone()
                    .cached(StyleRefinement::default().w(px(width)).h(px(height))),
            )
        };
        div()
            .size_full()
            .child(surface(0, 0., 0., 450., 200.))
            .child(surface(1, 10., 10., 140., 60.))
            .child(surface(2, 80., 30., 140., 60.))
            .child(surface(3, 0., 0., 230., 180.))
            .children((0..3).map(|i| surface(4 + i, 260. + 20. * i as f32, 10., 15., 150.)))
            .child(surface(7, 5., 90., 180., 80.))
            .child(crate::deferred(
                crate::anchored().position(point(px(120.), px(50.))).child(
                    self.0[8]
                        .clone()
                        .cached(StyleRefinement::default().w(px(90.)).h(px(50.))),
                ),
            ))
    }
}

#[test]
fn arrangement_patches_live_values_under_an_open_popover() {
    use Part::*;
    let mut cx = TestAppContext::single();
    let parts = [
        Underlay, Clip, Clip, Playhead, Meter, Meter, Meter, Curve, Popover,
    ];
    let counts: [Counts; 9] = Default::default();
    let surfaces =
        std::array::from_fn(|i| cx.new(|_| TrackSurface(parts[i], counts[i].clone(), 10)));
    let live = surfaces.clone();
    let (window, host) = shell(&mut cx, move |cx| cx.new(|_| Arrangement(surfaces)).into());
    draw_shell(&mut cx, window);
    draw_shell(&mut cx, window);
    let before = counts.each_ref().map(Counts::get);
    let renders = host.get();
    let patches = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, w, _| w.frame_patch_stats().patched)
            .unwrap()
    };
    let base = patches(&mut cx);
    for value in [26, 35, 47] {
        cx.update(|cx| {
            for view in &live[3..8] {
                view.update(cx, |v, cx| {
                    v.2 = value;
                    cx.notify()
                });
            }
        });
    }
    assert_eq!(patches(&mut cx), base + 3);
    assert_eq!(host.get(), renders);
    for (i, c) in counts.iter().enumerate() {
        let n = if (3..8).contains(&i) { 3 } else { 0 };
        assert!(before[i].1 > 0);
        assert_eq!(c.get(), (before[i].0 + n, before[i].1 + n), "surface {i}");
    }
    let changed = describe_shell(&mut cx, window);
    cx.update_window(window.into(), |_, w, _| w.set_view_retention(false))
        .unwrap();
    assert_eq!(changed, draw_shell(&mut cx, window));
}

#[test]
fn an_idle_scroll_panel_without_a_record_allows_sibling_patches() {
    if !crate::fast::layers::COMPILED {
        return;
    }
    struct Readout(u32);
    impl Render for Readout {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            // Change a quad too, so the no-op test text system still paints a change.
            div()
                .size_full()
                .bg(crate::rgb(0x101010 + self.0))
                .child(format!("tick {}", self.0))
        }
    }

    struct Host {
        builds: Rc<Cell<usize>>,
        scroll: crate::ScrollHandle,
        readout: Entity<Readout>,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.builds.set(self.builds.get() + 1);
            div()
                .size_full()
                .bg(crate::white())
                .child(
                    div()
                        .id("panel")
                        .w(px(200.))
                        .h(px(40.))
                        .overflow_x_scroll()
                        .track_scroll(&self.scroll)
                        .child(div().w(px(400.)).h(px(20.)).bg(crate::red())),
                )
                .child(
                    self.readout
                        .clone()
                        .cached(StyleRefinement::default().w(px(200.)).h(px(20.))),
                )
        }
    }

    let mut cx = TestAppContext::single();
    let builds = Rc::new(Cell::new(0));
    let scroll = crate::ScrollHandle::new();
    let readout = cx.new(|_| Readout(0));
    let window = cx.add_window({
        let builds = builds.clone();
        let scroll = scroll.clone();
        let readout = readout.clone();
        move |_, _| Host {
            builds,
            scroll,
            readout,
        }
    });
    let patches = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, w, _| w.frame_patch_stats().patched)
            .unwrap()
    };
    cx.update_window(window.into(), |_, w, cx| {
        w.draw(cx).clear(cx);
        w.simulate_mouse_move(point(px(10.), px(10.)), cx);
        w.draw(cx).clear(cx);
    })
    .unwrap();

    // Compare the same ten ticks before and after the first wheel event.
    for scrolled in [false, true] {
        let before = patches(&mut cx);
        if scrolled {
            cx.update_window(window.into(), |_, w, cx| {
                w.dispatch_event(
                    crate::PlatformInput::Scroll(crate::ScrollEvent {
                        position: point(px(10.), px(10.)),
                        delta: crate::ScrollDelta::Pixels(point(px(-30.), px(0.))),
                        touch_phase: crate::TouchPhase::Moved,
                        ..Default::default()
                    }),
                    cx,
                );
                assert!(w.fast_layers.scrolls.any_scrolled());
                cx.notify(readout.entity_id());
            })
            .unwrap();
            assert_eq!(scroll.offset().x, px(-30.));
            assert_eq!(patches(&mut cx), before, "active scroll must draw in full");
        }
        cx.update_window(window.into(), |_, w, _| {
            assert!(!w.fast_layers.scrolls.any_scrolled());
            assert_eq!(w.fast_layers.layers.len(), usize::from(scrolled));
            for layer in w.fast_layers.layers.values() {
                assert!(!layer.rows.list && layer.record.is_none());
            }
        })
        .unwrap();
        let host_builds = builds.get();
        for _ in 0..10 {
            cx.update(|cx| {
                readout.update(cx, |row, cx| {
                    row.0 += 1;
                    cx.notify();
                })
            });
        }
        assert_eq!(patches(&mut cx) - before, 10);
        assert_eq!(builds.get(), host_builds);
    }
    cx.update_window(window.into(), |_, w, cx| {
        let patched = w.describe_rendered_frame();
        w.set_view_retention(false);
        w.draw(cx).clear(cx);
        assert_eq!(patched, w.describe_rendered_frame());
    })
    .unwrap();
}
