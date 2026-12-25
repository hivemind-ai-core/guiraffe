//! Kit's CSS-style motion (keyframes, springs, presence, sequences, staggers), its element
//! animation helpers and the system reduce-motion preference, merged from Kit Base (#299).
//! GUIraffe's own motion types sit at the crate root; Phase 2 unifies the two.
pub mod animation;
mod control;
pub mod motion;
pub mod reduce_motion;

pub use control::ControlMotion;
pub use reduce_motion::apply_system_reduce_motion;
