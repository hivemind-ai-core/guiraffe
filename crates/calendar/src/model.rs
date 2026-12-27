use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
};

use guiraffe_core::ColorName;
use jiff::{
    SignedDuration, Timestamp,
    civil::{Date, DateTime, Time},
    tz::{AmbiguousOffset, TimeZone},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct EventId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SourceId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarSource {
    pub id: SourceId,
    pub name: Arc<str>,
    pub color: ColorName,
    pub visible: bool,
}

impl CalendarSource {
    pub fn new(id: SourceId, name: impl Into<Arc<str>>, color: ColorName) -> Self {
        Self {
            id,
            name: name.into(),
            color,
            visible: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ItemTime {
    Timed { start: Timestamp, end: Timestamp },
    AllDay { start: Date, end_exclusive: Date },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalendarItem {
    pub id: EventId,
    pub source: SourceId,
    pub title: Arc<str>,
    pub time: ItemTime,
    pub color: Option<ColorName>,
    pub locked: bool,
    pub icon: Option<Arc<str>>,
}

impl CalendarItem {
    pub fn timed(
        id: EventId,
        source: SourceId,
        title: impl Into<Arc<str>>,
        start: Timestamp,
        end: Timestamp,
    ) -> Result<Self, CalendarError> {
        let time = ItemTime::Timed { start, end };
        validate_time(&time)?;
        Ok(Self {
            id,
            source,
            title: title.into(),
            time,
            color: None,
            locked: false,
            icon: None,
        })
    }

    pub fn all_day(
        id: EventId,
        source: SourceId,
        title: impl Into<Arc<str>>,
        start: Date,
        end_exclusive: Date,
    ) -> Result<Self, CalendarError> {
        let time = ItemTime::AllDay {
            start,
            end_exclusive,
        };
        validate_time(&time)?;
        Ok(Self {
            id,
            source,
            title: title.into(),
            time,
            color: None,
            locked: false,
            icon: None,
        })
    }

    pub const fn color(mut self, color: ColorName) -> Self {
        self.color = Some(color);
        self
    }

    pub const fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    pub fn icon(mut self, icon: impl Into<Arc<str>>) -> Self {
        self.icon = Some(icon.into());
        self
    }
}

fn validate_time(time: &ItemTime) -> Result<(), CalendarError> {
    let invalid = match time {
        ItemTime::Timed { start, end } => end <= start,
        ItemTime::AllDay {
            start,
            end_exclusive,
        } => end_exclusive <= start,
    };
    if invalid {
        Err(CalendarError::InvalidRange)
    } else {
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CalendarError {
    InvalidRange,
    DuplicateEvent(EventId),
    DuplicateSource(SourceId),
    MissingSource(SourceId),
}

impl fmt::Display for CalendarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidRange => f.write_str("calendar interval must end after it starts"),
            Self::DuplicateEvent(id) => write!(f, "duplicate calendar event id {}", id.0),
            Self::DuplicateSource(id) => write!(f, "duplicate calendar source id {}", id.0),
            Self::MissingSource(id) => {
                write!(f, "calendar event refers to missing source {}", id.0)
            }
        }
    }
}

impl std::error::Error for CalendarError {}

/// The instant `local` stands for in `zone`: the earlier one when a fold repeats it, `None`
/// when a gap skips it.
pub(crate) fn local_timestamp(zone: &TimeZone, local: DateTime) -> Option<Timestamp> {
    let ambiguous = zone.to_ambiguous_timestamp(local);
    match ambiguous.offset() {
        AmbiguousOffset::Gap { .. } => None,
        _ => ambiguous.earlier().ok(),
    }
}

#[derive(Clone, Debug, Default)]
pub struct CalendarModel {
    items: Arc<[Arc<CalendarItem>]>,
    sources: Arc<[CalendarSource]>,
    revision: u64,
}

impl CalendarModel {
    pub fn new(
        items: impl IntoIterator<Item = Arc<CalendarItem>>,
        sources: impl IntoIterator<Item = CalendarSource>,
    ) -> Result<Self, CalendarError> {
        let items: Arc<[Arc<CalendarItem>]> = items.into_iter().collect();
        let sources: Arc<[CalendarSource]> = sources.into_iter().collect();
        validate_model(&items, &sources)?;
        Ok(Self {
            items,
            sources,
            revision: 0,
        })
    }

    pub fn sources(&self) -> &[CalendarSource] {
        &self.sources
    }

    pub fn items(&self) -> &[Arc<CalendarItem>] {
        &self.items
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub fn source(&self, id: SourceId) -> Option<&CalendarSource> {
        self.sources.iter().find(|source| source.id == id)
    }

    pub fn item(&self, id: EventId) -> Option<&Arc<CalendarItem>> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn set_items(
        &mut self,
        items: impl IntoIterator<Item = Arc<CalendarItem>>,
    ) -> Result<u64, CalendarError> {
        let items: Arc<[Arc<CalendarItem>]> = items.into_iter().collect();
        validate_model(&items, &self.sources)?;
        self.items = items;
        self.revision = self.revision.wrapping_add(1);
        Ok(self.revision)
    }

    pub fn set_source_visible(&mut self, id: SourceId, visible: bool) -> Option<u64> {
        let index = self.sources.iter().position(|source| source.id == id)?;
        if self.sources.get(index)?.visible == visible {
            return Some(self.revision);
        }
        let mut sources = self.sources.to_vec();
        sources.get_mut(index)?.visible = visible;
        self.sources = sources.into();
        self.revision = self.revision.wrapping_add(1);
        Some(self.revision)
    }

    pub fn index(&self, zone: TimeZone) -> CalendarIndex {
        CalendarIndex::new(self, zone)
    }
}

fn validate_model(
    items: &[Arc<CalendarItem>],
    sources: &[CalendarSource],
) -> Result<(), CalendarError> {
    let mut event_ids = BTreeSet::new();
    let mut source_ids = BTreeSet::new();
    for source in sources {
        if !source_ids.insert(source.id) {
            return Err(CalendarError::DuplicateSource(source.id));
        }
    }
    for item in items {
        validate_time(&item.time)?;
        if !event_ids.insert(item.id) {
            return Err(CalendarError::DuplicateEvent(item.id));
        }
        if !source_ids.contains(&item.source) {
            return Err(CalendarError::MissingSource(item.source));
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct CalendarIndex {
    by_day: Arc<BTreeMap<Date, Vec<Arc<CalendarItem>>>>,
    revision: u64,
    zone: TimeZone,
}

impl Default for CalendarIndex {
    fn default() -> Self {
        Self {
            by_day: Arc::default(),
            revision: 0,
            zone: TimeZone::UTC,
        }
    }
}

impl CalendarIndex {
    fn new(model: &CalendarModel, zone: TimeZone) -> Self {
        let mut by_day = BTreeMap::<Date, Vec<Arc<CalendarItem>>>::new();
        for item in model
            .items
            .iter()
            .filter(|item| visible_source(model, item.source))
        {
            match &item.time {
                ItemTime::AllDay {
                    start,
                    end_exclusive,
                } => {
                    insert_days(&mut by_day, item, *start, *end_exclusive);
                }
                ItemTime::Timed { start, end } => {
                    let local_start = zone.to_datetime(*start);
                    let local_end = zone.to_datetime(*end);
                    let mut end_date = local_end.date();
                    if local_end.time() == Time::MIN {
                        end_date = end_date.yesterday().unwrap_or(end_date);
                    }
                    if let Ok(next) = end_date.tomorrow() {
                        insert_days(&mut by_day, item, local_start.date(), next);
                    }
                }
            }
        }
        for items in by_day.values_mut() {
            items.sort_by(|left, right| item_order(left, right));
        }
        Self {
            by_day: Arc::new(by_day),
            revision: model.revision,
            zone,
        }
    }

    pub fn day(&self, date: Date) -> &[Arc<CalendarItem>] {
        self.by_day.get(&date).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn count(&self, date: Date) -> usize {
        self.day(date).len()
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub const fn zone(&self) -> &TimeZone {
        &self.zone
    }
}

fn visible_source(model: &CalendarModel, id: SourceId) -> bool {
    model.source(id).is_some_and(|source| source.visible)
}

fn insert_days(
    by_day: &mut BTreeMap<Date, Vec<Arc<CalendarItem>>>,
    item: &Arc<CalendarItem>,
    start: Date,
    end_exclusive: Date,
) {
    let mut date = start;
    while date < end_exclusive {
        by_day.entry(date).or_default().push(Arc::clone(item));
        let Ok(next) = date.tomorrow() else { break };
        date = next;
    }
}

fn item_order(left: &CalendarItem, right: &CalendarItem) -> std::cmp::Ordering {
    let key = |item: &CalendarItem| match &item.time {
        ItemTime::AllDay { .. } => (0, Timestamp::UNIX_EPOCH, SignedDuration::ZERO, item.id),
        ItemTime::Timed { start, end } => (1, *start, start.duration_since(*end), item.id),
    };
    key(left).cmp(&key(right))
}

pub fn seconds_in_display_day(
    item: &CalendarItem,
    date: Date,
    zone: &TimeZone,
) -> Option<(i32, i32)> {
    time_seconds_in_display_day(&item.time, date, zone)
}

pub fn time_seconds_in_display_day(
    time: &ItemTime,
    date: Date,
    zone: &TimeZone,
) -> Option<(i32, i32)> {
    let ItemTime::Timed { start, end } = time else {
        return None;
    };
    let local_start = zone.to_datetime(*start);
    let local_end = zone.to_datetime(*end);
    if local_start.date() > date
        || local_end.date() < date
        || (local_end.date() == date && local_end.time() == Time::MIN)
    {
        return None;
    }
    let start_second = if local_start.date() < date {
        0
    } else {
        second_of_day(local_start.time())
    };
    let end_second = if local_end.date() > date {
        86_400
    } else {
        second_of_day(local_end.time())
    };
    Some((
        start_second.max(0),
        end_second.max(start_second + 1).min(86_400),
    ))
}

fn second_of_day(time: Time) -> i32 {
    i32::from(time.hour()) * 3600 + i32::from(time.minute()) * 60 + i32::from(time.second())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::{ToSpan, civil::date};

    fn source(id: u64) -> CalendarSource {
        CalendarSource::new(SourceId(id), "Work", ColorName::Blue)
    }

    fn at(utc: DateTime) -> Timestamp {
        TimeZone::UTC.to_timestamp(utc).unwrap_or_default()
    }

    fn zone(name: &str) -> TimeZone {
        TimeZone::get(name).unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn duplicate_and_missing_identities_are_rejected() {
        let item = Arc::new(
            CalendarItem::all_day(
                EventId(1),
                SourceId(1),
                "A",
                date(2026, 11, 21),
                date(2026, 11, 22),
            )
            .unwrap_or_else(|error| panic!("{error}")),
        );
        assert!(matches!(
            CalendarModel::new([item.clone(), item], [source(1)]),
            Err(CalendarError::DuplicateEvent(_))
        ));
        let other = Arc::new(
            CalendarItem::all_day(
                EventId(2),
                SourceId(9),
                "B",
                date(2026, 11, 21),
                date(2026, 11, 22),
            )
            .unwrap_or_else(|error| panic!("{error}")),
        );
        assert!(matches!(
            CalendarModel::new([other], [source(1)]),
            Err(CalendarError::MissingSource(SourceId(9)))
        ));
    }

    #[test]
    fn source_visibility_filters_lookup_and_counts() -> Result<(), CalendarError> {
        let (date, end) = (date(2026, 11, 21), date(2026, 11, 22));
        let one = Arc::new(CalendarItem::all_day(
            EventId(1),
            SourceId(1),
            "One",
            date,
            end,
        )?);
        let two = Arc::new(CalendarItem::all_day(
            EventId(2),
            SourceId(2),
            "Two",
            date,
            end,
        )?);
        let mut model = CalendarModel::new([one, two], [source(1), source(2)])?;
        assert_eq!(model.index(TimeZone::UTC).count(date), 2);
        model.set_source_visible(SourceId(1), false);
        let index = model.index(TimeZone::UTC);
        assert_eq!(index.count(date), 1);
        assert_eq!(index.day(date)[0].id, EventId(2));
        Ok(())
    }

    #[test]
    fn timed_items_cross_local_midnight_without_touching_exclusive_end() -> Result<(), CalendarError>
    {
        let first = date(2026, 11, 21);
        let next = date(2026, 11, 22);
        let (start, end) = (
            at(date(2026, 11, 22).at(4, 30, 0, 0)),
            at(date(2026, 11, 23).at(5, 0, 0, 0)),
        );
        let item = Arc::new(CalendarItem::timed(
            EventId(1),
            SourceId(1),
            "Late",
            start,
            end,
        )?);
        let model = CalendarModel::new([item], [source(1)])?;
        let index = model.index(zone("America/New_York"));
        assert_eq!(index.count(first), 1);
        assert_eq!(index.count(next), 1);
        Ok(())
    }

    #[test]
    fn a_gap_has_no_instant_and_a_fold_takes_the_earlier() {
        let zone = zone("America/New_York");
        assert_eq!(
            local_timestamp(&zone, date(2026, 3, 8).at(2, 30, 0, 0)),
            None
        );
        // Both edges of the skipped hour exist: 02:00 EST is 03:00 EDT.
        assert_eq!(
            local_timestamp(&zone, date(2026, 3, 8).at(1, 59, 0, 0)),
            Some(at(date(2026, 3, 8).at(6, 59, 0, 0)))
        );
        assert_eq!(
            local_timestamp(&zone, date(2026, 3, 8).at(3, 0, 0, 0)),
            Some(at(date(2026, 3, 8).at(7, 0, 0, 0)))
        );
        // 01:30 happens in EDT (05:30Z), then again in EST (06:30Z).
        assert_eq!(
            local_timestamp(&zone, date(2026, 11, 1).at(1, 30, 0, 0)),
            Some(at(date(2026, 11, 1).at(5, 30, 0, 0)))
        );
        assert_eq!(
            local_timestamp(&zone, date(2026, 11, 1).at(2, 0, 0, 0)),
            Some(at(date(2026, 11, 1).at(7, 0, 0, 0)))
        );
    }

    #[test]
    fn display_days_use_wall_clock_seconds_across_gaps_and_folds() {
        let zone = zone("America/New_York");
        let seconds = |day: Date, start: DateTime, end: DateTime| {
            let time = ItemTime::Timed {
                start: at(start),
                end: at(end),
            };
            time_seconds_in_display_day(&time, day, &zone)
        };
        // 01:30 EST to 03:30 EDT lasts one hour and spans the skipped one.
        let gap = date(2026, 3, 8);
        assert_eq!(
            seconds(gap, gap.at(6, 30, 0, 0), gap.at(7, 30, 0, 0)),
            Some((5_400, 12_600))
        );
        // Both 01:30s of the fold are drawn at the same wall-clock position.
        let fold = date(2026, 11, 1);
        for hour in [5, 6] {
            assert_eq!(
                seconds(fold, fold.at(hour, 30, 0, 0), fold.at(hour, 45, 0, 0)),
                Some((5_400, 6_300))
            );
        }
        // The second 01:15 ends before the first 01:45 on the clock: one second is kept.
        assert_eq!(
            seconds(fold, fold.at(5, 45, 0, 0), fold.at(6, 15, 0, 0)),
            Some((6_300, 6_301))
        );
    }

    proptest::proptest! {
        #[test]
        fn random_operations_match_a_naive_reference_model(
            operations in proptest::collection::vec(
                (0u8..4, 0u64..12, 0i64..40, 1i64..5, proptest::bool::ANY),
                1..50,
            ),
        ) {
            let base = date(2026, 11, 1);
            let mut naive = std::collections::BTreeMap::<u64, (i64, i64, u64)>::new();
            let mut hidden = std::collections::BTreeSet::<u64>::new();
            let mut model = CalendarModel::new([], [source(1), source(2)])
                .map_err(|error| proptest::test_runner::TestCaseError::fail(error.to_string()))?;
            for (kind, id, day, days, second) in operations {
                let source_id = if second { 2 } else { 1 };
                match kind {
                    0 | 1 => {
                        naive.insert(id, (day, days, source_id));
                    }
                    2 => {
                        naive.remove(&id);
                    }
                    _ => {
                        let visible = hidden.remove(&source_id);
                        if !visible {
                            hidden.insert(source_id);
                        }
                        model.set_source_visible(SourceId(source_id), visible);
                    }
                }
                let mut items = Vec::new();
                for (&id, &(day, days, source_id)) in &naive {
                    let item = CalendarItem::all_day(
                        EventId(id),
                        SourceId(source_id),
                        "item",
                        base + day.days(),
                        base + (day + days).days(),
                    )
                    .map_err(|error| proptest::test_runner::TestCaseError::fail(error.to_string()))?;
                    items.push(Arc::new(item));
                }
                model
                    .set_items(items)
                    .map_err(|error| proptest::test_runner::TestCaseError::fail(error.to_string()))?;
                let index = model.index(TimeZone::UTC);
                for day in 0..45 {
                    let expected: Vec<EventId> = naive
                        .iter()
                        .filter(|(_, (start, days, source_id))| {
                            *start <= day && day < start + days && !hidden.contains(source_id)
                        })
                        .map(|(id, _)| EventId(*id))
                        .collect();
                    let got: Vec<EventId> = index
                        .day(base + day.days())
                        .iter()
                        .map(|item| item.id)
                        .collect();
                    proptest::prop_assert_eq!(got, expected);
                }
            }
        }

        #[test]
        fn arbitrary_valid_events_never_leave_empty_bucket(day in 0i32..20_000) {
            let date = date(1970, 1, 1) + day.days();
            let end = date + 1.day();
            let item = Arc::new(CalendarItem::all_day(EventId(1), SourceId(1), "A", date, end).map_err(std::io::Error::other)?);
            let model = CalendarModel::new([item], [source(1)]).map_err(std::io::Error::other)?;
            proptest::prop_assert_eq!(model.index(TimeZone::UTC).count(date), 1);
        }
    }
}
