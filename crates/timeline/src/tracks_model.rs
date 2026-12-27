//! The `TracksView` model: track rows with heights, the selection, the playhead, follow mode
//! and the view range. It lives in a [`Store`], so hosts write it with store events and
//! users change it with bus actions ([`TracksAction`]). GPUI-free apart from `SharedString`.
//!
//! - **Host writes** are store events ([`SetTracks`], [`SetPlayhead`], [`SetView`],
//!   [`SetFollow`], [`SetTrackHeight`], [`SetSelection`]). They never reach the bus or
//!   emit a `TracksEvent`, so a host never sees its own write come back as a user action.
//! - **User edits** are [`TracksAction`]s applied through the control protocol, from the
//!   pointer, the keyboard or any bus client alike.
//! - **Undo** covers track content and heights (see [`tracks_store`]); selection, playhead
//!   and view changes are not undoable.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use crate::live_playhead::LastSeek;
use guiraffe_core::{
    protocol::{Action, ActionError, bus_id},
    widget_value::Value,
};
use guiraffe_gpui::{App, SharedString};
use guiraffe_state::{Event, Fx, HistoryLimits, Store};

use crate::{
    axis::Axis,
    clips::{Clip, Edge, MIN_LEN, Track},
};

/// Height of a track row unless set.
pub const DEFAULT_TRACK_HEIGHT: f32 = 40.0;
/// Smallest and largest row height a resize accepts.
pub const MIN_TRACK_HEIGHT: f32 = 20.0;
pub const MAX_TRACK_HEIGHT: f32 = 800.0;

/// Clamp a requested height; a non-finite one becomes the default.
pub fn clamp_height(height: f32) -> f32 {
    if height.is_finite() {
        height.clamp(MIN_TRACK_HEIGHT, MAX_TRACK_HEIGHT)
    } else {
        DEFAULT_TRACK_HEIGHT
    }
}

/// A track's stable key, provided by the host (Passage's track id). Rows, heights, the
/// selection and actions refer to tracks by it, so inserting, removing or reordering
/// tracks never moves state onto a neighbour. Actions carry it as an `f64`: keep it at most
/// [`MAX_BUS_ID`](guiraffe_core::protocol::MAX_BUS_ID) (2^53 - 1) or the tracks view rejects edits that name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TrackId(pub u64);

impl From<u64> for TrackId {
    fn from(id: u64) -> Self {
        Self(id)
    }
}

/// One track: its key, name, clips and row height.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackRow {
    pub id: TrackId,
    pub name: SharedString,
    pub track: Track,
    pub height: f32,
}

impl TrackRow {
    pub fn new(id: impl Into<TrackId>, name: impl Into<SharedString>, track: Track) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            track,
            height: DEFAULT_TRACK_HEIGHT,
        }
    }

    pub fn with_height(mut self, height: f32) -> Self {
        self.height = clamp_height(height);
        self
    }
}

/// A clip by track key and clip id (both stable; never positions).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClipRef {
    pub track: TrackId,
    pub clip: u32,
}

impl ClipRef {
    pub fn new(track: impl Into<TrackId>, clip: u32) -> Self {
        Self {
            track: track.into(),
            clip,
        }
    }
}

/// Keep the playhead visible while it moves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Follow {
    #[default]
    Off,
    /// Turn the page when the playhead leaves the view.
    Page,
    /// Keep the playhead centred.
    Center,
}

/// The visible time range: the time at the left edge and seconds per pixel. Independent of
/// the view width, so it survives resizes and rebuilds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewRange {
    pub start: f64,
    pub scale: f64,
}

impl ViewRange {
    pub fn axis(self, width: f64) -> Axis {
        let mut axis = Axis::new(0.0, 1.0, width);
        axis.scale = self.scale.clamp(axis.min_scale, axis.max_scale);
        axis.start = self.start;
        axis
    }
}

/// The model a `TracksView` renders. Cheap to clone: rows are shared.
#[derive(Debug, Clone)]
pub struct TracksModel {
    rows: Arc<Vec<Arc<TrackRow>>>,
    pub selection: Option<ClipRef>,
    additional: Arc<BTreeSet<ClipRef>>,
    playhead: LastSeek,
    pub follow: Follow,
    /// `None` until the view fits the initial range.
    pub view: Option<ViewRange>,
    /// Width the view last laid out at, for follow mode.
    pub viewport: f64,
    /// Lowest time the view scrolls to, if any.
    pub min_time: Option<f64>,
}

/// Shared rows compare by pointer first, so a store flush after an edit to one row
/// compares one row's clips, not every track's.
impl PartialEq for TracksModel {
    fn eq(&self, other: &Self) -> bool {
        self.playhead == other.playhead && self.same_but_playhead(other)
    }
}

impl Default for TracksModel {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl TracksModel {
    pub fn new(rows: Vec<TrackRow>) -> Self {
        Self {
            rows: Arc::new(rows.into_iter().map(Arc::new).collect()),
            selection: None,
            additional: Default::default(),
            playhead: LastSeek::start(0.0),
            follow: Follow::Off,
            view: None,
            viewport: 0.0,
            min_time: None,
        }
    }

    /// From `(name, track)` pairs at the default height, keyed by their position.
    pub fn from_tracks(tracks: Vec<(String, Track)>) -> Self {
        Self::new(
            tracks
                .into_iter()
                .enumerate()
                .map(|(i, (name, track))| TrackRow::new(i as u64, name, track))
                .collect(),
        )
    }

    pub fn rows(&self) -> &[Arc<TrackRow>] {
        &self.rows
    }

    /// The row at display position `index`.
    pub fn row(&self, index: usize) -> Option<&TrackRow> {
        self.rows.get(index).map(|r| &**r)
    }

    /// The display position of track `id`.
    pub fn index_of(&self, id: TrackId) -> Option<usize> {
        self.rows.iter().position(|r| r.id == id)
    }

    /// The row with key `id`.
    pub fn row_by_id(&self, id: TrackId) -> Option<&TrackRow> {
        self.row(self.index_of(id)?)
    }

    pub fn clip(&self, at: ClipRef) -> Option<&Clip> {
        self.row_by_id(at.track)?.track.clip(at.clip)
    }

    /// Selected stable clip keys, with the primary keyboard target first.
    pub fn selected_clips(&self) -> impl Iterator<Item = ClipRef> + '_ {
        self.selection
            .into_iter()
            .chain(self.additional.iter().copied())
    }

    /// The clips a Shift-click range from `anchor` to `to` selects, `to` first: on every
    /// row from the anchor's to the target's, the clips that start between the two clips'
    /// starts (inclusive). Empty when either clip is gone.
    pub fn clip_range(&self, anchor: ClipRef, to: ClipRef) -> Vec<ClipRef> {
        let (Some(a), Some(b)) = (self.clip(anchor), self.clip(to)) else {
            return Vec::new();
        };
        let (Some(ra), Some(rb)) = (self.index_of(anchor.track), self.index_of(to.track)) else {
            return Vec::new();
        };
        let (lo, hi) = (a.start.min(b.start), a.start.max(b.start));
        let mut clips = vec![to];
        for row in &self.rows[ra.min(rb)..=ra.max(rb)] {
            clips.extend(
                row.track
                    .clips()
                    .iter()
                    .filter(|c| c.start >= lo && c.start <= hi)
                    .map(|c| ClipRef::new(row.id, c.id))
                    .filter(|at| *at != to),
            );
        }
        clips
    }

    pub fn is_selected(&self, clip: ClipRef) -> bool {
        self.selection == Some(clip) || self.additional.contains(&clip)
    }

    pub(crate) fn selected_on(&self, track: TrackId) -> impl Iterator<Item = ClipRef> + '_ {
        let range = ClipRef::new(track, 0)..=ClipRef::new(track, u32::MAX);
        self.selection
            .filter(|at| at.track == track)
            .into_iter()
            .chain(self.additional.range(range).copied())
    }

    fn replace_selection(
        &mut self,
        clips: impl IntoIterator<Item = ClipRef>,
    ) -> Option<TracksChange> {
        let mut requested = clips.into_iter();
        let first = requested.next();
        let second = requested.next();
        // The common single-click path probes just one clip. For a marquee, scan
        // each requested row once instead of doing a linear ID lookup per clip.
        let mut members = BTreeSet::new();
        let selection = if second.is_none() {
            first.filter(|at| self.clip(*at).is_some())
        } else {
            let ordered: Vec<_> = first.into_iter().chain(second).chain(requested).collect();
            let wanted: BTreeSet<_> = ordered.iter().copied().collect();
            for row in self.rows() {
                if wanted
                    .range(ClipRef::new(row.id, 0)..=ClipRef::new(row.id, u32::MAX))
                    .next()
                    .is_none()
                {
                    continue;
                }
                members.extend(
                    row.track
                        .clips()
                        .iter()
                        .map(|c| ClipRef::new(row.id, c.id))
                        .filter(|at| wanted.contains(at)),
                );
            }
            ordered.into_iter().find(|at| members.contains(at))
        };
        if let Some(at) = selection {
            members.remove(&at);
        }
        let additional = members;
        if self.selection == selection && *self.additional == additional {
            return None;
        }
        self.selection = selection;
        self.additional = Arc::new(additional);
        Some(TracksChange::SelectionChanged {
            selection,
            clips: self.selected_clips().collect(),
        })
    }
    fn prune_selection(&mut self) {
        let remaining: Vec<_> = self.selected_clips().collect();
        self.replace_selection(remaining);
    }
    /// The selection as a display position and clip id.
    pub fn selected_index(&self) -> Option<(usize, u32)> {
        let s = self.selection?;
        Some((self.index_of(s.track)?, s.clip))
    }

    /// Whether the rows (content or heights) are the same allocation as `other`'s.
    pub fn same_rows(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.rows, &other.rows)
    }

    fn row_mut(&mut self, id: TrackId) -> Option<&mut TrackRow> {
        let index = self.index_of(id)?;
        Arc::make_mut(&mut self.rows)
            .get_mut(index)
            .map(Arc::make_mut)
    }

    /// Replace the tracks, diffing by [`TrackId`]: a row whose key and content are unchanged
    /// keeps its allocation, a known key keeps its height (unless `height` is given) wherever
    /// it moves, new keys get the default height, and removed keys take only their own state
    /// with them. The selection follows its track's key and survives while its clip exists.
    /// Zoom and scroll are untouched. Later duplicates of a key are ignored. Returns whether
    /// anything changed.
    pub fn update_tracks(&mut self, tracks: Vec<TrackUpdate>) -> bool {
        let same = tracks.len() == self.rows.len()
            && tracks
                .iter()
                .zip(self.rows.iter())
                .all(|(u, row)| u.matches(row));
        if same {
            return false;
        }
        let old: std::collections::HashMap<TrackId, &Arc<TrackRow>> =
            self.rows.iter().map(|r| (r.id, r)).collect();
        let mut seen = std::collections::HashSet::with_capacity(tracks.len());
        let rows = tracks
            .into_iter()
            .filter(|u| seen.insert(u.id))
            .map(|u| match old.get(&u.id) {
                Some(row) if u.matches(row) => Arc::clone(row),
                Some(row) => Arc::new(u.into_row(row.height)),
                None => Arc::new(u.into_row(DEFAULT_TRACK_HEIGHT)),
            })
            .collect();
        drop(old);
        self.rows = Arc::new(rows);
        self.prune_selection();
        true
    }

    /// Apply a user action. Returns what changed, or `None` for a no-op. A seek to a valid time
    /// is never one (see [`TracksModel::set_playhead`]).
    pub fn apply(&mut self, action: TracksAction) -> Option<TracksChange> {
        match action {
            TracksAction::ResizeTrack { track, height } => {
                let height = clamp_height(height);
                let row = self.row_by_id(track)?;
                if row.height == height {
                    return None;
                }
                self.row_mut(track)?.height = height;
                Some(TracksChange::TrackResized { track, height })
            }
            TracksAction::MoveClip { clip, start } => {
                // Never earlier than the time floor (a clip already before it stays put).
                let start = start.max(self.time_floor().min(self.clip(clip)?.start));
                let next = self.row_by_id(clip.track)?.track.moved(clip.clip, start)?;
                self.set_clip(clip, next, ClipEdit::Move)
            }
            TracksAction::TrimClip { clip, edge, time } => {
                let next = self
                    .row_by_id(clip.track)?
                    .track
                    .trimmed(clip.clip, edge, time)?;
                self.set_clip(clip, next, ClipEdit::Trim(edge))
            }
            TracksAction::TransferClips {
                clips,
                rows,
                dt,
                copy,
            } => self.transfer(&clips, rows, dt, copy),
            TracksAction::Select(selection) => self.replace_selection(selection),
            TracksAction::SelectMany(clips) => self.replace_selection(clips.iter().copied()),
            TracksAction::Seek(time) => {
                let time = self.clamp_time(time)?;
                self.set_playhead(time);
                Some(TracksChange::Seek { time })
            }
        }
    }

    /// The earliest time a clip move may reach: the minimum time, and never before 0.
    pub fn time_floor(&self) -> f64 {
        self.min_time.unwrap_or(0.0).max(0.0)
    }

    /// The lowest shift that keeps `clips` at or after [`TracksModel::time_floor`]: the
    /// earliest clip lands on the floor (0 when it already starts before it). Missing clips
    /// are ignored.
    pub fn min_shift(&self, clips: &[ClipRef]) -> f64 {
        let floor = self.time_floor();
        clips
            .iter()
            .filter_map(|at| self.clip(*at))
            .map(|c| (floor - c.start).min(0.0))
            .fold(f64::NEG_INFINITY, f64::max)
            .min(0.0)
    }

    /// Plan moving (or with `copy`, copying) `clips` by `rows` display rows and `dt`
    /// seconds, all or nothing: fills `out` with where each clip lands (sorted by target row,
    /// then start) and returns whether the whole set may land. It may not when a clip or its
    /// track is missing, a clip is listed twice, a target row is outside the rows, a clip
    /// would overlap a clip it does not leave behind (a moved clip clears its old place, a
    /// copied one does not), or two landing clips overlap. Reuses `out`'s storage, so a drag
    /// preview that keeps its buffer allocates nothing per pointer move.
    pub fn plan_transfer(
        &self,
        clips: &[ClipRef],
        rows: isize,
        dt: f64,
        copy: bool,
        out: &mut Vec<TransferTarget>,
    ) -> bool {
        out.clear();
        let planned = self.plan_into(clips, rows, dt, copy, out, None).is_some();
        if !planned {
            out.clear();
        }
        planned
    }

    /// As [`TracksModel::plan_transfer`], but landing over clips that stay is allowed
    /// ([`OverlapPolicy::Allow`](crate::tracks_view::OverlapPolicy)): each landing clip's
    /// overlap with an existing clip is written to `overlaps` (cleared first) instead of
    /// refusing the set. Landing clips that overlap each other still refuse it. Reuses both
    /// buffers.
    pub fn plan_transfer_over(
        &self,
        clips: &[ClipRef],
        rows: isize,
        dt: f64,
        copy: bool,
        out: &mut Vec<TransferTarget>,
        overlaps: &mut Vec<Overlap>,
    ) -> bool {
        out.clear();
        overlaps.clear();
        let planned = self
            .plan_into(clips, rows, dt, copy, out, Some(overlaps))
            .is_some();
        if !planned {
            out.clear();
            overlaps.clear();
        }
        planned
    }

    /// Clip `clip` with `edge` trimmed to `time` running over its neighbours (the
    /// [`OverlapPolicy::Allow`](crate::tracks_view::OverlapPolicy) trim), and its overlaps with
    /// them written to `overlaps` (cleared first).
    pub fn plan_trim_over(
        &self,
        clip: ClipRef,
        edge: Edge,
        time: f64,
        overlaps: &mut Vec<Overlap>,
    ) -> Option<Clip> {
        overlaps.clear();
        let row = self.row(self.index_of(clip.track)?)?;
        let span = row.track.trimmed_over(clip.clip, edge, time)?;
        let span = if edge == Edge::Start && span.start < self.time_floor() {
            row.track.trimmed_over(clip.clip, edge, self.time_floor())?
        } else {
            span
        };
        for c in row.track.overlapping(span.start, span.end()) {
            if c.id != clip.clip {
                overlaps.push(Overlap {
                    clip,
                    track: clip.track,
                    span: span.start..span.end(),
                    under: ClipRef::new(clip.track, c.id),
                    overlapped: c.start.max(span.start)..c.end().min(span.end()),
                });
            }
        }
        Some(span)
    }

    fn plan_into(
        &self,
        clips: &[ClipRef],
        rows: isize,
        dt: f64,
        copy: bool,
        out: &mut Vec<TransferTarget>,
        mut overlaps: Option<&mut Vec<Overlap>>,
    ) -> Option<()> {
        if clips.is_empty() || !dt.is_finite() {
            return None;
        }
        // Clamped so the earliest clip stops at the time floor, keeping offsets.
        let dt = dt.max(self.min_shift(clips));
        for &from in clips {
            let source = self.index_of(from.track)?;
            let row = source
                .checked_add_signed(rows)
                .filter(|r| *r < self.rows.len())?;
            let span = *self.rows[source].track.clip(from.clip)?;
            let span = Clip {
                start: span.start + dt,
                ..span
            };
            let end = span.end();
            if !(span.start.is_finite() && end.is_finite() && span.len >= MIN_LEN) {
                return None;
            }
            out.push(TransferTarget {
                from,
                track: self.rows[row].id,
                row,
                span,
            });
        }
        // By source, to find duplicates and the clips a move leaves behind.
        out.sort_unstable_by_key(|t| t.from);
        if out.windows(2).any(|w| w[0].from == w[1].from) {
            return None;
        }
        let leaves = |at: ClipRef| !copy && out.binary_search_by_key(&at, |t| t.from).is_ok();
        for t in out.iter() {
            let row = &self.rows[t.row];
            let (start, end) = (t.span.start, t.span.end());
            for c in row.track.overlapping(start, end) {
                let under = ClipRef::new(row.id, c.id);
                if leaves(under) {
                    continue;
                }
                overlaps.as_deref_mut()?.push(Overlap {
                    clip: t.from,
                    track: t.track,
                    span: start..end,
                    under,
                    overlapped: c.start.max(start)..c.end().min(end),
                });
            }
        }
        // By landing place, to find landing clips that overlap each other.
        out.sort_unstable_by(|a, b| {
            a.row
                .cmp(&b.row)
                .then(a.span.start.total_cmp(&b.span.start))
        });
        let clash = out
            .windows(2)
            .any(|w| w[0].row == w[1].row && w[0].span.end() > w[1].span.start + 1e-12);
        (!clash).then_some(())
    }

    fn transfer(
        &mut self,
        clips: &[ClipRef],
        rows: isize,
        dt: f64,
        copy: bool,
    ) -> Option<TracksChange> {
        if let ([clip], 0, false) = (clips, rows, copy) {
            let track = &self.row_by_id(clip.track)?.track;
            let current = track.clip(clip.clip)?.start;
            let start = (current + dt).max(self.time_floor().min(current));
            let bounded = track.moved(clip.clip, start)?;
            // Allow previews a transfer beyond the original neighbours. Only
            // bypass the bounded move when the entire landing is free.
            if bounded.start != start {
                let mut plan = Vec::new();
                if self.plan_transfer(clips, rows, dt, copy, &mut plan) {
                    return self.shift_in_place(&plan);
                }
            }
            return self.set_clip(*clip, bounded, ClipEdit::Move);
        }
        let mut plan = Vec::with_capacity(clips.len());
        if !self.plan_transfer(clips, rows, dt, copy, &mut plan) {
            return None;
        }
        if rows == 0 && !copy {
            return self.shift_in_place(&plan);
        }
        if !copy {
            for t in &plan {
                self.row_mut(t.from.track)?.track.remove(t.from.clip)?;
            }
        }
        let mut moved = Vec::with_capacity(plan.len());
        for t in &plan {
            let span = t.span;
            let id = self.row_mut(t.track)?.track.insert_span(
                span.start,
                span.len,
                span.source_offset,
            )?;
            moved.push(ClipTransfer {
                from: t.from,
                to: ClipRef::new(t.track, id),
                span: Clip { id, ..span },
            });
        }
        // The first listed clip (the grabbed one) lands as the primary selection.
        let primary = moved.iter().find(|m| m.from == clips[0]).map(|m| m.to);
        self.replace_selection(primary.into_iter().chain(moved.iter().map(|m| m.to)));
        Some(TracksChange::ClipsTransferred {
            clips: moved.into(),
            copy,
        })
    }

    /// A same-row group move: every clip keeps its id (`to == from`), its track is resorted.
    fn shift_in_place(&mut self, plan: &[TransferTarget]) -> Option<TracksChange> {
        if plan
            .iter()
            .all(|t| self.clip(t.from).is_some_and(|c| c.start == t.span.start))
        {
            return None;
        }
        for t in plan {
            self.row_mut(t.track)?
                .track
                .place(t.from.clip, t.span.start);
        }
        // `plan` is sorted by row: resort each touched track once.
        for (i, t) in plan.iter().enumerate() {
            if i == 0 || plan[i - 1].row != t.row {
                self.row_mut(t.track)?.track.resort();
            }
        }
        Some(TracksChange::ClipsTransferred {
            clips: plan
                .iter()
                .map(|t| ClipTransfer {
                    from: t.from,
                    to: t.from,
                    span: t.span,
                })
                .collect(),
            copy: false,
        })
    }

    fn set_clip(&mut self, at: ClipRef, next: Clip, edit: ClipEdit) -> Option<TracksChange> {
        if self.clip(at) == Some(&next) {
            return None;
        }
        let row = self.row_mut(at.track)?;
        match edit {
            ClipEdit::Move => row.track.move_clip(at.clip, next.start),
            ClipEdit::Trim(edge) => {
                let t = match edge {
                    Edge::Start => next.start,
                    Edge::End => next.end(),
                };
                row.track.trim(at.clip, edge, t)
            }
        };
        Some(TracksChange::ClipChanged {
            clip: at,
            edit,
            span: next,
        })
    }

    fn clamp_time(&self, time: f64) -> Option<f64> {
        time.is_finite()
            .then(|| time.max(self.min_time.unwrap_or(0.0)).max(0.0))
    }

    pub(crate) fn last_seek(&self) -> LastSeek {
        self.playhead
    }

    /// Where the last seek put the playhead. During playback a view's live position moves on
    /// from it ([`TracksView::playhead`](crate::TracksView::playhead)).
    pub fn playhead(&self) -> f64 {
        self.playhead.time()
    }

    /// Move the playhead (no event) and follow it if follow mode is on. A seek even when it is
    /// at `time` already: a live playhead that moved on comes back.
    pub fn set_playhead(&mut self, time: f64) {
        let Some(time) = self.clamp_time(time) else {
            return;
        };
        self.playhead.seek(time);
        if let Some(view) = self.follow_view(time) {
            self.view = Some(view);
        }
    }

    /// The view that follows a playhead at `time` under the follow mode, or `None` when the
    /// view stays where it is.
    pub fn follow_view(&self, time: f64) -> Option<ViewRange> {
        let view = self.view.filter(|_| self.viewport > 0.0)?;
        let span = view.scale * self.viewport;
        let start = match self.follow {
            Follow::Off => return None,
            Follow::Page if time < view.start || time >= view.start + span => time,
            Follow::Page => return None,
            Follow::Center => time - span / 2.0,
        };
        let start = self.min_time.map_or(start, |min| start.max(min));
        (start != view.start).then_some(ViewRange { start, ..view })
    }

    /// Equal in everything but the playhead, which a view paints from its live cell.
    pub(crate) fn same_but_playhead(&self, other: &Self) -> bool {
        self.eq_rows(other)
            && self.selection == other.selection
            && self.additional == other.additional
            && self.follow == other.follow
            && self.view == other.view
            && self.viewport == other.viewport
            && self.min_time == other.min_time
    }

    fn eq_rows(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.rows, &other.rows)
            || (self.rows.len() == other.rows.len()
                && self
                    .rows
                    .iter()
                    .zip(other.rows.iter())
                    .all(|(a, b)| Arc::ptr_eq(a, b) || a == b))
    }

    /// Set the view range, honouring the minimum time.
    pub fn set_view(&mut self, view: ViewRange) {
        if !(view.start.is_finite() && view.scale.is_finite() && view.scale > 0.0) {
            return;
        }
        let start = self.min_time.map_or(view.start, |min| view.start.max(min));
        self.view = Some(ViewRange { start, ..view });
    }

    /// The axis for a view `width` pixels wide (fitting `0..length` if no range is set).
    pub fn axis(&self, width: f64, length: f64) -> Axis {
        match self.view {
            Some(view) => view.axis(width),
            None => Axis::new(0.0, length.max(1.0), width),
        }
    }
}

/// How a clip changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipEdit {
    Move,
    Trim(Edge),
}

/// One track in a [`SetTracks`] write, keyed by `id`. `height: None` keeps the row's
/// current height.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackUpdate {
    pub id: TrackId,
    pub name: SharedString,
    pub track: Track,
    pub height: Option<f32>,
}

impl TrackUpdate {
    pub fn new(id: impl Into<TrackId>, name: impl Into<SharedString>, track: Track) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            track,
            height: None,
        }
    }

    pub fn with_height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    fn matches(&self, row: &TrackRow) -> bool {
        self.id == row.id
            && self.name == row.name
            && self.track == row.track
            && self.height.is_none_or(|h| clamp_height(h) == row.height)
    }

    fn into_row(self, height: f32) -> TrackRow {
        TrackRow {
            id: self.id,
            name: self.name,
            track: self.track,
            height: self.height.map_or(height, clamp_height),
        }
    }
}

/// A user edit: what pointer, keyboard and bus clients send. Erased form: see
/// [`TracksAction::decode`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TracksAction {
    /// Set a track's row height (clamped).
    ResizeTrack {
        track: TrackId,
        height: f32,
    },
    /// Move a clip to start at `start` (clamped by its neighbours).
    MoveClip {
        clip: ClipRef,
        start: f64,
    },
    /// Move one edge of a clip to `time`. The end may extend past the clip's content.
    TrimClip {
        clip: ClipRef,
        edge: Edge,
        time: f64,
    },
    /// Move a set of clips `rows` display rows down (negative: up) and `dt` seconds later,
    /// or copy them there (`copy`), as one edit: each clip keeps its length and source offset,
    /// its row offset and its timing relative to the others, and gets a new id on its target
    /// track. All or nothing (see [`TracksModel::plan_transfer`]): a set where any clip would
    /// leave the rows or overlap a clip that stays is refused whole. The new clips become the
    /// selection, the first listed clip's copy the primary. A move by 0 rows without `copy`
    /// is a move in place: every clip keeps its id (`to == from`) and the selection stays;
    /// one such clip uses [`TracksAction::MoveClip`] unless it lands entirely
    /// beyond a neighbour in free space, which is an in-place transfer. `dt` is
    /// clamped so the earliest clip stops at [`TracksModel::time_floor`] (0, or the minimum
    /// time), keeping offsets.
    TransferClips {
        clips: Arc<[ClipRef]>,
        rows: isize,
        dt: f64,
        copy: bool,
    },
    /// Select a clip, or clear the selection.
    Select(Option<ClipRef>),
    SelectMany(Arc<[ClipRef]>),
    /// Move the playhead.
    Seek(f64),
}

/// What a [`TracksAction`] changed: the outcome bus subscribers and `TracksEvent`
/// listeners see.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TracksChange {
    TrackResized {
        track: TrackId,
        height: f32,
    },
    ClipChanged {
        clip: ClipRef,
        edit: ClipEdit,
        span: Clip,
    },
    SelectionChanged {
        selection: Option<ClipRef>,
        clips: Arc<[ClipRef]>,
    },
    /// Clips moved or were copied (`copy`) as one [`TracksAction::TransferClips`] edit.
    ClipsTransferred {
        clips: Arc<[ClipTransfer]>,
        copy: bool,
    },
    Seek {
        time: f64,
    },
}

/// A landing clip running over an existing one, under
/// [`OverlapPolicy::Allow`](crate::tracks_view::OverlapPolicy). The view never edits the clip
/// underneath: the host trims it ("trim under") when it applies the edit.
#[derive(Debug, Clone, PartialEq)]
pub struct Overlap {
    /// The dragged or trimmed clip, on its own track.
    pub clip: ClipRef,
    /// The track it lands on.
    pub track: TrackId,
    /// Where it lands.
    pub span: std::ops::Range<f64>,
    /// The existing clip it runs over.
    pub under: ClipRef,
    /// The part of `under` it covers.
    pub overlapped: std::ops::Range<f64>,
}

/// Where one clip of a [`TracksAction::TransferClips`] would land, as
/// [`TracksModel::plan_transfer`] plans it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransferTarget {
    /// The clip, on its own track.
    pub from: ClipRef,
    /// The target track and its display row.
    pub track: TrackId,
    pub row: usize,
    /// The clip as it lands: its id, length and source offset, at the new start.
    pub span: Clip,
}

/// One clip a [`TracksChange::ClipsTransferred`] moved or copied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipTransfer {
    /// The original clip (gone after a move).
    pub from: ClipRef,
    /// The new clip.
    pub to: ClipRef,
    /// The new clip's span (`span.id == to.clip`).
    pub span: Clip,
}

/// Erased action names (the payload is a record).
pub mod action_names {
    /// `{track, height}`
    pub const RESIZE_TRACK: &str = "resize_track";
    /// `{track, clip, start}`
    pub const MOVE_CLIP: &str = "move_clip";
    /// `{track, clip, edge: "start" | "end", time}`
    pub const TRIM_CLIP: &str = "trim_clip";
    /// `{clips: [{track, clip}], rows, dt, copy}` (`rows` and `dt` default 0, `copy` false)
    pub const TRANSFER_CLIPS: &str = "transfer_clips";
    /// `{track, clip}`, or `null` to clear.
    pub const SELECT: &str = guiraffe_core::protocol::names::SELECT;
    /// `{time}` or a number.
    pub const SEEK: &str = "seek";
}

fn record(fields: &[(&str, Value)]) -> Value {
    Value::Record(Arc::new(
        fields
            .iter()
            .map(|(k, v)| (SharedString::from(*k), v.clone()))
            .collect::<BTreeMap<_, _>>(),
    ))
}

fn num(value: &Value, name: &'static str) -> Result<f64, ActionError> {
    value
        .field(&[SharedString::new_static(name)])
        .as_f64()
        .filter(|v| v.is_finite())
        .ok_or(ActionError::Invalid(name))
}

fn index(value: &Value, name: &'static str) -> Result<u64, ActionError> {
    let v = num(value, name)?;
    (v >= 0.0 && v.fract() == 0.0 && v <= u32::MAX as f64)
        .then_some(v as u64)
        .ok_or(ActionError::Invalid(name))
}

/// Track keys travel as numbers, so they must be at most [`MAX_BUS_ID`](guiraffe_core::protocol::MAX_BUS_ID).
fn track_id(value: &Value) -> Result<TrackId, ActionError> {
    track_field(value, "track")
}

fn track_field(value: &Value, name: &'static str) -> Result<TrackId, ActionError> {
    bus_id(num(value, name)?)
        .map(TrackId)
        .ok_or(ActionError::Invalid(name))
}

fn clip_ref(value: &Value) -> Result<ClipRef, ActionError> {
    Ok(ClipRef {
        track: track_id(value)?,
        clip: index(value, "clip")? as u32,
    })
}

fn edge_name(edge: Edge) -> &'static str {
    match edge {
        Edge::Start => "start",
        Edge::End => "end",
    }
}

fn clip_fields(at: ClipRef) -> [(&'static str, Value); 2] {
    [
        ("track", Value::Num(at.track.0 as f64)),
        ("clip", Value::Num(f64::from(at.clip))),
    ]
}

impl TracksAction {
    /// The erased form a bus client sends.
    pub fn to_action(&self) -> Action {
        use action_names::*;
        let (name, payload) = match self.clone() {
            Self::ResizeTrack { track, height } => (
                RESIZE_TRACK,
                record(&[
                    ("track", Value::Num(track.0 as f64)),
                    ("height", Value::Num(f64::from(height))),
                ]),
            ),
            Self::MoveClip { clip, start } => {
                let [t, c] = clip_fields(clip);
                (MOVE_CLIP, record(&[t, c, ("start", Value::Num(start))]))
            }
            Self::TrimClip { clip, edge, time } => {
                let [t, c] = clip_fields(clip);
                (
                    TRIM_CLIP,
                    record(&[
                        t,
                        c,
                        ("edge", Value::Str(edge_name(edge).into())),
                        ("time", Value::Num(time)),
                    ]),
                )
            }
            Self::TransferClips {
                clips,
                rows,
                dt,
                copy,
            } => (
                TRANSFER_CLIPS,
                record(&[
                    (
                        "clips",
                        Value::List(clips.iter().map(|at| record(&clip_fields(*at))).collect()),
                    ),
                    ("rows", Value::Num(rows as f64)),
                    ("dt", Value::Num(dt)),
                    ("copy", Value::Bool(copy)),
                ]),
            ),
            Self::SelectMany(clips) => (
                SELECT,
                Value::List(clips.iter().map(|at| record(&clip_fields(*at))).collect()),
            ),
            Self::Select(None) => (SELECT, Value::Null),
            Self::Select(Some(at)) => (SELECT, record(&clip_fields(at))),
            Self::Seek(time) => (SEEK, record(&[("time", Value::Num(time))])),
        };
        Action {
            name: SharedString::new_static(name),
            payload,
        }
    }

    /// Decode the erased form.
    pub fn decode(action: &Action) -> Result<Self, ActionError> {
        use action_names::*;
        let p = &action.payload;
        Ok(match action.name.as_ref() {
            RESIZE_TRACK => Self::ResizeTrack {
                track: track_id(p)?,
                height: num(p, "height")? as f32,
            },
            MOVE_CLIP => Self::MoveClip {
                clip: clip_ref(p)?,
                start: num(p, "start")?,
            },
            TRIM_CLIP => Self::TrimClip {
                clip: clip_ref(p)?,
                edge: match p.field(&[SharedString::new_static("edge")]).as_str() {
                    Some("start") => Edge::Start,
                    Some("end") => Edge::End,
                    _ => return Err(ActionError::Invalid("edge")),
                },
                time: num(p, "time")?,
            },
            TRANSFER_CLIPS => Self::TransferClips {
                clips: match p.field(&[SharedString::new_static("clips")]) {
                    Value::List(items) => items.iter().map(clip_ref).collect::<Result<_, _>>()?,
                    Value::Sequence(items) => {
                        items.iter().map(clip_ref).collect::<Result<_, _>>()?
                    }
                    _ => return Err(ActionError::Invalid("clips")),
                },
                rows: match p.field(&[SharedString::new_static("rows")]) {
                    Value::Null => 0,
                    v => v
                        .as_f64()
                        .filter(|r| r.fract() == 0.0 && r.abs() <= f64::from(u32::MAX))
                        .ok_or(ActionError::Invalid("rows"))? as isize,
                },
                dt: match p.field(&[SharedString::new_static("dt")]) {
                    Value::Null => 0.0,
                    _ => num(p, "dt")?,
                },
                copy: match p.field(&[SharedString::new_static("copy")]) {
                    Value::Null => false,
                    Value::Bool(b) => *b,
                    _ => return Err(ActionError::Invalid("copy")),
                },
            },
            SELECT if *p == Value::Null => Self::Select(None),
            SELECT => match p {
                Value::List(items) => {
                    Self::SelectMany(items.iter().map(clip_ref).collect::<Result<_, _>>()?)
                }
                Value::Sequence(items) => {
                    Self::SelectMany(items.iter().map(clip_ref).collect::<Result<_, _>>()?)
                }
                _ => Self::Select(Some(clip_ref(p)?)),
            },
            SEEK => Self::Seek(match p.as_f64() {
                Some(t) if t.is_finite() => t,
                _ => num(p, "time")?,
            }),
            _ => return Err(ActionError::Unsupported),
        })
    }
}

impl From<TracksChange> for Value {
    fn from(change: TracksChange) -> Self {
        match change {
            TracksChange::TrackResized { track, height } => record(&[
                ("kind", Value::Str("trackResized".into())),
                ("track", Value::Num(track.0 as f64)),
                ("height", Value::Num(f64::from(height))),
            ]),
            TracksChange::ClipChanged { clip, edit, span } => {
                let [t, c] = clip_fields(clip);
                let edit = match edit {
                    ClipEdit::Move => "move".to_owned(),
                    ClipEdit::Trim(edge) => format!("trim_{}", edge_name(edge)),
                };
                record(&[
                    ("kind", Value::Str("clipChanged".into())),
                    t,
                    c,
                    ("edit", Value::Str(edit.into())),
                    ("start", Value::Num(span.start)),
                    ("length", Value::Num(span.len)),
                    ("sourceOffset", Value::Num(span.source_offset)),
                ])
            }
            TracksChange::SelectionChanged { selection, clips } => {
                let mut fields = vec![
                    ("kind", Value::Str("selectionChanged".into())),
                    (
                        "clips",
                        Value::List(clips.iter().map(|at| record(&clip_fields(*at))).collect()),
                    ),
                ];
                if let Some(at) = selection {
                    fields.extend(clip_fields(at));
                }
                record(&fields)
            }
            TracksChange::ClipsTransferred { clips, copy } => record(&[
                ("kind", Value::Str("clipsTransferred".into())),
                ("copy", Value::Bool(copy)),
                (
                    "clips",
                    Value::List(
                        clips
                            .iter()
                            .map(|m| {
                                let [t, c] = clip_fields(m.from);
                                record(&[
                                    t,
                                    c,
                                    ("toTrack", Value::Num(m.to.track.0 as f64)),
                                    ("toClip", Value::Num(f64::from(m.to.clip))),
                                    ("start", Value::Num(m.span.start)),
                                    ("length", Value::Num(m.span.len)),
                                    ("sourceOffset", Value::Num(m.span.source_offset)),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]),
            TracksChange::Seek { time } => record(&[
                ("kind", Value::Str("seek".into())),
                ("time", Value::Num(time)),
            ]),
        }
    }
}

/// The playhead, for the views that show it live.
pub(crate) const PLAYHEAD: guiraffe_state::Field<TracksModel, LastSeek> =
    guiraffe_state::Field::new("playhead", |m| &m.playhead, |m| &mut m.playhead);

/// A store with lens undo over the rows (content and heights), so selection, playhead and
/// view changes are never undone.
pub fn tracks_store(
    model: TracksModel,
    undo: impl Into<HistoryLimits>,
    cx: &mut App,
) -> Store<TracksModel> {
    let store = Store::new(model, cx);
    store.enable_undo_lens(
        undo,
        |m: &TracksModel| Arc::clone(&m.rows),
        |m: &mut TracksModel, rows| {
            m.rows = rows;
            m.prune_selection();
        },
        cx,
    );
    store
}

/// Apply a user action to the store (undoable unless it is a selection or a seek).
#[derive(Debug, Clone)]
pub struct ApplyAction(pub TracksAction);

impl Event<TracksModel> for ApplyAction {
    fn handle(self, fx: &mut Fx<'_, TracksModel>) {
        let mut next = fx.state().clone();
        if next.apply(self.0).is_some() {
            fx.set(next);
        }
    }
    fn undoable(&self) -> bool {
        matches!(
            self.0,
            TracksAction::ResizeTrack { .. }
                | TracksAction::MoveClip { .. }
                | TracksAction::TrimClip { .. }
                | TracksAction::TransferClips { .. }
        )
    }
}

macro_rules! host_event {
    ($(#[$doc:meta])* $name:ident($($field:ty),*), |$m:ident, $($arg:ident),*| $body:expr) => {
        $(#[$doc])*
        #[derive(Debug, Clone)]
        pub struct $name($(pub $field),*);
        impl Event<TracksModel> for $name {
            fn handle(self, fx: &mut Fx<'_, TracksModel>) {
                let $name($($arg),*) = self;
                let mut $m = fx.state().clone();
                $body;
                if $m != *fx.state() {
                    fx.set($m);
                }
            }
            fn undoable(&self) -> bool {
                false
            }
        }
    };
}

host_event!(
    /// Host write: replace the tracks, diffed in place (see [`TracksModel::update_tracks`]).
    SetTracks(Vec<TrackUpdate>),
    |m, tracks| m.update_tracks(tracks)
);
host_event!(
    /// Host write: move the playhead (the transport), following it if follow mode is on. It
    /// moves the live playhead too, even back to the time of the last seek.
    SetPlayhead(f64),
    |m, time| m.set_playhead(time)
);
host_event!(
    /// Host write: restore the view range.
    SetView(ViewRange),
    |m, view| m.set_view(view)
);
host_event!(
    /// Host write: follow mode.
    SetFollow(Follow),
    |m, follow| m.follow = follow
);
host_event!(
    /// Host write: the lowest time the view and playhead reach (`None`: no limit).
    SetMinTime(Option<f64>),
    |m, min| {
        m.min_time = min.filter(|t| t.is_finite());
        if let Some(view) = m.view {
            m.set_view(view);
        }
    }
);
host_event!(
    /// Host write: a track's height.
    SetTrackHeight(TrackId, f32),
    |m, track, height| {
        let h = clamp_height(height);
        if m.row_by_id(track).is_some_and(|r| r.height != h)
            && let Some(row) = m.row_mut(track)
        {
            row.height = h;
        }
    }
);
host_event!(
    /// Host write: the selection.
    SetSelection(Option<ClipRef>),
    |m, selection| {m.replace_selection(selection); }
);
host_event!(
    /// Replace the full selection without an edit event.
    SetSelectionMany(Arc<[ClipRef]>), |m, clips| { m.replace_selection(clips.iter().copied()); }
);
host_event!(
    /// The view's own layout and navigation writes (width, wheel zoom and pan).
    SetViewport(f64, Option<ViewRange>),
    |m, width, view| {
        if width.is_finite() && width > 0.0 {
            m.viewport = width;
        }
        if let Some(view) = view {
            m.set_view(view);
        }
    }
);

#[cfg(test)]
mod tests {
    use super::*;

    fn track(clips: &[(f64, f64)]) -> Track {
        let mut t = Track::default();
        for &(s, l) in clips {
            t.insert(s, l);
        }
        t
    }

    fn model() -> TracksModel {
        TracksModel::new(vec![
            TrackRow::new(10, "A", track(&[(1.0, 2.0), (5.0, 1.0)])),
            TrackRow::new(20, "B", track(&[(0.0, 1.0)])).with_height(100.0),
            TrackRow::new(30, "C", track(&[])).with_height(25.0),
        ])
    }

    #[test]
    fn clip_range_spans_rows_and_start_times_from_either_end() {
        let m = model();
        let (a1, a2, b1) = (
            ClipRef::new(10, 1),
            ClipRef::new(10, 2),
            ClipRef::new(20, 1),
        );
        // A(1..3) to B(0..1): rows A..=B, starts in 0..=1.
        assert_eq!(m.clip_range(a1, b1), [b1, a1]);
        assert_eq!(m.clip_range(b1, a1), [a1, b1]);
        // Same row: both, the target first.
        assert_eq!(m.clip_range(a2, a1), [a1, a2]);
        assert_eq!(m.clip_range(a1, a1), [a1]);
        assert!(
            m.clip_range(ClipRef::new(10, 9), a1).is_empty(),
            "anchor gone"
        );
    }

    #[test]
    fn selection_set_deduplicates_valid_keys_and_survives_row_replacement() {
        let mut m = model();
        let a = ClipRef::new(10, 1);
        let b = ClipRef::new(20, 1);
        let action = TracksAction::SelectMany([b, a, b, ClipRef::new(40, 1)].into());
        assert_eq!(
            TracksAction::decode(&action.to_action()),
            Ok(action.clone())
        );
        assert!(m.apply(action.clone()).is_some());
        assert_eq!(m.selected_clips().collect::<Vec<_>>(), [b, a]);
        assert!(m.apply(action).is_none());
        m.update_tracks(vec![TrackUpdate::new(10, "A", track(&[(1., 2.)]))]);
        assert_eq!(m.selected_clips().collect::<Vec<_>>(), [a]);
        assert!(m.apply(TracksAction::Select(None)).is_some());
        assert_eq!(m.selected_clips().next(), None);
    }

    #[test]
    fn row_lookup_matches_a_linear_scan() {
        let heights: Vec<f32> = (0..50).map(|i| 20.0 + (i * 37 % 90) as f32).collect();
        let layout = guiraffe_geometry::extent::Extents::new(heights.iter().copied());
        let mut y = 0.0;
        for (row, h) in heights.iter().enumerate() {
            for dy in [0.0, h / 2.0, h - 0.01] {
                assert_eq!(layout.index_at(f64::from(y + dy)), Some(row));
            }
            y += h;
        }
    }

    #[test]
    fn actions_report_what_changed_and_no_ops_report_nothing() {
        let mut m = model();
        let a = ClipRef::new(10, 1);
        assert_eq!(
            m.apply(TracksAction::ResizeTrack {
                track: TrackId(10),
                height: 5.0
            }),
            Some(TracksChange::TrackResized {
                track: TrackId(10),
                height: MIN_TRACK_HEIGHT
            })
        );
        assert_eq!(
            m.apply(TracksAction::ResizeTrack {
                track: TrackId(10),
                height: 5.0
            }),
            None
        );
        assert!(matches!(
            m.apply(TracksAction::MoveClip { clip: a, start: 1.5 }),
            Some(TracksChange::ClipChanged { edit: ClipEdit::Move, span, .. }) if span.start == 1.5
        ));
        assert_eq!(
            m.apply(TracksAction::MoveClip {
                clip: a,
                start: 1.5
            }),
            None
        );
        // The end trims past the content up to the next clip at 5.
        assert!(matches!(
            m.apply(TracksAction::TrimClip { clip: a, edge: Edge::End, time: 9.0 }),
            Some(TracksChange::ClipChanged { edit: ClipEdit::Trim(Edge::End), span, .. })
                if span.end() == 5.0
        ));
        assert_eq!(
            m.apply(TracksAction::Select(Some(a))),
            Some(TracksChange::SelectionChanged {
                selection: Some(a),
                clips: [a].into()
            })
        );
        assert_eq!(
            m.apply(TracksAction::Select(Some(ClipRef::new(10, 99)))),
            Some(TracksChange::SelectionChanged {
                selection: None,
                clips: [].into()
            }),
            "a missing clip clears"
        );
        assert_eq!(
            m.apply(TracksAction::Seek(-3.0)),
            Some(TracksChange::Seek { time: 0.0 }),
            "a seek to where it is is still a seek"
        );
        assert_eq!(
            m.apply(TracksAction::Seek(2.0)),
            Some(TracksChange::Seek { time: 2.0 })
        );
        assert_eq!(m.apply(TracksAction::Seek(f64::NAN)), None);
    }

    #[test]
    fn update_tracks_diffs_in_place_and_keeps_heights_selection_and_view() {
        let mut m = model();
        m.selection = Some(ClipRef::new(10, 2));
        m.set_view(ViewRange {
            start: 3.0,
            scale: 0.01,
        });
        let before = m.clone();
        let same: Vec<_> = m
            .rows()
            .iter()
            .map(|r| TrackUpdate::new(r.id, r.name.clone(), r.track.clone()))
            .collect();
        assert!(!m.update_tracks(same.clone()));
        assert!(m.same_rows(&before));
        let mut changed = same;
        changed[1].track = track(&[(2.0, 1.0)]);
        assert!(m.update_tracks(changed));
        assert!(
            Arc::ptr_eq(&m.rows()[0], &before.rows()[0]),
            "unchanged row shared"
        );
        assert_eq!(m.rows()[1].height, 100.0, "height kept");
        assert_eq!(m.view, before.view, "zoom survives");
        assert_eq!(m.selection, before.selection);
        assert!(m.update_tracks(vec![TrackUpdate::new(10, "A", Track::default())]));
        assert_eq!(m.selection, None, "selected clip gone");
        assert_eq!(m.rows().len(), 1);
    }

    #[test]
    fn follow_modes_and_min_time() {
        let mut m = model();
        m.viewport = 100.0;
        m.set_view(ViewRange {
            start: 0.0,
            scale: 0.1,
        }); // 10 s visible
        m.set_playhead(5.0);
        assert_eq!(m.view.map(|v| v.start), Some(0.0), "follow off");
        m.follow = Follow::Page;
        m.set_playhead(9.0);
        assert_eq!(m.view.map(|v| v.start), Some(0.0), "still on the page");
        m.set_playhead(12.0);
        assert_eq!(m.view.map(|v| v.start), Some(12.0), "turned the page");
        m.follow = Follow::Center;
        m.set_playhead(30.0);
        assert_eq!(m.view.map(|v| v.start), Some(25.0));
        m.min_time = Some(0.0);
        m.set_view(ViewRange {
            start: -4.0,
            scale: 0.1,
        });
        assert_eq!(
            m.view.map(|v| v.start),
            Some(0.0),
            "clamped to the minimum time"
        );
        m.set_playhead(-1.0);
        assert_eq!(m.playhead(), 0.0);
    }

    fn xfer(clips: &[ClipRef], rows: isize, dt: f64, copy: bool) -> TracksAction {
        TracksAction::TransferClips {
            clips: clips.into(),
            rows,
            dt,
            copy,
        }
    }

    #[test]
    fn transfers_move_or_copy_across_tracks_and_refuse_overlaps() {
        let mut m = model();
        let a1 = ClipRef::new(10, 1);
        // Trim the start so the source offset travels with the clip: A1 is now 1.5..3.
        m.apply(TracksAction::TrimClip {
            clip: a1,
            edge: Edge::Start,
            time: 1.5,
        });
        // Two rows down (A to C), 2.5 s later.
        let change = m.apply(xfer(&[a1], 2, 2.5, false));
        let to = ClipRef::new(30, 1);
        assert_eq!(
            change,
            Some(TracksChange::ClipsTransferred {
                clips: [ClipTransfer {
                    from: a1,
                    to,
                    span: Clip {
                        id: 1,
                        start: 4.0,
                        len: 1.5,
                        source_offset: 0.5
                    },
                }]
                .into(),
                copy: false,
            })
        );
        assert_eq!(m.clip(a1), None, "moved away");
        assert_eq!(m.selection, Some(to));
        // A copy back onto B overlapping B's clip at 0..1 is refused; at 1.0 it fits.
        assert_eq!(m.apply(xfer(&[to], -1, -3.5, true)), None);
        let copied = m.apply(xfer(&[to], -1, -3.0, true));
        assert!(matches!(
            &copied,
            Some(TracksChange::ClipsTransferred { copy: true, clips })
                if clips[0].to.track == TrackId(20)
        ));
        assert!(m.clip(to).is_some(), "a copy keeps the original");
        // A copy onto its own track must clear the original.
        assert_eq!(m.apply(xfer(&[to], 0, 1.0, true)), None);
        assert!(m.apply(xfer(&[to], 0, 1.5, true)).is_some());
        // One clip moved along its own track is a plain move; rows outside the view and
        // unknown clips are no-ops.
        assert!(matches!(
            m.apply(xfer(&[to], 0, -1.0, false)),
            Some(TracksChange::ClipChanged {
                edit: ClipEdit::Move,
                ..
            })
        ));
        assert_eq!(
            m.apply(xfer(&[to], 1, 0.0, false)),
            None,
            "past the last row"
        );
        assert_eq!(
            m.apply(xfer(&[to], -3, 0.0, false)),
            None,
            "above the first row"
        );
        assert_eq!(m.apply(xfer(&[ClipRef::new(30, 77)], -1, 9.0, false)), None);
        assert!(m.rows().iter().all(|r| r.track.is_valid()));
    }

    /// Four tracks: A has clips at 0..1 and 4..5, B at 2..3, C and D are empty.
    fn four() -> TracksModel {
        TracksModel::new(vec![
            TrackRow::new(1, "A", track(&[(0.0, 1.0), (4.0, 1.0)])),
            TrackRow::new(2, "B", track(&[(2.0, 1.0)])),
            TrackRow::new(3, "C", track(&[])),
            TrackRow::new(4, "D", track(&[(10.0, 1.0)])),
        ])
    }

    #[test]
    fn a_multi_track_selection_moves_down_two_rows_keeping_its_offsets() {
        let mut m = four();
        let set = [ClipRef::new(1, 2), ClipRef::new(1, 1), ClipRef::new(2, 1)];
        let Some(TracksChange::ClipsTransferred { clips, copy: false }) =
            m.apply(xfer(&set, 2, 0.5, false))
        else {
            panic!("the transfer applies");
        };
        let landed: Vec<_> = clips
            .iter()
            .map(|c| (c.from, c.to.track, c.span.start))
            .collect();
        assert_eq!(
            landed,
            [
                (ClipRef::new(1, 1), TrackId(3), 0.5),
                (ClipRef::new(1, 2), TrackId(3), 4.5),
                (ClipRef::new(2, 1), TrackId(4), 2.5),
            ]
        );
        let starts = |i: usize| {
            m.rows()[i]
                .track
                .clips()
                .iter()
                .map(|c| c.start)
                .collect::<Vec<_>>()
        };
        assert_eq!((starts(0), starts(1)), (vec![], vec![]), "all moved away");
        assert_eq!((starts(2), starts(3)), (vec![0.5, 4.5], vec![2.5, 10.0]));
        // The new clips are the selection, the first listed clip's copy the primary.
        let primary = clips.iter().find(|c| c.from == set[0]).map(|c| c.to);
        assert_eq!(m.selection, primary);
        assert_eq!(m.selected_clips().count(), 3);
    }

    #[test]
    fn a_transfer_is_refused_whole_when_any_clip_collides() {
        let mut m = four();
        let before = m.clone();
        // B's clip would land on D's clip at 10..11; A's clips would fit on C.
        let set = [ClipRef::new(1, 1), ClipRef::new(2, 1)];
        assert_eq!(m.apply(xfer(&set, 2, 8.0, false)), None);
        assert_eq!(m, before, "nothing moved");
        let mut plan = Vec::new();
        assert!(!m.plan_transfer(&set, 2, 8.0, false, &mut plan));
        assert!(plan.is_empty());
        // Duplicates, and landing clips that overlap each other, are refused too.
        assert_eq!(m.apply(xfer(&[set[0], set[0]], 2, 0.0, false)), None);
        assert_eq!(
            m.apply(xfer(
                &[ClipRef::new(1, 1), ClipRef::new(1, 2)],
                0,
                0.0,
                true
            )),
            None,
            "copies onto their own originals"
        );
        // A move may land where another moved clip leaves: A's clips shift by 4 s.
        let a = [ClipRef::new(1, 1), ClipRef::new(1, 2)];
        assert!(m.plan_transfer(&a, 0, 4.0, false, &mut plan));
        assert_eq!(
            plan.iter().map(|t| t.span.start).collect::<Vec<_>>(),
            [4.0, 8.0]
        );
        assert!(m.apply(xfer(&a, 0, 4.0, false)).is_some());
    }

    #[test]
    fn single_transfer_crosses_only_to_free_spans_and_keeps_identity() {
        for (id, dt, start) in [(1, 5., 6.), (2, -5., 0.)] {
            let mut m = model();
            let key = ClipRef::new(10, id);
            m.replace_selection([key]);
            let Some(&original) = m.clip(key) else {
                panic!("clip {id} is missing");
            };
            let expected = Clip { start, ..original };
            assert_eq!(
                m.apply(xfer(&[key], 0, dt, false)),
                Some(TracksChange::ClipsTransferred {
                    clips: [ClipTransfer {
                        from: key,
                        to: key,
                        span: expected
                    }]
                    .into(),
                    copy: false,
                })
            );
            assert_eq!(m.clip(key), Some(&expected));
            assert_eq!(m.selection, Some(key));
            assert!(m.rows().iter().all(|row| row.track.is_valid()));
        }
        let mut m = model();
        let key = ClipRef::new(10, 1);
        // 4..6 overlaps the second clip at 5..6. A direct transfer
        // still falls back to the bounded move, stopping at 3..5.
        assert!(matches!(
            m.apply(xfer(&[key], 0, 3., false)),
            Some(TracksChange::ClipChanged { .. })
        ));
        assert_eq!(m.clip(key).map(|c| c.start), Some(3.));
    }

    #[test]
    fn a_same_row_group_move_keeps_ids_and_the_selection() {
        let mut m = four();
        let set = [ClipRef::new(1, 1), ClipRef::new(2, 1)];
        m.replace_selection(set);
        let Some(TracksChange::ClipsTransferred { clips, copy: false }) =
            m.apply(xfer(&set, 0, 1.5, false))
        else {
            panic!("the move applies");
        };
        assert!(clips.iter().all(|c| c.from == c.to), "ids kept: {clips:?}");
        assert_eq!(m.clip(set[0]).map(|c| c.start), Some(1.5));
        assert_eq!(m.clip(set[1]).map(|c| c.start), Some(3.5));
        assert!(m.is_selected(set[0]) && m.is_selected(set[1]));
        // Clips that land where a moving neighbour was are fine.
        let a = [ClipRef::new(1, 1), ClipRef::new(1, 2)];
        assert!(m.apply(xfer(&a, 0, 4.0, false)).is_some());
        assert!(m.rows().iter().all(|r| r.track.is_valid()));
    }

    #[test]
    fn moves_clamp_at_the_time_floor_keeping_offsets() {
        let mut m = four();
        // A's 0..1 and B's 2..3 dragged 5 s earlier: the earliest stops at 0, B keeps +2 s.
        let set = [ClipRef::new(2, 1), ClipRef::new(1, 1)];
        assert!(m.apply(xfer(&set, 1, -5.0, false)).is_some());
        let starts: Vec<_> = (1..3)
            .map(|i| {
                m.rows()[i]
                    .track
                    .clips()
                    .iter()
                    .map(|c| c.start)
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(starts, [vec![0.0], vec![2.0]]);
        // A single clip and a transfer stop at the minimum time when one is set.
        m.min_time = Some(0.5);
        let d = ClipRef::new(4, 1);
        assert!(
            m.apply(TracksAction::MoveClip {
                clip: d,
                start: -3.0
            })
            .is_some()
        );
        assert_eq!(m.clip(d).map(|c| c.start), Some(0.5));
        let mut plan = Vec::new();
        assert!(m.plan_transfer(&[d], -1, -9.0, true, &mut plan));
        assert_eq!(plan[0].span.start, 0.5);
    }

    #[test]
    fn a_copy_keeps_the_originals() {
        let mut m = four();
        let set = [ClipRef::new(1, 1), ClipRef::new(2, 1)];
        let change = m.apply(xfer(&set, 1, 0.0, true));
        assert!(
            matches!(change, Some(TracksChange::ClipsTransferred { copy: true, ref clips }) if clips.len() == 2)
        );
        assert!(set.iter().all(|at| m.clip(*at).is_some()));
        assert_eq!(m.rows()[1].track.clips().len(), 2, "B gained A's clip");
        assert_eq!(m.rows()[2].track.clips().len(), 1, "C gained B's clip");
    }

    #[test]
    fn erased_actions_round_trip_and_reject_bad_payloads() {
        let at = ClipRef::new(2, 7);
        for action in [
            TracksAction::ResizeTrack {
                track: TrackId(1),
                height: 64.0,
            },
            TracksAction::MoveClip {
                clip: at,
                start: 1.25,
            },
            TracksAction::TrimClip {
                clip: at,
                edge: Edge::End,
                time: 9.5,
            },
            TracksAction::TrimClip {
                clip: at,
                edge: Edge::Start,
                time: 0.5,
            },
            TracksAction::TransferClips {
                clips: [at, ClipRef::new(3, 1)].into(),
                rows: -2,
                dt: 3.5,
                copy: true,
            },
            TracksAction::TransferClips {
                clips: [at].into(),
                rows: 0,
                dt: 0.0,
                copy: false,
            },
            TracksAction::Select(Some(at)),
            TracksAction::Select(None),
            TracksAction::Seek(3.0),
        ] {
            assert_eq!(TracksAction::decode(&action.to_action()), Ok(action));
        }
        let bad = Action {
            name: action_names::MOVE_CLIP.into(),
            payload: record(&[("track", Value::Num(-1.0))]),
        };
        assert_eq!(
            TracksAction::decode(&bad),
            Err(ActionError::Invalid("track"))
        );
        let seek = Action {
            name: action_names::SEEK.into(),
            payload: Value::Num(2.0),
        };
        assert_eq!(TracksAction::decode(&seek), Ok(TracksAction::Seek(2.0)));
        let other = Action {
            name: "toggle".into(),
            payload: Value::Null,
        };
        assert_eq!(TracksAction::decode(&other), Err(ActionError::Unsupported));
    }

    fn ids(m: &TracksModel) -> Vec<u64> {
        m.rows().iter().map(|r| r.id.0).collect()
    }

    fn updates(m: &TracksModel) -> Vec<TrackUpdate> {
        m.rows()
            .iter()
            .map(|r| TrackUpdate::new(r.id, r.name.clone(), r.track.clone()))
            .collect()
    }

    #[test]
    fn insert_remove_and_reorder_keep_state_on_the_right_tracks() {
        let mut m = model(); // 10: 40 px, 20: 100 px, 30: 25 px
        m.selection = Some(ClipRef::new(20, 1));
        let before = m.clone();

        // Insert a track in the middle.
        let mut rows = updates(&m);
        rows.insert(1, TrackUpdate::new(15, "New", track(&[(0.0, 4.0)])));
        assert!(m.update_tracks(rows));
        assert_eq!(ids(&m), [10, 15, 20, 30]);
        let heights: Vec<f32> = m.rows().iter().map(|r| r.height).collect();
        assert_eq!(heights, [40.0, DEFAULT_TRACK_HEIGHT, 100.0, 25.0]);
        for id in [10, 20, 30] {
            let (a, b) = (
                m.rows()[m.index_of(TrackId(id)).unwrap_or(0)].clone(),
                before.row_by_id(TrackId(id)),
            );
            assert!(
                b.is_some_and(|b| std::ptr::eq(&*a, b)),
                "track {id} keeps its allocation"
            );
        }
        assert_eq!(
            m.selection,
            Some(ClipRef::new(20, 1)),
            "selection follows the key"
        );
        assert_eq!(m.selected_index(), Some((2, 1)), "and moves down a row");

        // Remove the track above the selection.
        let mut rows = updates(&m);
        rows.remove(0);
        assert!(m.update_tracks(rows));
        assert_eq!(ids(&m), [15, 20, 30]);
        assert_eq!(m.row_by_id(TrackId(20)).map(|r| r.height), Some(100.0));
        assert_eq!(m.selected_index(), Some((1, 1)));

        // Reorder: state moves with the key.
        let mut rows = updates(&m);
        rows.reverse();
        assert!(m.update_tracks(rows));
        assert_eq!(ids(&m), [30, 20, 15]);
        let heights: Vec<f32> = m.rows().iter().map(|r| r.height).collect();
        assert_eq!(heights, [25.0, 100.0, DEFAULT_TRACK_HEIGHT]);
        assert_eq!(m.selection, Some(ClipRef::new(20, 1)));

        // Actions address tracks by key wherever they are.
        assert!(
            m.apply(TracksAction::ResizeTrack {
                track: TrackId(30),
                height: 60.0
            })
            .is_some()
        );
        assert_eq!(m.rows()[0].height, 60.0);
        assert!(
            m.apply(TracksAction::MoveClip {
                clip: ClipRef::new(20, 1),
                start: 0.5
            })
            .is_some()
        );
        assert_eq!(
            m.row_by_id(TrackId(20)).map(|r| r.track.clips()[0].start),
            Some(0.5)
        );

        // Removing the selected track clears the selection; a duplicate key is ignored.
        let mut rows = updates(&m);
        rows.retain(|u| u.id != TrackId(20));
        rows.push(TrackUpdate::new(30, "Dup", Track::default()));
        assert!(m.update_tracks(rows));
        assert_eq!(ids(&m), [30, 15]);
        assert_eq!(
            m.rows()[0].name.as_ref(),
            "C",
            "the first occurrence of a key wins"
        );
        assert_eq!(m.selection, None);
    }
}
