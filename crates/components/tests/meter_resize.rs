//! A MeterBank resized in place (#241): `set_cells` adds and removes meters by key, the
//! survivors keep their peak hold, clip latch and feeds, and only the bank is drawn again:
//! the view holding it renders 0 times and no other view is built.
use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, TestAppContext,
    Window, div, px,
};
use guiraffe_components::{Level, MeterBank, MeterKey, MeterLevels, MeterOptions};
use guiraffe_core::live::LivePublisher;
use guiraffe_layout::region;
use guiraffe_test::render::RenderCounter;

/// Passage's root: holds the bank in a region of its own and never reads it.
struct Root {
    renders: RenderCounter,
    bank: Entity<MeterBank>,
    sibling: Entity<Sibling>,
}

/// Another panel beside the meters (a mixer's channel list, say).
struct Sibling {
    renders: RenderCounter,
}

impl Render for Sibling {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div().size_full().child(div().h(px(10.)).w(px(40.)))
    }
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div()
            .size_full()
            .child(region(&self.sibling).w(px(200.)).h(px(20.)))
            .child(region(&self.bank).w(px(1600.)).h(px(120.)))
    }
}

fn options() -> MeterOptions {
    MeterOptions {
        ticks: Vec::new(),
        length: 80.,
        ..MeterOptions::stereo()
    }
}

#[gpui_kit::test]
fn resizing_a_bank_in_place_keeps_the_survivors_state_and_draws_the_bank_alone(
    cx: &mut TestAppContext,
) {
    cx.update(guiraffe_components::init);
    // Keys are track ids, not positions.
    let keys = |range: std::ops::Range<MeterKey>| range.map(|k| 1000 + k);
    let bank = cx.update(|cx| MeterBank::keyed(keys(0..64), options(), cx));
    let renders = RenderCounter::new();
    let sibling_renders = RenderCounter::new();
    let sibling = cx.new(|_| Sibling {
        renders: sibling_renders.clone(),
    });
    let (_, vcx) = cx.add_window_view(|_, _| Root {
        renders: renders.clone(),
        bank: bank.clone(),
        sibling,
    });
    vcx.run_until_parked();

    // Track 1005 clips; track 1010 peaks at -6 dB.
    vcx.update(|_, cx| {
        let clip = bank.read(cx).level_cell(1005).expect("1005");
        clip.store(MeterLevels::stereo(Level::new(3., 0.), Level::new(3., 0.)));
        let peak = bank.read(cx).level_cell(1010).expect("1010");
        peak.store(MeterLevels::stereo(
            Level::new(-6., -12.),
            Level::new(-6., -12.),
        ));
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
    let survivors = [1005, 1010, 1031];
    let state = |vcx: &mut gpui_kit::VisualTestContext| {
        vcx.update(|_, cx| {
            let bank = bank.read(cx);
            survivors.map(|k| (bank.clipped(k), bank.channel_states(k)))
        })
    };
    let before = state(vcx);
    assert!(before[0].0, "1005 latched its clip");
    let feed_1010 = vcx.update(|_, cx| bank.read(cx).level_cell(1010).expect("1010"));

    let host = renders.get();
    let siblings = sibling_renders.get();
    // 64 -> 65 -> 32, and the order of the survivors changes on the way.
    let resizes: [Vec<MeterKey>; 2] = [keys(0..65).collect(), keys(0..32).rev().collect()];
    for next in resizes {
        let count = next.len();
        let built = vcx.update(|window, cx| {
            bank.update(cx, |bank, cx| bank.set_cells(next.clone(), cx));
            window.reset_layout_stats();
            window.draw(cx).clear(cx);
            window.layout_stats().views_built
        });
        assert_eq!(renders.get(), host, "the root never renders");
        assert_eq!(sibling_renders.get(), siblings, "a sibling never renders");
        // The bank renders and wakes its live layer (a view of its own, laid out inside the
        // bank's element); its width
        // changed, so the view enclosing its region is laid out again from last frame (not
        // rendered). No other view is built.
        assert!(built <= 4, "{built} views built: no window-wide redraw");
        assert_eq!(vcx.update(|_, cx| bank.read(cx).len()), count);
        assert_eq!(vcx.update(|_, cx| bank.read(cx).keys()), next);
        assert_eq!(state(vcx), before, "survivors keep peak hold and clip");
    }
    assert!(
        vcx.update(|_, cx| bank.read(cx).level_cell(1040)).is_none(),
        "1040 is gone"
    );

    // A feed taken before the resizes still drives its meter.
    vcx.update(|_, cx| {
        feed_1010.store(MeterLevels::stereo(
            Level::new(-1., -3.),
            Level::new(-1., -3.),
        ));
        LivePublisher::publish(cx);
    });
    vcx.run_until_parked();
    let after = vcx.update(|_, cx| bank.read(cx).channel_states(1010));
    assert_ne!(
        after, before[1].1,
        "the old feed reaches the surviving meter"
    );
    assert_eq!(renders.get(), host, "the root never renders");
}
