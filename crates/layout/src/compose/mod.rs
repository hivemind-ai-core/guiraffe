//! Compositing blocks (#241): decoupled regions, render-only views, fused
//! views and overlays on any element. Custom controls built from them never
//! pay for each other's redraws. See `docs/design/compositing.md`.

mod decorate;
mod fused;
mod live;
mod live_layer;
mod paint_view;
mod region;

pub use decorate::{Decorate, Decorated};
pub use fused::{Fused, FusedCell, FusedKey, FusedPainter, FusedPlace};
pub use live::{LivePainter, PulsePainter, live_view, pulse_view};
pub use live_layer::{
    LiveContext, LiveFn, LiveFrame, LiveHandle, LiveLayer, LiveSlot, MAX_STEP, Motion, Sources,
    live_layer, live_layer_in, live_paint,
};
pub use paint_view::{PaintView, Painter, paint_view};
pub use region::{Region, region};
