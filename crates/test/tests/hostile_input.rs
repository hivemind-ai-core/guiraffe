//! Input an app can get wrong, or get from its users, that must not take a window down: each
//! case draws a few frames with real text shaping and the headless renderer.

use std::{ops::Range, panic::AssertUnwindSafe, sync::Arc, time::Duration};

use guiraffe_gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, Bounds, BoxShadow, Context,
    HeadlessAppContext, HighlightStyle, Image, ImageFormat, InteractiveElement, IntoElement,
    ListAlignment, ListSizingBehavior, ListState, ParentElement, PathBuilder, Render, RenderImage,
    ScrollHandle, ScrollStrategy, SharedString, StatefulInteractiveElement, StrikethroughStyle,
    Styled, StyledText, TextRun, UniformListScrollHandle, Window, anchored, canvas, deferred, div,
    fill, hsla, img, linear_color_stop, linear_gradient, list, point, px, relative, size, svg,
    uniform_list,
};

type Build = Box<dyn Fn(usize, &mut Window, &mut App) -> AnyElement>;

struct Case(Build, usize);
impl Render for Case {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.1 += 1;
        div().size_full().child((self.0)(self.1, window, cx))
    }
}

struct Cases(Vec<(String, Build)>);
impl Cases {
    fn add<E: IntoElement>(
        &mut self,
        name: impl Into<String>,
        build: impl Fn(usize, &mut Window, &mut App) -> E + 'static,
    ) {
        self.0.push((
            name.into(),
            Box::new(move |frame, window, cx| build(frame, window, cx).into_any_element()),
        ));
    }
}

fn app() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        guiraffe_gpui::platform::current_platform(true).text_system(),
        Arc::new(guiraffe_icons::GuiraffeAssets::default()),
        guiraffe_gpui::platform::current_headless_renderer,
    )
}

/// Draw `build` for three frames and render the last. The error is the panic message.
fn draw(cx: &mut HeadlessAppContext, build: Build) -> Result<(), String> {
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        let window = cx
            .open_window(size(px(300.), px(200.)), |_, cx| cx.new(|_| Case(build, 0)))
            .expect("window");
        for _ in 0..3 {
            cx.update_window(window.into(), |root, window, cx| {
                let _ = window.draw(cx);
                cx.notify(root.entity_id());
            })
            .expect("draw");
            cx.run_until_parked();
        }
        // It cannot render a window without an area, and says so.
        let _ = cx.capture_screenshot(window.into());
        cx.update_window(window.into(), |_, window, _| window.remove_window())
            .expect("close");
        cx.run_until_parked();
    }))
    .map_err(|payload| {
        let text = payload.downcast_ref::<String>().cloned();
        text.or_else(|| payload.downcast_ref::<&str>().map(ToString::to_string))
            .unwrap_or_default()
    })
}

fn sizes(cases: &mut Cases) {
    for (label, v) in [
        ("zero", 0.),
        ("negative", -50.),
        ("nan", f32::NAN),
        ("infinite", f32::INFINITY),
        ("huge", 1e30),
    ] {
        let v = px(v);
        cases.add(format!("{label} size"), move |_, _, _| {
            div().w(v).h(v).bg(hsla(0., 1., 0.5, 1.)).child("text")
        });
        cases.add(format!("{label} padding, margin, gap"), move |_, _, _| {
            div().flex().p(v).m(v).gap(v).child("a").child("b")
        });
        cases.add(format!("{label} border and radius"), move |_, _, _| {
            div()
                .size(px(40.))
                .border(v)
                .rounded(v)
                .border_color(hsla(0., 1., 0.5, 1.))
                .bg(hsla(0.5, 1., 0.5, 1.))
        });
        cases.add(format!("{label} clip"), move |_, _, _| {
            div()
                .size(px(40.))
                .rounded(v)
                .overflow_hidden()
                .child(div().size(px(80.)).bg(hsla(0.5, 1., 0.5, 1.)))
        });
        cases.add(format!("{label} shadow"), move |_, _, _| {
            let mut shadow = BoxShadow::new(v, v, hsla(0., 0., 0., 1.));
            shadow.blur_radius = v;
            shadow.spread_radius = v;
            div().size(px(40.)).shadow(vec![shadow])
        });
        cases.add(format!("{label} font size"), move |_, _, _| {
            div().text_size(v).child("Some text\nin two lines")
        });
        cases.add(format!("{label} line height"), move |_, _, _| {
            div().line_height(v).child("Some text\nin two lines")
        });
        cases.add(format!("{label} text width"), move |_, _, _| {
            div()
                .w(v)
                .child(div().truncate().child("Some text to cut"))
                .child("Some text to wrap")
                .child(
                    div()
                        .line_clamp(2)
                        .text_ellipsis()
                        .child("Some text to clamp"),
                )
        });
        cases.add(format!("{label} fraction, opacity"), move |_, _, _| {
            div()
                .size(relative(f32::from(v)))
                .opacity(f32::from(v))
                .bg(hsla(f32::from(v), f32::from(v), f32::from(v), f32::from(v)))
                .child("x")
        });
        cases.add(format!("{label} uniform list row"), move |_, _, _| {
            uniform_list("rows", 100, move |range, _, _| {
                range.map(|_| div().h(v).child("row")).collect()
            })
            .size_full()
        });
        cases.add(format!("{label} uniform list"), move |_, _, _| {
            uniform_list("rows", 100, move |range, _, _| {
                range.map(|_| div().h(px(20.)).child("row")).collect()
            })
            .h(v)
        });
        let state = ListState::new(100, ListAlignment::Top, v);
        cases.add(format!("{label} list row, overdraw"), move |_, _, _| {
            list(state.clone(), move |_, _, _| {
                div().h(v).child("row").into_any_element()
            })
            .size_full()
        });
        let state = ListState::new(100, ListAlignment::Bottom, px(10.));
        cases.add(format!("{label} list"), move |_, _, _| {
            list(state.clone(), |_, _, _| {
                div().child("row").into_any_element()
            })
            .with_sizing_behavior(ListSizingBehavior::Infer)
            .w(v)
            .max_h(v)
        });
        cases.add(format!("{label} scroll"), move |_, _, _| {
            let handle = ScrollHandle::new();
            handle.set_offset(point(v, v));
            handle.scroll_to_item(9);
            div()
                .id("scroll")
                .size(px(50.))
                .overflow_scroll()
                .track_scroll(&handle)
                .child(div().size(px(100.)))
        });
        cases.add(format!("{label} anchored"), move |_, _, _| {
            deferred(
                anchored()
                    .position(point(v, v))
                    .snap_to_window_with_margin(v)
                    .child(div().size(px(50.)).child("popup")),
            )
        });
        cases.add(format!("{label} canvas paint"), move |_, _, _| {
            canvas(
                |_, _, _| (),
                move |_, (), window, cx| {
                    let bounds = Bounds::new(point(v, v), size(v, v));
                    window.paint_quad(fill(bounds, hsla(0., 1., 0.5, 1.)));
                    window.paint_quad(fill(
                        Bounds::new(point(px(1.), px(1.)), size(px(50.), px(50.))),
                        linear_gradient(
                            f32::from(v),
                            linear_color_stop(hsla(0., 1., 0.5, 1.), f32::from(v)),
                            linear_color_stop(hsla(0.5, 1., 0.5, 1.), f32::from(v)),
                        ),
                    ));
                    for builder in [PathBuilder::stroke(v), PathBuilder::fill()] {
                        let mut builder = builder;
                        builder.move_to(point(px(1.), px(1.)));
                        builder.line_to(point(v, px(20.)));
                        builder.curve_to(point(px(9.), v), point(v, v));
                        if let Ok(path) = builder.build() {
                            window.paint_path(path, hsla(0., 1., 0.5, 1.));
                        }
                    }
                    let line = window.text_system().shape_line(
                        "abc".into(),
                        v,
                        &[TextRun {
                            len: 3,
                            ..TextRun::default()
                        }],
                        Some(v),
                    );
                    let _ = line.paint(
                        point(v, v),
                        v,
                        guiraffe_gpui::TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    window.with_content_mask(
                        Some(guiraffe_gpui::ContentMask {
                            bounds,
                            ..Default::default()
                        }),
                        |window| {
                            window.paint_quad(fill(bounds, hsla(0., 1., 0.5, 1.)));
                        },
                    );
                },
            )
            .size_full()
        });
        cases.add(format!("{label} svg and image size"), move |_, _, _| {
            div()
                .child(
                    svg()
                        .path("icons/check.svg")
                        .size(v)
                        .text_color(hsla(0., 1., 0.5, 1.)),
                )
                .child(img(png(3, 3)).size(v))
        });
        cases.add(format!("{label} grid gap"), move |_, _, _| {
            div().grid().grid_cols(3).gap(v).child("a").child("b")
        });
    }
}

fn png(w: u32, h: u32) -> Arc<Image> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(w, h)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("encode");
    Arc::new(Image::from_bytes(ImageFormat::Png, bytes.into_inner()))
}

fn strings(cases: &mut Cases) {
    let long = "x".repeat(200_000);
    let strings: Vec<(&str, String)> = vec![
        ("empty", String::new()),
        ("newlines", "\n\n\r\n\r\n".into()),
        ("lone cr", "a\rb".into()),
        (
            "nul and controls",
            "a\0b\u{1}\u{1b}[31m\u{7f}\u{85}\u{2028}\u{2029}".into(),
        ),
        ("tabs", "\t\ta\tb".into()),
        ("bidi", "abc אבג \u{202e}def\u{202c} \u{2066}مرحبا".into()),
        ("emoji zwj", "👩‍👩‍👧‍👦🏳️‍🌈🇩🇪e\u{301}\u{fe0f}\u{200d}".into()),
        ("lone marks", "\u{301}\u{301}\u{20dd}".into()),
        ("zalgo", format!("a{}", "\u{301}".repeat(3000))),
        ("private use", "\u{e000}\u{10ffff}\u{fffe}\u{feff}".into()),
        ("long line", long),
        ("wide unicode", "𒐫﷽꧅".repeat(50)),
    ];
    for (label, text) in strings {
        let text = SharedString::from(text);
        let t = text.clone();
        cases.add(format!("{label} string"), move |_, _, _| {
            div()
                .w(px(80.))
                .child(t.clone())
                .child(div().truncate().child(t.clone()))
                .child(div().line_clamp(2).text_ellipsis().child(t.clone()))
                .child(div().text_ellipsis_start().child(t.clone()))
                .child(div().whitespace_nowrap().child(t.clone()))
        });
        let t = text.clone();
        cases.add(
            format!("{label} string as id, family, path"),
            move |_, _, _| {
                div()
                    .id(t.clone())
                    .font_family(t.clone())
                    .child(svg().path(t.clone()).size(px(10.)))
                    .child(img(t.clone()).size(px(10.)))
                    .child("text")
            },
        );
        let t = text.clone();
        cases.add(format!("{label} string shape_line"), move |_, _, _| {
            let t = t.clone();
            canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| {
                    let run = TextRun {
                        len: t.len(),
                        ..TextRun::default()
                    };
                    let line = window
                        .text_system()
                        .shape_line(t.clone(), px(14.), &[run], None);
                    let _ = line.paint(
                        bounds.origin,
                        px(20.),
                        guiraffe_gpui::TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                },
            )
            .size_full()
        });
        let t = text;
        cases.add(format!("{label} string highlighted"), move |_, _, _| {
            let style = HighlightStyle {
                strikethrough: Some(StrikethroughStyle::default()),
                ..HighlightStyle::default()
            };
            StyledText::new(t.clone()).with_highlights(vec![(0..t.len(), style)])
        });
    }
}

fn ranges(cases: &mut Cases) {
    let highlight = |ranges: Vec<Range<usize>>| {
        move |_: usize, _: &mut Window, _: &mut App| {
            let style = HighlightStyle {
                color: Some(hsla(0., 1., 0.5, 1.)),
                ..HighlightStyle::default()
            };
            StyledText::new("héllo wörld")
                .with_highlights(ranges.iter().cloned().map(|r| (r, style)))
        }
    };
    cases.add("highlight past the end", highlight(vec![0..500]));
    cases.add("highlight starting past the end", highlight(vec![400..500]));
    cases.add("highlight inside a character", highlight(vec![0..2]));
    #[allow(clippy::reversed_empty_ranges)]
    cases.add("highlight reversed", highlight(vec![5..3]));
    cases.add("highlights overlapping", highlight(vec![0..6, 4..8]));
    cases.add("highlights unsorted", highlight(vec![6..8, 0..4]));
    for (label, lens) in [
        ("short", vec![3]),
        ("long", vec![50]),
        ("split character", vec![2, 11]),
        ("none", vec![]),
    ] {
        cases.add(format!("text runs: {label}"), move |_, _, _| {
            let runs = lens
                .iter()
                .map(|&len| TextRun {
                    len,
                    ..TextRun::default()
                })
                .collect();
            StyledText::new("héllo wörld").with_runs(runs)
        });
        let lens: Vec<usize> = match label {
            "short" => vec![3],
            "long" => vec![50],
            "split character" => vec![2, 11],
            _ => vec![],
        };
        cases.add(format!("shape_line runs: {label}"), move |_, _, _| {
            let lens = lens.clone();
            canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| {
                    let runs: Vec<_> = lens
                        .iter()
                        .map(|&len| TextRun {
                            len,
                            ..TextRun::default()
                        })
                        .collect();
                    let line =
                        window
                            .text_system()
                            .shape_line("héllo wörld".into(), px(14.), &runs, None);
                    let _ = line.x_for_index(500);
                    let _ = line.index_for_x(px(f32::NAN));
                    let _ = line.paint(
                        bounds.origin,
                        px(20.),
                        guiraffe_gpui::TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                },
            )
        });
    }
    cases.add("text layout read before drawing", |_, _, _| {
        let text = StyledText::new("hello");
        let layout = text.layout().clone();
        let _ = layout.index_for_position(point(px(1.), px(1.)));
        let _ = layout.position_for_index(3);
        let _ = layout.line_layout_for_index(3);
        let _ = layout.line_layouts();
        let _ = layout.text();
        let _ = layout.wrapped_text();
        let _ = layout.len();
        let _ = layout.line_height();
        let _ = layout.bounds();
        text
    });
}

fn lists(cases: &mut Cases) {
    let handle = UniformListScrollHandle::new();
    cases.add("uniform list: scroll past the end", move |frame, _, _| {
        handle.scroll_to_item(10_000 * frame, ScrollStrategy::Center);
        uniform_list("rows", 10, |range, _, _| {
            range.map(|i| div().child(i.to_string())).collect()
        })
        .track_scroll(&handle)
        .size_full()
    });
    let handle = UniformListScrollHandle::new();
    cases.add(
        "uniform list: shrinks while scrolled",
        move |frame, _, _| {
            let count = [1000, 3, 0][(frame - 1).min(2)];
            handle.scroll_to_item(999, ScrollStrategy::Bottom);
            uniform_list("rows", count, |range, _, _| {
                range.map(|i| div().child(i.to_string())).collect()
            })
            .track_scroll(&handle)
            .size_full()
        },
    );
    cases.add("uniform list: too few rows returned", |_, _, _| {
        uniform_list("rows", 100, |_, _, _| Vec::<AnyElement>::new()).size_full()
    });
    cases.add("uniform list: too many rows returned", |_, _, _| {
        uniform_list("rows", 3, |_, _, _| {
            (0..50).map(|_| div().child("x")).collect()
        })
        .size_full()
    });
    cases.add("uniform list: measured item out of range", |_, _, _| {
        uniform_list("rows", 3, |range, _, _| {
            range.map(|_| div().child("x")).collect()
        })
        .with_width_from_item(Some(77))
        .size_full()
    });
    cases.add("uniform list: usize::MAX rows", |_, _, _| {
        uniform_list("rows", usize::MAX, |range, _, _| {
            range.map(|_| div().child("x")).collect()
        })
        .size_full()
    });
    type Act = fn(&ListState);
    let acts: [(&str, Act); 9] = [
        ("scroll_to far", |s| {
            s.scroll_to(guiraffe_gpui::ListOffset {
                item_ix: 500,
                offset_in_item: px(5.),
            });
        }),
        ("reveal far", |s| s.scroll_to_reveal_item(500)),
        ("splice past the end", |s| s.splice(5..500, 3)),
        ("splice far past the end", |s| s.splice(400..500, 3)),
        #[allow(clippy::reversed_empty_ranges)]
        ("splice reversed", |s| s.splice(5..2, 3)),
        ("remeasure past the end", |s| s.remeasure_items(5..500)),
        ("reset to none", |s| s.reset(0)),
        ("scroll by nan", |s| s.scroll_by(px(f32::NAN))),
        ("bounds for far item", |s| {
            let _ = s.bounds_for_item(500);
        }),
    ];
    for (label, act) in acts {
        let state = ListState::new(10, ListAlignment::Top, px(20.));
        cases.add(format!("list: {label}"), move |frame, _, _| {
            if frame == 2 {
                act(&state);
            }
            list(state.clone(), |ix, _, _| {
                div().child(ix.to_string()).into_any_element()
            })
            .size_full()
        });
    }
    cases.add("scroll handle: items out of range", |_, _, _| {
        let handle = ScrollHandle::new();
        handle.scroll_to_item(500);
        let _ = handle.bounds_for_item(500);
        let _ = (handle.top_item(), handle.bottom_item());
        div()
            .id("s")
            .overflow_scroll()
            .size(px(30.))
            .track_scroll(&handle)
    });
}

fn images(cases: &mut Cases) {
    for (label, format, bytes) in [
        ("empty png", ImageFormat::Png, vec![]),
        ("junk png", ImageFormat::Png, vec![7; 300]),
        ("junk gif", ImageFormat::Gif, b"GIF89a\0\0\0\0\0\0\0".to_vec()),
        ("junk webp", ImageFormat::Webp, b"RIFF\x10\0\0\0WEBPVP8 ".to_vec()),
        ("junk svg", ImageFormat::Svg, b"<svg".to_vec()),
        (
            "empty svg",
            ImageFormat::Svg,
            b"<svg xmlns='http://www.w3.org/2000/svg' width='0' height='0'/>".to_vec(),
        ),
        (
            "huge svg",
            ImageFormat::Svg,
            b"<svg xmlns='http://www.w3.org/2000/svg' width='1e9' height='1e9'><rect width='9' height='9'/></svg>".to_vec(),
        ),
        (
            "truncated png",
            ImageFormat::Png,
            png(20, 20).bytes()[..40].to_vec(),
        ),
        (
            "one frame, no frame gif",
            ImageFormat::Gif,
            b"GIF89a\x01\0\x01\0\0\0\0;".to_vec(),
        ),
    ] {
        let image = Arc::new(Image::from_bytes(format, bytes));
        cases.add(format!("image: {label}"), move |_, _, _| {
            img(image.clone()).size(px(20.))
        });
    }
    cases.add("image: no frames", |_, _, _| {
        img(Arc::new(RenderImage::new(Vec::<image::Frame>::new())))
    });
    cases.add("image: zero by zero", |_, _, _| {
        let frame = image::Frame::new(image::RgbaImage::new(0, 0));
        img(Arc::new(RenderImage::new(vec![frame]))).size(px(20.))
    });
    cases.add("image: zero by zero, natural size", |_, _, _| {
        let frame = image::Frame::new(image::RgbaImage::new(0, 5));
        img(Arc::new(RenderImage::new(vec![frame])))
    });
    cases.add("image: larger than a texture", |_, _, _| {
        let frame = image::Frame::new(image::RgbaImage::new(40_000, 2));
        img(Arc::new(RenderImage::new(vec![frame]))).size(px(20.))
    });
    cases.add("svg: a size beyond any texture", |_, _, _| {
        svg()
            .path("icons/check.svg")
            .size(px(50_000.))
            .text_color(hsla(0., 1., 0.5, 1.))
    });
}

fn structure(cases: &mut Cases) {
    for (label, dashes) in [
        ("none", vec![]),
        ("zero", vec![0., 0.]),
        ("negative", vec![-5., 2.]),
        ("nan", vec![f32::NAN]),
        ("tiny", vec![1e-7]),
    ] {
        cases.add(format!("dashes: {label}"), move |_, _, _| {
            let dashes: Vec<_> = dashes.iter().copied().map(px).collect();
            canvas(
                |_, _, _| (),
                move |_, (), window, _| {
                    let mut path = PathBuilder::stroke(px(2.)).dash_array(&dashes);
                    path.move_to(point(px(1.), px(1.)));
                    path.line_to(point(px(200.), px(100.)));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, hsla(0., 1., 0.5, 1.));
                    }
                },
            )
            .size_full()
        });
    }
    cases.add(
        "animations: none, no easing value, any frame rate",
        |_, _, _| {
            let odd = |fps| {
                Animation::new(Duration::from_secs(1))
                    .repeat()
                    .with_easing(|_| f32::NAN)
                    .with_max_fps(fps)
            };
            div()
                .child(div().with_animations("none", vec![], |div, _, t| div.opacity(t)))
                .children(
                    [1e-38, 1e30, 0., -1., f32::NAN]
                        .into_iter()
                        .enumerate()
                        .map(|(ix, fps)| {
                            div().with_animation(("odd", ix), odd(fps), |div, t| div.opacity(t))
                        }),
                )
        },
    );
    cases.add("duplicate ids", |_, _, _| {
        let handle = ScrollHandle::new();
        div().children((0..3).map(|i| {
            let same = div()
                .id("same")
                .overflow_scroll()
                .size(px(20.))
                .hover(|s| s.opacity(0.5));
            match i {
                0 => same.track_scroll(&handle).child("a").into_any_element(),
                1 => same
                    .child(uniform_list("same", 9, |r, _, _| {
                        r.map(|_| div().child("x")).collect()
                    }))
                    .into_any_element(),
                _ => same
                    .tooltip(|_, cx| cx.new(|_| guiraffe_gpui::Empty).into())
                    .into_any_element(),
            }
        }))
    });
    cases.add("duplicate id nested in itself", |_, window, cx| {
        let state = window.use_keyed_state("same", cx, |_, _| 1u32);
        let other = window.use_keyed_state("same", cx, |_, _| String::new());
        let _ = (state, other);
        div()
            .id("same")
            .child(div().id("same").child(div().id("same")))
    });
    cases.add("deferred twenty deep", |_, _, _| {
        fn nest(depth: usize) -> AnyElement {
            if depth == 0 {
                return div().child("deep").into_any_element();
            }
            deferred(div().child(nest(depth - 1))).into_any_element()
        }
        nest(20)
    });
    cases.add("zero duration animation", |_, _, _| {
        div().size(px(10.)).with_animation(
            "a",
            Animation::new(Duration::ZERO).repeat(),
            |div, t| div.opacity(t),
        )
    });
    cases.add("grid of nothing", |_, _, _| {
        div()
            .grid()
            .grid_cols(0)
            .grid_rows(0)
            .child(div().col_span(0).row_span(0).child("a"))
            .child(div().col_start(-300).col_end(300).child("b"))
            .child(div().col_span(u16::MAX).child("c"))
    });
    cases.add("strange key contexts", |_, _, _| {
        div()
            .key_context("")
            .child(div().key_context("a b=c = ="))
            .child(div().key_context("🦒 !"))
            .child(div().key_context("app.editor"))
    });
    cases.add("focus handle on two elements", |_, window, cx| {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        div()
            .child(
                div()
                    .id("a")
                    .role(guiraffe_gpui::Role::Button)
                    .track_focus(&focus),
            )
            .child(
                div()
                    .id("b")
                    .role(guiraffe_gpui::Role::Button)
                    .track_focus(&focus),
            )
    });
    cases.add("window resized to nothing", |frame, window, _| {
        window.resize([size(px(0.), px(0.)), size(px(f32::NAN), px(-4.))][frame % 2]);
        div().size_full().bg(hsla(0., 1., 0.5, 1.)).child("x")
    });
}

#[test]
fn hostile_input_draws() {
    let mut cases = Cases(Vec::new());
    sizes(&mut cases);
    strings(&mut cases);
    ranges(&mut cases);
    lists(&mut cases);
    images(&mut cases);
    structure(&mut cases);
    let mut cx = app();
    let mut failures = Vec::new();
    for (name, build) in cases.0 {
        if let Err(message) = draw(&mut cx, build) {
            failures.push(format!("{name}: {message}"));
            // The failed draw left the old one unusable, and it may panic when dropped.
            std::mem::forget(std::mem::replace(&mut cx, app()));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
