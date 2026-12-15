//! gpui-fast's global scopes (#268), which theme scopes are built on: reads in a scope come
//! from it, unset types and writes go to the app's globals, scopes nest, ids are not reused.
#![allow(clippy::unwrap_used, reason = "test assertions")]

use guiraffe_gpui::{
    Global, GlobalScope, TestAppContext, active_global_scope, enter_global_scope,
    leave_global_scope,
};

struct Paint(u32);
impl Global for Paint {}
struct Other;
impl Global for Other {}

#[guiraffe_gpui::test]
fn scopes_override_reads_nest_and_fall_back(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Paint(1));
        cx.set_global(Other);
        let red = cx.insert_global_scope(GlobalScope::new().with(Paint(2)));
        let blue = cx.insert_global_scope(GlobalScope::new().with(Paint(3)));
        assert_ne!(red, blue);
        assert_eq!(cx.global::<Paint>().0, 1);
        enter_global_scope(Some(red));
        assert_eq!(cx.global::<Paint>().0, 2);
        assert!(cx.try_global::<Other>().is_some(), "unset types fall back");
        enter_global_scope(Some(blue));
        assert_eq!(cx.global::<Paint>().0, 3);
        enter_global_scope(None);
        assert_eq!(cx.global::<Paint>().0, 1, "None reads the app's globals");
        leave_global_scope();
        assert_eq!(active_global_scope(), Some(blue));
        leave_global_scope();
        assert_eq!(cx.global::<Paint>().0, 2);
        // Writes reach the app's own global, and removing the scope falls back.
        cx.global_mut::<Paint>().0 = 5;
        assert_eq!(cx.global::<Paint>().0, 2);
        assert!(cx.remove_global_scope(red).is_some());
        assert_eq!(cx.global::<Paint>().0, 5);
        leave_global_scope();
        assert_eq!(active_global_scope(), None);
        let next = cx.insert_global_scope(GlobalScope::new());
        assert!(next > blue, "ids are not reused");
    });
}
