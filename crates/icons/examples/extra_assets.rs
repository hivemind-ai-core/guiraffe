#![allow(clippy::unwrap_used)]
// Native binary size measurement.
#[cfg(not(target_family = "wasm"))]
use guiraffe_gpui::AssetSource;
#[cfg(not(target_family = "wasm"))]
guiraffe_icons::icon_assets!(
    ExtraIcons,
    [
        Accessibility,
        AlarmClock,
        Archive,
        Award,
        Backpack,
        Bike,
        Bird,
        Camera,
        Coffee,
        Compass
    ]
);
#[cfg(not(target_family = "wasm"))]
struct AppAssets;
#[cfg(not(target_family = "wasm"))]
impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> guiraffe_gpui::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        guiraffe_icons::GuiraffeAssets::COMPONENT.load(path)
    }
    fn list(&self, path: &str) -> guiraffe_gpui::Result<Vec<guiraffe_gpui::SharedString>> {
        let mut paths = guiraffe_icons::GuiraffeAssets::COMPONENT.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| guiraffe_icons::IconName::Accessibility.path().to_string());
    let source: &dyn AssetSource = std::hint::black_box(&AppAssets);
    let bytes = std::hint::black_box(source.load(&path).unwrap());
    println!("{:?}", bytes.map(|bytes| bytes.len()));
}

#[cfg(target_family = "wasm")]
fn main() {}
