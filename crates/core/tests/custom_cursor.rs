//! Issue 275: custom cursor images (image + hotspot, HiDPI, cached once per image and scale)
//! with a standard-cursor fallback, and the built-in Loop cursor.
use std::sync::Arc;

use guiraffe_core::cursor::{
    BuiltinCursor, CursorBitmap, CursorExt as _, CustomCursor, CustomCursorError,
};
use guiraffe_gpui::{
    Context, CursorStyle, InteractiveElement, IntoElement, Modifiers, ParentElement, Render,
    Styled, TestAppContext, Window, div, point, px, size,
};

fn argb(bitmap: &CursorBitmap, x: u32, y: u32) -> u32 {
    let i = ((y * bitmap.width + x) * 4) as usize;
    u32::from_ne_bytes([
        bitmap.pixels[i],
        bitmap.pixels[i + 1],
        bitmap.pixels[i + 2],
        bitmap.pixels[i + 3],
    ])
}

#[test]
fn the_loop_cursor_rasterizes_once_per_scale_with_a_scaled_hotspot() {
    let cursor = BuiltinCursor::Loop
        .cursor()
        .unwrap_or_else(|| panic!("artwork parses"));
    assert_eq!(cursor.fallback(), CursorStyle::ResizeLeftRight);
    // A fresh image with the same artwork, so the cache count is this test's own.
    let cursor = CustomCursor::from_svg(
        BuiltinCursor::Loop.svg().as_bytes(),
        cursor.size(),
        cursor.hotspot(),
        cursor.fallback(),
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(cursor.cached_rasters(), 0, "nothing is drawn until used");
    let one = cursor.bitmap(1.0).unwrap_or_else(|| panic!("raster"));
    assert_eq!((one.width, one.height, one.hotspot), (24, 24, (12, 12)));
    let two = cursor.bitmap(2.0).unwrap_or_else(|| panic!("raster"));
    assert_eq!((two.width, two.height, two.hotspot), (48, 48, (24, 24)));
    assert_eq!(two.pixels.len(), 48 * 48 * 4);
    let again = cursor
        .clone()
        .bitmap(2.01)
        .unwrap_or_else(|| panic!("raster"));
    assert!(
        Arc::ptr_eq(&two, &again),
        "a clone at the same quarter step reuses the raster"
    );
    assert_eq!(cursor.cached_rasters(), 2);
    let opaque = (0..48 * 48)
        .filter(|i| argb(&two, i % 48, i / 48) >> 24 == 0xff)
        .count();
    assert!(opaque > 100, "the arrow is drawn ({opaque} opaque pixels)");
    let fractional = cursor.bitmap(1.5).unwrap_or_else(|| panic!("raster"));
    assert_eq!((fractional.width, fractional.hotspot), (36, (18, 18)));
}

#[test]
fn pixels_are_premultiplied_argb_words() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect width="2" height="2" fill="#ff0000" fill-opacity="0.5"/></svg>"##;
    let cursor = CustomCursor::from_svg(
        svg.as_bytes(),
        size(px(2.), px(2.)),
        point(px(0.), px(0.)),
        CursorStyle::Arrow,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let bitmap = cursor.bitmap(1.0).unwrap_or_else(|| panic!("raster"));
    let word = argb(&bitmap, 0, 0);
    let (a, r, g, b) = (
        word >> 24,
        (word >> 16) & 0xff,
        (word >> 8) & 0xff,
        word & 0xff,
    );
    assert!((127..=129).contains(&a), "alpha {a}");
    assert_eq!(r, a, "red is premultiplied by alpha");
    assert_eq!((g, b), (0, 0));
}

#[test]
fn ids_are_shared_by_clones_and_unique_per_image() {
    let loop_cursor = BuiltinCursor::Loop
        .cursor()
        .unwrap_or_else(|| panic!("parses"));
    let again = BuiltinCursor::Loop
        .cursor()
        .unwrap_or_else(|| panic!("parses"));
    assert!(std::ptr::eq(loop_cursor, again), "one shared built-in");
    assert_eq!(loop_cursor.clone().id(), loop_cursor.id());
    let other = CustomCursor::from_svg(
        BuiltinCursor::Loop.svg().as_bytes(),
        size(px(24.), px(24.)),
        point(px(12.), px(12.)),
        CursorStyle::Arrow,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert_ne!(loop_cursor.id(), other.id());
}

#[test]
fn bad_input_is_an_error() {
    let svg = BuiltinCursor::Loop.svg().as_bytes();
    let fb = CursorStyle::Arrow;
    let at = |x: f32, y: f32| point(px(x), px(y));
    assert!(matches!(
        CustomCursor::from_svg(svg, size(px(0.), px(24.)), at(0., 0.), fb),
        Err(CustomCursorError::Size(_))
    ));
    assert!(matches!(
        CustomCursor::from_svg(svg, size(px(300.), px(24.)), at(0., 0.), fb),
        Err(CustomCursorError::Size(_))
    ));
    assert!(matches!(
        CustomCursor::from_svg(svg, size(px(24.), px(24.)), at(24., 0.), fb),
        Err(CustomCursorError::Hotspot(_))
    ));
    assert!(matches!(
        CustomCursor::from_svg(b"not svg", size(px(24.), px(24.)), at(0., 0.), fb),
        Err(CustomCursorError::Svg(_))
    ));
    let short = CursorBitmap {
        width: 2,
        height: 2,
        hotspot: (0, 0),
        pixels: Box::new([0; 4]),
    };
    assert!(matches!(
        CustomCursor::from_bitmaps([(1.0, short)], size(px(2.), px(2.)), at(0., 0.), fb),
        Err(CustomCursorError::Bitmap {
            got: 4,
            expected: 16
        })
    ));
    assert!(matches!(
        CustomCursor::from_bitmaps([], size(px(2.), px(2.)), at(0., 0.), fb),
        Err(CustomCursorError::Bitmap { .. })
    ));
}

#[test]
fn ready_rasters_pick_the_smallest_scale_at_or_above() {
    let raster = |side: u32| CursorBitmap {
        width: side,
        height: side,
        hotspot: (0, 0),
        pixels: vec![0; (side * side * 4) as usize].into_boxed_slice(),
    };
    let cursor = CustomCursor::from_bitmaps(
        [(2.0, raster(32)), (1.0, raster(16))],
        size(px(16.), px(16.)),
        point(px(0.), px(0.)),
        CursorStyle::Arrow,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let side = |scale| cursor.bitmap(scale).map(|b| b.width);
    assert_eq!(side(1.0), Some(16));
    assert_eq!(side(1.5), Some(32));
    assert_eq!(side(2.0), Some(32));
    assert_eq!(side(3.0), Some(32), "the largest when none is big enough");
}

/// A clip with a loop handle on its upper half and a plain trim zone below.
struct Clip {
    custom: CustomCursor,
}

impl Render for Clip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(
                div()
                    .id("loop")
                    .w(px(100.))
                    .h(px(50.))
                    .builtin_cursor(BuiltinCursor::Loop),
            )
            .child(
                div()
                    .id("trim")
                    .w(px(100.))
                    .h(px(50.))
                    .cursor(CursorStyle::ResizeLeft),
            )
            .child(
                div()
                    .id("own")
                    .w(px(100.))
                    .h(px(50.))
                    .custom_cursor(&self.custom),
            )
    }
}

fn hover(cx: &mut guiraffe_gpui::VisualTestContext, y: f32) {
    cx.simulate_mouse_move(point(px(10.), px(y)), None, Modifiers::default());
    cx.run_until_parked();
}

fn mount(cx: &mut TestAppContext) -> (&mut guiraffe_gpui::VisualTestContext, CustomCursor) {
    let custom = CustomCursor::from_svg(
        BuiltinCursor::Loop.svg().as_bytes(),
        size(px(16.), px(16.)),
        point(px(1.), px(1.)),
        CursorStyle::Crosshair,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let c = custom.clone();
    let (_, vcx) = cx.add_window_view(move |_, _| Clip { custom: c });
    vcx.simulate_hover_status_change(true);
    vcx.simulate_scale_factor_change(1.0);
    vcx.update(|window, cx| window.draw(cx).clear(cx));
    (vcx, custom)
}

#[guiraffe_gpui::test]
fn unsupported_platforms_show_the_fallback(cx: &mut TestAppContext) {
    let (vcx, custom) = mount(cx);
    hover(vcx, 10.);
    assert_eq!(
        vcx.active_cursor(),
        (CursorStyle::ResizeLeftRight, None),
        "the Loop cursor falls back to its standard style"
    );
    hover(vcx, 110.);
    assert_eq!(vcx.active_cursor(), (CursorStyle::Crosshair, None));
    assert_eq!(
        custom.cached_rasters(),
        0,
        "nothing is rasterized for a fallback"
    );
    hover(vcx, 60.);
    assert_eq!(vcx.active_cursor(), (CursorStyle::ResizeLeft, None));
}

#[guiraffe_gpui::test]
fn supported_platforms_show_the_image_and_switch_back(cx: &mut TestAppContext) {
    cx.set_custom_cursors_supported(true);
    let (vcx, custom) = mount(cx);
    let loop_id = BuiltinCursor::Loop.cursor().map(|c| c.id());
    hover(vcx, 10.);
    assert_eq!(vcx.active_cursor().1, loop_id, "the Loop image is shown");
    hover(vcx, 60.);
    assert_eq!(
        vcx.active_cursor(),
        (CursorStyle::ResizeLeft, None),
        "a standard style replaces the image"
    );
    hover(vcx, 110.);
    hover(vcx, 112.);
    hover(vcx, 60.);
    hover(vcx, 110.);
    assert_eq!(vcx.active_cursor().1, Some(custom.id()));
    assert_eq!(
        custom.cached_rasters(),
        1,
        "shown four times at one scale, rasterized once"
    );
    // A HiDPI display: the next request rasterizes at scale 2 once, and keeps the 1x raster.
    vcx.simulate_scale_factor_change(2.0);
    hover(vcx, 60.);
    hover(vcx, 110.);
    assert_eq!(vcx.active_cursor().1, Some(custom.id()));
    assert_eq!(custom.cached_rasters(), 2);
}

#[test]
fn a_bitmap_hotspot_outside_the_bitmap_is_an_error() {
    let raster = |hotspot| CursorBitmap {
        width: 4,
        height: 2,
        hotspot,
        pixels: vec![0; 32].into_boxed_slice(),
    };
    let build = |hotspot| {
        CustomCursor::from_bitmaps(
            [(1.0, raster(hotspot))],
            size(px(4.), px(2.)),
            point(px(0.), px(0.)),
            CursorStyle::Arrow,
        )
    };
    assert!(build((3, 1)).is_ok(), "the last pixel is inside");
    assert!(matches!(
        build((4, 0)),
        Err(CustomCursorError::BitmapHotspot {
            hotspot: (4, 0),
            width: 4,
            height: 2
        })
    ));
    assert!(matches!(
        build((0, 2)),
        Err(CustomCursorError::BitmapHotspot { .. })
    ));
}

#[test]
fn the_native_cursor_cache_evicts_only_what_is_off_screen_once_full() {
    use std::collections::HashMap;
    let mut cache: HashMap<u32, &'static str> = HashMap::new();
    for (key, value) in [(1, "a"), (2, "b"), (3, "c")] {
        cache.insert(key, value);
    }
    let none = guiraffe_gpui::evict_cursor_cache(&mut cache, 4, |_, _| false);
    assert!(none.is_empty(), "under the cap nothing goes");
    assert_eq!(cache.len(), 3);

    // Full: everything but the cursor on screen is returned for freeing.
    cache.insert(4, "d");
    let mut evicted = guiraffe_gpui::evict_cursor_cache(&mut cache, 4, |_, value| *value == "c");
    evicted.sort();
    assert_eq!(evicted, vec!["a", "b", "d"]);
    assert_eq!(cache.into_iter().collect::<Vec<_>>(), vec![(3, "c")]);

    // Every entry on screen: none is evicted, and the cache may exceed the cap by them.
    let mut busy: HashMap<u32, u32> = (0..3).map(|k| (k, k)).collect();
    assert!(guiraffe_gpui::evict_cursor_cache(&mut busy, 2, |_, _| true).is_empty());
    assert_eq!(busy.len(), 3);
}
