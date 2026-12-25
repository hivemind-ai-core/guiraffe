//! Kit's CSS-style motion (keyframes, springs, presence, sequences, staggers), its element
//! animation helpers and the system reduce-motion preference, merged from Kit Base (#299).
//! GUIraffe's own motion types sit at the crate root; Phase 2 unifies the two.
// Kit's lint debt, allowed while it moves (plan #299 R3); paid off when Phase 2 unifies motion.
#![allow(
    clippy::unwrap_used,
    clippy::type_complexity,
    clippy::manual_is_multiple_of
)]
pub mod animation;
mod control;
pub mod motion;
pub mod reduce_motion;

pub use control::ControlMotion;
pub use reduce_motion::apply_system_reduce_motion;
