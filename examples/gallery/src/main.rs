//! `cargo run -p guiraffe-gallery`
fn main() {
    guiraffe_gpui::application()
        .with_assets(guiraffe_icons::GuiraffeAssets::default())
        .run(|cx| {
            guiraffe_gallery::init(cx);
            guiraffe_windows::WindowManager::init(guiraffe_windows::WindowConfig::default(), cx);
            if let Err(e) = guiraffe_gallery::shell::open(guiraffe_gallery::Page::Overview, cx) {
                eprintln!("failed to open gallery: {e}");
                cx.quit();
            }
        });
}
