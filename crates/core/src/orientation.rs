//! [`Orientation`]: the one direction type every orientation-generic control takes
//! (meters, segmented controls, progress rails, dividers, splitters, toolbars, strips).

use guiraffe_gpui::Axis;

/// Which way a control runs: a row (left to right) or a column (top to bottom).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Orientation {
    /// A row: items left to right; a bar fills from the left.
    #[default]
    Horizontal,
    /// A column: items top to bottom; a bar fills from the bottom.
    Vertical,
}

impl Orientation {
    pub fn is_vertical(self) -> bool {
        self == Self::Vertical
    }

    /// The layout axis items flow along.
    pub fn axis(self) -> Axis {
        match self {
            Self::Horizontal => Axis::Horizontal,
            Self::Vertical => Axis::Vertical,
        }
    }

    /// The other orientation.
    pub fn cross(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_and_cross() {
        assert_eq!(Orientation::default(), Orientation::Horizontal);
        assert_eq!(Orientation::Vertical.axis(), Axis::Vertical);
        assert_eq!(Orientation::Horizontal.cross(), Orientation::Vertical);
        assert!(Orientation::Vertical.is_vertical());
    }
}
