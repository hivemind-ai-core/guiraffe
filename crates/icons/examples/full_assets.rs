#![allow(clippy::unwrap_used)]
// Native binary size measurement.
#[cfg(not(target_family = "wasm"))]
use guiraffe_gpui::AssetSource;
#[cfg(not(target_family = "wasm"))]
fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "icons/search.svg".into());
    // Keep the bytes observable so release size measurements include the SVG payload.
    println!(
        "{}",
        std::hint::black_box(
            guiraffe_icons::GuiraffeAssets::default()
                .load(&path)
                .unwrap()
                .unwrap()
        )
        .len()
    );
}

#[cfg(target_family = "wasm")]
fn main() {}
