//! DAW-shaped widgets built only from GUIraffe's public API, staged here for Passage to vendor
//! (#249). Nothing in GUIraffe depends on this crate; see the README.
//!
//! - [`wavetable`]: the frames of a wavetable, stacked in pseudo-3D or in a strip.
//! - [`step_grid`] and [`step_model`]: a step-sequencer cell matrix and its store model.
//! - [`cables`]: patch cables between element anchors and flow ports.

pub mod cables;
pub mod step_grid;
pub mod step_model;
pub mod wavetable;

pub use step_grid::{
    LevelStyle, RowId, StepCell, StepCellColors, StepGrid, StepGridEvent, StepGridOptions,
    StepPlayheadFeed, StepRow, StepRowHeader,
};
pub use wavetable::{Wavetable, WavetableEvent, WavetableLayout, WavetableOptions};
