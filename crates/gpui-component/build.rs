use std::env;

fn main() {
    // Keep the existing expansion-time directory available for custom macro
    // calls. The shared enum and legacy adapter no longer rely on this path.
    let icons_dir = env::var("DEP_GUIRAFFE_GPUI_DEFAULT_ICONS_ICONS_DIR")
        .expect("guiraffe-gpui-assets publishes its icon directory through Cargo metadata");
    println!("cargo:rustc-env=GPUI_KIT_DEFAULT_ICONS_DIR={icons_dir}");
    println!("cargo:rerun-if-changed={icons_dir}");
    println!("cargo:rerun-if-changed=build.rs");
    // Observation code follows the facade's `test-support` choice (see guiraffe-gpui's build.rs).
    println!("cargo::rustc-check-cfg=cfg(guiraffe_test_support)");
    if env::var("DEP_GUIRAFFE_GPUI_TEST_SUPPORT").as_deref() == Ok("1") {
        println!("cargo::rustc-cfg=guiraffe_test_support");
    }
    // The highlighter lives in guiraffe-text; its API follows the features that
    // crate was built with, which may be more than this crate asked for.
    println!("cargo::rustc-check-cfg=cfg(guiraffe_tree_sitter)");
    println!("cargo::rustc-check-cfg=cfg(guiraffe_syntect)");
    if env::var("DEP_GUIRAFFE_TEXT_TREE_SITTER").as_deref() == Ok("1") {
        println!("cargo::rustc-cfg=guiraffe_tree_sitter");
    }
    if env::var("DEP_GUIRAFFE_TEXT_SYNTECT").as_deref() == Ok("1") {
        println!("cargo::rustc-cfg=guiraffe_syntect");
    }
}
