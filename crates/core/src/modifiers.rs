//! GPUI's modifiers to [`guiraffe_geometry::Modifiers`], at the element edge.

/// Convert GPUI's modifiers to GUIraffe's GPUI-free [`Modifiers`](guiraffe_geometry::Modifiers).
pub trait ModifiersExt {
    fn to_modifiers(&self) -> guiraffe_geometry::Modifiers;
}

impl ModifiersExt for guiraffe_gpui::Modifiers {
    fn to_modifiers(&self) -> guiraffe_geometry::Modifiers {
        guiraffe_geometry::Modifiers {
            shift: self.shift,
            control: self.control,
            alt: self.alt,
            platform: self.platform,
            function: self.function,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_converts() {
        let m = guiraffe_gpui::Modifiers {
            control: true,
            alt: false,
            shift: true,
            platform: true,
            function: false,
        };
        let g = m.to_modifiers();
        assert!(g.control && g.shift && g.platform && !g.alt && !g.function);
    }
}
