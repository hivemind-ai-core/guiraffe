//! Builds observation code against the facade's `test-support` choice, so a build that
//! unifies features differently for this crate and the facade still agrees on the types.
fn main() {
    println!("cargo::rustc-check-cfg=cfg(guiraffe_test_support)");
    if std::env::var("DEP_GUIRAFFE_GPUI_TEST_SUPPORT").as_deref() == Ok("1") {
        println!("cargo::rustc-cfg=guiraffe_test_support");
    }
}
