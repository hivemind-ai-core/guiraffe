//! Host framing calls on the sheet (#184): frame keys (F) and a time range (Home).

use guiraffe_gpui::{App, Context};

use super::{DopeSheet, KeyRef};
use crate::{
    TimeFormat,
    framing::{FRAME_MARGIN, span, time_window},
};

impl DopeSheet {
    /// The time format the sheet snaps and labels with.
    pub fn time_format(&self) -> TimeFormat {
        self.format
    }

    /// Host write: show `t0..=t1` (with a small margin), such as the clip's time bounds
    /// for Home. No event. Before the first layout it applies once the width is known.
    pub fn frame_time(&mut self, t0: f64, t1: f64, cx: &mut Context<Self>) {
        let axis = self.surface.axis;
        let Some((a, b)) = time_window(t0, t1, axis.end() - axis.start) else {
            return;
        };
        if f32::from(self.body.get().size.width) > 0. {
            self.surface.fit(a, b, FRAME_MARGIN);
            self.pending_fit = None;
        } else {
            self.pending_fit = Some((a, b, FRAME_MARGIN));
        }
        cx.notify();
    }

    /// Host write: show the time span of `keys` (one key: centred at the current zoom).
    /// Keys that don't exist are skipped; returns whether any did. No event.
    pub fn frame_keys(&mut self, keys: &[KeyRef], cx: &mut Context<Self>) -> bool {
        let Some((lo, hi)) = self.key_span(keys, cx) else {
            return false;
        };
        self.frame_time(lo, hi, cx);
        true
    }

    /// Frame the selected keys (what F does).
    pub fn frame_selected(&mut self, cx: &mut Context<Self>) -> bool {
        let keys = self.selected_keys(cx);
        self.frame_keys(&keys, cx)
    }

    fn key_span(&self, keys: &[KeyRef], cx: &App) -> Option<(f64, f64)> {
        let doc = self.doc(cx);
        span(keys.iter().filter_map(|k| doc.key(*k)).map(|k| k.key.t))
    }
}
