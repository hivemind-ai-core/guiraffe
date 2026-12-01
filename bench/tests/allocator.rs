use guiraffe_bench::allocator::{CountingAllocator, count_allocations};
use guiraffe_core::live::{LivePublisher, LiveRing};

/// A headless app, for live sources (they register with the app's publisher).
fn live_app() -> gpui_kit::HeadlessAppContext {
    let text = gpui_kit::platform::current_platform(true).text_system();
    gpui_kit::HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(gpui_kit::assets::Assets),
        || Ok(None),
    )
}
use guiraffe_geometry::axis::TimeFormat;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[test]
fn ruler_dynamic_paint_commands_do_not_allocate() -> anyhow::Result<()> {
    use guiraffe_geometry::axis::Axis;
    use guiraffe_timeline::{Layer, plot::PlotContext, ruler_view::RulerOverlay};
    let p = PlotContext {
        x: Axis::new(0., 1000., 800.),
        y: None,
        height: 24.,
        row_height: 0.,
        row_offset: 0.,
        header: true,
    };
    let mut commands = Vec::with_capacity(2);
    let (_, counts) = count_allocations(|| {
        for i in 1..1000 {
            commands.clear();
            RulerOverlay {
                range: Some(0.0..f64::from(i)),
                playhead: f64::from(i),
            }
            .prepaint(&p, &mut commands);
            std::hint::black_box(&commands);
        }
    })?;
    assert_eq!(counts.allocations, 0);
    Ok(())
}

#[test]
fn ruler_edits_reuse_locator_storage() -> anyhow::Result<()> {
    use guiraffe_timeline::ruler_model::{LocatorId, RulerAction, RulerModel};
    let mut model = RulerModel::new(0.0..1000., TimeFormat::Seconds);
    let id = LocatorId(7);
    model.apply(RulerAction::AddLocator {
        id,
        name: "Verse".into(),
        time: 0.,
    });
    let (_, counts) = count_allocations(|| {
        for i in 1..1000 {
            let time = f64::from(i);
            std::hint::black_box(model.apply(RulerAction::SetRange { range: 0.0..time }));
            std::hint::black_box(model.apply(RulerAction::MoveLocator { id, time }));
        }
    })?;
    assert_eq!(counts.allocations, 0);
    Ok(())
}

#[test]
fn counts_frame_allocations_and_resets() -> anyhow::Result<()> {
    let (value, counts) = count_allocations(|| std::hint::black_box(Box::new(42_u64)))?;
    assert_eq!(counts.allocations, 1);
    assert_eq!(counts.bytes, 8);
    assert_eq!(*value, 42);
    let (_, empty) = count_allocations(|| std::hint::black_box(12))?;
    assert_eq!(empty.allocations, 0);
    Ok(())
}
#[test]
fn reallocations_and_zeroed_allocations_count() -> anyhow::Result<()> {
    let (_, counts) = count_allocations(|| {
        // Preserve the small initial capacity so the second push exercises realloc.
        let mut values = std::hint::black_box(Vec::with_capacity(1));
        values.push(1_u64);
        values.push(2);
        std::hint::black_box(values)
    })?;
    assert_eq!(counts.allocations, 2);
    assert!(counts.bytes >= 24);
    let (_, counts) = count_allocations(|| std::hint::black_box(vec![0_u8; 512]))?;
    assert_eq!(counts.allocations, 1);
    assert_eq!(counts.bytes, 512);
    Ok(())
}
#[test]
fn rejects_nesting_and_recovers_from_panic() -> anyhow::Result<()> {
    let (_, counts) = count_allocations(|| assert!(count_allocations(|| {}).is_err()))?;
    assert!(counts.allocations > 0); // The nested-scope error itself allocates.
    let _ = std::panic::catch_unwind(|| {
        let _ = count_allocations(|| panic!("frame failed"));
    });
    assert!(count_allocations(|| {}).is_ok());
    Ok(())
}
#[test]
fn scopes_are_thread_local() -> anyhow::Result<()> {
    let worker =
        std::thread::spawn(|| count_allocations(|| std::hint::black_box(Box::new([0_u8; 64]))));
    let result = worker
        .join()
        .map_err(|_| anyhow::anyhow!("worker panicked"))??;
    assert_eq!(result.1.allocations, 1);
    assert_eq!(result.1.bytes, 64);
    Ok(())
}
#[test]
fn warmed_hot_paths_allocate_nothing() -> anyhow::Result<()> {
    for suite in guiraffe_bench::suites::registered()
        .into_iter()
        .filter(|s| {
            !s.name.starts_with("flow-")
                && !matches!(s.name, "timeline-box-select-100k" | "timeline-draw-bars-100k")
                && !s.name.starts_with("data-ui-")
                && !s.name.starts_with("warm-")
                && s.name != "datagrid-sort-1m"
                && s.name != "code-index-10m"
                // Compiling a chart scene for a new viewport builds its output geometry; it is
                // budgeted below (bounded by the viewport, independent of data size). Repaints
                // reuse the cached scene.
                && !s.name.starts_with("chart-")
                && !s.name.contains("-frame-")
        })
    {
        // Immutable code fixtures, like flow fixtures, are initialized during warmup.
        (suite.run)();
        let (_, counts) = count_allocations(suite.run)?;
        assert_eq!(counts.allocations, 0, "{} allocates", suite.name);
    }
    Ok(())
}

/// A warm repaint of an unchanged view may not grow: the same frame, drawn
/// again, allocates the same. The budget is what one frame of each family
/// costs today; a regression in a component's render path shows up here.
#[test]
fn warm_repaints_allocate_a_bounded_amount() -> anyhow::Result<()> {
    for suite in guiraffe_bench::suites::registered()
        .into_iter()
        .filter(|s| s.name.starts_with("warm-"))
    {
        (suite.run)(); // Mount and warm the fixture.
        (suite.run)();
        (suite.run)();
        let (_, counts) = count_allocations(suite.run)?;
        let (_, again) = count_allocations(suite.run)?;
        eprintln!("{}: {counts:?} then {again:?}", suite.name);
        assert_eq!(
            counts.allocations, again.allocations,
            "{} allocates more on every repaint",
            suite.name
        );
        // The budget is what one frame of the family costs today. It is the
        // crates' own render paths that are counted here, so a component that
        // starts allocating on every repaint shows up.
        let budget = match suite.name {
            "warm-components" => 400,
            "warm-inputs" => 500,
            "warm-layout" => 250,
            "warm-overlays" => 100,
            // A week of 41 events: toolbar, all-day lane, virtualized hours,
            // overlap lanes, business hours and the now-line (2,892 today).
            "warm-calendar" => 3_200,
            _ => 4_000,
        };
        assert!(
            counts.allocations <= budget,
            "{} allocates {} on a warm repaint, over its budget of {budget}",
            suite.name,
            counts.allocations
        );
    }
    Ok(())
}

#[test]
fn mounted_frame_allocations_do_not_grow_with_source_size() -> anyhow::Result<()> {
    use guiraffe_bench::suites::{
        code_frame_10m, code_frame_100k, datagrid_frame_10k, datagrid_frame_10m,
    };
    let (grid_allocations, grid_bytes) = (1_900, 420 * 1024);
    for (name, small, large, allocation_budget, byte_budget) in [
        (
            "datagrid",
            datagrid_frame_10k as fn(),
            datagrid_frame_10m as fn(),
            grid_allocations,
            grid_bytes,
        ),
        (
            "code",
            code_frame_100k as fn(),
            code_frame_10m as fn(),
            160,
            192 * 1024,
        ),
    ] {
        small();
        large();
        let (_, small_counts) = count_allocations(small)?;
        let (_, large_counts) = count_allocations(large)?;
        eprintln!("{name}: small {small_counts:?}, 10M {large_counts:?}");
        assert_eq!(small_counts.allocations, large_counts.allocations, "{name}");
        assert!(
            large_counts.bytes <= small_counts.bytes + 4096,
            "{name} requested bytes grew with source size"
        );
        for counts in [small_counts, large_counts] {
            assert!(
                counts.allocations <= allocation_budget && counts.bytes <= byte_budget,
                "{name} mounted frame allocation budget exceeded: {counts:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn calendar_frame_allocations_do_not_grow_with_source_size() -> anyhow::Result<()> {
    use guiraffe_bench::suites::{calendar_frame_10k, calendar_frame_100k};
    calendar_frame_10k();
    calendar_frame_100k();
    let (_, small) = count_allocations(calendar_frame_10k)?;
    let (_, large) = count_allocations(calendar_frame_100k)?;
    eprintln!("calendar: 10k {small:?}, 100k {large:?}");
    assert!(
        large.allocations <= small.allocations,
        "calendar frame allocations grew with source size: {small:?} vs {large:?}"
    );
    assert!(
        large.bytes <= small.bytes + 4096,
        "calendar frame bytes grew with source size: {small:?} vs {large:?}"
    );
    Ok(())
}

#[test]
fn warmed_flow_queries_reuse_storage() -> anyhow::Result<()> {
    guiraffe_bench::suites::flow_query();
    let (_, counts) = count_allocations(guiraffe_bench::suites::flow_query)?;
    assert_eq!(counts.allocations, 0);
    Ok(())
}

// Flow rendering

#[test]
fn flow_default_short_label_uses_only_the_element_allocation() -> anyhow::Result<()> {
    use gpui_kit::{AppContext, EmptyView, TestAppContext, TestDispatcher, WindowOptions};
    use guiraffe_flow::{
        DefaultNodeRenderer, NodeRenderer,
        core::{Node, Point},
    };

    let mut cx = TestAppContext::build(TestDispatcher::new(0), Some("flow_default_label"));
    let (window, _) = cx.update(|cx| {
        guiraffe_core::init(cx);
        gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| EmptyView))
    })?;
    let node = Node::new(1, "Flow node", Point::default());
    let (_, counts) = window.update(&mut cx, |_, window, cx| {
        drop(DefaultNodeRenderer.render(&node, 1., window, cx));
        count_allocations(|| {
            std::hint::black_box(DefaultNodeRenderer.render(&node, 1., window, cx))
        })
    })??;
    assert_eq!(counts.allocations, 1, "{counts:?}");
    Ok(())
}

#[test]
fn production_flow_pan_and_hit_reuse_storage() -> anyhow::Result<()> {
    use guiraffe_bench::suites::flow_pan_hit_50k;
    flow_pan_hit_50k();
    let (_, counts) = count_allocations(flow_pan_hit_50k)?;
    assert_eq!(counts.allocations, 0);
    Ok(())
}

#[test]
fn production_timeline_edits_have_bounded_allocation_traffic() -> anyhow::Result<()> {
    use guiraffe_bench::suites::{timeline_box_select_100k, timeline_draw_bars_100k};
    timeline_box_select_100k();
    timeline_draw_bars_100k();
    let (_, selection) = count_allocations(timeline_box_select_100k)?;
    let (_, bars) = count_allocations(timeline_draw_bars_100k)?;
    assert!(selection.allocations <= 64, "{selection:?}");
    assert!(selection.bytes <= 16 * 1024, "{selection:?}");
    assert_eq!(bars.allocations, 0);
    Ok(())
}

#[test]
fn data_ui_native_workloads_have_bounded_allocation_traffic() -> anyhow::Result<()> {
    guiraffe_bench::suites::prepare_data_ui();
    for suite in guiraffe_bench::suites::registered()
        .into_iter()
        .filter(|suite| suite.name.starts_with("data-ui-"))
    {
        (suite.run)(); // Initialize native platform, template, list and caches outside counting.
        (suite.run)();
        let (_, counts) = count_allocations(suite.run)?;
        eprintln!(
            "{}: {} allocations, {} requested bytes",
            suite.name, counts.allocations, counts.bytes
        );
        let (allocation_budget, byte_budget) = match suite.name {
            "data-ui-instantiate" => (24, 4096),
            "data-ui-patch" => (12, 2048),
            _ => (64, 131_072),
        };
        assert!(
            counts.allocations <= allocation_budget,
            "{} allocation regression: {counts:?}",
            suite.name
        );
        assert!(
            counts.bytes <= byte_budget,
            "{} copies the 10k list: {counts:?}",
            suite.name
        );
    }
    guiraffe_bench::suites::prepare_data_ui();
    Ok(())
}

#[test]
fn datagrid_sort_allocates_only_the_permutation() -> anyhow::Result<()> {
    guiraffe_bench::suites::datagrid_sort_million();
    let (_, counts) = count_allocations(guiraffe_bench::suites::datagrid_sort_million)?;
    eprintln!("datagrid-sort-1m: {counts:?}");
    // Keyed (CellRef, u32) pairs, std's stable-sort scratch and the final u32 permutation;
    // never a copy of row data.
    assert!(counts.allocations <= 8, "{counts:?}");
    assert!(counts.bytes <= 120_000_000, "{counts:?}");
    Ok(())
}

#[test]
fn code_document_index_allocations_are_bounded() -> anyhow::Result<()> {
    // Warm the shared source before measuring only index construction.
    guiraffe_bench::suites::code_index_ten_million();
    let (_, counts) = count_allocations(guiraffe_bench::suites::code_index_ten_million)?;
    assert_eq!(counts.allocations, 0, "{counts:?}");
    assert_eq!(counts.bytes, 0, "{counts:?}");
    Ok(())
}

#[test]
fn grid_permutation_and_inverse_stay_within_row_budget() -> anyhow::Result<()> {
    use guiraffe_datagrid::{
        CellRef, FnSource,
        order::{FilterSpec, RowOrder, compute_order},
    };
    use std::sync::{Arc, atomic::AtomicBool};
    let rows = 1_000_000;
    let source = FnSource::new(rows, |row, _| CellRef::Int(row as i64));
    let filter = FilterSpec {
        source_col: 0,
        pred: Arc::new(|_| true),
    };
    let order = compute_order(&source, &[filter], &[], &AtomicBool::new(false))
        .map_err(|_| anyhow::anyhow!("unexpected cancellation"))?;
    let RowOrder::Indices(indices) = &order else {
        anyhow::bail!("filtered row order must store a permutation");
    };
    let (inverse, counts) = count_allocations(|| order.inverse(rows))?;
    assert_eq!(inverse.view_row(rows - 1), Some(rows - 1));
    assert!(std::mem::size_of_val(indices.as_ref()) as u64 + counts.bytes <= 16 * rows as u64);
    Ok(())
}

#[test]
fn one_item_splice_shares_an_immutable_large_list_snapshot() -> anyhow::Result<()> {
    use guiraffe_ui::{PatchBuf, SlotId, SlotTable, Value};
    use std::sync::Arc;
    for len in [1_000, 100_000] {
        let mut table = SlotTable::with_defaults(&[Value::List(
            (0..len).map(|i| Value::from(i as i64)).collect(),
        )]);
        let snapshot = table.clone();
        let mut out = PatchBuf::default();
        out.splice(
            SlotId(0),
            len / 2..len / 2 + 1,
            Arc::from([Value::from(-1i64)]),
        );
        let (changed, counts) = count_allocations(|| table.apply(&mut out))?;
        assert_eq!(changed, 1);
        assert_eq!(
            snapshot.get(SlotId(0)).list_get(len / 2),
            Some(&Value::from((len / 2) as i64))
        );
        assert_eq!(
            table.get(SlotId(0)).list_get(len / 2),
            Some(&Value::from(-1i64))
        );
        assert!(
            counts.bytes < 131_072,
            "splice copied the {len}-item snapshot: {counts:?}"
        );
        eprintln!(
            "snapshot splice {len}: {} allocations / {} bytes",
            counts.allocations, counts.bytes
        );
    }
    Ok(())
}

#[test]
fn chart_scene_compile_allocations_are_bounded_by_the_viewport_not_the_data() -> anyhow::Result<()>
{
    // Warm both suites, then count one scene compile each.
    guiraffe_bench::suites::chart_line_million();
    guiraffe_bench::suites::chart_scatter_hundred_thousand();
    let (_, line) = count_allocations(guiraffe_bench::suites::chart_line_million)?;
    let (_, scatter) = count_allocations(guiraffe_bench::suites::chart_scatter_hundred_thousand)?;
    // A 1M-point line (two viewports) and a 100k scatter stay within a small fixed budget.
    const BUDGET: u64 = 1024;
    assert!(
        line.allocations <= BUDGET,
        "chart-line-1m allocates {} (> {BUDGET})",
        line.allocations
    );
    assert!(
        scatter.allocations <= BUDGET,
        "chart-scatter-100k allocates {} (> {BUDGET})",
        scatter.allocations
    );
    Ok(())
}

// The budget is zero allocations for warmed CPU layout traversal at overview and
// detail zoom. Native painting shapes at most one label per visible segment wider
// than 32 px. GPU scene storage and the text shaper are outside this counter.
#[test]
fn warmed_flamegraph_million_frame_traversal_allocates_nothing() -> anyhow::Result<()> {
    use guiraffe_bench::suites::flamegraph_million;
    flamegraph_million();
    let (_, counts) = count_allocations(flamegraph_million)?;
    assert_eq!(counts.allocations, 0);
    Ok(())
}

#[test]
fn large_timeline_bar_storage_is_one_value_per_bar() -> anyhow::Result<()> {
    const BARS: usize = 100_000;
    let (bars, storage) = count_allocations(|| guiraffe_timeline::BarCurve::new(BARS, -1., 1.))?;
    assert_eq!(bars.values().len(), BARS);
    // One shared allocation containing the vector header, plus the value buffer.
    assert!(storage.allocations <= 2, "{storage:?}");
    assert!(
        storage.bytes <= (BARS * size_of::<f64>() + 64) as u64,
        "{storage:?}"
    );
    Ok(())
}

#[test]
fn production_scatter_recompute_bounds_allocation_traffic() -> anyhow::Result<()> {
    use guiraffe_bench::suites::chart_scatter_1m_100_series;
    chart_scatter_1m_100_series();
    let (_, counts) = count_allocations(chart_scatter_1m_100_series)?;
    assert!(counts.allocations <= 1_024, "{counts:?}");
    assert!(counts.bytes <= 128 * 1024 * 1024, "{counts:?}");
    Ok(())
}

#[test]
fn flow_layout_allocation_traffic_scales_linearly() -> anyhow::Result<()> {
    use guiraffe_bench::suites::{flow_layout_5k, flow_layout_50k};

    for (nodes, workload) in [(5_000, flow_layout_5k as fn()), (50_000, flow_layout_50k)] {
        workload();
        let (_, counts) = count_allocations(workload)?;
        eprintln!("flow layout {nodes}: {counts:?}");
        assert!(
            counts.allocations <= 15 * nodes,
            "allocation count: {counts:?}"
        );
        assert!(counts.bytes <= 2_500 * nodes, "requested bytes: {counts:?}");
    }
    Ok(())
}

#[test]
fn production_flame_and_tree_model_traversals_allocate_nothing() -> anyhow::Result<()> {
    use guiraffe_bench::suites::{flamegraph_ten_million, tree_scroll_million};

    for suite in [flamegraph_ten_million as fn(), tree_scroll_million] {
        // Construct the immutable index/visible rows before entering the
        // allocator scope. This only counts the warmed model traversal.
        suite();
        let (_, counts) = count_allocations(suite)?;
        assert_eq!(counts.allocations, 0, "{counts:?}");
    }
    Ok(())
}

#[test]
fn tree_tail_expansion_uses_one_visible_row_buffer() -> anyhow::Result<()> {
    use guiraffe_tree::{Children, NodeId, TreeModel, TreeSource};

    struct Source(Vec<NodeId>);

    impl TreeSource for Source {
        fn roots(&self) -> &[NodeId] {
            &[0]
        }

        fn children(&self, id: NodeId) -> Children<'_> {
            Children::Ready(if id == 0 { &self.0 } else { &[] })
        }

        fn label(&self, _: NodeId) -> &str {
            "node"
        }
    }

    for count in [125_000_u64, 1_000_000] {
        let source = Source((1..=count).collect());
        let mut model = TreeModel::new(&source);
        let (_, counts) = count_allocations(|| model.set_expanded(0, true, &source))?;
        assert!(
            counts.bytes <= 185 * count,
            "tail expansion allocated a second set of rows: {counts:?}"
        );
        assert_eq!(model.row_index(count), Some(count as usize));
    }
    Ok(())
}

#[test]
fn ui_macro_matches_builder_allocations_for_a_thousand_nodes() -> anyhow::Result<()> {
    use guiraffe_bench::suites::{ui_builder_tree, ui_macro_tree};

    for _ in 0..8 {
        ui_builder_tree();
        ui_macro_tree();
    }
    let (_, builder) = count_allocations(ui_builder_tree)?;
    let (_, declarative) = count_allocations(ui_macro_tree)?;
    assert_eq!(declarative, builder);
    Ok(())
}

// Charts

#[inline(never)]
fn draw_cached_chart(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    window.draw(cx).clear(cx);
}

#[gpui_kit::test]
fn warmed_chart_replays_cached_ink(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{Context, Entity, IntoElement, Render, StyleRefinement, Styled, Window, px};
    use guiraffe_charts::{Channels, ChartOptions, ChartSpec, ChartView, Layer, Mark};

    struct CachedChart(Entity<ChartView>);
    impl Render for CachedChart {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0
                .clone()
                .cached(StyleRefinement::default().w_full().h(px(290.)))
        }
    }

    cx.update(|cx| {
        gpui_kit::base::init(cx);
        gpui_kit::component::init(cx);
        guiraffe_core::apply(Default::default(), cx);
    });
    let (root, window) = cx.add_window_view(|_, cx| {
        let spec = ChartSpec::new("Cached scatter").layer(Layer::new(
            Mark::Point,
            (0..10_000).collect::<Vec<_>>(),
            Channels::new(|i| f64::from(*i), |i| (f64::from(*i) * 0.01).sin())
                .group(|i| (i % 100) as u32),
        ));
        let options = ChartOptions {
            legend: false,
            navigation: false,
            ..Default::default()
        };
        CachedChart(ChartView::new(spec.prepare(), options, cx))
    });
    window.run_until_parked();
    window.update(|window, cx| {
        for _ in 0..4 {
            window.draw(cx).clear(cx);
        }
        let chart = root.read(cx).0.clone();
        let paints = chart.read(cx).canvas_paint_count();
        let builds = chart.read(cx).scene_build_count();
        assert!(paints > 0 && builds > 0, "chart never mounted");
        let (_, counts) =
            count_allocations(|| draw_cached_chart(window, cx)).expect("count frame allocations");
        eprintln!("cached chart frame: {counts:?}");
        // GPUI duplicates the vertex buffers during cached scene replay.
        // Bound the full draw until the backend shares those buffers.
        let (allocations, bytes) = (80, 24 * 1024);
        assert!(counts.allocations <= allocations, "{counts:?}");
        assert!(counts.bytes <= bytes, "{counts:?}");
        assert_eq!(chart.read(cx).canvas_paint_count(), paints);
        assert_eq!(chart.read(cx).scene_build_count(), builds);
    });
}

// Mermaid

#[test]
fn mermaid_warm_repaint_allocation_traffic_is_independent_of_node_count() -> anyhow::Result<()> {
    use gpui_kit::{
        AppContext, Context, Entity, HeadlessAppContext, IntoElement, Render, Window, px, size,
    };
    use guiraffe_bench::allocator::Counts;
    use guiraffe_mermaid::{MermaidView, MermaidViewState, view::Status};
    use std::{fmt::Write as _, sync::Arc};

    const FRAMES: u64 = 8;

    struct Diagram(Entity<MermaidViewState>);

    impl Render for Diagram {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            MermaidView::new("allocation-diagram").state(&self.0)
        }
    }

    fn measure(nodes: usize) -> anyhow::Result<Counts> {
        let mut source = String::from("flowchart TD\n");
        for i in (0..nodes).step_by(2) {
            writeln!(source, "  n{i} --> n{}", i + 1)?;
        }
        let text = gpui_kit::platform::current_platform(true).text_system();
        let mut app =
            HeadlessAppContext::with_platform(text, Arc::new(gpui_kit::assets::Assets), || {
                Ok(None)
            });
        app.update(guiraffe_core::init);
        let window = app.open_window(size(px(1200.), px(800.)), |_, cx| {
            let diagram = MermaidView::create_state("allocation-diagram", cx);
            if nodes != 0 {
                diagram.update(cx, |state, cx| state.set_source(source.into(), false, cx));
            }
            cx.new(|_| Diagram(diagram))
        })?;
        app.run_until_parked();
        for _ in 0..FRAMES {
            app.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
            app.run_until_parked();
        }
        app.update_window(window.into(), |host, window, cx| {
            let diagram = host
                .downcast::<Diagram>()
                .expect("Mermaid test host")
                .read(cx)
                .0
                .clone();
            let state = diagram.read(cx);
            if nodes == 0 {
                assert_eq!(state.status(), &Status::Empty);
            } else {
                assert_eq!(state.status(), &Status::Ready);
            }
            let image = state.image().map(|image| image.image.clone());
            let (_, counts) = count_allocations(|| {
                for _ in 0..FRAMES {
                    window.draw(cx).clear(cx);
                }
            })?;
            if let Some(image) = image {
                assert!(Arc::ptr_eq(
                    &image,
                    &diagram.read(cx).image().expect("unchanged diagram").image
                ));
            }
            Ok(counts)
        })?
    }

    let empty = measure(0)?;
    let small = measure(50)?;
    let large = measure(500)?;
    eprintln!(
        "Mermaid allocations over eight draws: empty {empty:?}, 50 nodes {small:?}, 500 nodes {large:?}"
    );
    assert_eq!(empty, small, "painting a diagram adds no warm allocations");
    assert_eq!(small, large);
    assert!(
        large.allocations <= FRAMES * 12,
        "warm redraw must reuse the Mermaid view: {large:?}"
    );
    Ok(())
}

#[test]
fn layered_code_viewport_queries_allocate_nothing_at_both_scales() -> anyhow::Result<()> {
    use guiraffe_code::{
        AnchorBias, CodeDocument, DecorationInput, DecorationStyle, Decorations, Position,
        SourceRange,
    };
    use std::sync::Arc;

    for count in [10_000, 1_000_000] {
        let document = Arc::new(CodeDocument::new("x\n".repeat(count)));
        let mut decorations = Decorations::new(document)?;
        let style = decorations.intern_style(DecorationStyle::Deprecated)?;
        decorations.update_layer(
            0,
            Default::default(),
            &[],
            (0..count).map(|line| DecorationInput {
                id: line as u64,
                range: SourceRange::new(Position::new(line, 0), Position::new(line, 1)),
                style,
                start_bias: AnchorBias::Left,
                end_bias: AnchorBias::Right,
            }),
        )?;
        let layer = decorations.layer(0).expect("published layer");
        let (visible, counts) = count_allocations(|| {
            let mut visible = 0;
            for line in 100..140 {
                layer.query((line * 2)..(line * 2 + 1), |mark| {
                    std::hint::black_box(mark);
                    visible += 1;
                });
            }
            visible
        })?;
        assert_eq!(visible, 40);
        assert_eq!(counts.allocations, 0, "{counts:?}");
        assert_eq!(counts.bytes, 0, "{counts:?}");
    }
    Ok(())
}

#[gpui_kit::test]
fn cached_annotated_code_viewer_reuses_its_render(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{
        App, AppContext, Context, Entity, IntoElement, Render, StyleRefinement, Styled, Window, px,
    };
    use guiraffe_code::{
        AnchorBias, CodeDocument, CodeHandle, CodeViewer, DecorationInput, DecorationStyle,
        Decorations, Position, Severity, SourceRange, UnderlinePattern,
    };
    use std::sync::Arc;

    struct Viewer(CodeHandle, Arc<Decorations>);
    impl Render for Viewer {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            CodeViewer::new(&self.0)
        }
    }

    struct CachedRoot(Entity<Viewer>);
    impl Render for CachedRoot {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.0
                .clone()
                .cached(StyleRefinement::default().w(px(600.)).h(px(400.)))
        }
    }

    let (view, window) = cx.add_window_view(|_, cx| {
        let document = Arc::new(CodeDocument::new("reference\n".repeat(10_000)));
        let code = CodeHandle::new(1, document.clone(), cx);
        let mut decorations = Decorations::new(document).expect("compact document");
        let style = decorations
            .intern_style(DecorationStyle::Diagnostic {
                severity: Severity::Error,
                pattern: UnderlinePattern::Wavy,
                message: "Test diagnostic".into(),
            })
            .expect("interned style");
        decorations
            .update_layer(
                0,
                Default::default(),
                &[],
                [DecorationInput {
                    id: 1,
                    range: SourceRange::new(Position::new(0, 0), Position::new(0, 8)),
                    style,
                    start_bias: AnchorBias::Left,
                    end_bias: AnchorBias::Right,
                }],
            )
            .expect("prepared layer");
        CachedRoot(cx.new(|_| Viewer(code, Arc::new(decorations))))
    });
    window.run_until_parked();
    let (code, decorations) = window.update(|_, cx| {
        let viewer = view.read(cx).0.read(cx);
        (viewer.0.clone(), viewer.1.clone())
    });
    let warm = |window: &mut Window, cx: &mut App| {
        for _ in 0..8 {
            window.draw(cx).clear(cx);
        }
        let before = code.stats();
        let (_, counts) = count_allocations(|| {
            for _ in 0..8 {
                window.draw(cx).clear(cx);
            }
        })
        .expect("measured cached viewer draw");
        assert_eq!(code.stats(), before);
        counts
    };
    let plain = window.update(warm);
    window.update(|_, cx| assert!(code.set_decorations(Some(decorations), cx)));
    window.run_until_parked();
    let annotated = window.update(warm);
    eprintln!("eight warm draws: plain {plain:?}, annotated {annotated:?}");
    assert_eq!(plain, annotated);
}

#[gpui_kit::test]
fn unchanged_list_draw_allocations_are_independent_of_list_length(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{
        Context, IntoElement, ListAlignment, ListState, Render, Styled, Window, div, list, px,
    };
    use std::{cell::Cell, rc::Rc};

    struct ListFixture {
        list: ListState,
        rows_rendered: Rc<Cell<usize>>,
    }

    impl Render for ListFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let rows_rendered = self.rows_rendered.clone();
            list(self.list.clone(), move |_, _, _| {
                rows_rendered.set(rows_rendered.get() + 1);
                div().w_full().h(px(20.)).into_any_element()
            })
            .w(px(320.))
            .h(px(200.))
        }
    }

    let mut measure = |length| {
        let rows_rendered = Rc::new(Cell::new(0));
        let (_, window) = cx.add_window_view(|_, _| ListFixture {
            list: ListState::new(length, ListAlignment::Top, px(40.))
                .with_uniform_item_height(px(20.)),
            rows_rendered: rows_rendered.clone(),
        });
        window.update(|window, cx| {
            for _ in 0..4 {
                window.refresh();
                window.draw(cx).clear(cx);
            }
            rows_rendered.set(0);
            let (_, counts) = count_allocations(|| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .expect("count unchanged list draw");
            (rows_rendered.get(), counts)
        })
    };

    let small = measure(10_000);
    let large = measure(100_000);
    eprintln!("plain list: 10,000 items {small:?}, 100,000 items {large:?}");
    assert!(small.0 > 0, "the warm draw must lay out visible rows");
    assert_eq!(small, large, "list length changed warm viewport work");
}

#[test]
fn registered_protocol_dispatch_and_repaint() -> anyhow::Result<()> {
    use guiraffe_bench::protocol::Fixture;
    let mut unused = Fixture::new(false)?;
    let mut registered = Fixture::new(true)?;
    let (plain, baseline) = count_allocations(|| unused.draw())?;
    plain?;
    let (frame, bound) = count_allocations(|| registered.draw())?;
    frame?;
    eprintln!("protocol repaint: unregistered {baseline:?}, registered {bound:?}");
    assert_eq!(bound.allocations, baseline.allocations);
    assert_eq!(bound.bytes, baseline.bytes);
    registered.dispatch(|call| call())?;
    let (_, counts) = registered.dispatch(|call| count_allocations(call))??;
    assert_eq!(counts.allocations, 0);
    registered.dispatch_batch(|call| call())?;
    let (_, batch) = registered.dispatch_batch(|call| count_allocations(call))??;
    assert_eq!(batch.allocations, 0, "a batch of eight dispatches inline");
    Ok(())
}

#[test]
fn adopted_controls_cost_the_same_bound_or_unbound() -> anyhow::Result<()> {
    use guiraffe_bench::protocol::Controls;
    let mut unbound = Controls::new(false)?;
    let mut bound = Controls::new(true)?;
    assert_eq!((unbound.registered()?, bound.registered()?), (0, 1000));
    let (plain, baseline) = count_allocations(|| unbound.draw())?;
    plain?;
    let (frame, registered) = count_allocations(|| bound.draw())?;
    frame?;
    eprintln!("adopted controls: unbound {baseline:?}, bound {registered:?}");
    assert_eq!(registered.allocations, baseline.allocations);
    assert_eq!(registered.bytes, baseline.bytes);
    Ok(())
}

// Undo history

#[derive(Clone, Default, PartialEq)]
struct Counter(u64);

#[derive(Debug)]
struct Bump;
impl guiraffe_state::Event<Counter> for Bump {
    fn handle(self, fx: &mut guiraffe_state::Fx<'_, Counter>) {
        // The in-place keyed write: no new state Arc, so only history could allocate.
        let next = fx.state().0 + 1;
        fx.set_keyed_field(1, next, |c| &c.0, |c| &mut c.0);
    }
}

#[test]
fn disabled_undo_history_allocates_nothing_on_the_push_path() -> anyhow::Result<()> {
    use guiraffe_state::{BoundedHistory, Coeffects, Engine, HistoryLimits};
    let cofx = Coeffects::default();
    for limits in [None, Some(HistoryLimits::DISABLED)] {
        let mut engine = Engine::new(Counter::default());
        if let Some(limits) = limits {
            engine.enable_undo(limits);
        }
        // Warm the queue, then time only processing (the event box is the dispatch's cost).
        engine.dispatch(Bump);
        engine.process(&cofx);
        engine.dispatch(Bump);
        let (_, counts) = count_allocations(|| {
            engine.begin_undo_group();
            let out = engine.process(&cofx);
            engine.end_undo_group();
            out.changed
        })?;
        assert_eq!(counts.allocations, 0, "{limits:?}: {counts:?}");
        assert!(!engine.can_undo());
    }
    let mut history = BoundedHistory::new(HistoryLimits::DISABLED);
    let (_, counts) = count_allocations(|| history.push(vec![0_u8; 0], 1))?;
    assert_eq!(counts.allocations, 0);
    Ok(())
}

#[test]
fn store_writes_outside_a_batch_allocate_nothing_extra() -> anyhow::Result<()> {
    use guiraffe_state::Store;
    let text = gpui_kit::platform::current_platform(true).text_system();
    let mut app = gpui_kit::HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(gpui_kit::assets::Assets),
        || Ok(None),
    );
    app.update(|cx| -> anyhow::Result<()> {
        let store = Store::new(Counter::default(), cx);
        // Warm the store; the batch check reads an absent global and then a present one.
        store.dispatch_now(Bump, cx);
        let (_, absent) = count_allocations(|| store.dispatch_now(Bump, cx))?;
        assert_eq!(absent.allocations, 0, "no batch global: {absent:?}");
        cx.default_global::<Marker>();
        let (_, counts) = count_allocations(|| store.dispatch_now(Bump, cx))?;
        assert_eq!(counts.allocations, 0, "{counts:?}");
        assert_eq!(store.state(cx).0, 3);
        Ok(())
    })
}

/// Any global, so the app's global map is non-empty like a real app's.
#[derive(Default)]
struct Marker;
impl gpui_kit::Global for Marker {}

#[test]
fn control_host_setters_allocate_nothing() -> anyhow::Result<()> {
    let mut writes = guiraffe_bench::protocol::HostWrites::new()?;
    let (_, counts) = writes.write(|call| count_allocations(call))??;
    assert_eq!(counts.allocations, 0, "host writes: {counts:?}");
    Ok(())
}

// TracksView 0.3.1: painter, mixed heights and selection

struct Notes;
impl guiraffe_timeline::ClipPainter for Notes {
    fn paint(
        &self,
        clip: &guiraffe_timeline::ClipPaint<'_>,
        window: &mut gpui_kit::Window,
        _: &mut gpui_kit::App,
    ) {
        let b = clip.bounds;
        for k in 0..16 {
            window.paint_quad(gpui_kit::fill(
                gpui_kit::Bounds::new(
                    b.origin
                        + gpui_kit::point(
                            gpui_kit::px(k as f32 * 3.),
                            gpui_kit::px((k % 12) as f32),
                        ),
                    gpui_kit::size(gpui_kit::px(2.), gpui_kit::px(1.)),
                ),
                gpui_kit::rgb(0x33_66_cc),
            ));
        }
    }
}

struct TracksRoot(gpui_kit::Entity<guiraffe_timeline::TracksView>);
impl gpui_kit::Render for TracksRoot {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement, Styled};
        gpui_kit::div().size_full().child(self.0.clone())
    }
}

/// Allocations of one repaint of a 64 x 200 TracksView after a notify.
fn tracks_repaint(painter: bool, mixed: bool) -> anyhow::Result<guiraffe_bench::allocator::Counts> {
    use gpui_kit::AppContext;
    use guiraffe_timeline::{
        Track, TracksView,
        tracks_model::{ClipRef, SetSelection, TrackRow, TracksModel, tracks_store},
    };
    let text = gpui_kit::platform::current_platform(true).text_system();
    let mut app = gpui_kit::HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(gpui_kit::assets::Assets),
        || Ok(None),
    );
    let mut handle = None;
    let window = app.open_window(
        gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(800.)),
        |_, cx| {
            guiraffe_timeline::init(cx);
            let rows = (0..64)
                .map(|t| {
                    let mut track = Track::default();
                    for k in 0..200 {
                        track.insert(k as f64 * 2. + (t % 4) as f64 * 0.25, 1.5);
                    }
                    // 30 + 50 per pair keeps the same rows in view as 40 + 40.
                    let h = if mixed { [30., 50.][t % 2] } else { 40. };
                    TrackRow::new(t as u64, format!("Track {t}"), track).with_height(h)
                })
                .collect();
            let store = tracks_store(TracksModel::new(rows), 100, cx);
            store.dispatch_now(SetSelection(Some(ClipRef::new(1, 3))), cx);
            let view = TracksView::with_store(store, TimeFormat::Seconds, 40., cx);
            if painter {
                view.update(cx, |v, cx| {
                    v.set_clip_painter(Some(std::rc::Rc::new(Notes)), cx)
                });
            }
            handle = Some(view.clone());
            cx.new(|_| TracksRoot(view))
        },
    )?;
    let view = handle.ok_or_else(|| anyhow::anyhow!("no view"))?;
    let frame = |app: &mut gpui_kit::HeadlessAppContext| {
        app.update_window(window.into(), |_, w, cx| {
            view.update(cx, |_, cx| cx.notify());
            w.draw(cx).clear(cx)
        })
    };
    for _ in 0..6 {
        frame(&mut app)?;
        app.run_until_parked();
    }
    let (result, counts) = count_allocations(|| frame(&mut app))?;
    result?;
    Ok(counts)
}

#[test]
fn tracks_painter_heights_and_selection_add_no_frame_allocations() -> anyhow::Result<()> {
    let plain = tracks_repaint(false, false)?;
    let painted = tracks_repaint(true, false)?;
    let mixed = tracks_repaint(true, true)?;
    eprintln!("tracks repaint: plain {plain:?}, painter {painted:?}, mixed heights {mixed:?}");
    assert_eq!(
        painted.allocations, plain.allocations,
        "the clip painter allocates nothing"
    );
    assert_eq!(
        mixed.allocations, plain.allocations,
        "variable heights allocate nothing"
    );
    Ok(())
}

/// Allocations of a 300-clip cross-track drag snapping to 300 host targets: one pointer
/// move's preview (group snap, plan, drop filter)
/// and one repaint with every ghost, against a plain repaint of the same view.
fn tracks_transfer_frame() -> anyhow::Result<(
    guiraffe_bench::allocator::Counts,
    i64,
    guiraffe_bench::allocator::Counts,
)> {
    use gpui_kit::AppContext;
    use guiraffe_timeline::{
        Track, TracksView,
        tracks_model::{ClipRef, SetSelectionMany, TrackRow, TracksModel, tracks_store},
    };
    let text = gpui_kit::platform::current_platform(true).text_system();
    let mut app = gpui_kit::HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(gpui_kit::assets::Assets),
        || Ok(None),
    );
    let mut handle = None;
    let window = app.open_window(
        gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(800.)),
        |_, cx| {
            guiraffe_timeline::init(cx);
            // 20 rows of 15 clips at 0, 2, 4, ... s: the selection is all 300.
            let rows = (0..20)
                .map(|t| {
                    let mut track = Track::default();
                    for k in 0..15 {
                        track.insert(k as f64 * 2., 1.);
                    }
                    TrackRow::new(t as u64, format!("Track {t}"), track).with_height(20.)
                })
                .collect();
            let store = tracks_store(TracksModel::new(rows), 100, cx);
            let all: std::sync::Arc<[ClipRef]> = (0..20u64)
                .flat_map(|t| (1..=15).map(move |c| ClipRef::new(t, c)))
                .collect();
            store.dispatch_now(SetSelectionMany(all), cx);
            let view = TracksView::with_store(store, TimeFormat::Seconds, 40., cx);
            view.update(cx, |v, cx| {
                v.set_cross_track_drag(true, cx);
                v.set_drop_filter(Some(std::rc::Rc::new(|_, _| true)), cx);
                // 300 host targets (markers, edges) that beat the grid within 8 px.
                let mut targets = guiraffe_geometry::snap::SnapTargets::new();
                (0..300).for_each(|k| targets.push(f64::from(k) * 0.1 + 0.03));
                v.set_snap_targets(targets);
                v.set_snap(guiraffe_geometry::snap::Snap {
                    targets: true,
                    radius_px: 8.0,
                    ..guiraffe_geometry::snap::Snap::every(0.25)
                });
            });
            handle = Some(view.clone());
            cx.new(|_| TracksRoot(view))
        },
    )?;
    let view = handle.ok_or_else(|| anyhow::anyhow!("no view"))?;
    let frame = |app: &mut gpui_kit::HeadlessAppContext| {
        app.update_window(window.into(), |_, w, cx| {
            view.update(cx, |_, cx| cx.notify());
            w.draw(cx).clear(cx)
        })
    };
    for _ in 0..6 {
        frame(&mut app)?;
        app.run_until_parked();
    }
    let (result, plain) = count_allocations(|| frame(&mut app))?;
    result?;
    // Grab the first clip of row 0 and carry the selection along its row, so every clip
    // stays in range: 0.5 s later on even moves, 0.25 s on odd ones.
    let x = |v: &TracksView, t: f64| v.axis().x(t);
    let step = |app: &mut gpui_kit::HeadlessAppContext, k: u32| {
        app.update_window(window.into(), |_, _, cx| {
            view.update(cx, |v, cx| {
                let t = 0.5 + [0.5, 0.25][k as usize % 2];
                let at = x(v, t);
                v.drag_across(at, 10., k % 4 == 3, cx);
            })
        })
    };
    app.update_window(window.into(), |_, _, cx| {
        view.update(cx, |v, cx| {
            let at = x(v, 0.5);
            v.press(0, at, cx)
        })
    })?;
    for k in 0..8 {
        step(&mut app, k)?;
        frame(&mut app)?;
    }
    // The same window update with only a notify: what a step costs without the drag.
    let (result, idle) = count_allocations(|| {
        app.update_window(window.into(), |_, _, cx| {
            view.update(cx, |_, cx| cx.notify())
        })
    })?;
    result?;
    let (result, preview) = count_allocations(|| step(&mut app, 0))?;
    result?;
    let targets = app.update_window(window.into(), |_, _, cx| {
        view.read(cx)
            .transfer_preview()
            .map_or(0, |p| p.targets.len())
    })?;
    anyhow::ensure!(targets == 300, "the drag previews every clip: {targets}");
    let (result, ghosts) = count_allocations(|| frame(&mut app))?;
    result?;
    Ok((
        plain,
        preview.allocations as i64 - idle.allocations as i64,
        ghosts,
    ))
}

#[test]
fn a_300_clip_transfer_preview_with_300_snap_targets_allocates_nothing_extra() -> anyhow::Result<()>
{
    let (plain, preview, ghosts) = tracks_transfer_frame()?;
    eprintln!("tracks transfer: plain {plain:?}, preview step {preview:?}, ghost frame {ghosts:?}");
    assert_eq!(
        preview, 0,
        "a drag step (group snap, plan, filter) allocates nothing"
    );
    assert_eq!(
        ghosts.allocations, plain.allocations,
        "300 ghosts paint without allocating"
    );
    Ok(())
}

// DopeSheet 0.3.1: value and toggle segments

struct DopeRoot(gpui_kit::Entity<guiraffe_timeline::DopeSheet>);
impl gpui_kit::Render for DopeRoot {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement, Styled};
        gpui_kit::div().size_full().child(self.0.clone())
    }
}

/// Allocations of one repaint of 40 value and 40 toggle channels (200 keys each).
fn dope_repaint(segments: bool) -> anyhow::Result<guiraffe_bench::allocator::Counts> {
    use gpui_kit::AppContext;
    use guiraffe_timeline::{
        Interp,
        dope_store::{DopeChannel, DopeDoc, DopeKey, KeyId, ValueBounds, dope_store},
    };
    let text = gpui_kit::platform::current_platform(true).text_system();
    let mut app = gpui_kit::HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(gpui_kit::assets::Assets),
        || Ok(None),
    );
    let mut handle = None;
    let window = app.open_window(
        gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(800.)),
        |_, cx| {
            guiraffe_timeline::init(cx);
            let interps = [
                Interp::Constant,
                Interp::Linear,
                Interp::Bezier,
                Interp::EaseInOut,
            ];
            let mut channels = Vec::new();
            for c in 0..40u64 {
                let keys = (0..200u64)
                    .map(|k| {
                        DopeKey::new(
                            k + 1,
                            k as f64 * 0.5,
                            ((k * 7 + c) % 10) as f64,
                            interps[(k % 4) as usize],
                        )
                    })
                    .collect();
                channels.push(DopeChannel::value(
                    c * 2,
                    format!("Value {c}"),
                    keys,
                    ValueBounds::new(0., 10.),
                ));
                let switches = (0..200u64)
                    .map(|k| (KeyId(k + 1), k as f64 * 0.5, k % 2 == 0))
                    .collect();
                channels.push(DopeChannel::toggle(
                    c * 2 + 1,
                    format!("Toggle {c}"),
                    switches,
                ));
            }
            let store = dope_store(DopeDoc::new(channels), 100, cx);
            let sheet =
                guiraffe_timeline::DopeSheet::with_store(store, TimeFormat::Seconds, 30., cx);
            sheet.update(cx, |s, cx| s.set_show_segments(segments, cx));
            handle = Some(sheet.clone());
            cx.new(|_| DopeRoot(sheet))
        },
    )?;
    let view = handle.ok_or_else(|| anyhow::anyhow!("no view"))?;
    let frame = |app: &mut gpui_kit::HeadlessAppContext| {
        app.update_window(window.into(), |_, w, cx| {
            view.update(cx, |_, cx| cx.notify());
            w.draw(cx).clear(cx)
        })
    };
    for _ in 0..6 {
        frame(&mut app)?;
        app.run_until_parked();
    }
    let (result, counts) = count_allocations(|| frame(&mut app))?;
    result?;
    Ok(counts)
}

#[test]
fn dope_segments_add_no_frame_allocations() -> anyhow::Result<()> {
    let keys_only = dope_repaint(false)?;
    let segments = dope_repaint(true)?;
    eprintln!("dope repaint: keys only {keys_only:?}, with segments {segments:?}");
    assert_eq!(
        segments.allocations, keys_only.allocations,
        "segments and bars allocate nothing"
    );
    Ok(())
}

// Meter (0.3.1 #4): fed every frame, only the bars repaint

struct MeterWall {
    children: Vec<gpui_kit::AnyView>,
    renders: std::rc::Rc<std::cell::Cell<usize>>,
}
impl gpui_kit::Render for MeterWall {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement, Styled};
        self.renders.set(self.renders.get() + 1);
        gpui_kit::div()
            .flex()
            .flex_wrap()
            .children(self.children.iter().cloned())
    }
}

/// One idle and two fed frames of `n` meters (separate views, or one bank), after warm-up,
/// and the parent's renders across them.
/// Frame-to-frame jitter from GPUI's next-frame callback storage.
fn close(a: u64, b: u64) -> bool {
    a.abs_diff(b) <= 2
}

fn meter_frames(
    n: usize,
    bank: bool,
) -> anyhow::Result<([guiraffe_bench::allocator::Counts; 3], usize)> {
    meter_frames_with(n, bank, false)
}

/// [`meter_frames`]; `scale`: the bank draws its shared dB scale beside its meters.
fn meter_frames_with(
    n: usize,
    bank: bool,
    scale: bool,
) -> anyhow::Result<([guiraffe_bench::allocator::Counts; 3], usize)> {
    use gpui_kit::AppContext;
    use guiraffe_components::{Level, MeterBank, MeterLevels, MeterOptions};
    let text = gpui_kit::platform::current_platform(true).text_system();
    let mut app = gpui_kit::HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(gpui_kit::assets::Assets),
        || Ok(None),
    );
    let renders = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut feeds = Vec::new();
    let counter = renders.clone();
    let window = app.open_window(
        gpui_kit::size(gpui_kit::px(1600.), gpui_kit::px(900.)),
        |_, cx| {
            guiraffe_components::init(cx);
            let children: Vec<gpui_kit::AnyView> = if bank {
                let view = MeterBank::new(n, MeterOptions::stereo(), cx);
                if scale {
                    view.update(cx, |b, cx| {
                        b.set_scale(Some(guiraffe_components::ScaleSide::Start), cx)
                    });
                }
                feeds = MeterBank::level_cells(&view, cx);
                vec![view.into()]
            } else {
                (0..n)
                    .map(|i| {
                        let options = if i % 2 == 0 {
                            MeterOptions::stereo()
                        } else {
                            MeterOptions::default().with_lufs()
                        };
                        // A single meter: a bank of one.
                        let meter = MeterBank::new(1, options, cx);
                        feeds.extend(meter.read(cx).level_cell(0));
                        meter.into()
                    })
                    .collect()
            };
            cx.new(|_| MeterWall {
                children,
                renders: counter,
            })
        },
    )?;
    let mut tick = 0u32;
    let mut frame = |app: &mut gpui_kit::HeadlessAppContext, feed: bool| {
        tick += 1;
        app.update_window(window.into(), |_, w, cx| {
            if feed {
                for (i, f) in feeds.iter().enumerate() {
                    let wobble = ((tick as usize + i * 7) % 24) as f32;
                    f.store(MeterLevels::stereo(
                        Level::new(-30.0 + wobble, -36.0 + wobble),
                        Level::new(-28.0 + wobble, -34.0),
                    ));
                }
                LivePublisher::publish(cx);
            }
            w.draw(cx).clear(cx)
        })
    };
    for _ in 0..8 {
        frame(&mut app, true)?;
        app.run_until_parked();
    }
    let before = renders.get();
    let (idle, idle_counts) = count_allocations(|| frame(&mut app, false))?;
    idle?;
    let (fed, fed_counts) = count_allocations(|| frame(&mut app, true))?;
    fed?;
    let (again, again_counts) = count_allocations(|| frame(&mut app, true))?;
    again?;
    Ok((
        [idle_counts, fed_counts, again_counts],
        renders.get() - before,
    ))
}

#[test]
fn meters_fed_every_frame_never_render_their_parent_and_cost_a_fixed_amount_each()
-> anyhow::Result<()> {
    let (small, small_parent) = meter_frames(16, false)?;
    let (large, large_parent) = meter_frames(32, false)?;
    eprintln!("meters: 16 {small:?}, 32 {large:?}");
    assert_eq!(
        (small_parent, large_parent),
        (0, 0),
        "the meters' parent never renders"
    );
    assert_eq!(
        (small[0].allocations, large[0].allocations),
        (0, 0),
        "an idle frame allocates nothing"
    );
    // Half the meters show a LUFS readout, so their bank wraps its meters in a div: the
    // first fed frame after an idle one costs at most one more allocation per wrapped
    // meter than the next (measured: 9 for 8, 17 for 16), then it is stable.
    let settled = |n: u64, a: u64, b: u64| a.abs_diff(b) <= n / 2 + 2;
    assert!(
        settled(16, small[1].allocations, small[2].allocations),
        "stable frame to frame"
    );
    assert!(settled(32, large[1].allocations, large[2].allocations));
    // The per-view re-render cost of gpui-fast (KNOWN_ISSUES): the same for every meter.
    // Each extra meter, a bank of one, adds the same cost (about 15 today; a separate
    // `Meter` cost about 60 before #234).
    let per_meter = (large[1].allocations - small[1].allocations) / 16;
    assert!(per_meter <= 20, "{per_meter} allocations per fed meter");
    Ok(())
}

#[test]
fn a_meter_bank_costs_one_view_whatever_its_size() -> anyhow::Result<()> {
    let (small, small_parent) = meter_frames(16, true)?;
    let (large, large_parent) = meter_frames(128, true)?;
    eprintln!("meter bank: 16 {small:?}, 128 {large:?}");
    assert_eq!(
        (small_parent, large_parent),
        (0, 0),
        "the bank's parent never renders"
    );
    assert_eq!(
        (small[0].allocations, large[0].allocations),
        (0, 0),
        "an idle frame allocates nothing"
    );
    assert!(
        close(large[1].allocations, large[2].allocations),
        "stable frame to frame"
    );
    assert!(
        close(large[1].allocations, small[1].allocations),
        "independent of the meter count"
    );
    Ok(())
}

#[test]
fn a_meter_banks_scale_never_renders_and_costs_a_fixed_amount() -> anyhow::Result<()> {
    let mut extra = Vec::new();
    for n in [16, 128] {
        let (plain, _) = meter_frames_with(n, true, false)?;
        let (scaled, parent) = meter_frames_with(n, true, true)?;
        eprintln!("meter bank {n}: plain {plain:?}, with scale {scaled:?}");
        assert!(close(scaled[1].allocations, scaled[2].allocations));
        assert_eq!(parent, 0, "the bank's parent never renders");
        assert_eq!(scaled[0].allocations, 0, "an idle frame allocates nothing");
        extra.push(scaled[1].allocations.saturating_sub(plain[1].allocations));
    }
    if let [small, large] = extra[..] {
        // The scale view is replayed, not rendered (meter_cells checks its render count);
        // the bank's render places it beside the meters: a few allocations a fed frame,
        // whatever the number of meters.
        assert!(
            close(small, large),
            "the scale's cost is independent of the meters"
        );
        assert!(small <= 10, "{small} extra allocations per fed frame");
    }
    Ok(())
}

// MeterBank cells (#200): one bank's meters placed in many host containers

struct CellHost {
    /// The bank's cells, or `None` for plain divs of a cell's size (the baseline).
    cells: Option<guiraffe_components::MeterCells>,
    indices: std::ops::Range<usize>,
    renders: std::rc::Rc<std::cell::Cell<usize>>,
}
impl gpui_kit::Render for CellHost {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{IntoElement, ParentElement, Styled, px};
        self.renders.set(self.renders.get() + 1);
        gpui_kit::div()
            .flex()
            .gap(px(4.))
            .p(px(4.))
            .children(self.indices.clone().map(|i| {
                match &self.cells {
                    Some(cells) => cells
                        .cell(i as guiraffe_components::MeterKey)
                        .into_any_element(),
                    None => gpui_kit::div().w(px(8.)).h(px(60.)).into_any_element(),
                }
            }))
    }
}

/// One idle and two fed frames of a bank of `n` meters after `hosts` host views, after
/// warm-up, and the hosts' and their parent's renders across them. `placed`: the hosts hold
/// the bank's cells; otherwise plain divs, and the bank paints its meters side by side.
fn placed_meter_frames(
    n: usize,
    hosts: usize,
    placed: bool,
) -> anyhow::Result<([guiraffe_bench::allocator::Counts; 3], usize)> {
    use gpui_kit::AppContext;
    use guiraffe_components::{Level, MeterBank, MeterLevels, MeterOptions};
    let text = gpui_kit::platform::current_platform(true).text_system();
    let mut app = gpui_kit::HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(gpui_kit::assets::Assets),
        || Ok(None),
    );
    let renders = std::rc::Rc::new(std::cell::Cell::new(0));
    let mut feeds = Vec::new();
    let counter = renders.clone();
    let window = app.open_window(
        gpui_kit::size(gpui_kit::px(1600.), gpui_kit::px(900.)),
        |_, cx| {
            guiraffe_components::init(cx);
            let options = MeterOptions {
                length: 60.,
                thickness: 3.,
                ..MeterOptions::stereo()
            };
            let bank = MeterBank::new(n, options, cx);
            feeds = MeterBank::level_cells(&bank, cx);
            let cells = placed.then(|| MeterBank::cells(&bank, cx));
            let per = n / hosts;
            let mut children: Vec<gpui_kit::AnyView> = (0..hosts)
                .map(|h| {
                    let (cells, renders) = (cells.clone(), counter.clone());
                    cx.new(|_| CellHost {
                        cells,
                        indices: h * per..(h + 1) * per,
                        renders,
                    })
                    .into()
                })
                .collect();
            children.push(bank.into());
            cx.new(|_| MeterWall {
                children,
                renders: counter.clone(),
            })
        },
    )?;
    let mut tick = 0u32;
    let mut frame = |app: &mut gpui_kit::HeadlessAppContext, feed: bool| {
        tick += 1;
        app.update_window(window.into(), |_, w, cx| {
            if feed {
                for (i, f) in feeds.iter().enumerate() {
                    let wobble = ((tick as usize + i * 7) % 24) as f32;
                    f.store(MeterLevels::stereo(
                        Level::new(-30.0 + wobble, -36.0 + wobble),
                        Level::new(-28.0 + wobble, -34.0),
                    ));
                }
                LivePublisher::publish(cx);
            }
            w.draw(cx).clear(cx)
        })
    };
    for _ in 0..8 {
        frame(&mut app, true)?;
        app.run_until_parked();
    }
    let before = renders.get();
    let (idle, idle_counts) = count_allocations(|| frame(&mut app, false))?;
    idle?;
    let (fed, fed_counts) = count_allocations(|| frame(&mut app, true))?;
    fed?;
    let (again, again_counts) = count_allocations(|| frame(&mut app, true))?;
    again?;
    app.run_until_parked();
    Ok((
        [idle_counts, fed_counts, again_counts],
        renders.get() - before,
    ))
}

#[test]
fn meter_bank_cells_in_many_hosts_cost_one_view_and_never_render_the_hosts() -> anyhow::Result<()> {
    for (n, hosts) in [(16, 4), (128, 32), (128, 128)] {
        let (cells, renders) = placed_meter_frames(n, hosts, true)?;
        // The same window with plain divs in the hosts and the bank's meters side by side:
        // the frame's cost around the one view repainted grows with the window (gpui-fast
        // copies the rest of the frame), so the cells are measured against it.
        let (side_by_side, _) = placed_meter_frames(n, hosts, false)?;
        eprintln!(
            "meter bank cells: {n} in {hosts} hosts {cells:?}, side by side {side_by_side:?}"
        );
        assert_eq!(renders, 0, "neither the hosts nor their parent render");
        assert_eq!(cells[0].allocations, 0, "an idle frame allocates nothing");
        assert!(
            close(cells[1].allocations, cells[2].allocations),
            "stable frame to frame"
        );
        assert!(
            close(cells[1].allocations, side_by_side[1].allocations),
            "placed cells cost what a side-by-side bank does: one view's repaint"
        );
    }
    Ok(())
}

// StepGrid (0.3.1 #6): one-pass cells, a fed playhead and toggles without a parent render

struct StepHost {
    grid: gpui_kit::Entity<guiraffe_app_widgets::StepGrid>,
    renders: std::rc::Rc<std::cell::Cell<usize>>,
}
impl gpui_kit::Render for StepHost {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement, Styled};
        self.renders.set(self.renders.get() + 1);
        gpui_kit::div().size_full().child(self.grid.clone())
    }
}

/// Allocations of a playhead frame and a toggle frame on a `rows` x `columns` grid, after
/// warm-up, and the parent's renders across them.
fn step_frames(rows: usize, columns: usize) -> anyhow::Result<(u64, u64, u64, usize)> {
    use gpui_kit::AppContext;
    use guiraffe_app_widgets::step_grid::{
        RowId, StepAction, StepCell, StepDoc, StepGrid, StepGridOptions, StepRow, step_store,
    };
    let text = gpui_kit::platform::current_platform(true).text_system();
    let mut app = gpui_kit::HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(gpui_kit::assets::Assets),
        || Ok(None),
    );
    let renders = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = renders.clone();
    let mut handle = None;
    let window = app.open_window(
        gpui_kit::size(gpui_kit::px(2400.), gpui_kit::px(1600.)),
        |_, cx| {
            guiraffe_components::init(cx);
            let rows = (0..rows as u64)
                .map(|r| {
                    let mut row = StepRow::new(r, format!("Row {r}"), columns - (r as usize % 3));
                    for c in (0..columns).step_by(3) {
                        row = row.with_cell(c, StepCell::on().with_level(0.5).with_ratchet(2));
                    }
                    row
                })
                .collect();
            let store = step_store(StepDoc::new(columns, 4, rows), 100, cx);
            let grid = StepGrid::new(
                store,
                StepGridOptions {
                    cell: 14.,
                    ..Default::default()
                },
                cx,
            );
            handle = Some(grid.clone());
            cx.new(|_| StepHost {
                grid,
                renders: counter,
            })
        },
    )?;
    let grid = handle.ok_or_else(|| anyhow::anyhow!("no grid"))?;
    let feed = app.update(|cx| grid.read(cx).playhead());
    let mut column = 0;
    let mut playhead = |app: &mut gpui_kit::HeadlessAppContext| {
        column = (column + 1) % columns;
        app.update_window(window.into(), |_, w, cx| {
            feed.set(Some(column));
            LivePublisher::publish(cx);
            w.draw(cx).clear(cx)
        })
    };
    let toggle = |app: &mut gpui_kit::HeadlessAppContext| {
        app.update_window(window.into(), |_, w, cx| {
            grid.update(cx, |g, cx| {
                g.perform(
                    StepAction::ToggleCell {
                        row: RowId(1),
                        column: 1,
                    },
                    cx,
                )
                .ok()
            });
            w.draw(cx).clear(cx)
        })
    };
    for _ in 0..6 {
        playhead(&mut app)?;
        toggle(&mut app)?;
        app.run_until_parked();
    }
    let before = renders.get();
    let (r, idle) =
        count_allocations(|| app.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx)))?;
    r?;
    let (r, head) = count_allocations(|| playhead(&mut app))?;
    r?;
    let (r, edit) = count_allocations(|| toggle(&mut app))?;
    r?;
    Ok((
        idle.allocations,
        head.allocations,
        edit.allocations,
        renders.get() - before,
    ))
}

#[test]
fn step_grid_playhead_and_toggles_cost_a_fixed_amount_without_a_parent_render() -> anyhow::Result<()>
{
    let (small_idle, small_head, small_edit, small_parent) = step_frames(4, 16)?;
    let (large_idle, large_head, large_edit, large_parent) = step_frames(64, 64)?;
    eprintln!(
        "step grid: 4x16 idle {small_idle} playhead {small_head} toggle {small_edit}; 64x64 idle {large_idle} playhead {large_head} toggle {large_edit}"
    );
    assert_eq!(
        (small_parent, large_parent),
        (0, 0),
        "the grid's parent never renders"
    );
    // A frame-level jitter of a few; the playhead's own work is the same at any size.
    assert!(
        small_head.abs_diff(large_head) <= 4,
        "the playhead costs the same at any grid size"
    );
    assert!(large_head <= 96, "{large_head}");
    // 4,096 cells against 64: one-pass paint allocates per frame, not per cell. GPUI's own
    // buffers grow a little with the scene (about 70 here), far below one per added cell.
    assert_eq!(
        (small_idle, large_idle),
        (0, 0),
        "an unchanged repaint allocates nothing"
    );
    let added_cells = 64 * 64 - 4 * 16;
    assert!(
        large_edit.saturating_sub(small_edit) * 16 < added_cells,
        "a toggle costs {small_edit} at 64 cells and {large_edit} at 4,096"
    );
    Ok(())
}

// Tabs (0.3.1 #10): an unchanged repaint allocates nothing

struct TabsRoot(gpui_kit::Entity<guiraffe_components::SegmentedControl>);
impl gpui_kit::Render for TabsRoot {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement, Styled};
        gpui_kit::div().size_full().child(self.0.clone())
    }
}

#[test]
fn tabs_unchanged_repaint_allocates_nothing() -> anyhow::Result<()> {
    use gpui_kit::AppContext;
    use guiraffe_components::{
        SegmentedControl, SegmentedDoc, SegmentedItem, SegmentedStyle, segmented_store,
    };
    let text = gpui_kit::platform::current_platform(true).text_system();
    let mut app = gpui_kit::HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(gpui_kit::assets::Assets),
        || Ok(None),
    );
    let window = app.open_window(
        gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(200.)),
        |_, cx| {
            guiraffe_components::init(cx);
            let tabs: Vec<SegmentedItem> = (0..12u64)
                .map(|i| {
                    let t = SegmentedItem::keyed(i, format!("Tab {i}")).badge("3");
                    if i % 2 == 0 {
                        t.closable().icon(gpui_kit::assets::IconName::File)
                    } else {
                        t
                    }
                })
                .collect();
            let store = segmented_store(SegmentedDoc::new(tabs), cx);
            let view = SegmentedControl::with_store(store, SegmentedStyle::TABS, cx);
            cx.new(|_| TabsRoot(view))
        },
    )?;
    let frame = |app: &mut gpui_kit::HeadlessAppContext| {
        app.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx))
    };
    for _ in 0..6 {
        frame(&mut app)?;
        app.run_until_parked();
    }
    let (r, counts) = count_allocations(|| frame(&mut app))?;
    r?;
    eprintln!("tabs unchanged repaint {counts:?}");
    assert_eq!(
        counts.allocations, 0,
        "an unchanged repaint allocates nothing"
    );
    Ok(())
}

// Menu section labels (0.3.1 #149): an unchanged repaint of a menu with sections allocates
// nothing

struct MenuRoot(gpui_kit::Entity<gpui_kit::component::menu::PopupMenu>);
impl gpui_kit::Render for MenuRoot {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement, Styled};
        gpui_kit::div().size_full().child(self.0.clone())
    }
}

#[test]
fn menu_sections_unchanged_repaint_allocates_nothing() -> anyhow::Result<()> {
    use gpui_kit::AppContext;
    use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
    let text = gpui_kit::platform::current_platform(true).text_system();
    let mut app = gpui_kit::HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(gpui_kit::assets::Assets),
        || Ok(None),
    );
    let window = app.open_window(
        gpui_kit::size(gpui_kit::px(400.), gpui_kit::px(600.)),
        |window, cx| {
            guiraffe_components::init(cx);
            let menu = PopupMenu::build(window, cx, |mut menu, _, _| {
                for section in ["Edit", "View", "Window"] {
                    menu = menu.label(section);
                    for i in 0..4 {
                        menu = menu.item(PopupMenuItem::new(format!("{section} {i}")));
                    }
                }
                menu
            });
            cx.new(|_| MenuRoot(menu))
        },
    )?;
    let frame = |app: &mut gpui_kit::HeadlessAppContext| {
        app.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx))
    };
    for _ in 0..6 {
        frame(&mut app)?;
        app.run_until_parked();
    }
    let (r, counts) = count_allocations(|| frame(&mut app))?;
    r?;
    eprintln!("menu sections unchanged repaint {counts:?}");
    assert_eq!(
        counts.allocations, 0,
        "an unchanged repaint allocates nothing"
    );
    Ok(())
}

// Flow cable styles (0.3.1 #150): an unchanged repaint of dashed or dotted edges allocates
// no more than the same graph with solid edges

struct FlowRoot(gpui_kit::Entity<guiraffe_flow::FlowState>);
impl gpui_kit::Render for FlowRoot {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement, Styled};
        gpui_kit::div()
            .size_full()
            .child(guiraffe_flow::FlowCanvas::new(&self.0))
    }
}

fn flow_repaint_counts(
    style: guiraffe_flow::core::StrokeStyle,
) -> anyhow::Result<guiraffe_bench::allocator::Counts> {
    use gpui_kit::AppContext;
    use guiraffe_flow::core::{Edge, Graph, Node, Point};
    let text = gpui_kit::platform::current_platform(true).text_system();
    let mut app = gpui_kit::HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(gpui_kit::assets::Assets),
        || Ok(None),
    );
    let nodes = (0..40u64).map(|i| {
        Node::new(
            i,
            format!("N{i}"),
            Point::new((i % 8) as f32 * 200., (i / 8) as f32 * 120.),
        )
    });
    let edges = (1..40u64).map(|i| Edge::new(i, i - 1, i));
    let mut graph = Graph::from_parts(nodes, edges).map_err(|e| anyhow::anyhow!("{e:?}"))?;
    graph.edge_stroke = style;
    let window = app.open_window(
        gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(700.)),
        move |_, cx| {
            guiraffe_core::init(cx);
            let state = cx.new(|cx| {
                guiraffe_flow::FlowState::new(graph, cx)
                    .unwrap_or_else(|e| panic!("{e:?}"))
                    .options(guiraffe_flow::FlowOptions {
                        minimap: false,
                        ..Default::default()
                    })
            });
            cx.new(|_| FlowRoot(state))
        },
    )?;
    let frame = |app: &mut gpui_kit::HeadlessAppContext| {
        app.update_window(window.into(), |_, w, cx| w.draw(cx).clear(cx))
    };
    for _ in 0..6 {
        frame(&mut app)?;
        app.run_until_parked();
    }
    let (r, counts) = count_allocations(|| frame(&mut app))?;
    r?;
    Ok(counts)
}

#[test]
fn dashed_edges_repaint_without_extra_allocations() -> anyhow::Result<()> {
    use guiraffe_flow::core::StrokeStyle;
    let solid = flow_repaint_counts(StrokeStyle::Solid)?;
    let dashed = flow_repaint_counts(StrokeStyle::DASHED)?;
    let dotted = flow_repaint_counts(StrokeStyle::DOTTED)?;
    eprintln!("flow unchanged repaint: solid {solid:?} dashed {dashed:?} dotted {dotted:?}");
    assert!(
        dashed.allocations <= solid.allocations && dotted.allocations <= solid.allocations,
        "patterned edges allocate no more than solid ones"
    );
    Ok(())
}

// Scope and Spectrum (0.3.2 #26, #27): fed from live rings, only the trace repaints

#[test]
fn scope_and_spectrum_reductions_allocate_nothing_per_frame() -> anyhow::Result<()> {
    use guiraffe_timeline::{
        ScopeOptions, SpectrumOptions, Trigger, scope::ScopeColumns, spectrum::SpectrumState,
    };
    let mut app = live_app();
    // 48 kHz at 60 frames a second: 800 frames per block, a 4096-sample window.
    let samples: Vec<LiveRing<f32>> =
        app.update(|cx| (0..2).map(|_| LiveRing::new(8192, cx)).collect());
    let block: Vec<f32> = (0..800).map(|i| ((i as f32) * 0.01).sin()).collect();
    let options = ScopeOptions::default()
        .channels(2)
        .window(4096)
        .trigger(Trigger::RisingZero);
    let mut columns = ScopeColumns::new();
    let bins = app.update(|cx| LiveRing::new(2049, cx));
    let magnitudes: Vec<f32> = (0..2049).map(|k| 1.0 / (k as f32 + 1.0)).collect();
    let spectrum = SpectrumOptions::default();
    let mut state = SpectrumState::new();
    let frame = |columns: &mut ScopeColumns, state: &mut SpectrumState| {
        for ring in &samples {
            ring.push_slice(&block);
        }
        columns.update(&samples, &options, 600, true);
        bins.replace(&magnitudes);
        state.advance(&bins, &spectrum, 1.0 / 60.0);
        std::hint::black_box(state.fold(&spectrum, 600));
    };
    frame(&mut columns, &mut state);
    let (_, counts) = count_allocations(|| {
        for _ in 0..240 {
            frame(&mut columns, &mut state);
        }
    })?;
    assert_eq!(counts.allocations, 0, "four seconds of frames");
    Ok(())
}

// Wavetable (#221): 256 frames of 2048 samples, decimated once per table change

#[test]
fn a_wavetable_repaint_with_an_unchanged_table_allocates_nothing() -> anyhow::Result<()> {
    use guiraffe_app_widgets::wavetable::{
        WavetableColumns, WavetableGeometry, WavetableLayout, WavetableOptions, blend,
    };
    let mut app = live_app();
    let (frames, len) = (256, 2048);
    let table = app.update(|cx| LiveRing::new(frames * len, cx));
    let samples: Vec<f32> = (0..frames * len)
        .map(|i| ((i % len) as f32 * 0.003 * (1 + i / len) as f32).sin())
        .collect();
    table.replace(&samples);
    let mut columns = WavetableColumns::new();
    // What a paint walks per frame: geometry, the cached columns, every drawn trace and the
    // blended highlight, for both layouts.
    let paint = |columns: &mut WavetableColumns, layout: WavetableLayout, position: f32| {
        let options = WavetableOptions::default().layout(layout);
        let probe = WavetableGeometry::new(frames, 600., 300., options);
        columns.update(&table, len, probe.frame_columns());
        let g = WavetableGeometry::new(columns.frames(), 600., 300., options);
        let mut sum = 0.0f32;
        g.drawn_frames(|f| {
            for (lo, hi) in columns.frame(f) {
                sum += options.value_y(*hi, 100.) - options.value_y(*lo, 100.);
            }
        });
        let (a, b, t) = blend(position, g.frames);
        for c in 0..columns.width() {
            sum += columns.blended(a, b, t, c).1;
        }
        std::hint::black_box(sum);
    };
    let start = std::time::Instant::now();
    paint(&mut columns, WavetableLayout::Stacked, 0.0);
    let decimate = start.elapsed();
    let mut position = 0.0;
    let start = std::time::Instant::now();
    let (_, counts) = count_allocations(|| {
        for _ in 0..240 {
            position = (position + 0.37) % 255.0;
            paint(&mut columns, WavetableLayout::Stacked, position);
        }
    })?;
    let repaint = start.elapsed() / 240;
    assert_eq!(counts.allocations, 0, "stacked: four seconds of repaints");
    assert_eq!(columns.rebuilds(), 1, "decimated once");
    paint(&mut columns, WavetableLayout::Strip, 0.0);
    let (_, counts) = count_allocations(|| {
        for _ in 0..240 {
            position = (position + 0.37) % 255.0;
            paint(&mut columns, WavetableLayout::Strip, position);
        }
    })?;
    assert_eq!(counts.allocations, 0, "strip: four seconds of repaints");
    // A new table of the same size rebuilds in place.
    table.replace(&samples);
    let (_, counts) = count_allocations(|| paint(&mut columns, WavetableLayout::Strip, 3.0))?;
    assert_eq!(
        counts.allocations, 0,
        "a same-size table change reuses its storage"
    );
    eprintln!("wavetable 256x2048: decimate {decimate:?}, unchanged repaint walk {repaint:?}");
    Ok(())
}

struct SignalWall {
    child: gpui_kit::AnyView,
    renders: std::rc::Rc<std::cell::Cell<usize>>,
}
impl gpui_kit::Render for SignalWall {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement, Styled};
        self.renders.set(self.renders.get() + 1);
        gpui_kit::div()
            .w(gpui_kit::px(600.))
            .h(gpui_kit::px(160.))
            .child(self.child.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Signal {
    /// A scope over a window of this many samples.
    Scope(usize),
    /// A spectrum of this many bins.
    Spectrum(usize),
    /// A 256 × 2048 wavetable, repainted unchanged.
    Wavetable,
    /// One fed stereo meter (a bank of one), the reference.
    Meter,
}

/// Allocations of one fed stereo `Meter` frame before #234 made a meter a bank of one,
/// measured on 64c602be: a bank of one must cost no more.
const METER_BEFORE_234: u64 = 53;

/// One idle and two fed frames of one signal view, after warm-up, and the parent's renders.
fn signal_frames(
    signal: Signal,
) -> anyhow::Result<([guiraffe_bench::allocator::Counts; 3], usize)> {
    use gpui_kit::AppContext;
    use guiraffe_app_widgets::wavetable::{Wavetable, WavetableOptions};
    use guiraffe_components::{Level, MeterBank, MeterLevels, MeterOptions};
    use guiraffe_timeline::{Scope, ScopeOptions, Spectrum, SpectrumOptions};
    let text = gpui_kit::platform::current_platform(true).text_system();
    let mut app = gpui_kit::HeadlessAppContext::with_platform(
        text,
        std::sync::Arc::new(gpui_kit::assets::Assets),
        || Ok(None),
    );
    let renders = std::rc::Rc::new(std::cell::Cell::new(0));
    let counter = renders.clone();
    let mut buffer: Option<LiveRing<f32>> = None;
    let mut frames = None;
    let mut meter = None;
    let window = app.open_window(
        gpui_kit::size(gpui_kit::px(800.), gpui_kit::px(400.)),
        |_, cx| {
            guiraffe_timeline::init(cx);
            guiraffe_components::init(cx);
            let child: gpui_kit::AnyView = match signal {
                Signal::Scope(window) => {
                    let b = LiveRing::new(window * 2, cx);
                    let view = Scope::new(
                        std::slice::from_ref(&b),
                        ScopeOptions::default().window(window),
                        cx,
                    );
                    buffer = Some(b);
                    view.into()
                }
                Signal::Spectrum(bins) => {
                    let b = LiveRing::new(bins, cx);
                    let view = Spectrum::new(&b, SpectrumOptions::default(), cx);
                    buffer = Some(b);
                    view.into()
                }
                Signal::Wavetable => {
                    let b = LiveRing::new(256 * 2048, cx);
                    let table: Vec<f32> = (0..256 * 2048)
                        .map(|i| ((i % 2048) as f32 * 0.01).sin())
                        .collect();
                    b.replace(&table);
                    let view = Wavetable::new(&b, WavetableOptions::default(), cx);
                    frames = Some(view.read(cx).frames_id());
                    buffer = Some(b);
                    view.into()
                }
                Signal::Meter => {
                    let view = MeterBank::new(1, MeterOptions::stereo(), cx);
                    meter = view.read(cx).level_cell(0);
                    view.into()
                }
            };
            cx.new(|_| SignalWall {
                child,
                renders: counter,
            })
        },
    )?;
    let block: Vec<f32> = (0..800).map(|i| ((i as f32) * 0.05).sin()).collect();
    let bins: Vec<f32> = match signal {
        Signal::Spectrum(n) => (0..n).map(|k| 1.0 / (k as f32 + 1.0)).collect(),
        _ => Vec::new(),
    };
    let mut tick = 0u32;
    let mut frame = |app: &mut gpui_kit::HeadlessAppContext, feed: bool| {
        tick += 1;
        app.update_window(window.into(), |_, w, cx| {
            if feed {
                if let Some(b) = &buffer {
                    match signal {
                        Signal::Spectrum(_) => b.replace(&bins),
                        Signal::Wavetable => {}
                        _ => b.push_slice(&block),
                    }
                }
                // An unchanged table: repaint its frames view alone.
                if let Some(id) = frames {
                    cx.notify(id);
                }
                if let Some(f) = &meter {
                    let wobble = (tick % 24) as f32;
                    f.store(MeterLevels::stereo(
                        Level::new(-30.0 + wobble, -36.0 + wobble),
                        Level::new(-28.0 + wobble, -34.0),
                    ));
                }
                LivePublisher::publish(cx);
            }
            w.draw(cx).clear(cx)
        })
    };
    for _ in 0..8 {
        frame(&mut app, true)?;
        app.run_until_parked();
    }
    let before = renders.get();
    let (idle, idle_counts) = count_allocations(|| frame(&mut app, false))?;
    idle?;
    let (fed, fed_counts) = count_allocations(|| frame(&mut app, true))?;
    fed?;
    let (again, again_counts) = count_allocations(|| frame(&mut app, true))?;
    again?;
    Ok((
        [idle_counts, fed_counts, again_counts],
        renders.get() - before,
    ))
}

#[test]
fn a_fed_scope_or_spectrum_costs_what_a_fed_meter_costs() -> anyhow::Result<()> {
    let (meter, _) = signal_frames(Signal::Meter)?;
    let (small, small_parent) = signal_frames(Signal::Scope(512))?;
    let (large, large_parent) = signal_frames(Signal::Scope(4096))?;
    let (spectrum, spectrum_parent) = signal_frames(Signal::Spectrum(2049))?;
    let (table, table_parent) = signal_frames(Signal::Wavetable)?;
    eprintln!(
        "signal frames: meter {meter:?}, scope 512 {small:?}, scope 4096 {large:?}, spectrum 2049 {spectrum:?}, wavetable 256x2048 {table:?}"
    );
    assert_eq!(
        (small_parent, large_parent, spectrum_parent, table_parent),
        (0, 0, 0, 0),
        "the parent never renders"
    );
    assert_eq!(
        (small[0].allocations, large[0].allocations),
        (0, 0),
        "an idle scope frame allocates nothing"
    );
    assert!(close(large[1].allocations, large[2].allocations));
    assert!(
        close(small[1].allocations, large[1].allocations),
        "the window size costs no allocation"
    );
    // A meter is a bank of one (#234): no more than the separate `Meter` cost.
    assert!(
        meter[1].allocations <= METER_BEFORE_234,
        "a fed bank of one: {} allocations, a Meter cost {}",
        meter[1].allocations,
        METER_BEFORE_234
    );
    // The per-view re-render cost (KNOWN_ISSUES), and nothing per sample or per bin: within
    // the nested-view Meter's frame (a bank of one, one view, is cheaper).
    // A wavetable repaint walks cached columns: nothing per wavetable frame or sample.
    for (name, fed) in [
        ("scope", large[1]),
        ("spectrum", spectrum[1]),
        ("wavetable", table[1]),
    ] {
        assert!(
            fed.allocations <= METER_BEFORE_234 + 2,
            "{name}: {} allocations, a view repaint {}",
            fed.allocations,
            METER_BEFORE_234
        );
    }
    Ok(())
}
