//! Fast answers for drawing a timeline: the work depends on the size of the screen, not on the
//! size of the trace.

use trace_format::{FrameId, Timestamp, ZoneId};

use crate::{Counter, Frame, FrameSeries, Sample, Thread, TimeRange, Zone};

/// Neighbours that are drawn together, by position: `first..first + count`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    first: usize,
    count: usize,
}

/// Goes through intervals that are sorted and do not overlap.
///
/// Intervals shorter than `min_ns` that begin in the same stretch of `min_ns` form one run. These
/// stretches have fixed positions, so the runs stay the same while the user moves the view.
struct Runs<F> {
    interval: F,
    len: usize,
    next: usize,
    end: Timestamp,
    min_ns: u64,
}

impl<F: Fn(usize) -> TimeRange> Runs<F> {
    fn new(interval: F, len: usize, range: TimeRange, min_ns: u64) -> Self {
        let min_ns = min_ns.max(1);
        // From the start of a stretch, so that its run is complete.
        let start = Timestamp(range.start.0 / min_ns * min_ns);
        let mut next = partition_point(0, len, |i| interval(i).end < start);
        // A short interval may reach in from the stretch before. Its run begins further left.
        if next < len && interval(next).start < start && interval(next).duration() < min_ns {
            let stretch = interval(next).start.0 / min_ns;
            next = partition_point(0, next, |i| interval(i).start.0 / min_ns < stretch);
        }
        Self {
            interval,
            len,
            next,
            end: range.end,
            min_ns,
        }
    }
}

impl<F: Fn(usize) -> TimeRange> Iterator for Runs<F> {
    type Item = Run;

    fn next(&mut self) -> Option<Run> {
        let first = self.next;
        if first >= self.len {
            return None;
        }
        let interval = (self.interval)(first);
        if interval.start >= self.end {
            return None;
        }
        let mut end = first + 1;
        if interval.duration() < self.min_ns {
            let stretch = interval.start.0 / self.min_ns;
            let in_stretch = |i| (self.interval)(i).start.0 / self.min_ns == stretch;
            end = partition_point(end, self.len, in_stretch);
            // Only the last one can be long, because it would cover all after it.
            if end - first > 1 && (self.interval)(end - 1).duration() >= self.min_ns {
                end -= 1;
            }
        }
        self.next = end;
        Some(Run {
            first,
            count: end - first,
        })
    }
}

/// The first position in `from..to` for which `before` is false.
///
/// Looks near `from` first, because the answer is usually close.
fn partition_point(from: usize, to: usize, before: impl Fn(usize) -> bool) -> usize {
    let (mut low, mut high, mut step) = (from, from, 1);
    while high < to && before(high) {
        low = high + 1;
        high = high.saturating_add(step).min(to);
        step *= 2;
    }
    while low < high {
        let middle = low + (high - low) / 2;
        if before(middle) {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    low
}

/// How many zones of a joined bar are compared to find a long one.
const COMPARED: usize = 16;

/// Something to draw in a lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    /// The zone, or a long one of several. (Only the first few are compared, to stay fast.)
    pub zone: ZoneId,
    /// How many zones this bar stands for; more than one if they are too short to tell apart.
    pub count: usize,
    /// From the start of the first zone to the end of the last one.
    pub range: TimeRange,
}

/// The zones of a thread, sorted by depth. Within a depth they never overlap.
#[derive(Clone, Debug)]
pub struct Lanes {
    /// Positions in `Thread::zones`, one depth after the other.
    order: Vec<u32>,
    /// Where each depth begins in `order`, and the end of the last one.
    offsets: Vec<usize>,
}

impl Lanes {
    /// Sorts the zones of `thread`.
    pub fn new(thread: &Thread) -> Self {
        Self::filtered(thread, |_| true)
    }

    /// Sorts only the zones of `thread` that are `wanted`.
    pub fn filtered(thread: &Thread, wanted: impl Fn(&Zone) -> bool) -> Self {
        let zones = || thread.zones.iter().filter(|zone| wanted(zone));
        let depths = zones().map(|zone| zone.depth as usize + 1);
        let depths = depths.max().unwrap_or(0);
        let mut offsets = vec![0; depths + 1];
        for zone in zones() {
            offsets[zone.depth as usize + 1] += 1;
        }
        for depth in 0..depths {
            offsets[depth + 1] += offsets[depth];
        }
        let mut next = offsets.clone();
        let mut order = vec![0; offsets[depths]];
        let all = thread.zones.iter().enumerate();
        for (index, zone) in all.filter(|(_, zone)| wanted(zone)) {
            let position = &mut next[zone.depth as usize];
            order[*position] = index as u32;
            *position += 1;
        }
        Self { order, offsets }
    }

    /// How many lanes there are: the deepest nesting of the thread.
    pub fn depths(&self) -> usize {
        self.offsets.len() - 1
    }

    /// The bars to draw for one depth within `range`. Zones shorter than `min_ns` are joined
    /// with their neighbours. `thread` must be the one that was sorted, or a longer
    /// version of it.
    pub fn bars<'a>(
        &'a self,
        thread: &'a Thread,
        depth: usize,
        range: TimeRange,
        min_ns: u64,
    ) -> impl Iterator<Item = Bar> + 'a {
        let lane = match (self.offsets.get(depth), self.offsets.get(depth + 1)) {
            (Some(&start), Some(&end)) => &self.order[start..end],
            _ => &[],
        };
        let interval = move |i: usize| {
            let zone = &thread.zones[lane[i] as usize];
            TimeRange {
                start: zone.start,
                end: zone.end,
            }
        };
        // The first of the longest zones.
        let representative = move |run: Run| {
            let candidates = run.first..run.first + run.count.min(COMPARED);
            let longest = candidates.rev().max_by_key(|&i| interval(i).duration());
            longest.unwrap_or(run.first)
        };
        Runs::new(interval, lane.len(), range, min_ns).map(move |run| Bar {
            zone: ZoneId {
                thread: thread.id,
                index: lane[representative(run)],
            },
            count: run.count,
            range: TimeRange {
                start: interval(run.first).start,
                end: interval(run.first + run.count - 1).end,
            },
        })
    }
}

/// One or several frames to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameBar {
    /// The frame, or the first one of several. Its range covers all of them.
    pub frame: Frame,
    /// How many frames this stands for.
    pub count: usize,
}

impl FrameSeries {
    /// The frame with this number.
    pub fn frame(&self, id: FrameId) -> Option<Frame> {
        let index = id.0 as usize;
        Some(Frame {
            id,
            range: TimeRange {
                start: *self.marks.get(index)?,
                end: *self.marks.get(index.checked_add(1)?)?,
            },
        })
    }

    /// The frame that is running at `time`.
    pub fn frame_at(&self, time: Timestamp) -> Option<Frame> {
        let index = self.marks.partition_point(|mark| *mark <= time);
        self.frame(FrameId(index.checked_sub(1)? as u32))
    }

    /// The frames to draw within `range`. Frames shorter than `min_ns` are joined.
    pub fn bars(&self, range: TimeRange, min_ns: u64) -> impl Iterator<Item = FrameBar> + '_ {
        let interval = |i: usize| TimeRange {
            start: self.marks[i],
            end: self.marks[i + 1],
        };
        let len = self.marks.len().saturating_sub(1);
        Runs::new(interval, len, range, min_ns).map(move |run| FrameBar {
            frame: Frame {
                id: FrameId(run.first as u32),
                range: TimeRange {
                    start: interval(run.first).start,
                    end: interval(run.first + run.count - 1).end,
                },
            },
            count: run.count,
        })
    }
}

/// How much of a frame a zone fills.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameShare {
    /// The frame in which the zone began.
    pub frame: Frame,
    /// From 0 to 1. Counts only the part of the zone inside the frame.
    pub share: f64,
}

/// How much of its frame in `series` the zone fills, or `None` if it began outside of all frames.
pub fn frame_share(series: &FrameSeries, zone: &Zone) -> Option<FrameShare> {
    let frame = series.frame_at(zone.start)?;
    let inside = zone.end.min(frame.range.end).since(zone.start);
    Some(FrameShare {
        frame,
        share: inside as f64 / frame.range.duration() as f64,
    })
}

/// The smallest and the largest of some values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Extremes {
    /// The smallest value.
    pub min: f64,
    /// The largest value.
    pub max: f64,
}

impl Extremes {
    /// `None` if no value is a normal number.
    fn of(values: impl Iterator<Item = f64>) -> Option<Self> {
        Self::join(values.map(|value| Self {
            min: value,
            max: value,
        }))
    }

    fn join(extremes: impl Iterator<Item = Self>) -> Option<Self> {
        extremes
            .filter(|e| e.min.is_finite() && e.max.is_finite())
            .reduce(|a, b| Self {
                min: a.min.min(b.min),
                max: a.max.max(b.max),
            })
    }
}

/// Finds the extremes of a counter quickly, even over millions of samples.
#[derive(Clone, Debug)]
pub struct CounterIndex {
    /// The extremes of every [`BLOCK`] samples.
    blocks: Vec<Option<Extremes>>,
    /// The extremes of all samples.
    pub overall: Option<Extremes>,
}

const BLOCK: usize = 64;

impl CounterIndex {
    /// Prepares the samples of `counter`.
    pub fn new(counter: &Counter) -> Self {
        let blocks: Vec<_> = counter
            .samples
            .chunks(BLOCK)
            .map(|samples| Extremes::of(samples.iter().map(|sample| sample.value)))
            .collect();
        let overall = Extremes::join(blocks.iter().copied().flatten());
        Self { blocks, overall }
    }

    /// The extremes of the counter within `range`, including the value it already had at the
    /// start. `counter` must be the one given to [`new`](Self::new).
    pub fn extremes(&self, counter: &Counter, range: TimeRange) -> Option<Extremes> {
        let samples = &counter.samples;
        let before = |time| move |sample: &Sample| sample.time <= time;
        let first = samples.partition_point(before(range.start));
        let first = first.saturating_sub(1);
        let end = first + samples[first..].partition_point(|sample| sample.time < range.end);

        let first_block = first.div_ceil(BLOCK);
        let end_block = end / BLOCK;
        let values = |from: usize, to: usize| {
            let samples = samples.get(from..to).unwrap_or_default();
            Extremes::of(samples.iter().map(|sample| sample.value))
        };
        if first_block >= end_block {
            return values(first, end);
        }
        let blocks = self.blocks[first_block..end_block].iter().copied();
        let edges = [
            values(first, first_block * BLOCK),
            values(end_block * BLOCK, end),
        ];
        Extremes::join(blocks.chain(edges).flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::{DemoConfig, write_demo};
    use crate::{Trace, load};
    use trace_format::{StringId, ThreadId};

    fn range(start: u64, end: u64) -> TimeRange {
        TimeRange {
            start: Timestamp(start),
            end: Timestamp(end),
        }
    }

    fn thread(zones: &[(u64, u64, u32)]) -> Thread {
        let zones = zones.iter().map(|&(start, end, depth)| Zone {
            name: StringId(0),
            start: Timestamp(start),
            end: Timestamp(end),
            parent: None,
            depth,
            unfinished: false,
        });
        Thread {
            id: ThreadId(3),
            name: String::new(),
            zones: zones.collect(),
            dropped: 0,
            stray_ends: 0,
        }
    }

    fn demo() -> Trace {
        let config = DemoConfig {
            seed: 1,
            frames: 100,
        };
        load(&write_demo(Vec::new(), config).unwrap()[..]).unwrap()
    }

    fn bars(thread: &Thread, depth: usize, range: TimeRange, min: u64) -> Vec<(u32, usize, u64)> {
        Lanes::new(thread)
            .bars(thread, depth, range, min)
            .map(|bar| (bar.zone.index, bar.count, bar.range.end.0))
            .collect()
    }

    #[test]
    fn short_neighbours_are_joined_and_long_zones_stay() {
        // Stretches of 10: three short ones, one of them of no length; then a long one that
        // begins in the same stretch; a short one alone.
        let thread = thread(&[
            (0, 100, 0),
            (0, 2, 1),
            (3, 3, 1),
            (4, 7, 1),
            (7, 40, 1),
            (41, 42, 1),
            (50, 51, 1),
            (52, 53, 1),
        ]);
        let all = range(0, 100);
        assert_eq!(bars(&thread, 0, all, 10), [(0, 1, 100)]);
        assert_eq!(
            bars(&thread, 1, all, 10),
            [(3, 3, 7), (4, 1, 40), (5, 1, 42), (6, 2, 53)]
        );
        assert_eq!(bars(&thread, 1, all, 0).len(), 7);
        assert_eq!(bars(&thread, 2, all, 10), []);
        // A long zone that began earlier is still there, one that begins at the end is not.
        assert_eq!(bars(&thread, 1, range(20, 41), 10), [(4, 1, 40)]);
    }

    #[test]
    fn no_visible_zone_is_forgotten() {
        let trace = demo();
        for thread in &trace.threads {
            let lanes = Lanes::new(thread);
            for (start, length) in [(0, 2_000_000_000), (500_000_000, 40_000_000), (7, 1_000)] {
                let view = range(start, start + length);
                for depth in 0..lanes.depths() {
                    for min in [0, 1_000, 300_000, 50_000_000] {
                        let bars: Vec<_> = lanes.bars(thread, depth, view, min).collect();
                        let drawn = |zone: &Zone| {
                            bars.iter().any(|bar| {
                                bar.range.start <= zone.start && zone.end <= bar.range.end
                            })
                        };
                        let visible = |zone: &&Zone| {
                            zone.depth as usize == depth
                                && zone.start < view.end
                                && zone.end >= view.start
                        };
                        assert!(thread.zones.iter().filter(visible).all(drawn));
                        assert!(bars.is_sorted_by(|a, b| a.range.end <= b.range.start));
                        if min == 0 {
                            assert!(bars.iter().all(|bar| bar.count == 1));
                        } else {
                            let stretches = length.div_ceil(min) + 1;
                            assert!(bars.len() as u64 <= 2 * stretches);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn joined_bars_stay_the_same_while_moving() {
        let trace = demo();
        let thread = &trace.threads[0];
        let lanes = Lanes::new(thread);
        let bars = |start| -> Vec<_> {
            let view = range(start, start + 100_000_000);
            lanes.bars(thread, 2, view, 500_000).collect()
        };
        let (a, b) = (bars(200_000_000), bars(212_345_678));
        let first = a.iter().position(|bar| *bar == b[0]).unwrap();
        assert_eq!(a[first..], b[..a.len() - first]);
    }

    #[test]
    fn a_joined_bar_reaching_in_from_the_left_is_complete() {
        let thread = thread(&[(1, 2, 0), (3, 4, 0), (8, 12, 0), (15, 16, 0)]);
        for start in [0, 9, 10, 11, 12] {
            let bars = bars(&thread, 0, range(start, 30), 10);
            assert_eq!(bars, [(2, 3, 12), (3, 1, 16)], "from {start}");
        }
    }

    #[test]
    fn frames_are_found_by_time_and_joined() {
        let series = FrameSeries {
            name: StringId(0),
            thread: ThreadId(0),
            marks: [10, 20, 22, 24, 40].map(Timestamp).into(),
        };
        let at = |time| series.frame_at(Timestamp(time)).map(|frame| frame.id.0);
        assert_eq!(
            [9, 10, 19, 20, 39, 40].map(at),
            [None, Some(0), Some(0), Some(1), Some(3), None]
        );
        let bars: Vec<_> = series
            .bars(range(0, 100), 10)
            .map(|bar| (bar.frame.id.0, bar.count, bar.frame.range))
            .collect();
        assert_eq!(
            bars,
            [
                (0, 1, range(10, 20)),
                (1, 2, range(20, 24)),
                (3, 1, range(24, 40))
            ]
        );
    }

    #[test]
    fn the_share_counts_only_the_part_inside_the_frame() {
        let series = FrameSeries {
            name: StringId(0),
            thread: ThreadId(0),
            marks: [0, 100, 200].map(Timestamp).into(),
        };
        let share = |start, end| {
            let thread = thread(&[(start, end, 0)]);
            frame_share(&series, &thread.zones[0]).map(|s| (s.frame.id.0, s.share))
        };
        assert_eq!(share(10, 35), Some((0, 0.25)));
        assert_eq!(share(150, 500), Some((1, 0.5)));
        assert_eq!(share(200, 210), None);
    }

    #[test]
    fn extremes_equal_a_full_search() {
        let values = (0..1_000u64).map(|i| match i % 97 {
            13 => f64::NAN,
            14 => f64::INFINITY,
            _ => ((i * 7_919) % 1_009) as f64,
        });
        let samples = values.enumerate().map(|(i, value)| Sample {
            time: Timestamp(i as u64 * 10),
            value,
        });
        let counter = Counter {
            name: StringId(0),
            samples: samples.collect(),
        };
        let index = CounterIndex::new(&counter);
        for (start, end) in [
            (0, 10_000),
            (5, 6),
            (130, 140),
            (333, 7_777),
            (9_990, 20_000),
        ] {
            let first = start / 10;
            let last = (end - 1) / 10;
            let expected = counter
                .samples
                .iter()
                .filter(|s| (first..=last).contains(&(s.time.0 / 10)))
                .map(|s| s.value);
            let result = index.extremes(&counter, range(start, end));
            assert_eq!(result, Extremes::of(expected), "{start}..{end}");
        }
        assert_eq!(index.extremes(&counter, range(130, 140)), None);
        let empty = Counter {
            name: StringId(0),
            samples: vec![],
        };
        let index = CounterIndex::new(&empty);
        assert_eq!(index.extremes(&empty, range(0, 10)), None);
    }
}
