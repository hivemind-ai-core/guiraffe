//! Graph-mode edits on a [`DopeDoc`]: what [`crate::DopeCurves`] sends (#181, #183, #185).
//! Moving keys in time and value at once, moving a bezier handle, and replacing a span with
//! a drawn stroke. Erasing is [`DopeAction::RemoveKeys`].

use std::collections::BTreeSet;

use guiraffe_core::{
    protocol::{Action, ActionError},
    widget_value::Value,
};
use guiraffe_gpui::SharedString;

use super::{
    ChannelId, ChannelKind, DopeAction, DopeChange, DopeDoc, DopeKey, KeyRef, get, id, key_fields,
    key_list, key_ref, num, record,
};
use crate::curves::{Interp, Key};

/// Which tangent handle of a key: `In` shapes the segment that ends at it, `Out` the one
/// that starts at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HandleSide {
    In,
    Out,
}

impl HandleSide {
    pub fn name(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Out => "out",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "in" => Some(Self::In),
            "out" => Some(Self::Out),
            _ => None,
        }
    }
}

/// Where one key goes in a graph drag: absolute time and value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeyMove {
    pub key: KeyRef,
    pub t: f64,
    pub v: f64,
}

pub(super) mod names {
    /// `{moves: [{channel, key, time, value}]}`
    pub const MOVE_KEYS: &str = "move_keys";
    /// `{channel, key, side: "in" | "out", dt, dv}`
    pub const MOVE_HANDLE: &str = "move_handle";
    /// `{channel, keys: [{time, value, interpolation}]}`
    pub const DRAW_KEYS: &str = "draw_keys";
}

impl DopeDoc {
    /// Move value keys to new times and values at once. Times clamp to the time bounds and
    /// values to the channel's bounds; refused when a key would land on a key that isn't moving, or two on one time.
    pub(super) fn move_keys(&mut self, moves: Vec<KeyMove>) -> Option<DopeChange> {
        let mut seen = BTreeSet::new();
        let mut planned = Vec::with_capacity(moves.len());
        for m in moves {
            let Some(c) = self.channel(m.key.channel) else {
                continue;
            };
            if c.kind != ChannelKind::Value || !self.editable(m.key.channel) {
                continue;
            }
            let Some(key) = c.curve.key(m.key.key) else {
                continue;
            };
            if !seen.insert(m.key) {
                continue;
            }
            if !(m.t.is_finite() && m.v.is_finite()) || m.t < 0.0 {
                return None;
            }
            let t = self.clamp_time(m.t);
            let v = c.curve.bounds.clamp(m.v);
            if (t, v) != (key.key.t, key.key.v) {
                planned.push(KeyMove { key: m.key, t, v });
            }
        }
        if planned.is_empty() {
            return None;
        }
        let moving: BTreeSet<KeyRef> = planned.iter().map(|m| m.key).collect();
        let mut landing = BTreeSet::new();
        for m in &planned {
            if !landing.insert((m.key.channel, m.t.to_bits())) {
                return None;
            }
            let blocked = self
                .channel(m.key.channel)?
                .curve
                .at_time(m.t)
                .is_some_and(|other| {
                    !moving.contains(&KeyRef {
                        channel: m.key.channel,
                        key: other.id,
                    })
                });
            if blocked {
                return None;
            }
        }
        for m in &planned {
            let key = self.channel_mut(m.key.channel)?.curve.key_mut(m.key.key)?;
            key.key.t = m.t;
            key.key.v = m.v;
        }
        for c in planned
            .iter()
            .map(|m| m.key.channel)
            .collect::<BTreeSet<_>>()
        {
            self.channel_mut(c)?.curve.resort();
        }
        Some(DopeChange::KeysMoved {
            keys: planned.into_iter().map(|m| m.key).collect(),
        })
    }

    /// Set a key's handle to `(dt, dv)` from the key, and make the segment it shapes
    /// Bezier. `dt` clamps to the segment (an In handle can't reach past the previous key,
    /// an Out handle past the next) and the handle's value to the channel's bounds. Refused
    /// at an end with no segment on that side.
    pub(super) fn move_handle(
        &mut self,
        key: KeyRef,
        side: HandleSide,
        dt: f64,
        dv: f64,
    ) -> Option<DopeChange> {
        let c = self.channel(key.channel)?;
        if c.kind != ChannelKind::Value
            || !(dt.is_finite() && dv.is_finite())
            || !self.editable(key.channel)
        {
            return None;
        }
        let i = c.curve.index_of(key.key)?;
        let keys = c.curve.keys();
        let k = keys.get(i)?.key;
        let (segment, dt) = match side {
            HandleSide::In => {
                let prev = i.checked_sub(1)?;
                (prev, dt.clamp(-(k.t - keys.get(prev)?.key.t), 0.0))
            }
            HandleSide::Out => (i, dt.clamp(0.0, keys.get(i + 1)?.key.t - k.t)),
        };
        let dv = c.curve.bounds.clamp(k.v + dv) - k.v;
        let current = match side {
            HandleSide::In => k.in_handle,
            HandleSide::Out => k.out_handle,
        };
        if current == (dt, dv) && keys.get(segment)?.key.interp == Interp::Bezier {
            return None;
        }
        let curve = &mut self.channel_mut(key.channel)?.curve;
        match side {
            HandleSide::In => curve.keys.get_mut(i)?.key.in_handle = (dt, dv),
            HandleSide::Out => curve.keys.get_mut(i)?.key.out_handle = (dt, dv),
        }
        curve.keys.get_mut(segment)?.key.interp = Interp::Bezier;
        Some(DopeChange::HandleMoved { key, side, dt, dv })
    }

    /// Replace a value channel's keys from the first drawn time to the last with `keys`
    /// (a simplified stroke). Times clamp to the time bounds and values to the channel's;
    /// equal times keep the last key.
    pub(super) fn draw_keys(&mut self, channel: ChannelId, keys: Vec<Key>) -> Option<DopeChange> {
        let c = self.channel(channel)?;
        if c.kind != ChannelKind::Value || c.group || !self.editable(channel) {
            return None;
        }
        let bounds = c.curve.bounds;
        let mut drawn: Vec<Key> = keys
            .into_iter()
            .filter(|k| k.t.is_finite() && k.v.is_finite() && k.t >= 0.0)
            .map(|mut k| {
                k.t = self.clamp_time(k.t);
                k.v = bounds.clamp(k.v);
                k
            })
            .collect();
        drawn.sort_by(|a, b| a.t.total_cmp(&b.t));
        // Keep the last of equal times: reverse, dedup keeps the first, reverse back.
        drawn.reverse();
        drawn.dedup_by(|a, b| a.t == b.t);
        drawn.reverse();
        let (first, last) = (drawn.first()?.t, drawn.last()?.t);
        let removed: Vec<KeyRef> = c
            .curve
            .keys()
            .iter()
            .filter(|k| (first..=last).contains(&k.key.t))
            .map(|k| KeyRef { channel, key: k.id })
            .collect();
        let unchanged = removed.len() == drawn.len()
            && removed
                .iter()
                .zip(&drawn)
                .all(|(r, d)| c.curve.key(r.key).is_some_and(|k| k.key == *d));
        if unchanged {
            return None;
        }
        let mut added = Vec::with_capacity(drawn.len());
        let ids: Vec<_> = drawn.iter().map(|_| self.fresh_key()).collect();
        let curve = &mut self.channel_mut(channel)?.curve;
        curve.keys.retain(|k| !(first..=last).contains(&k.key.t));
        for (id, key) in ids.into_iter().zip(drawn) {
            if curve.insert(DopeKey { id, key }) {
                added.push(KeyRef { channel, key: id });
            }
        }
        self.prune_selection();
        Some(DopeChange::KeysDrawn {
            channel,
            keys: added,
            removed,
        })
    }
}

/// The erased form of a graph-mode action (`None` for the other actions).
pub(super) fn encode(action: &DopeAction) -> Option<(&'static str, Value)> {
    Some(match action {
        DopeAction::MoveKeys(moves) => (
            names::MOVE_KEYS,
            record(vec![(
                "moves",
                Value::List(
                    moves
                        .iter()
                        .map(|m| {
                            let mut f = key_fields(m.key);
                            f.extend([("time", Value::Num(m.t)), ("value", Value::Num(m.v))]);
                            record(f)
                        })
                        .collect(),
                ),
            )]),
        ),
        DopeAction::MoveHandle { key, side, dt, dv } => {
            let mut f = key_fields(*key);
            f.extend([
                ("side", Value::Str(side.name().into())),
                ("dt", Value::Num(*dt)),
                ("dv", Value::Num(*dv)),
            ]);
            (names::MOVE_HANDLE, record(f))
        }
        DopeAction::DrawKeys { channel, keys } => (
            names::DRAW_KEYS,
            record(vec![
                ("channel", Value::Num(channel.0 as f64)),
                (
                    "keys",
                    Value::List(
                        keys.iter()
                            .map(|k| {
                                record(vec![
                                    ("time", Value::Num(k.t)),
                                    ("value", Value::Num(k.v)),
                                    ("interpolation", Value::Str(k.interp.name().into())),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]),
        ),
        _ => return None,
    })
}

fn list<'a>(p: &'a Value, name: &'static str) -> Result<(&'a Value, usize), ActionError> {
    let list = get(p, name);
    Ok((list, list.list_len().ok_or(ActionError::Invalid(name))?))
}

/// Decode a graph-mode action by name.
pub(super) fn decode(action: &Action) -> Result<DopeAction, ActionError> {
    let p = &action.payload;
    Ok(match action.name.as_ref() {
        names::MOVE_KEYS => {
            let (moves, n) = list(p, "moves")?;
            DopeAction::MoveKeys(
                (0..n)
                    .map(|i| {
                        let m = moves.list_get(i).ok_or(ActionError::Invalid("moves"))?;
                        Ok(KeyMove {
                            key: key_ref(m)?,
                            t: num(m, "time")?,
                            v: num(m, "value")?,
                        })
                    })
                    .collect::<Result<_, ActionError>>()?,
            )
        }
        names::MOVE_HANDLE => DopeAction::MoveHandle {
            key: key_ref(p)?,
            side: get(p, "side")
                .as_str()
                .and_then(HandleSide::from_name)
                .ok_or(ActionError::Invalid("side"))?,
            dt: num(p, "dt")?,
            dv: num(p, "dv")?,
        },
        names::DRAW_KEYS => {
            let (keys, n) = list(p, "keys")?;
            DopeAction::DrawKeys {
                channel: ChannelId(id(p, "channel")?),
                keys: (0..n)
                    .map(|i| {
                        let k = keys.list_get(i).ok_or(ActionError::Invalid("keys"))?;
                        Ok(Key::new(
                            num(k, "time")?,
                            num(k, "value")?,
                            get(k, "interpolation")
                                .as_str()
                                .and_then(Interp::from_name)
                                .unwrap_or(Interp::Linear),
                        ))
                    })
                    .collect::<Result<_, ActionError>>()?,
            }
        }
        _ => return Err(ActionError::Unsupported),
    })
}

/// The erased form of a graph-mode change (`None` for the other changes).
pub(super) fn change_value(change: &DopeChange) -> Option<Value> {
    let kind = |k: &'static str| ("kind", Value::Str(SharedString::new_static(k)));
    Some(match change {
        DopeChange::KeysMoved { keys } => record(vec![kind("keysMoved"), ("keys", key_list(keys))]),
        DopeChange::HandleMoved { key, side, dt, dv } => {
            let mut f = vec![kind("handleMoved")];
            f.extend(key_fields(*key));
            f.extend([
                ("side", Value::Str(side.name().into())),
                ("dt", Value::Num(*dt)),
                ("dv", Value::Num(*dv)),
            ]);
            record(f)
        }
        DopeChange::KeysDrawn {
            channel,
            keys,
            removed,
        } => record(vec![
            kind("keysDrawn"),
            ("channel", Value::Num(channel.0 as f64)),
            ("keys", key_list(keys)),
            ("removed", key_list(removed)),
        ]),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dope_store::{DopeChannel, ValueBounds};

    fn k(c: u64, key: u64) -> KeyRef {
        KeyRef::new(c, key)
    }

    fn doc() -> DopeDoc {
        DopeDoc::new(vec![
            DopeChannel::value(
                10,
                "Cutoff",
                vec![
                    DopeKey::new(1, 0.0, 0.0, Interp::Linear),
                    DopeKey::new(2, 1.0, 10.0, Interp::Linear),
                    DopeKey::new(3, 2.0, 4.0, Interp::Linear),
                ],
                ValueBounds::new(0.0, 10.0),
            ),
            DopeChannel::value(
                20,
                "Gain",
                vec![DopeKey::new(4, 0.5, 1.0, Interp::Linear)],
                ValueBounds::new(0.0, 1.0),
            ),
            DopeChannel::keys(30, "Notes", vec![DopeKey::new(5, 0.5, 0.0, Interp::Linear)]),
        ])
    }

    fn times(d: &DopeDoc, c: u64) -> Vec<(f64, f64)> {
        d.channel(ChannelId(c))
            .map(|c| c.curve.keys().iter().map(|k| (k.key.t, k.key.v)).collect())
            .unwrap_or_default()
    }

    #[test]
    fn move_keys_moves_time_and_value_across_channels_and_clamps() {
        let mut d = doc();
        let change = d.apply(DopeAction::MoveKeys(vec![
            KeyMove {
                key: k(10, 2),
                t: 1.5,
                v: 12.0,
            },
            KeyMove {
                key: k(20, 4),
                t: 0.75,
                v: 0.5,
            },
            // Not a value channel: skipped.
            KeyMove {
                key: k(30, 5),
                t: 3.0,
                v: 0.0,
            },
        ]));
        assert_eq!(
            change,
            Some(DopeChange::KeysMoved {
                keys: vec![k(10, 2), k(20, 4)]
            })
        );
        assert_eq!(times(&d, 10), [(0.0, 0.0), (1.5, 10.0), (2.0, 4.0)]);
        assert_eq!(times(&d, 20), [(0.75, 0.5)]);
        assert_eq!(times(&d, 30), [(0.5, 0.0)]);
    }

    #[test]
    fn move_keys_reorders_and_refuses_collisions() {
        let mut d = doc();
        // Past its neighbour: the channel resorts.
        assert!(
            d.apply(DopeAction::MoveKeys(vec![KeyMove {
                key: k(10, 1),
                t: 1.5,
                v: 1.0,
            }]))
            .is_some()
        );
        assert_eq!(times(&d, 10), [(1.0, 10.0), (1.5, 1.0), (2.0, 4.0)]);
        // Onto a key that isn't moving.
        assert_eq!(
            d.apply(DopeAction::MoveKeys(vec![KeyMove {
                key: k(10, 1),
                t: 2.0,
                v: 1.0,
            }])),
            None
        );
        // Two keys swap times: allowed, both move.
        assert!(
            d.apply(DopeAction::MoveKeys(vec![
                KeyMove {
                    key: k(10, 2),
                    t: 2.0,
                    v: 1.0,
                },
                KeyMove {
                    key: k(10, 3),
                    t: 1.0,
                    v: 1.0,
                },
            ]))
            .is_some()
        );
        // A no-op and a non-finite target.
        assert_eq!(
            d.apply(DopeAction::MoveKeys(vec![KeyMove {
                key: k(10, 2),
                t: 2.0,
                v: 1.0,
            }])),
            None
        );
        assert_eq!(
            d.apply(DopeAction::MoveKeys(vec![KeyMove {
                key: k(10, 2),
                t: f64::NAN,
                v: 1.0,
            }])),
            None
        );
    }

    #[test]
    fn move_handle_clamps_to_segment_and_range_and_makes_the_segment_bezier() {
        let mut d = doc();
        let change = d.apply(DopeAction::MoveHandle {
            key: k(10, 2),
            side: HandleSide::Out,
            dt: 5.0,
            dv: 3.0,
        });
        // The segment to key 3 is 1 s long; the value can rise at most to 10 (already there).
        assert_eq!(
            change,
            Some(DopeChange::HandleMoved {
                key: k(10, 2),
                side: HandleSide::Out,
                dt: 1.0,
                dv: 0.0,
            })
        );
        let key = d
            .key(k(10, 2))
            .map(|k| k.key)
            .unwrap_or(Key::new(0., 0., Interp::Linear));
        assert_eq!(key.out_handle, (1.0, 0.0));
        assert_eq!(key.interp, Interp::Bezier);
        // The In handle shapes the previous segment.
        assert!(
            d.apply(DopeAction::MoveHandle {
                key: k(10, 2),
                side: HandleSide::In,
                dt: -0.25,
                dv: -2.0,
            })
            .is_some()
        );
        assert_eq!(d.key(k(10, 1)).map(|k| k.key.interp), Some(Interp::Bezier));
        assert_eq!(
            d.key(k(10, 2)).map(|k| k.key.in_handle),
            Some((-0.25, -2.0))
        );
        // No segment before the first key, or after the last.
        for (key, side) in [(k(10, 1), HandleSide::In), (k(10, 3), HandleSide::Out)] {
            assert_eq!(
                d.apply(DopeAction::MoveHandle {
                    key,
                    side,
                    dt: 0.1,
                    dv: 0.0
                }),
                None
            );
        }
        // Repeating it is a no-op.
        assert_eq!(
            d.apply(DopeAction::MoveHandle {
                key: k(10, 2),
                side: HandleSide::In,
                dt: -0.25,
                dv: -2.0,
            }),
            None
        );
    }

    #[test]
    fn draw_keys_replaces_the_drawn_span_with_fresh_keys() {
        let mut d = doc();
        let change = d.apply(DopeAction::DrawKeys {
            channel: ChannelId(10),
            keys: vec![
                Key::new(0.5, 2.0, Interp::Linear),
                Key::new(1.5, 20.0, Interp::Linear),
                Key::new(1.0, 5.0, Interp::Linear),
                Key::new(1.0, 6.0, Interp::Linear),
            ],
        });
        let Some(DopeChange::KeysDrawn {
            channel,
            keys,
            removed,
        }) = change
        else {
            panic!("drawn: {change:?}");
        };
        assert_eq!(channel, ChannelId(10));
        assert_eq!(removed, [k(10, 2)], "only the key inside 0.5..=1.5");
        assert_eq!(keys.len(), 3);
        assert!(keys.iter().all(|k| k.key.0 > 5), "fresh ids");
        assert_eq!(
            times(&d, 10),
            [(0.0, 0.0), (0.5, 2.0), (1.0, 6.0), (1.5, 10.0), (2.0, 4.0)],
            "sorted, last of equal times, clamped"
        );
        // Drawing the same keys again changes nothing.
        let again = d.apply(DopeAction::DrawKeys {
            channel: ChannelId(10),
            keys: vec![
                Key::new(0.5, 2.0, Interp::Linear),
                Key::new(1.0, 6.0, Interp::Linear),
                Key::new(1.5, 10.0, Interp::Linear),
            ],
        });
        assert_eq!(again, None);
        // Not a value channel, or nothing drawn.
        assert_eq!(
            d.apply(DopeAction::DrawKeys {
                channel: ChannelId(30),
                keys: vec![Key::new(1.0, 0.0, Interp::Linear)],
            }),
            None
        );
        assert_eq!(
            d.apply(DopeAction::DrawKeys {
                channel: ChannelId(10),
                keys: vec![Key::new(f64::NAN, 0.0, Interp::Linear)],
            }),
            None
        );
    }

    #[test]
    fn moves_and_strokes_clamp_into_the_time_bounds() {
        let mut d = doc();
        assert!(d.set_time_bounds(Some((0.0, 2.5))));
        assert!(
            d.apply(DopeAction::MoveKeys(vec![KeyMove {
                key: k(20, 4),
                t: 9.0,
                v: 0.5,
            }]))
            .is_some()
        );
        assert_eq!(times(&d, 20), [(2.5, 0.5)]);
        // A stroke past the end lands its last key on the end (replacing key 3 at 2.0).
        assert!(
            d.apply(DopeAction::DrawKeys {
                channel: ChannelId(10),
                keys: vec![
                    Key::new(1.5, 1.0, Interp::Linear),
                    Key::new(4.0, 2.0, Interp::Linear),
                ],
            })
            .is_some()
        );
        assert_eq!(
            times(&d, 10),
            [(0.0, 0.0), (1.0, 10.0), (1.5, 1.0), (2.5, 2.0)]
        );
    }

    #[test]
    fn graph_actions_round_trip_through_the_erased_form() {
        let actions = [
            DopeAction::MoveKeys(vec![KeyMove {
                key: k(10, 2),
                t: 1.5,
                v: 3.0,
            }]),
            DopeAction::MoveHandle {
                key: k(10, 2),
                side: HandleSide::In,
                dt: -0.2,
                dv: 1.0,
            },
            DopeAction::DrawKeys {
                channel: ChannelId(10),
                keys: vec![Key::new(0.5, 2.0, Interp::Bezier)],
            },
        ];
        for a in actions {
            assert_eq!(DopeAction::decode(&a.to_action()), Ok(a.clone()), "{a:?}");
        }
        let bad = Action {
            name: SharedString::new_static(names::MOVE_HANDLE),
            payload: record(vec![("channel", Value::Num(1.0)), ("key", Value::Num(2.0))]),
        };
        assert!(DopeAction::decode(&bad).is_err());
    }

    #[test]
    fn graph_changes_have_an_erased_form() {
        let v = Value::from(&DopeChange::HandleMoved {
            key: k(10, 2),
            side: HandleSide::Out,
            dt: 0.5,
            dv: 1.0,
        });
        assert_eq!(
            v.field(&[SharedString::new_static("kind")]).as_str(),
            Some("handleMoved")
        );
    }
}
