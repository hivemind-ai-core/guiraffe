//! The dope sheet's public hit test (#239): what a view-local point is over, from the same
//! layout and key picking its own pointer handling uses, so hosts never rebuild it from
//! `NAME_W`, `RULER_H` and `ROW_H`.

use guiraffe_components::hit::HitTest;
use guiraffe_gpui::{App, Bounds, Pixels, Point};

use super::{ChannelId, ChannelKind, DopeSheet, KeyRef, NAME_W, ROW_H, RULER_H};

/// What a point on a [`DopeSheet`] is over: the sheet's one hit answer, from
/// [`HitTest::hit`] and given to a [`super::DopeContentHandler`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DopeHit {
    /// What is there: a key, a segment, a row, the ruler...
    pub target: DopeTarget,
    /// The display row (`None` over the ruler or past the last row).
    pub row: Option<usize>,
    /// The channel drawn on that row.
    pub channel: Option<ChannelId>,
    /// The time under the point (not snapped).
    pub time: f64,
}

/// The kind of thing a [`DopeHit`] is over.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum DopeTarget {
    /// A key marker (within the standard grab radius of its time).
    Key(KeyRef),
    /// A value segment, by the key it starts at.
    Segment(KeyRef),
    /// A side of the selection's transform box: `(anchor, edge)` times, as its drag scales.
    TransformHandle { anchor: f64, edge: f64 },
    /// A channel's row away from any key, or its name in the header column.
    Row(ChannelId),
    /// The curve lane of an expanded channel.
    Lane(ChannelId),
    /// The time ruler, at time `t`.
    Ruler { t: f64 },
    /// Inside the sheet, over nothing.
    Empty,
}

impl DopeSheet {
    /// The view-local offset of the key area's origin (the header column's width, the
    /// ruler's height).
    pub fn body_origin(&self) -> Point<Pixels> {
        Point::new(
            guiraffe_gpui::px(NAME_W) + self.header_extra_width,
            guiraffe_gpui::px(RULER_H),
        )
    }

    fn body_local(&self, local: Point<Pixels>) -> (f64, f64) {
        let o = self.body_origin();
        (
            f64::from(f32::from(local.x - o.x)),
            f64::from(f32::from(local.y - o.y)),
        )
    }
}

impl DopeSheet {
    /// The target and display row under view-local `local`.
    fn target(&self, local: Point<Pixels>, cx: &App) -> Option<(DopeTarget, Option<usize>)> {
        if local.x < guiraffe_gpui::px(0.) || local.y < guiraffe_gpui::px(0.) {
            return None;
        }
        let axis = self.surface.axis;
        let (x, y) = self.body_local(local);
        if x > axis.width {
            return None;
        }
        if y < 0. {
            let target = if x >= 0. {
                DopeTarget::Ruler { t: axis.t(x) }
            } else {
                DopeTarget::Empty
            };
            return Some((target, None));
        }
        let content = y + self.offset;
        let Some(row) = self.row_at(content) else {
            return Some((DopeTarget::Empty, None));
        };
        let (_, c) = self.row_channel(row, cx)?;
        if x < 0. {
            return Some((DopeTarget::Row(c.id), Some(row)));
        }
        if let Some((anchor, edge)) = self.transform_handle(x, y as f32) {
            return Some((DopeTarget::TransformHandle { anchor, edge }, Some(row)));
        }
        if content - self.derived.tops.get(row)? >= f64::from(ROW_H) {
            return Some((DopeTarget::Lane(c.id), Some(row)));
        }
        if let Some((channel, t)) = self.key_hit(row, x)
            && let Some(key) = self.key_at(channel, t, cx)
        {
            return Some((DopeTarget::Key(key), Some(row)));
        }
        if c.kind == ChannelKind::Value
            && c.visible
            && let Some(key) = Self::segment_at(c, axis.t(x))
        {
            return Some((DopeTarget::Segment(key), Some(row)));
        }
        Some((DopeTarget::Row(c.id), Some(row)))
    }

    /// [`HitTest::hit`] at a window position, as of the last paint.
    pub(super) fn hit_window(&self, position: Point<Pixels>, cx: &App) -> Option<DopeHit> {
        let origin = self.body.get().origin - self.body_origin();
        self.hit(position - origin, cx)
    }
}

impl HitTest for DopeSheet {
    type Target = DopeHit;

    /// `local` is relative to the sheet's top-left corner (header column and ruler
    /// included). `None` is outside the sheet.
    fn hit(&self, local: Point<Pixels>, cx: &App) -> Option<DopeHit> {
        let (x, _) = self.body_local(local);
        let time = self.surface.axis.t(x);
        let (target, row) = self.target(local, cx)?;
        let channel = row.and_then(|r| self.row_channel(r, cx)).map(|(_, c)| c.id);
        Some(DopeHit {
            target,
            row,
            channel,
            time,
        })
    }

    /// The keys whose markers lie in `rect` (view-local), as [`DopeTarget::Key`] hits.
    fn hits_in(&self, rect: Bounds<Pixels>, cx: &App, out: &mut Vec<DopeHit>) {
        let axis = self.surface.axis;
        let (x0, y0) = self.body_local(rect.origin);
        let (x1, y1) = self.body_local(rect.bottom_right());
        let (t0, t1) = (axis.t(x0.max(0.)), axis.t(x1.min(axis.width)));
        let (c0, c1) = (y0.max(0.) + self.offset, y1 + self.offset);
        let tops = &self.derived.tops;
        let rows = self.model.rows();
        let first = tops.partition_point(|t| *t + f64::from(ROW_H) <= c0);
        for (row, top) in tops.iter().enumerate().skip(first) {
            if *top >= c1 || row >= rows.len() {
                break;
            }
            let mid = top + f64::from(ROW_H) / 2.;
            if !(c0..=c1).contains(&mid) {
                continue;
            }
            let Some((_, c)) = self.row_channel(row, cx) else {
                continue;
            };
            if !c.visible {
                continue;
            }
            let keys = c.curve.keys();
            let lo = keys.partition_point(|k| k.key.t < t0);
            for k in keys.get(lo..).unwrap_or(&[]) {
                if k.key.t > t1 {
                    break;
                }
                out.push(DopeHit {
                    target: DopeTarget::Key(KeyRef {
                        channel: c.id,
                        key: k.id,
                    }),
                    row: Some(row),
                    channel: Some(c.id),
                    time: k.key.t,
                });
            }
        }
    }
}
