//! Questions about a trace, answered by pure functions. All times are nanoseconds.

use std::collections::HashMap;

use trace_format::{StringId, ThreadId};

use crate::{Frame, FrameSeries, Thread, TimeRange, Trace, Zone};

/// Summary of a list of durations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DurationStats {
    /// How many there are.
    pub count: usize,
    /// The shortest.
    pub min: u64,
    /// The longest.
    pub max: u64,
    /// The average, rounded down.
    pub mean: u64,
    /// Half of the durations are at most this long.
    pub p50: u64,
    /// 95 of 100 durations are at most this long.
    pub p95: u64,
    /// 99 of 100 durations are at most this long.
    pub p99: u64,
}

impl DurationStats {
    /// Summarises the durations, or returns `None` if there are none.
    pub fn new(mut durations: Vec<u64>) -> Option<Self> {
        durations.sort_unstable();
        let (&min, &max) = (durations.first()?, durations.last()?);
        let sum: u128 = durations.iter().map(|&d| u128::from(d)).sum();
        // "Nearest rank": always one of the real durations, never a value in between.
        let percentile = |percent: usize| {
            let rank = (durations.len() * percent).div_ceil(100);
            durations[rank.saturating_sub(1)]
        };
        Some(Self {
            count: durations.len(),
            min,
            max,
            mean: (sum / durations.len() as u128) as u64,
            p50: percentile(50),
            p95: percentile(95),
            p99: percentile(99),
        })
    }
}

/// Summary of the frame times of a series, or `None` if it has no complete frame.
pub fn frame_stats(series: &FrameSeries) -> Option<DurationStats> {
    DurationStats::new(
        series
            .frames()
            .map(|frame| frame.range.duration())
            .collect(),
    )
}

/// The longest frame of a series; the first of them if several are equal.
pub fn longest_frame(series: &FrameSeries) -> Option<Frame> {
    series
        .frames()
        .min_by_key(|frame| std::cmp::Reverse(frame.range.duration()))
}

/// The frame whose duration is closest to `duration`, for example to find a typical frame.
pub fn frame_closest_to(series: &FrameSeries, duration: u64) -> Option<Frame> {
    series
        .frames()
        .min_by_key(|frame| frame.range.duration().abs_diff(duration))
}

/// How much time all zones with the same name took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Consumer {
    /// The name, as a [`group`](crate::Name::group).
    pub name: StringId,
    /// How many zones there were.
    pub count: u64,
    /// Time in these zones, including the zones inside them. A zone inside another one with the
    /// same name does not count twice.
    pub total: u64,
    /// Time in these zones without the zones inside them.
    pub self_time: u64,
}

/// Which names took the most time within `range`, sorted by self time, longest first.
///
/// Zones that stick out of the range count only with their part inside. `thread` limits the
/// answer to one thread; otherwise the times of all threads are added up.
pub fn top_consumers(trace: &Trace, range: TimeRange, thread: Option<ThreadId>) -> Vec<Consumer> {
    let mut consumers = HashMap::new();
    for candidate in &trace.threads {
        if thread.is_none_or(|id| id == candidate.id) {
            add_consumers(trace, candidate, range, &mut consumers);
        }
    }
    let mut consumers: Vec<_> = consumers.into_values().collect();
    consumers.sort_by(|a, b| {
        let by_time = b.self_time.cmp(&a.self_time);
        by_time.then_with(|| trace.name(a.name).text.cmp(&trace.name(b.name).text))
    });
    consumers
}

fn add_consumers(
    trace: &Trace,
    thread: &Thread,
    range: TimeRange,
    consumers: &mut HashMap<StringId, Consumer>,
) {
    /// A zone around the current one.
    struct Outer {
        name: StringId,
        depth: u32,
    }
    let mut outer: Vec<Outer> = Vec::new();
    // How many of the outer zones have this name.
    let mut open: HashMap<StringId, u32> = HashMap::new();

    let begun = thread.zones.partition_point(|zone| zone.start < range.end);
    for zone in thread.zones.iter().take(begun) {
        let Some(duration) = duration_within(zone, range) else {
            continue;
        };
        while let Some(last) = outer.pop_if(|last| last.depth >= zone.depth) {
            open.entry(last.name).and_modify(|count| *count -= 1);
        }
        let parent = outer.last().and_then(|last| consumers.get_mut(&last.name));
        if let Some(parent) = parent {
            parent.self_time = parent.self_time.saturating_sub(duration);
        }

        let name = trace.name(zone.name).group;
        let same_name_outside = open.entry(name).or_default();
        let consumer = consumers.entry(name).or_insert(Consumer {
            name,
            count: 0,
            total: 0,
            self_time: 0,
        });
        consumer.count += 1;
        consumer.self_time = consumer.self_time.saturating_add(duration);
        if *same_name_outside == 0 {
            consumer.total = consumer.total.saturating_add(duration);
        }
        *same_name_outside += 1;
        outer.push(Outer {
            name,
            depth: zone.depth,
        });
    }
}

/// The part of a zone inside `range`, or `None` if it lies outside.
pub(crate) fn duration_within(zone: &Zone, range: TimeRange) -> Option<u64> {
    let begins_inside = zone.start >= range.start && zone.start < range.end;
    let reaches_in = zone.start < range.start && zone.end > range.start;
    (begins_inside || reaches_in)
        .then(|| zone.end.min(range.end).since(zone.start.max(range.start)))
}

/// How the time of one name differs between two frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Difference {
    /// The name, as a [`group`](crate::Name::group).
    pub name: StringId,
    /// Self time in the first frame.
    pub first: u64,
    /// Self time in the second frame.
    pub second: u64,
}

/// Compares the self times of two ranges, usually frames. The largest difference comes first.
pub fn compare(
    trace: &Trace,
    first: TimeRange,
    second: TimeRange,
    thread: Option<ThreadId>,
) -> Vec<Difference> {
    let mut differences: HashMap<StringId, Difference> = HashMap::new();
    let empty = |name| Difference {
        name,
        first: 0,
        second: 0,
    };
    for consumer in top_consumers(trace, first, thread) {
        let name = consumer.name;
        differences.entry(name).or_insert(empty(name)).first = consumer.self_time;
    }
    for consumer in top_consumers(trace, second, thread) {
        let name = consumer.name;
        differences.entry(name).or_insert(empty(name)).second = consumer.self_time;
    }
    let mut differences: Vec<_> = differences.into_values().collect();
    differences.sort_by(|a, b| {
        let by_size = b.first.abs_diff(b.second).cmp(&a.first.abs_diff(a.second));
        by_size.then_with(|| trace.name(a.name).text.cmp(&trace.name(b.name).text))
    });
    differences
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TraceBuilder;
    use trace_format::{Chunk, Ending, Event, EventBlock, EventKind, Timestamp};

    const A: StringId = StringId(0);
    const B: StringId = StringId(1);
    const C: StringId = StringId(2);

    /// Builds one thread from (time, zone begin or end).
    fn trace(threads: &[&[(u64, Option<StringId>)]]) -> Trace {
        let mut builder = TraceBuilder::default();
        for (id, events) in threads.iter().enumerate() {
            let events = events.iter().map(|&(time, begin)| Event {
                time: Timestamp(time),
                kind: begin.map_or(EventKind::ZoneEnd, |name| EventKind::ZoneBegin { name }),
            });
            let block = EventBlock {
                thread: ThreadId(id as u32),
                dropped: 0,
                events: events.collect(),
            };
            builder.add(Chunk::Events(block)).unwrap();
        }
        let strings = [(A, "A"), (B, "B"), (C, "C")].map(|(id, text)| trace_format::StringDef {
            id,
            text: text.into(),
            color: None,
        });
        builder.add(Chunk::Strings(strings.into())).unwrap();
        builder.finish(Ending::Clean)
    }

    fn range(start: u64, end: u64) -> TimeRange {
        TimeRange {
            start: Timestamp(start),
            end: Timestamp(end),
        }
    }

    fn consumer(name: StringId, count: u64, total: u64, self_time: u64) -> Consumer {
        Consumer {
            name,
            count,
            total,
            self_time,
        }
    }

    fn series(marks: &[u64]) -> FrameSeries {
        FrameSeries {
            name: A,
            thread: ThreadId(0),
            marks: marks.iter().copied().map(Timestamp).collect(),
        }
    }

    #[test]
    fn percentiles_use_the_nearest_rank() {
        let stats = DurationStats::new((1..=200).rev().collect()).unwrap();
        let expected = DurationStats {
            count: 200,
            min: 1,
            max: 200,
            mean: 100,
            p50: 100,
            p95: 190,
            p99: 198,
        };
        assert_eq!(stats, expected);
        let one = DurationStats::new(vec![7]).unwrap();
        assert_eq!((one.min, one.p50, one.p99, one.max), (7, 7, 7, 7));
        assert_eq!(DurationStats::new(vec![]), None);
        // The sum does not overflow.
        assert_eq!(
            DurationStats::new(vec![u64::MAX; 3]).unwrap().mean,
            u64::MAX
        );
    }

    #[test]
    fn frames_are_found_by_duration() {
        let frames = series(&[0, 10, 40, 50, 80, 92]);
        assert_eq!(frame_stats(&frames).unwrap().max, 30);
        assert_eq!(longest_frame(&frames).unwrap().id.0, 1);
        assert_eq!(frame_closest_to(&frames, 13).unwrap().id.0, 4);
        for too_short in [series(&[]), series(&[5])] {
            assert_eq!(frame_stats(&too_short), None);
            assert_eq!(longest_frame(&too_short), None);
        }
    }

    #[test]
    fn self_time_excludes_inner_zones() {
        // A 0..100 contains B 10..40, which contains C 20..30; then B 50..60.
        let trace = trace(&[&[
            (0, Some(A)),
            (10, Some(B)),
            (20, Some(C)),
            (30, None),
            (40, None),
            (50, Some(B)),
            (60, None),
            (100, None),
        ]]);
        assert_eq!(
            top_consumers(&trace, trace.range(), None),
            [
                consumer(A, 1, 100, 60),
                consumer(B, 2, 40, 30),
                consumer(C, 1, 10, 10)
            ]
        );
        // Only 25..55: A 30, B 15 + 5, C 5.
        assert_eq!(
            top_consumers(&trace, range(25, 55), None),
            [
                consumer(B, 2, 20, 15),
                consumer(A, 1, 30, 10),
                consumer(C, 1, 5, 5)
            ]
        );
    }

    #[test]
    fn recursion_does_not_count_twice() {
        let trace = trace(&[&[
            (0, Some(A)),
            (10, Some(B)),
            (20, Some(A)),
            (50, None),
            (60, None),
            (100, None),
            (100, Some(A)),
            (110, None),
        ]]);
        assert_eq!(
            top_consumers(&trace, trace.range(), None),
            [consumer(A, 3, 110, 90), consumer(B, 1, 50, 20)]
        );
    }

    #[test]
    fn threads_are_added_up_or_chosen() {
        let trace = trace(&[
            &[(0, Some(A)), (10, None)],
            &[(5, Some(A)), (8, None), (9, Some(B)), (10, None)],
        ]);
        assert_eq!(
            top_consumers(&trace, trace.range(), None),
            [consumer(A, 2, 13, 13), consumer(B, 1, 1, 1)]
        );
        assert_eq!(
            top_consumers(&trace, trace.range(), Some(ThreadId(0))),
            [consumer(A, 1, 10, 10)]
        );
    }

    #[test]
    fn absurd_times_do_not_overflow() {
        let zone: &[_] = &[(0, Some(A)), (u64::MAX, None)];
        let trace = trace(&[zone, zone]);
        assert_eq!(
            top_consumers(&trace, trace.range(), None),
            [consumer(A, 2, u64::MAX, u64::MAX)]
        );
    }

    #[test]
    fn zones_at_the_edges_belong_to_one_range_only() {
        // A ends where the range starts, B has no length, C starts where the range ends.
        let trace = trace(&[&[
            (0, Some(A)),
            (10, None),
            (10, Some(B)),
            (10, None),
            (20, Some(C)),
            (30, None),
        ]]);
        assert_eq!(
            top_consumers(&trace, range(10, 20), None),
            [consumer(B, 1, 0, 0)]
        );
    }

    #[test]
    fn comparison_shows_the_largest_difference_first() {
        let trace = trace(&[&[
            (0, Some(A)),
            (10, None),
            (10, Some(B)),
            (15, None),
            (100, Some(A)),
            (112, None),
            (112, Some(C)),
            (150, None),
        ]]);
        let difference = |name, first, second| Difference {
            name,
            first,
            second,
        };
        assert_eq!(
            compare(&trace, range(0, 100), range(100, 200), None),
            [
                difference(C, 0, 38),
                difference(B, 5, 0),
                difference(A, 10, 12)
            ]
        );
    }
}
