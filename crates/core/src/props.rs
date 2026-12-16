//! Shared control props: Kit's sizing scale and the state traits controls implement
//! (`Selectable`, `Disableable`, `FocusableExt`), merged from Kit (#299).
// Kit code as it moved (plan #299 R3); Phase 2 reworks the size scale.
#[allow(clippy::should_implement_trait)]
mod sizing;
mod traits;

pub use sizing::{DROPDOWN_LIST_PADDING, Sizable, Size, StyleSized};
pub use traits::{Collapsible, Disableable, FocusableExt, Selectable};

impl From<crate::Size> for Size {
    /// Maps a GUIraffe size onto the control scale, so wrappers can pass
    /// `StyleContext::current().control_size` to Kit controls.
    fn from(size: crate::Size) -> Self {
        match size {
            crate::Size::Xs => Size::XSmall,
            crate::Size::Sm => Size::Small,
            crate::Size::Md => Size::Medium,
            crate::Size::Lg | crate::Size::Xl => Size::Large,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Size;

    #[test]
    fn guiraffe_sizes_map_monotonically() {
        assert_eq!(Size::from(crate::Size::Xs), Size::XSmall);
        assert_eq!(Size::from(crate::Size::Md), Size::Medium);
        assert_eq!(Size::from(crate::Size::Xl), Size::Large);
    }
}
