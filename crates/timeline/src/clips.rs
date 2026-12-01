//! DAW / animation track editing: clips on a track never overlap; moves, trims and splits
//! keep that invariant and respect snapping.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clip {
    pub id: u32,
    pub start: f64,
    pub len: f64,
    /// Offset into the source media (trimming the start advances it).
    pub source_offset: f64,
}

impl Clip {
    pub fn end(&self) -> f64 {
        self.start + self.len
    }
}

/// A track: clips sorted by start, non-overlapping.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Track {
    clips: Vec<Clip>,
    next_id: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Start,
    End,
}

/// Minimum clip length (seconds) for trims and splits.
pub const MIN_LEN: f64 = 1e-3;

impl Track {
    pub(crate) fn from_validated_clips(clips: Vec<Clip>) -> Self {
        let next_id = clips.iter().map(|clip| clip.id).max().unwrap_or_default();
        Self { clips, next_id }
    }

    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    fn find(&self, id: u32) -> Option<usize> {
        self.clips.iter().position(|c| c.id == id)
    }

    /// Index of clip `id` in [`Track::clips`].
    pub fn index_of(&self, id: u32) -> Option<usize> {
        self.find(id)
    }

    /// Free interval around position `i` (between neighbours), excluding the clip itself.
    fn room(&self, i: usize) -> (f64, f64) {
        let lo = if i == 0 {
            f64::NEG_INFINITY
        } else {
            self.clips[i - 1].end()
        };
        let hi = self
            .clips
            .get(i + 1)
            .map(|c| c.start)
            .unwrap_or(f64::INFINITY);
        (lo, hi)
    }

    /// Insert a clip if it fits without overlapping; returns its id.
    pub fn insert(&mut self, start: f64, len: f64) -> Option<u32> {
        self.insert_span(start, len, 0.0)
    }

    /// Remove clip `id`, returning it.
    pub fn remove(&mut self, id: u32) -> Option<Clip> {
        let i = self.find(id)?;
        Some(self.clips.remove(i))
    }

    /// Whether a clip `start..start + len` fits without overlapping (ignoring clip `except`).
    pub fn fits(&self, start: f64, len: f64, except: Option<u32>) -> bool {
        let end = start + len;
        start.is_finite()
            && end.is_finite()
            && len >= MIN_LEN
            && self
                .clips
                .iter()
                .filter(|c| Some(c.id) != except)
                .all(|c| end <= c.start + 1e-12 || start >= c.end() - 1e-12)
    }

    /// Insert a clip with a source offset (how far into its media it starts) if it fits;
    /// returns its new id. A negative offset is clamped to 0. A left-edge trim can extend the
    /// clip back by up to its offset (see [`Track::trim`]).
    pub fn insert_span(&mut self, start: f64, len: f64, source_offset: f64) -> Option<u32> {
        if !source_offset.is_finite() {
            return None;
        }
        let source_offset = source_offset.max(0.0);
        let end = start + len;
        if !(start.is_finite() && end.is_finite()) || len < MIN_LEN || end <= start {
            return None;
        }
        let pos = self.clips.partition_point(|c| c.start < start);
        let lo = if pos == 0 {
            f64::NEG_INFINITY
        } else {
            self.clips[pos - 1].end()
        };
        let hi = self
            .clips
            .get(pos)
            .map(|c| c.start)
            .unwrap_or(f64::INFINITY);
        if start < lo - 1e-12 || end > hi + 1e-12 {
            return None;
        }
        self.next_id = self.next_id.checked_add(1)?;
        self.clips.insert(
            pos,
            Clip {
                id: self.next_id,
                start,
                len,
                source_offset,
            },
        );
        Some(self.next_id)
    }

    /// Set how far into its media clip `id` starts (clamped to 0 and up), so a trimmed
    /// start can be extended back out to the media start. Returns whether it changed;
    /// a missing clip or a non-finite offset changes nothing.
    pub fn set_source_offset(&mut self, id: u32, offset: f64) -> bool {
        let Some(i) = self.find(id) else { return false };
        if !offset.is_finite() {
            return false;
        }
        let offset = offset.max(0.0);
        let Some(clip) = self.clips.get_mut(i) else {
            return false;
        };
        if clip.source_offset == offset {
            return false;
        }
        clip.source_offset = offset;
        true
    }

    /// Set clip `id`'s start without any check, leaving the track unsorted until
    /// [`Track::resort`]. For moves already validated as a whole.
    pub(crate) fn place(&mut self, id: u32, start: f64) -> bool {
        match self.find(id) {
            Some(i) => {
                self.clips[i].start = start;
                true
            }
            None => false,
        }
    }

    /// Sort the clips by start again after [`Track::place`].
    pub(crate) fn resort(&mut self) {
        self.clips.sort_by(|a, b| a.start.total_cmp(&b.start));
    }

    /// The clip with this id.
    pub fn clip(&self, id: u32) -> Option<&Clip> {
        self.find(id).map(|i| &self.clips[i])
    }

    /// Move clip `id` to `start`, clamped against its neighbours (it cannot jump over them).
    pub fn move_clip(&mut self, id: u32, start: f64) -> bool {
        self.apply(id, |track, i| track.moved_at(i, start))
    }

    /// Trim an edge to time `t`, clamped to neighbours and a minimum length. Trimming the
    /// start also advances the source offset so the content stays in place; extending it
    /// back stops at the media start (the offset reaches 0) and at time 0. The end has no
    /// content limit: a clip's length is the host's data, so an end trim may extend past
    /// its media (only the next clip stops it).
    pub fn trim(&mut self, id: u32, edge: Edge, t: f64) -> bool {
        self.apply(id, |track, i| track.trimmed_at(i, edge, t, track.room(i)))
    }

    /// Clip `id` as [`Track::move_clip`] would leave it, without changing the track.
    pub fn moved(&self, id: u32, start: f64) -> Option<Clip> {
        self.moved_at(self.find(id)?, start)
    }

    /// Clip `id` as [`Track::trim`] would leave it, without changing the track.
    pub fn trimmed(&self, id: u32, edge: Edge, t: f64) -> Option<Clip> {
        let i = self.find(id)?;
        self.trimmed_at(i, edge, t, self.room(i))
    }

    /// Clip `id` with an edge trimmed to `t` as if it had no neighbours (for an overlap
    /// policy that lets it run over them): only the minimum length, its source offset and
    /// the time-0 stop limit it.
    pub fn trimmed_over(&self, id: u32, edge: Edge, t: f64) -> Option<Clip> {
        let i = self.find(id)?;
        self.trimmed_at(i, edge, t, (f64::NEG_INFINITY, f64::INFINITY))
    }

    /// The clips overlapping `start..end`, in order.
    pub fn overlapping(&self, start: f64, end: f64) -> impl Iterator<Item = &Clip> {
        let first = self.clips.partition_point(|c| c.end() - 1e-12 <= start);
        self.clips[first..]
            .iter()
            .take_while(move |c| end > c.start + 1e-12)
    }

    fn apply(&mut self, id: u32, next: impl FnOnce(&Self, usize) -> Option<Clip>) -> bool {
        let Some(i) = self.find(id) else { return false };
        match next(self, i) {
            Some(clip) if clip != self.clips[i] => {
                self.clips[i] = clip;
                true
            }
            _ => false,
        }
    }

    fn moved_at(&self, i: usize, start: f64) -> Option<Clip> {
        if !start.is_finite() {
            return None;
        }
        let (lo, hi) = self.room(i);
        let mut c = self.clips[i];
        c.start = start.max(lo).min(hi - c.len);
        Some(c)
    }

    fn trimmed_at(&self, i: usize, edge: Edge, t: f64, (lo, hi): (f64, f64)) -> Option<Clip> {
        if !t.is_finite() {
            return None;
        }
        let mut c = self.clips[i];
        match edge {
            Edge::Start => {
                let end = c.end();
                // A clip placed before time 0 is not pulled forward by the time-0 stop.
                let s = t
                    .max(lo)
                    .max(c.start - c.source_offset)
                    .max(c.start.min(0.0))
                    .min(end - MIN_LEN);
                c.source_offset += s - c.start;
                c.len = end - s;
                c.start = s;
            }
            Edge::End => {
                let e = t.min(hi).max(c.start + MIN_LEN);
                c.len = e - c.start;
            }
        }
        Some(c)
    }

    /// Split clip `id` at `t`; returns the new right-hand clip id.
    pub fn split(&mut self, id: u32, t: f64) -> Option<u32> {
        let i = self.find(id)?;
        let c = self.clips[i];
        if !(t > c.start + MIN_LEN && t < c.end() - MIN_LEN) {
            return None;
        }
        self.next_id = self.next_id.checked_add(1)?;
        self.clips[i].len = t - c.start;
        let right = Clip {
            id: self.next_id,
            start: t,
            len: c.end() - t,
            source_offset: c.source_offset + (t - c.start),
        };
        self.clips.insert(i + 1, right);
        Some(self.next_id)
    }

    /// Invariant check (used by tests and debug assertions).
    pub fn is_valid(&self) -> bool {
        self.clips
            .windows(2)
            .all(|w| w[0].end() <= w[1].start + 1e-9)
            && self.clips.iter().all(|c| c.len >= MIN_LEN - 1e-12)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    proptest::proptest! {
        #[test]
        fn insertion_matches_linear_overlap_check(
            inserts in proptest::collection::vec((-100_i16..100, 1_i16..25), 0..100),
        ) {
            let mut track = Track::default();
            let mut reference = Vec::<(i16, i16)>::new();
            for (start, len) in inserts {
                let end = start + len;
                let fits = reference.iter().all(|&(a, b)| end <= a || start >= b);
                proptest::prop_assert_eq!(track.fits(f64::from(start), f64::from(len), None), fits);
                let actual = track.insert(f64::from(start), f64::from(len));
                proptest::prop_assert_eq!(actual.is_some(), fits);
                if fits {
                    reference.push((start, end));
                    reference.sort_unstable();
                }
                let spans: Vec<_> = track.clips().iter().map(|c| (c.start as i16, c.end() as i16)).collect();
                proptest::prop_assert_eq!(&spans, &reference);
            }
        }
    }

    #[test]
    fn insert_rejects_overlaps() {
        let mut t = Track::default();
        let a = t.insert(0.0, 2.0);
        assert!(a.is_some());
        assert!(t.insert(1.0, 2.0).is_none(), "overlaps a");
        assert!(t.insert(2.0, 1.0).is_some(), "touching is fine");
        assert!(t.insert(5.0, 0.0).is_none() && t.insert(f64::NAN, 1.0).is_none());
        assert!(t.is_valid());
    }

    #[test]
    fn overflowing_clip_end_is_rejected_without_mutation() {
        let mut track = Track::default();
        assert_eq!(track.insert(f64::MAX, f64::MAX), None);
        assert!(track.clips().is_empty());
        assert_eq!(track.insert(0., 1.), Some(1));
    }

    #[test]
    fn moves_clamp_against_neighbours() {
        let mut t = Track::default();
        let a = t.insert(0.0, 2.0).unwrap_or(0);
        let b = t.insert(5.0, 2.0).unwrap_or(0);
        assert!(t.move_clip(b, 1.0));
        assert_eq!(t.clips()[1].start, 2.0, "stops at a's end");
        assert!(!t.move_clip(a, 10.0), "boxed in by b: no change");
        assert_eq!(t.clips()[0].start, 0.0, "cannot jump over b");
        assert!(t.is_valid());
    }

    #[test]
    fn a_host_source_offset_lets_the_start_extend_back_to_the_media_start_and_time_zero() {
        let mut t = Track::default();
        let a = t.insert(0.0, 1.0).unwrap_or(0);
        let b = t.insert(10.0, 2.0).unwrap_or(0);
        assert!(
            !t.trim(b, Edge::Start, 8.0),
            "no offset: the start cannot extend"
        );
        assert!(t.set_source_offset(b, 3.0));
        assert!(!t.set_source_offset(b, 3.0), "unchanged");
        assert!(!t.set_source_offset(b, f64::NAN) && !t.set_source_offset(99, 1.0));
        assert!(t.trim(b, Edge::Start, 8.0));
        let c = t.clips()[1];
        assert_eq!((c.start, c.len, c.source_offset), (8.0, 4.0, 1.0));
        assert!(t.trim(b, Edge::Start, 0.0));
        let c = t.clips()[1];
        assert_eq!(
            (c.start, c.len, c.source_offset),
            (7.0, 5.0, 0.0),
            "stops at the media start"
        );
        // A negative offset clamps to 0; a long offset stops at time 0 (and at neighbours).
        assert!(!t.set_source_offset(a, -4.0) && t.clips()[0].source_offset == 0.0);
        assert!(t.remove(a).is_some());
        assert!(t.set_source_offset(b, 20.0));
        assert!(t.trim(b, Edge::Start, -5.0));
        let c = t.clips()[0];
        assert_eq!((c.start, c.len, c.source_offset), (0.0, 12.0, 13.0));
        let d = t.insert_span(20.0, 1.0, -2.0).unwrap_or(0);
        assert_eq!(t.clip(d).map(|c| c.source_offset), Some(0.0));
        // A clip the host placed before 0 is neither pulled forward nor extended further.
        let mut early = Track::default();
        let e = early.insert_span(-2.0, 4.0, 1.0).unwrap_or(0);
        assert!(!early.trim(e, Edge::Start, -10.0));
        assert!(early.trim(e, Edge::Start, -1.0));
        assert_eq!(early.clips()[0].start, -1.0);
        assert!(t.is_valid() && early.is_valid());
    }

    #[test]
    fn trims_respect_neighbours_min_length_and_source() {
        let mut t = Track::default();
        let a = t.insert(0.0, 2.0).unwrap_or(0);
        let b = t.insert(4.0, 4.0).unwrap_or(0);
        assert!(t.trim(b, Edge::Start, 5.0));
        let c = &t.clips()[1];
        assert_eq!(
            (c.start, c.len, c.source_offset),
            (5.0, 3.0, 1.0),
            "content stays in place"
        );
        assert!(t.trim(b, Edge::Start, 0.0));
        assert_eq!(
            t.clips()[1].start,
            4.0,
            "cannot extend before the source start"
        );
        assert!(t.trim(b, Edge::End, 100.0));
        assert_eq!(
            t.clips()[1].end(),
            100.0,
            "the last clip's end extends past its content: length is host data"
        );
        assert!(t.trim(a, Edge::End, 100.0));
        assert_eq!(t.clips()[0].end(), 4.0, "end trim stops at the next clip");
        t.trim(a, Edge::End, -50.0);
        assert!((t.clips()[0].len - MIN_LEN).abs() < 1e-9);
        assert!(t.is_valid());
    }

    #[test]
    fn split_preserves_content_mapping() {
        let mut t = Track::default();
        let a = t.insert(1.0, 4.0).unwrap_or(0);
        let r = t.split(a, 3.0);
        assert!(r.is_some());
        assert_eq!(t.clips().len(), 2);
        assert_eq!(
            (
                t.clips()[1].start,
                t.clips()[1].len,
                t.clips()[1].source_offset
            ),
            (3.0, 2.0, 2.0)
        );
        assert!(t.split(a, 1.0).is_none(), "at the edge: no split");
        assert!(t.is_valid());
    }
}
