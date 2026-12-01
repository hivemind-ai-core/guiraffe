//! Pure geometry of the dope-curves graph: channel scales, key and handle positions, drag
//! math and hit tests. No GPUI, so all of it is unit tested.

use std::rc::Rc;

use crate::{
    Axis, TimeFormat, ValueRange,
    channels::snap_time,
    dope_store::{DopeChannel, DopeKey, HandleSide, KeyMove, KeyRef, ValueBounds},
};
use guiraffe_geometry::axis::ValueAxis;

/// A channel's value mapping onto the graph's shared vertical unit: 0 at the channel's
/// lowest value, 1 at its highest, through its [`ValueAxis`] (linear when `None`). Channels
/// with different ranges and tapers overlay on one graph this way.
#[derive(Clone)]
pub struct ChannelScale {
    a0: f64,
    a1: f64,
    axis: Option<Rc<dyn ValueAxis>>,
}

impl ChannelScale {
    pub fn new(bounds: ValueBounds, axis: Option<Rc<dyn ValueAxis>>) -> Self {
        let to = |v: f64| axis.as_ref().map_or(v, |a| a.to_axis(v));
        let (a0, a1) = (to(bounds.lo), to(bounds.hi));
        let (a0, a1) = if a0.is_finite() && a1.is_finite() && a1 > a0 {
            (a0, a1)
        } else {
            (0.0, 1.0)
        };
        Self { a0, a1, axis }
    }

    /// The graph unit of value `v`.
    pub fn unit(&self, v: f64) -> f64 {
        let a = self.axis.as_ref().map_or(v, |axis| axis.to_axis(v));
        (a - self.a0) / (self.a1 - self.a0)
    }

    /// The value at graph unit `u`.
    pub fn value(&self, u: f64) -> f64 {
        let a = self.a0 + u * (self.a1 - self.a0);
        self.axis.as_ref().map_or(a, |axis| axis.from_axis(a))
    }

    /// Write the label for `v`: the axis's label when it has one, else the channel's
    /// number format (value and unit).
    pub fn label(&self, channel: &DopeChannel, v: f64, out: &mut String) {
        match &self.axis {
            Some(a) => a.label(v, out),
            None => channel.format.write(v, out),
        }
    }
}

/// The graph's pixel mapping: time across, graph units up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Graph {
    pub axis: Axis,
    /// The vertical window in graph units (0..1 spans each channel's range).
    pub window: ValueRange,
}

impl Graph {
    pub fn x(&self, t: f64) -> f64 {
        self.axis.x(t)
    }
    pub fn y(&self, u: f64) -> f64 {
        self.window.y(u)
    }
    pub fn t(&self, x: f64) -> f64 {
        self.axis.t(x)
    }
    pub fn u(&self, y: f64) -> f64 {
        self.window.v(y)
    }
    /// Pixel position of `(t, v)` on a channel.
    pub fn point(&self, scale: &ChannelScale, t: f64, v: f64) -> (f64, f64) {
        (self.x(t), self.y(scale.unit(v)))
    }
}

/// The handle offsets a key shows, `[in, out]`: a side shows when the segment it shapes is
/// Bezier. A zero handle shows at a third of its segment, flat, so it can be grabbed.
pub fn handle_offsets(keys: &[DopeKey], index: usize) -> [Option<(f64, f64)>; 2] {
    let Some(key) = keys.get(index).map(|k| k.key) else {
        return [None, None];
    };
    let prev = index
        .checked_sub(1)
        .and_then(|i| keys.get(i))
        .map(|k| k.key);
    let next = keys.get(index + 1).map(|k| k.key);
    let incoming = prev.filter(|p| p.interp == crate::Interp::Bezier).map(|p| {
        if key.in_handle == (0.0, 0.0) {
            (-(key.t - p.t) / 3.0, 0.0)
        } else {
            key.in_handle
        }
    });
    let outgoing = next
        .filter(|_| key.interp == crate::Interp::Bezier)
        .map(|n| {
            if key.out_handle == (0.0, 0.0) {
                ((n.t - key.t) / 3.0, 0.0)
            } else {
                key.out_handle
            }
        });
    [incoming, outgoing]
}

/// The side of a handle in [`handle_offsets`] order.
pub const SIDES: [HandleSide; 2] = [HandleSide::In, HandleSide::Out];

/// The handle offset `(dt, dv)` that puts a key's grip at graph pixel `(x, y)`.
pub fn handle_offset_at(
    graph: &Graph,
    scale: &ChannelScale,
    key: &DopeKey,
    x: f64,
    y: f64,
) -> (f64, f64) {
    (graph.t(x) - key.key.t, scale.value(graph.u(y)) - key.key.v)
}

/// Where a drag by `(dx, dy)` pixels moves `keys` (with their channels): time snapped to
/// `format`, value moved by the same graph-unit distance on every channel and clamped to
/// each channel's bounds, so keys on a log axis move evenly along it.
pub fn drag_moves<'a>(
    graph: &Graph,
    format: TimeFormat,
    keys: impl IntoIterator<Item = (&'a DopeChannel, &'a ChannelScale, &'a DopeKey)>,
    dx: f64,
    dy: f64,
) -> Vec<KeyMove> {
    let dt = snap_time(dx * graph.axis.scale, format);
    let du = -dy / graph.window.height.max(1.0) * (graph.window.hi - graph.window.lo);
    keys.into_iter()
        .map(|(channel, scale, key)| KeyMove {
            key: KeyRef {
                channel: channel.id,
                key: key.id,
            },
            t: (key.key.t + dt).max(0.0),
            v: channel
                .curve
                .bounds
                .clamp(scale.value(scale.unit(key.key.v) + du)),
        })
        .collect()
}

/// The key under `(x, y)` within `radius` pixels, nearest first.
pub fn pick<'a>(
    graph: &Graph,
    candidates: impl IntoIterator<Item = (&'a ChannelScale, &'a DopeChannel, &'a DopeKey)>,
    x: f64,
    y: f64,
    radius: f64,
) -> Option<KeyRef> {
    let point = |(x, y): (f64, f64)| guiraffe_geometry::Point::new(x as f32, y as f32);
    guiraffe_geometry::spatial::pick_nearest(
        candidates.into_iter().map(|(scale, channel, key)| {
            (
                KeyRef {
                    channel: channel.id,
                    key: key.id,
                },
                point(graph.point(scale, key.key.t, key.key.v)),
            )
        }),
        point((x, y)),
        radius as f32,
    )
}

/// Keys whose markers lie inside the pixel rectangle between two corners.
pub fn boxed<'a>(
    graph: &Graph,
    candidates: impl IntoIterator<Item = (&'a ChannelScale, &'a DopeChannel, &'a DopeKey)>,
    a: (f64, f64),
    b: (f64, f64),
) -> Vec<KeyRef> {
    let (x0, x1) = (a.0.min(b.0), a.0.max(b.0));
    let (y0, y1) = (a.1.min(b.1), a.1.max(b.1));
    candidates
        .into_iter()
        .filter_map(|(scale, channel, key)| {
            let (x, y) = graph.point(scale, key.key.t, key.key.v);
            ((x0..=x1).contains(&x) && (y0..=y1).contains(&y)).then_some(KeyRef {
                channel: channel.id,
                key: key.id,
            })
        })
        .collect()
}

/// The index range of `keys` within `margin` pixels of the visible time range.
pub fn visible(keys: &[DopeKey], axis: &Axis, margin: f64) -> std::ops::Range<usize> {
    let pad = margin * axis.scale;
    let lo = keys.partition_point(|k| k.key.t < axis.start - pad);
    let hi = keys.partition_point(|k| k.key.t <= axis.end() + pad);
    lo..hi.max(lo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Interp,
        dope_store::{ChannelId, KeyId},
    };
    use guiraffe_geometry::axis::LogAxis;

    fn channel() -> DopeChannel {
        DopeChannel::value(
            1,
            "Cutoff",
            vec![
                DopeKey::new(1, 0.0, 0.0, Interp::Bezier),
                DopeKey::new(2, 3.0, 10.0, Interp::Linear),
                DopeKey::new(3, 6.0, 4.0, Interp::Bezier),
            ],
            ValueBounds::new(0.0, 10.0),
        )
    }

    fn graph() -> Graph {
        Graph {
            axis: Axis::new(0.0, 10.0, 1000.0),
            window: ValueRange::new(0.0, 1.0, 100.0),
        }
    }

    #[test]
    fn channel_scales_normalise_each_range_through_its_axis() {
        let linear = ChannelScale::new(ValueBounds::new(-10.0, 10.0), None);
        assert_eq!(linear.unit(0.0), 0.5);
        assert_eq!(linear.value(0.25), -5.0);
        let log = ChannelScale::new(
            ValueBounds::new(20.0, 20_000.0),
            Some(Rc::new(LogAxis::new(1.0))),
        );
        assert!((log.unit(632.455_532) - 0.5).abs() < 1e-6);
        assert!((log.value(log.unit(440.0)) - 440.0).abs() < 1e-9);
        let mut s = String::new();
        let mut c = channel();
        c.format = crate::dope_store::NumberFormat::new(1, "Hz");
        linear.label(&c, 2.0, &mut s);
        assert_eq!(s, "2.0 Hz");
    }

    #[test]
    fn handles_show_on_bezier_segments_with_visible_defaults() {
        let c = channel();
        let keys = c.curve.keys();
        // Key 1 starts a Bezier segment: an out handle a third of the way, flat.
        assert_eq!(handle_offsets(keys, 0), [None, Some((1.0, 0.0))]);
        // Key 2 ends it (in) and starts a linear one (no out).
        assert_eq!(handle_offsets(keys, 1), [Some((-1.0, 0.0)), None]);
        // Key 3 starts a Bezier segment with nothing after it.
        assert_eq!(handle_offsets(keys, 2), [None, None]);
        assert_eq!(handle_offsets(keys, 9), [None, None]);
        let mut set = c.clone();
        set.curve = crate::dope_store::ChannelCurve::new(
            {
                let mut k = keys.to_vec();
                k[0].key.out_handle = (0.5, 2.0);
                k
            },
            c.curve.bounds,
            Interp::Linear,
        );
        assert_eq!(handle_offsets(set.curve.keys(), 0)[1], Some((0.5, 2.0)));
    }

    #[test]
    fn a_handle_follows_the_pointer_in_values() {
        let (g, c) = (graph(), channel());
        let scale = ChannelScale::new(c.curve.bounds, None);
        let key = c.curve.keys()[1];
        // 1 s later and 30 % up the graph (value 3), from a key at (3 s, 10): (+1 s, -7).
        let (dt, dv) = handle_offset_at(&g, &scale, &key, g.x(4.0), g.y(0.3));
        assert!(
            (dt - 1.0).abs() < 1e-9 && (dv + 7.0).abs() < 1e-9,
            "{dt} {dv}"
        );
    }

    #[test]
    fn dragging_moves_keys_by_snapped_time_and_even_units() {
        let (g, c) = (graph(), channel());
        let scale = ChannelScale::new(c.curve.bounds, None);
        let keys = c.curve.keys();
        // 104 px is 1.04 s: snapped to 1 s at 1 fps; 10 px up is 0.1 of the range (+1).
        let moves = drag_moves(
            &g,
            TimeFormat::Frames(1.0),
            [(&c, &scale, &keys[0]), (&c, &scale, &keys[1])],
            104.0,
            -10.0,
        );
        assert_eq!(
            moves,
            [
                KeyMove {
                    key: KeyRef::new(1, 1),
                    t: 1.0,
                    v: 1.0
                },
                KeyMove {
                    key: KeyRef::new(1, 2),
                    t: 4.0,
                    v: 10.0
                },
            ],
            "the key at the top clamps"
        );
    }

    #[test]
    fn pick_and_box_find_keys_by_their_markers() {
        let (g, c) = (graph(), channel());
        let scale = ChannelScale::new(c.curve.bounds, None);
        let all = || c.curve.keys().iter().map(|k| (&scale, &c, k));
        // Key 2 is at (300, 0) px.
        assert_eq!(
            pick(&g, all(), 302.0, 3.0, 7.0),
            Some(KeyRef {
                channel: ChannelId(1),
                key: KeyId(2)
            })
        );
        assert_eq!(pick(&g, all(), 150.0, 50.0, 7.0), None);
        assert_eq!(
            boxed(&g, all(), (250.0, -5.0), (700.0, 70.0)),
            [KeyRef::new(1, 2), KeyRef::new(1, 3)]
        );
    }

    #[test]
    fn visible_keys_are_culled_to_the_view() {
        let axis = Axis::new(2.0, 4.0, 200.0);
        let c = channel();
        assert_eq!(visible(c.curve.keys(), &axis, 0.0), 1..2);
        assert_eq!(visible(c.curve.keys(), &axis, 300.0), 0..3);
    }
}
