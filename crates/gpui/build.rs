//! Publishes whether `test-support` is on, so the crates above build their observation
//! code against the same choice (`cfg(guiraffe_test_support)`, see `observe.rs`).
fn main() {
    let on = std::env::var_os("CARGO_FEATURE_TEST_SUPPORT").is_some();
    println!("cargo:test_support={}", if on { "1" } else { "0" });
}
