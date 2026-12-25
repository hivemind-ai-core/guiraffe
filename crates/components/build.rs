//! Builds observation and highlighter code against what the facade and guiraffe-text were built
//! with, so a build that unifies features differently still agrees on the types.
fn main() {
    for (cfg, var) in [
        ("guiraffe_test_support", "DEP_GUIRAFFE_GPUI_TEST_SUPPORT"),
        ("guiraffe_tree_sitter", "DEP_GUIRAFFE_TEXT_TREE_SITTER"),
        ("guiraffe_syntect", "DEP_GUIRAFFE_TEXT_SYNTECT"),
    ] {
        println!("cargo::rustc-check-cfg=cfg({cfg})");
        if std::env::var(var).as_deref() == Ok("1") {
            println!("cargo::rustc-cfg={cfg}");
        }
    }
}
