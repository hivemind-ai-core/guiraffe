// Public only so exported macros can resolve dependencies in downstream crates,
// including applications that only depend on guiraffe-icons.
#[doc(hidden)]
pub mod __private {
    pub use crate::names::embedded::*;
    pub use guiraffe_gpui::{AssetSource, Result, SharedString};
}

/// Embed only the selected icons in a native or WebAssembly application.
///
/// ```ignore
/// use guiraffe_icons::{icon_assets, IconName};
/// icon_assets!(AppAssets, [Search, Check]);
/// // guiraffe_gpui::application().with_assets(AppAssets)
/// ```
///
/// Unlisted paths return `Ok(None)`. The selected SVG bytes are borrowed from
/// static storage; loading them does not copy them or build a runtime cache.
/// This source contains only the selected icons. Applications using components
/// can compose it with `GuiraffeAssets::COMPONENT` to retain their default icons.
#[macro_export]
macro_rules! icon_assets {
    ($vis:vis $name:ident, [$($icon:ident),* $(,)?]) => {
        #[derive(Clone, Copy, Debug, Default)]
        $vis struct $name;

        impl $crate::__private::AssetSource for $name {
            fn load(&self, path: &str) -> $crate::__private::Result<Option<::std::borrow::Cow<'static, [u8]>>> {
                $(if path == $crate::__private::$icon.0 {
                    return Ok(Some(::std::borrow::Cow::Borrowed($crate::__private::$icon.1)));
                })*
                let _ = path;
                Ok(None)
            }

            fn list(&self, path: &str) -> $crate::__private::Result<::std::vec::Vec<$crate::__private::SharedString>> {
                let paths: &[&str] = &[$($crate::__private::$icon.0),*];
                Ok(paths.iter().copied().filter(|name| name.starts_with(path)).map(Into::into).collect())
            }
        }
    };
}
