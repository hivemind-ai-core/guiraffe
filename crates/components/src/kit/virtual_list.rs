pub use crate::kit::base::{VirtualList, VirtualListScrollHandle, h_virtual_list, v_virtual_list};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_handle_is_the_base_type_and_a_scrollbar_handle() {
        fn accepts_base(_: crate::kit::base::VirtualListScrollHandle) {}
        fn accepts_scrollbar(_: impl crate::kit::scroll::ScrollbarHandle) {}
        fn legacy_list_is_base(value: crate::kit::VirtualList) {
            fn accepts_base(_: crate::kit::base::VirtualList) {}
            accepts_base(value);
        }

        let handle: crate::kit::VirtualListScrollHandle = VirtualListScrollHandle::new();
        accepts_base(handle.clone());
        accepts_scrollbar(handle);
        let _ = legacy_list_is_base;
    }
}
