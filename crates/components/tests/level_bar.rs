//! LevelBar (#253): a general progress or level bar fed by a `LiveCell` written from another
//! thread repaints alone (its host never renders), and painting it attaches the live publisher
//! to its window without the app asking.
use guiraffe_components::{LevelBar, LevelBarOptions, LevelReading, LevelZone};
use guiraffe_core::{
    ColorName,
    live::{LiveCell, LivePublisher},
};
use guiraffe_gpui::{
    Context, Entity, IntoElement, ParentElement, Render, TestAppContext, Window, div,
};
use guiraffe_layout::{PaintView, paint_view};
use guiraffe_test::render::RenderCounter;

struct Host {
    renders: RenderCounter,
    bar: Entity<PaintView<LevelBar>>,
    options: LevelBarOptions,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders.hit();
        div().child(self.options.sized(paint_view(&self.bar)))
    }
}

#[guiraffe_gpui::test]
fn a_bar_written_from_another_thread_repaints_alone(cx: &mut TestAppContext) {
    cx.update(guiraffe_components::init);
    let options = LevelBarOptions::default()
        .range(0.0, 100.0)
        .zones(vec![LevelZone::new(80.0, ColorName::Green)])
        .color(ColorName::Red);
    let cell = cx.update(|cx| LiveCell::new(LevelReading::new(0.0), cx));
    let bar = cx.update(|cx| LevelBar::new(&cell, options.clone(), cx));
    assert!(
        !cx.update(LivePublisher::is_attached),
        "nothing attached before a reader paints"
    );
    let renders = RenderCounter::new();
    let (r, b, o) = (renders.clone(), bar.clone(), options.clone());
    let (_, vcx) = cx.add_window_view(move |_, _| Host {
        renders: r,
        bar: b,
        options: o,
    });
    vcx.run_until_parked();
    assert!(
        vcx.update(|_, cx| LivePublisher::is_attached(cx)),
        "painting the bar attached the publisher"
    );
    let painted = vcx.update(|_, cx| bar.read(cx).bounds());
    let painted = painted.expect("the bar painted");
    assert_eq!(f32::from(painted.size.width), options.length);
    assert_eq!(f32::from(painted.size.height), options.thickness);
    assert_eq!(
        vcx.update(|_, cx| cell.watchers(cx)),
        1,
        "the bar watches its cell"
    );

    let host_before = renders.get();
    for value in [25.0, 60.0, 95.0] {
        let writer = cell.clone();
        std::thread::spawn(move || {
            writer.set(
                LevelReading::new(value)
                    .secondary(value / 2.0)
                    .marker(value),
            )
        })
        .join()
        .expect("writer");
        let notified = vcx.update(|_, cx| LivePublisher::publish(cx));
        assert_eq!(notified, 1, "only the bar is notified");
        vcx.run_until_parked();
    }
    // An unchanged value is not a change.
    cell.set(LevelReading::new(95.0).secondary(47.5).marker(95.0));
    assert_eq!(vcx.update(|_, cx| LivePublisher::publish(cx)), 0);
    assert_eq!(renders.get(), host_before, "the host never renders");
    assert_eq!(
        vcx.update(|_, cx| bar.read(cx).painter().cell().get().value),
        95.0
    );
}
