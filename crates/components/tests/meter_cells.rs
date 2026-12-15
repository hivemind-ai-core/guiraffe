//! MeterBank cells placed in the host's own containers: the bank paints each where its host
//! drew it, follows the hosts as they move, drops the cells they stop drawing, resets a
//! clip latch from a click in a cell, and never renders the hosts when meters update.
use std::{cell::Cell, rc::Rc};

use guiraffe_components::{Level, MeterBank, MeterCells, MeterLevels, MeterOptions, ScaleSide};
use guiraffe_core::GuiraffeTheme;
use guiraffe_core::live::LivePublisher;
use guiraffe_gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, TestAppContext,
    Window, div, point, px, size,
};
use guiraffe_test::snapshot::{SnapshotConfig, Snapshotter, assert_snapshot};

fn options() -> MeterOptions {
    MeterOptions {
        ticks: Vec::new(),
        length: 80.,
        ..MeterOptions::stereo()
    }
}

/// A host container (a mixer strip, a track header) holding some of the bank's cells.
struct Strip {
    cells: MeterCells,
    indices: Vec<guiraffe_components::MeterKey>,
    pad: f32,
    renders: Rc<Cell<usize>>,
}

impl Render for Strip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.set(self.renders.get() + 1);
        div()
            .flex()
            .gap(px(4.))
            .p(px(self.pad))
            .children(self.indices.iter().map(|i| self.cells.cell(*i)))
    }
}

/// The strips, then the bank's one view after them.
struct Mixer {
    strips: Vec<Entity<Strip>>,
    bank: Entity<MeterBank>,
}

impl Render for Mixer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(12.))
            .flex()
            .gap(px(16.))
            .children(self.strips.iter().cloned())
            .child(self.bank.clone())
    }
}

/// `hosts` strips of `per` cells each.
fn mixer(hosts: usize, per: usize, cx: &mut guiraffe_gpui::App) -> (Mixer, Rc<Cell<usize>>) {
    let renders = Rc::new(Cell::new(0));
    let bank = MeterBank::new(hosts * per, options(), cx);
    let cells = MeterBank::cells(&bank, cx);
    let strips = (0..hosts)
        .map(|h| {
            let (cells, renders) = (cells.clone(), renders.clone());
            cx.new(|_| Strip {
                cells,
                indices: ((h * per) as u64..((h + 1) * per) as u64).collect(),
                pad: 6.,
                renders,
            })
        })
        .collect();
    (Mixer { strips, bank }, renders)
}

fn levels(i: usize) -> (Level, Level) {
    let level = -40. + (i as f32 * 7.3) % 38.;
    (
        Level::new(level, level - 6.),
        Level::new(level - 3., level - 9.),
    )
}

fn feed_all(bank: &Entity<MeterBank>, cx: &mut guiraffe_gpui::App) {
    for (i, feed) in MeterBank::level_cells(bank, cx).iter().enumerate() {
        let (l, r) = levels(i);
        feed.store(MeterLevels::stereo(l, r));
        LivePublisher::publish(cx);
    }
}

#[guiraffe_gpui::test]
fn cells_follow_their_hosts_and_the_hosts_never_render(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let (mixer, renders) = mixer(3, 2, cx);
        built = Some((mixer.bank.clone(), mixer.strips.clone(), renders));
        mixer
    });
    let (bank, strips, renders) = built.expect("mixer");
    vcx.run_until_parked();
    let bounds = |vcx: &mut guiraffe_gpui::VisualTestContext, i| {
        vcx.update(|_, cx| bank.read(cx).cell_bounds(i))
    };
    // Stereo: two 10 px lanes and a 2 px gap; strips 2 * 22 + 4 + 2 * 6 = 60 px wide.
    let first = bounds(vcx, 0).expect("cell 0 placed");
    assert_eq!(first.origin, point(px(18.), px(18.)));
    assert_eq!(first.size, size(px(22.), px(80.)));
    assert_eq!(
        bounds(vcx, 1).map(|b| b.origin),
        Some(point(px(44.), px(18.)))
    );
    assert_eq!(
        bounds(vcx, 2).map(|b| b.origin),
        Some(point(px(18. + 60. + 16.), px(18.))),
        "the next strip's first cell"
    );

    let before = renders.get();
    for _ in 0..3 {
        vcx.update(|_, cx| feed_all(&bank, cx));
        vcx.run_until_parked();
    }
    assert_eq!(renders.get(), before, "fed meters never render their hosts");

    // A host moves its cells: the bank follows.
    vcx.update(|_, cx| {
        strips[0].update(cx, |s, cx| {
            s.pad = 10.;
            cx.notify();
        })
    });
    vcx.run_until_parked();
    assert_eq!(
        bounds(vcx, 0).map(|b| b.origin),
        Some(point(px(22.), px(22.)))
    );
    // A host stops drawing a cell: the bank stops painting it; drawn again, it is back.
    vcx.update(|_, cx| {
        strips[1].update(cx, |s, cx| {
            s.indices = vec![2];
            cx.notify();
        })
    });
    vcx.run_until_parked();
    assert!(bounds(vcx, 3).is_none(), "cell 3 is no longer drawn");
    assert!(bounds(vcx, 2).is_some());
    vcx.update(|_, cx| {
        strips[1].update(cx, |s, cx| {
            s.indices = vec![2, 3];
            cx.notify();
        })
    });
    vcx.run_until_parked();
    assert!(bounds(vcx, 3).is_some(), "cell 3 is drawn again");
}

#[guiraffe_gpui::test]
fn a_click_in_a_cells_clip_area_resets_that_meter(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let (mixer, _) = mixer(2, 2, cx);
        built = Some(mixer.bank.clone());
        mixer
    });
    let bank = built.expect("bank");
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let feeds = MeterBank::level_cells(&bank, cx);
        for i in [1, 3] {
            feeds[i].store(MeterLevels::stereo(
                Level::new(0.5, -3.0),
                Level::new(-10.0, -12.0),
            ));
            LivePublisher::publish(cx);
        }
    });
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| bank.read(cx).clipped(3)), "latched");
    let cell = vcx
        .update(|_, cx| bank.read(cx).cell_bounds(3))
        .expect("cell 3");
    // The middle of the bar is not the clip area.
    vcx.simulate_click(cell.center(), Default::default());
    vcx.run_until_parked();
    assert!(vcx.update(|_, cx| bank.read(cx).clipped(3)));
    vcx.simulate_click(cell.origin + point(px(4.), px(4.)), Default::default());
    vcx.run_until_parked();
    assert!(
        !vcx.update(|_, cx| bank.read(cx).clipped(3)),
        "the click resets cell 3"
    );
    assert!(
        vcx.update(|_, cx| bank.read(cx).clipped(1)),
        "and only cell 3"
    );
}

/// Two banks' cells with the same index side by side under one parent without an id.
struct TwoBanks {
    a: MeterCells,
    b: MeterCells,
    banks: [Entity<MeterBank>; 2],
}

impl Render for TwoBanks {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .gap(px(4.))
            .child(div().flex().child(self.a.cell(0)).child(self.b.cell(0)))
            .children(self.banks.iter().cloned())
    }
}

#[guiraffe_gpui::test]
fn two_banks_cells_with_one_index_share_a_parent(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let banks = [
            MeterBank::new(1, options(), cx),
            MeterBank::new(1, options(), cx),
        ];
        let (a, b) = (
            MeterBank::cells(&banks[0], cx),
            MeterBank::cells(&banks[1], cx),
        );
        built = Some(banks.clone());
        TwoBanks { a, b, banks }
    });
    let banks = built.expect("banks");
    vcx.run_until_parked();
    let at = |vcx: &mut guiraffe_gpui::VisualTestContext, bank: &Entity<MeterBank>| {
        vcx.update(|_, cx| bank.read(cx).cell_bounds(0).map(|b| b.origin))
    };
    assert_eq!(at(vcx, &banks[0]), Some(point(px(0.), px(0.))));
    assert_eq!(
        at(vcx, &banks[1]),
        Some(point(px(22.), px(0.))),
        "the second bank's cell 0 keeps its own slot"
    );
}

/// The same strips holding one-cell `MeterBank`s: the pixels placed cells must match.
struct RefStrip {
    meters: Vec<Entity<MeterBank>>,
}

impl Render for RefStrip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .gap(px(4.))
            .p(px(6.))
            .children(self.meters.iter().cloned())
    }
}

struct RefMixer(Vec<Entity<RefStrip>>);

impl Render for RefMixer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(12.))
            .flex()
            .gap(px(16.))
            .children(self.0.iter().cloned())
    }
}

/// The placed mixer, its first strip starting at padding `pad`; after the first frame every
/// meter is fed and (when `move_to` is given) that strip moves its cells in the same update.
fn placed_image(pad: f32, move_to: Option<f32>) -> image::RgbaImage {
    let built = Rc::new(std::cell::RefCell::new(None));
    let set = built.clone();
    Snapshotter::new()
        .unwrap_or_else(|e| panic!("{e}"))
        .with_setup(guiraffe_components::init)
        .render_after(
            size(px(260.), px(120.)),
            |_, cx| {
                let (mixer, _) = mixer(3, 2, cx);
                mixer.strips[0].update(cx, |s, _| s.pad = pad);
                *set.borrow_mut() = Some((mixer.bank.clone(), mixer.strips[0].clone()));
                cx.new(|_| mixer)
            },
            |_, cx| {
                if let Some((bank, strip)) = &*built.borrow() {
                    feed_all(bank, cx);
                    if let Some(pad) = move_to {
                        strip.update(cx, |s, cx| {
                            s.pad = pad;
                            cx.notify();
                        });
                    }
                }
            },
        )
        .unwrap_or_else(|e| panic!("{e:#}"))
}

fn reference_image() -> image::RgbaImage {
    let feeds = Rc::new(std::cell::RefCell::new(Vec::new()));
    let fed = feeds.clone();
    Snapshotter::new()
        .unwrap_or_else(|e| panic!("{e}"))
        .with_setup(guiraffe_components::init)
        .render_after(
            size(px(260.), px(120.)),
            |_, cx| {
                let strips = (0..3)
                    .map(|_| {
                        let meters: Vec<_> =
                            (0..2).map(|_| MeterBank::new(1, options(), cx)).collect();
                        fed.borrow_mut()
                            .extend(meters.iter().filter_map(|m| m.read(cx).level_cell(0)));
                        cx.new(|_| RefStrip { meters })
                    })
                    .collect();
                cx.new(|_| RefMixer(strips))
            },
            |_, cx| {
                for (i, feed) in feeds.borrow().iter().enumerate() {
                    let (l, r) = levels(i);
                    feed.store(MeterLevels::stereo(l, r));
                    LivePublisher::publish(cx);
                }
            },
        )
        .unwrap_or_else(|e| panic!("{e:#}"))
}

fn differing(a: &image::RgbaImage, b: &image::RgbaImage) -> usize {
    assert_eq!(a.dimensions(), b.dimensions());
    a.pixels().zip(b.pixels()).filter(|(a, b)| a != b).count()
}

#[test]
fn placed_cells_paint_what_separate_meters_paint() {
    let reference = reference_image();
    // Fed after the first frame: the second frame repaints the bank alone.
    assert_eq!(
        differing(&placed_image(6., None), &reference),
        0,
        "placed cells paint as separate meters do"
    );
    // A host moving its cells while the bank is fed: painted at the new place that frame.
    assert_eq!(
        differing(&placed_image(2., Some(6.)), &reference),
        0,
        "a fed bank paints moved cells in place on the same frame"
    );
    assert!(
        differing(&placed_image(2., None), &reference) > 0,
        "the comparison sees where the cells are"
    );
}

/// A bank with a shared scale beside it.
struct ScaledBank {
    bank: Entity<MeterBank>,
}

impl Render for ScaledBank {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = GuiraffeTheme::global(cx).surfaces();
        div()
            .size_full()
            .bg(s.body.to_hsla())
            .p(px(12.))
            .child(self.bank.clone())
    }
}

fn scaled_options() -> MeterOptions {
    MeterOptions {
        length: 96.,
        ..MeterOptions::stereo()
    }
}

#[guiraffe_gpui::test]
fn a_banks_scale_sits_beside_it_aligned_and_never_renders_when_fed(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let mut built = None;
    let (_, vcx) = cx.add_window_view(|_, cx| {
        let bank = MeterBank::new(4, scaled_options(), cx);
        bank.update(cx, |b, cx| b.set_scale(Some(ScaleSide::Start), cx));
        built = Some(bank.clone());
        ScaledBank { bank }
    });
    let bank = built.expect("bank");
    vcx.run_until_parked();
    let scale = vcx.update(|_, cx| MeterBank::scale(&bank, cx));
    let scale_bounds = vcx.debug_bounds("level-scale").expect("the scale is drawn");
    // Left of the bank, the meters' length, starting where they start.
    assert_eq!(scale_bounds.origin, point(px(12.), px(12.)));
    assert_eq!(scale_bounds.size, size(px(22.), px(96.)));
    let labels: Vec<String> = vcx.update(|_, cx| {
        scale
            .read(cx)
            .marks()
            .iter()
            .map(|m| m.label.to_string())
            .collect()
    });
    assert_eq!(labels, ["0", "-6", "-12", "-24", "-48"]);

    let before = vcx.update(|_, cx| scale.read(cx).render_count());
    assert!(before >= 1);
    for _ in 0..4 {
        vcx.update(|_, cx| feed_all(&bank, cx));
        vcx.run_until_parked();
    }
    assert_eq!(
        vcx.update(|_, cx| scale.read(cx).render_count()),
        before,
        "publishing levels never renders the scale"
    );
    // Moved to the right: the bank's four stereo meters (4 * 22 + 3 * 6), a 2 px gap.
    vcx.update(|_, cx| bank.update(cx, |b, cx| b.set_scale(Some(ScaleSide::End), cx)));
    vcx.run_until_parked();
    let right = vcx.debug_bounds("level-scale").expect("still drawn");
    assert_eq!(right.origin, point(px(12. + 106. + 2.), px(12.)));
    vcx.update(|_, cx| bank.update(cx, |b, cx| b.set_scale(None, cx)));
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("level-scale").is_none(), "removed");
}

#[test]
fn meter_bank_scale_golden() {
    let cfg = SnapshotConfig::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots"))
        .update_from_env();
    let image = Snapshotter::new()
        .unwrap_or_else(|e| panic!("{e}"))
        .with_setup(guiraffe_components::init)
        .render(size(px(160.), px(130.)), |_, cx| {
            let bank = MeterBank::new(4, scaled_options(), cx);
            bank.update(cx, |b, cx| b.set_scale(Some(ScaleSide::Start), cx));
            feed_all(&bank, cx);
            cx.new(|_| ScaledBank { bank })
        })
        .unwrap_or_else(|e| panic!("{e:#}"));
    assert_snapshot("meter-bank-scale", &image, &cfg).unwrap_or_else(|e| panic!("{e:#}"));
}
