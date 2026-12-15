//! `cargo run -p guiraffe-showcase [-- <entry name>]`
use guiraffe_gpui::WindowOptions;

fn main() {
    let start = std::env::args().nth(1);
    guiraffe_gpui::application()
        .with_assets(guiraffe_icons::GuiraffeAssets::default())
        .run(move |cx| {
            guiraffe_showcase::init(cx);
            let opts = WindowOptions {
                titlebar: Some(guiraffe_gpui::TitlebarOptions {
                    title: Some("GUIraffe showcase".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let start = start.clone();
            if let Err(e) = cx.open_window(opts, move |window, cx| {
                guiraffe_showcase::window_root(start.as_deref(), window, cx)
            }) {
                eprintln!("failed to open showcase: {e}");
                cx.quit();
            }
        });
}
