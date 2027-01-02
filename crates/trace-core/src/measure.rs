//! Sums up a whole run of a program without keeping it, for measuring over days.
//!
//! Feed the chunks of one connection to [`Measure::add`]; [`Measure::summary`] tells at any time
//! what was measured so far. The memory depends on how many names, threads and series a program
//! has, not on how long it runs. Durations are counted in steps, so percentiles are up to 3 %
//! too high; averages, sums and the longest are exact.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

use trace_format::{Chunk, EventKind, Program, StringId, ThreadId, Timestamp};

/// How many zone names a summary lists.
pub const TOP_ZONES: usize = 10;
/// How many of the worst frames a series keeps.
pub const WORST_FRAMES: usize = 5;
/// How many zone names a worst frame lists.
const FRAME_ZONES: usize = 3;
/// How many threads with open zones a summary lists, and how many zones of each.
const OPEN_THREADS: usize = 20;
const OPEN_ZONES: usize = 8;
/// Zones deeper than this are not measured. No real program needs that many.
pub(crate) const MAX_DEPTH: usize = 1_000;
/// So many threads are kept apart. A program that starts new ones for days has more.
const MAX_THREADS: usize = 1_000;
/// Only after so many frames it is known what is usual. The start of a program is always slow.
const FRAMES_TO_KNOW: u64 = 100;
/// Nobody notices less work than this, in nanoseconds.
const LEAST_STUTTER: u64 = 2_000_000;
/// A program that draws only now and then still has to be quicker than this, in nanoseconds.
const LONGEST_PERIOD: u64 = 50_000_000;
/// Every doubling of the duration has this many steps, as a power of two.
const STEP_BITS: u32 = 5;
const STEPS: usize = 1 << STEP_BITS;

/// Durations, counted in steps.
#[derive(Clone, Debug, Default)]
struct Histogram {
    /// Grows up to the longest duration, at most to 1,920 steps.
    counts: Vec<u64>,
    count: u64,
    sum: u128,
    longest: u64,
}

/// The step that a duration belongs to. Short durations have one each.
fn step_of(duration: u64) -> usize {
    let doublings = duration.max(1).ilog2().saturating_sub(STEP_BITS);
    doublings as usize * STEPS + (duration >> doublings) as usize
}

/// The longest duration that belongs to a step.
fn end_of(step: usize) -> u64 {
    if step < 2 * STEPS {
        return step as u64;
    }
    let doublings = step / STEPS - 1;
    let start = (step - doublings * STEPS) as u64;
    (start << doublings) | ((1 << doublings) - 1)
}

impl Histogram {
    fn add(&mut self, duration: u64) {
        let step = step_of(duration);
        if self.counts.len() <= step {
            self.counts.resize(step + 1, 0);
        }
        self.counts[step] += 1;
        self.count += 1;
        self.sum += u128::from(duration);
        self.longest = self.longest.max(duration);
    }

    fn merge(&mut self, other: &Self) {
        if self.counts.len() < other.counts.len() {
            self.counts.resize(other.counts.len(), 0);
        }
        for (count, more) in self.counts.iter_mut().zip(&other.counts) {
            *count += more;
        }
        self.count += other.count;
        self.sum += other.sum;
        self.longest = self.longest.max(other.longest);
    }

    fn percentile(&self, percent: u64) -> u64 {
        let rank = (u128::from(self.count) * u128::from(percent)).div_ceil(100);
        let mut below = 0;
        for (step, count) in self.counts.iter().enumerate() {
            below += u128::from(*count);
            if below >= rank {
                return end_of(step).min(self.longest);
            }
        }
        self.longest
    }

    fn durations(&self) -> Durations {
        Durations {
            average: (self.sum / u128::from(self.count.max(1))) as u64,
            p95: self.percentile(95),
            p99: self.percentile(99),
            longest: self.longest,
        }
    }
}

/// How long something took, in nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Durations {
    /// The mean.
    pub average: u64,
    /// 95 of 100 are at most this long.
    pub p95: u64,
    /// 99 of 100 are at most this long.
    pub p99: u64,
    /// The longest.
    pub longest: u64,
}

/// One of the worst frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorstFrame {
    /// When it began, in nanoseconds since the first event.
    pub at: u64,
    /// How long it took, in nanoseconds.
    pub time: u64,
    /// The part of it that was spent in zones of its thread.
    pub work: u64,
    /// The names that needed the most time in it, without the zones inside them.
    pub zones: Vec<(String, u64)>,
}

/// All frames of one name on threads of one name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeriesSummary {
    /// The thread that marked them.
    pub thread: String,
    /// The name, such as "Frame" or "Audio block".
    pub series: String,
    /// How many there were.
    pub count: u64,
    /// From one mark to the next. A program that waits for the user has long ones.
    pub time: Durations,
    /// The part spent in zones of the thread, or `None` if it has no zones.
    pub work: Option<Durations>,
    /// Those with the most work, or the longest if there are no zones. The worst comes first.
    pub worst: Vec<WorstFrame>,
}

/// A frame with more work than there was time for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stutter {
    /// The thread that marked the frame.
    pub thread: String,
    /// The name of the frames.
    pub series: String,
    /// When the frame began.
    pub begin: Timestamp,
    /// When it ended.
    pub end: Timestamp,
    /// Time spent in zones of the thread, in nanoseconds.
    pub work: u64,
    /// More work than this is a stutter, in nanoseconds.
    pub limit: u64,
}

impl Stutter {
    /// 2 means that the frame had twice as much work as there was time for.
    pub fn times_too_long(&self) -> f64 {
        self.work as f64 / self.limit.max(1) as f64
    }
}

/// All zones of one name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneSummary {
    /// The name.
    pub name: String,
    /// Time without the zones inside it, in nanoseconds.
    pub own: u64,
    /// Time with the zones inside it. A zone inside one of the same name does not count again.
    pub total: u64,
    /// How many ended.
    pub count: u64,
    /// The longest one.
    pub longest: u64,
}

/// What was measured.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunSummary {
    /// The program, if it told.
    pub program: Option<Program>,
    /// From the first to the last event, in nanoseconds.
    pub length: u64,
    /// The series with the most frames come first.
    pub series: Vec<SeriesSummary>,
    /// The names with the most own time, at most [`TOP_ZONES`].
    pub zones: Vec<ZoneSummary>,
    /// What was going on at the last event, the step that began last first.
    pub open: Vec<OpenZones>,
    /// Events lost because a buffer was full.
    pub dropped: u64,
}

/// The zones of a thread that have begun and not ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenZones {
    /// The thread.
    pub thread: String,
    /// The names, outermost first. If there are too many, "…" stands for some in the middle.
    pub zones: Vec<String>,
}

#[derive(Default)]
struct Series {
    last: Option<Timestamp>,
    time: Histogram,
    work: Histogram,
    /// The work of the latest frames, the newest counting most.
    recent_work: u64,
    worst: Vec<Worst>,
    /// Own time of the zones since the last mark.
    zones: HashMap<StringId, u64>,
}

/// A frame that took too long.
struct Late {
    series: StringId,
    begin: Timestamp,
    end: Timestamp,
    work: u64,
    limit: u64,
}

#[derive(Clone)]
struct Worst {
    begin: Timestamp,
    time: u64,
    work: u64,
    zones: Vec<(StringId, u64)>,
}

/// Keeps only the worst, the worst first.
fn keep_worst(worst: &mut Vec<Worst>) {
    worst.sort_by_key(|frame| Reverse((frame.work, frame.time)));
    worst.truncate(WORST_FRAMES);
}

#[derive(Default)]
struct Thread {
    name: String,
    /// The zones that are open, outermost first.
    open: Vec<(StringId, Timestamp)>,
    /// How many open zones are too deep.
    deeper: u64,
    /// Up to here, the time has been given to zones.
    counted: Timestamp,
    /// The number of the last chunk with news of it.
    heard: u64,
    series: BTreeMap<StringId, Series>,
}

#[derive(Clone, Copy, Default)]
struct Zone {
    own: u64,
    total: u64,
    count: u64,
    longest: u64,
}

/// The sums of the threads of one name, by thread and series: time, work and the worst frames.
type SeriesSums = BTreeMap<(String, String), (Histogram, Histogram, Vec<Worst>)>;

/// Sums up the chunks of one connection.
#[derive(Default)]
pub struct Measure {
    program: Option<Program>,
    texts: HashMap<StringId, String>,
    threads: BTreeMap<ThreadId, Thread>,
    /// The threads that made room for others.
    earlier: SeriesSums,
    zones: HashMap<StringId, Zone>,
    /// How many chunks came.
    chunks: u64,
    first: Option<Timestamp>,
    latest: Timestamp,
    dropped: u64,
    /// The worst since somebody asked.
    stutter: Option<Stutter>,
}

impl Measure {
    /// Takes the next chunk.
    pub fn add(&mut self, chunk: Chunk) {
        self.chunks += 1;
        match chunk {
            Chunk::Program(program) => self.program = Some(program),
            Chunk::Strings(strings) => {
                let texts = strings.into_iter().map(|string| (string.id, string.text));
                self.texts.extend(texts);
            }
            Chunk::Threads(threads) => {
                for thread in threads {
                    let known = self.threads.entry(thread.id).or_default();
                    known.name = thread.name;
                    known.heard = self.chunks;
                }
                self.make_room();
            }
            Chunk::Events(block) => {
                self.dropped = self.dropped.saturating_add(block.dropped);
                let thread = self.threads.entry(block.thread).or_default();
                thread.heard = self.chunks;
                for event in &block.events {
                    let first = self.first.get_or_insert(event.time);
                    *first = (*first).min(event.time);
                    self.latest = self.latest.max(event.time);
                    let late = thread.add(event.time, event.kind, &mut self.zones);
                    let Some(late) = late else { continue };
                    let name = self.texts.get(&late.series);
                    let stutter = Stutter {
                        thread: thread.name_or(block.thread),
                        series: name.map_or_else(|| "?".to_owned(), Clone::clone),
                        begin: late.begin,
                        end: late.end,
                        work: late.work,
                        limit: late.limit,
                    };
                    let worst = self.stutter.as_ref().map_or(0.0, Stutter::times_too_long);
                    if stutter.times_too_long() > worst {
                        self.stutter = Some(stutter);
                    }
                }
                self.make_room();
            }
            Chunk::End(_) => {}
        }
    }

    /// Forgets the threads that have been silent for the longest time, but not what they did.
    fn make_room(&mut self) {
        while self.threads.len() > MAX_THREADS {
            let threads = self.threads.iter();
            let oldest = threads.min_by_key(|(id, thread)| (thread.heard, **id));
            let Some((id, thread)) = oldest
                .map(|(id, _)| *id)
                .and_then(|id| Some((id, self.threads.remove(&id)?)))
            else {
                return;
            };
            let mut earlier = std::mem::take(&mut self.earlier);
            self.sum_up(id, &thread, &mut earlier);
            // Names that are new every time would fill the memory.
            while earlier.len() > MAX_THREADS {
                earlier.pop_first();
            }
            self.earlier = earlier;
        }
    }

    /// Adds the series of a thread to those of the threads with the same name.
    fn sum_up(&self, id: ThreadId, thread: &Thread, sums: &mut SeriesSums) {
        for (name, one) in &thread.series {
            if one.time.count == 0 {
                continue;
            }
            let key = (thread.name_or(id), self.text(*name));
            let (time, work, worst) = sums.entry(key).or_default();
            time.merge(&one.time);
            work.merge(&one.work);
            worst.extend(one.worst.iter().cloned());
            keep_worst(worst);
        }
    }

    /// The worst stutter since the last call.
    pub fn take_stutter(&mut self) -> Option<Stutter> {
        self.stutter.take()
    }

    /// Whether anything was measured.
    pub fn is_empty(&self) -> bool {
        self.first.is_none()
    }

    /// Everything until now.
    pub fn summary(&self) -> RunSummary {
        let first = self.first.unwrap_or_default();
        // A thread that ends and starts again is the same one for the user.
        let mut series = self.earlier.clone();
        for (id, thread) in &self.threads {
            self.sum_up(*id, thread, &mut series);
        }
        let series = series
            .into_iter()
            .map(|((thread, series), (time, work, worst))| SeriesSummary {
                thread,
                series,
                count: time.count,
                time: time.durations(),
                work: (work.longest > 0).then(|| work.durations()),
                worst: worst
                    .into_iter()
                    .map(|frame| WorstFrame {
                        at: frame.begin.since(first),
                        time: frame.time,
                        work: frame.work,
                        zones: frame
                            .zones
                            .iter()
                            .map(|(name, own)| (self.text(*name), *own))
                            .collect(),
                    })
                    .collect(),
            });
        let mut series: Vec<_> = series.collect();
        series.sort_by_key(|one| Reverse(one.count));

        // The same text can have several ids, for example with different colours.
        let mut zones: BTreeMap<String, Zone> = BTreeMap::new();
        for (name, zone) in &self.zones {
            let sum = zones.entry(self.text(*name)).or_default();
            sum.own = sum.own.saturating_add(zone.own);
            sum.total = sum.total.saturating_add(zone.total);
            sum.count += zone.count;
            sum.longest = sum.longest.max(zone.longest);
        }
        let zones = zones.into_iter().map(|(name, zone)| ZoneSummary {
            name,
            own: zone.own,
            total: zone.total,
            count: zone.count,
            longest: zone.longest,
        });
        let mut zones: Vec<_> = zones.collect();
        zones.sort_by_key(|zone| Reverse(zone.own));
        zones.truncate(TOP_ZONES);

        let open = self.threads.iter().filter_map(|(id, thread)| {
            let (_, begin) = thread.open.last()?;
            Some((*begin, *id, thread))
        });
        let mut open: Vec<_> = open.collect();
        open.sort_by_key(|(begin, id, _)| (Reverse(*begin), *id));
        let open = open.into_iter().take(OPEN_THREADS);
        let open = open.map(|(_, id, thread)| {
            let mut zones: Vec<_> = thread
                .open
                .iter()
                .map(|(name, _)| self.text(*name))
                .collect();
            if zones.len() > OPEN_ZONES {
                // The innermost ones tell the most.
                zones.splice(1..=zones.len() - OPEN_ZONES, ["…".to_owned()]);
            }
            OpenZones {
                thread: thread.name_or(id),
                zones,
            }
        });

        RunSummary {
            program: self.program.clone(),
            length: self.latest.since(first),
            series,
            zones,
            open: open.collect(),
            dropped: self.dropped,
        }
    }

    fn text(&self, id: StringId) -> String {
        let text = self.texts.get(&id);
        text.map_or_else(|| "?".to_owned(), Clone::clone)
    }
}

impl Thread {
    fn name_or(&self, id: ThreadId) -> String {
        if self.name.is_empty() {
            format!("Thread {}", id.0)
        } else {
            self.name.clone()
        }
    }

    /// Returns the frame that ends here if it is a stutter.
    fn add(
        &mut self,
        time: Timestamp,
        kind: EventKind,
        zones: &mut HashMap<StringId, Zone>,
    ) -> Option<Late> {
        // The time since the last event belongs to the innermost zone. So a zone that goes on
        // over the end of a frame counts in both frames.
        if let Some((name, _)) = self.open.last() {
            let own = time.since(self.counted);
            let zone = zones.entry(*name).or_default();
            zone.own = zone.own.saturating_add(own);
            for series in self.series.values_mut() {
                *series.zones.entry(*name).or_default() += own;
            }
        }
        self.counted = self.counted.max(time);
        match kind {
            EventKind::ZoneBegin { .. } if self.open.len() >= MAX_DEPTH => self.deeper += 1,
            EventKind::ZoneBegin { name } => self.open.push((name, time)),
            EventKind::ZoneEnd if self.deeper > 0 => self.deeper -= 1,
            EventKind::ZoneEnd => {
                // An end without a begin belongs to a zone begun before this connection.
                if let Some((name, begin)) = self.open.pop() {
                    let duration = time.since(begin);
                    let zone = zones.entry(name).or_default();
                    zone.count += 1;
                    zone.longest = zone.longest.max(duration);
                    if !self.open.iter().any(|(outer, _)| *outer == name) {
                        zone.total = zone.total.saturating_add(duration);
                    }
                }
            }
            EventKind::FrameMark { name } => {
                let series = self.series.entry(name).or_default();
                let (begin, work, limit) = series.mark(time)?;
                return Some(Late {
                    series: name,
                    begin,
                    end: time,
                    work,
                    limit,
                });
            }
            EventKind::Counter { .. } => {}
        }
        None
    }
}

impl Series {
    /// More work than this is a stutter. `None` as long as nobody knows what is usual.
    fn limit(&self) -> Option<u64> {
        if self.time.count < FRAMES_TO_KNOW {
            return None;
        }
        // Whoever has a pace must keep it. Without one, as fast as possible, a frame has to be like
        // the others, and what is usual changes quickly, for example from a menu to a game.
        let period = self.time.percentile(50).min(LONGEST_PERIOD);
        let usual = self.work.percentile(50).max(self.recent_work);
        Some(period.max(usual.saturating_mul(2)))
    }

    /// Returns the begin, the work and the limit if the frame that ends here is a stutter.
    fn mark(&mut self, now: Timestamp) -> Option<(Timestamp, u64, u64)> {
        let begin = self.last.replace(now);
        let Some(begin) = begin else {
            // The frame before the first mark has no beginning.
            self.zones.clear();
            return None;
        };
        let time = now.since(begin);
        let work = self.zones.values().sum();
        let limit = (work >= LEAST_STUTTER).then(|| self.limit()).flatten();
        self.recent_work = self.recent_work - self.recent_work / 16 + work / 16;
        self.time.add(time);
        self.work.add(work);
        let least = self.worst.last().map(|frame| (frame.work, frame.time));
        if self.worst.len() < WORST_FRAMES || least < Some((work, time)) {
            let mut zones: Vec<_> = self.zones.iter().map(|(name, own)| (*name, *own)).collect();
            zones.sort_by_key(|(name, own)| (Reverse(*own), name.0));
            zones.truncate(FRAME_ZONES);
            self.worst.push(Worst {
                begin,
                time,
                work,
                zones,
            });
            keep_worst(&mut self.worst);
        }
        self.zones.clear();
        let limit = limit.filter(|limit| work > *limit)?;
        Some((begin, work, limit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::{frame_stats, top_consumers};
    use trace_format::{Event, EventBlock, StringDef, ThreadDef, TraceReader};

    const MS: u64 = 1_000_000;

    fn names(texts: &[&str]) -> Chunk {
        let names = texts.iter().enumerate().map(|(id, text)| StringDef {
            id: StringId(id as u32),
            text: (*text).to_owned(),
            color: None,
        });
        Chunk::Strings(names.collect())
    }

    fn threads(names: &[&str]) -> Chunk {
        let threads = names.iter().enumerate().map(|(id, name)| ThreadDef {
            id: ThreadId(id as u32),
            name: (*name).to_owned(),
        });
        Chunk::Threads(threads.collect())
    }

    fn events(thread: u32, events: &[(u64, EventKind)]) -> Chunk {
        let events = events.iter().map(|&(ms, kind)| Event {
            time: Timestamp(ms * MS),
            kind,
        });
        Chunk::Events(EventBlock {
            thread: ThreadId(thread),
            dropped: 1,
            events: events.collect(),
        })
    }

    fn begin(name: u32) -> EventKind {
        EventKind::ZoneBegin {
            name: StringId(name),
        }
    }

    fn mark(name: u32) -> EventKind {
        EventKind::FrameMark {
            name: StringId(name),
        }
    }

    const END: EventKind = EventKind::ZoneEnd;

    #[test]
    fn steps_cover_every_duration_within_three_percent() {
        for duration in (0..5_000).chain([u64::MAX, u64::MAX / 3, 1 << 40, (1 << 40) - 1]) {
            let end = end_of(step_of(duration));
            assert!(end >= duration, "{duration}: {end}");
            assert!(end - duration <= duration / 32, "{duration}: {end}");
            if duration > 0 {
                assert!(end_of(step_of(duration) - 1) < duration, "{duration}");
            }
        }
    }

    #[test]
    fn a_summary_tells_what_was_still_going_on() {
        let mut measure = Measure::default();
        measure.add(names(&["Draw", "Install", "Download"]));
        measure.add(threads(&["Window", "Work", "Idle"]));
        measure.add(events(
            1,
            &[(5, begin(1)), (6, begin(2)), (7, END), (8, begin(2))],
        ));
        measure.add(events(0, &[(1, begin(0)), (2, END), (9, begin(0))]));
        measure.add(events(2, &[(1, begin(0)), (2, END)]));
        let open = measure.summary().open;
        let open: Vec<_> = open
            .iter()
            .map(|one| (&*one.thread, one.zones.join(" > ")))
            .collect();
        let expected = [("Window", "Draw"), ("Work", "Install > Download")];
        assert_eq!(
            open,
            expected.map(|(thread, zones)| (thread, zones.to_owned()))
        );
    }

    #[test]
    fn the_latest_steps_stay_if_there_are_too_many() {
        let mut measure = Measure::default();
        let texts: Vec<_> = (0..10).map(|number| format!("Z{number}")).collect();
        measure.add(names(&texts.iter().map(|text| &**text).collect::<Vec<_>>()));
        let deep: Vec<_> = (0..10)
            .map(|name| (100 + u64::from(name), begin(name)))
            .collect();
        measure.add(events(0, &deep));
        for thread in 1..=OPEN_THREADS as u32 {
            measure.add(events(thread, &[(1, begin(0))]));
        }
        let open = measure.summary().open;
        assert_eq!(open.len(), OPEN_THREADS);
        assert_eq!(open[0].thread, "Thread 0");
        assert_eq!(open[0].zones.join(" "), "Z0 … Z3 Z4 Z5 Z6 Z7 Z8 Z9");
        measure.add(events(0, &[(200, END), (201, END)]));
        let zones = &measure.summary().open[0].zones;
        assert_eq!(zones.join(" "), "Z0 Z1 Z2 Z3 Z4 Z5 Z6 Z7");
    }

    #[test]
    fn time_goes_to_the_innermost_zone_and_to_the_frame_it_is_in() {
        let mut measure = Measure::default();
        measure.add(names(&["Frame", "Update", "Physics"]));
        measure.add(threads(&["Main"]));
        measure.add(events(
            0,
            &[
                (90, END), // begun before the connection
                (100, mark(0)),
                (101, begin(1)),
                (103, begin(2)),
                (106, END),
                (107, END),
                (110, mark(0)),
                (111, begin(1)),
                (112, begin(1)),
                (115, mark(0)), // in the middle of both
                (118, END),
                (119, END),
                (130, mark(0)),
            ],
        ));
        let summary = measure.summary();
        assert_eq!((summary.length, summary.dropped), (40 * MS, 1));
        let zones: Vec<_> = summary
            .zones
            .iter()
            .map(|zone| {
                let times = [zone.own / MS, zone.total / MS, zone.longest / MS];
                (zone.name.as_str(), times, zone.count)
            })
            .collect();
        assert_eq!(
            zones,
            [("Update", [11, 14, 8], 3), ("Physics", [3, 3, 3], 1)]
        );

        let [series] = &summary.series[..] else {
            panic!("{:?}", summary.series)
        };
        assert_eq!((&*series.thread, &*series.series), ("Main", "Frame"));
        assert_eq!((series.count, series.time.longest), (3, 15 * MS));
        assert_eq!(series.time.average, 10 * MS);
        assert_eq!(series.work.unwrap().longest, 6 * MS);
        let worst: Vec<_> = series
            .worst
            .iter()
            .map(|frame| (frame.at / MS, frame.time / MS, frame.work / MS))
            .collect();
        assert_eq!(worst, [(10, 10, 6), (25, 15, 4), (20, 5, 4)]);
        let zones = &series.worst[0].zones;
        let expected = [
            ("Update".to_owned(), 3 * MS),
            ("Physics".to_owned(), 3 * MS),
        ];
        assert_eq!(zones[..], expected);
    }

    #[test]
    fn threads_of_the_same_name_are_one_and_the_worst_frames_are_few() {
        let mut measure = Measure::default();
        assert!(measure.is_empty());
        measure.add(names(&["Block"]));
        measure.add(threads(&["Audio", "Audio"]));
        for thread in 0..2 {
            let marks: Vec<_> = (0..=20).map(|n| (n * n, mark(0))).collect();
            measure.add(events(thread, &marks));
        }
        assert!(!measure.is_empty());
        let summary = measure.summary();
        assert_eq!(summary.series.len(), 1);
        assert_eq!(
            (summary.series[0].count, summary.series[0].work),
            (40, None)
        );
        let times: Vec<_> = summary.series[0]
            .worst
            .iter()
            .map(|one| one.time / MS)
            .collect();
        assert_eq!(times, [39, 39, 37, 37, 35]);
    }

    #[test]
    fn a_frame_with_too_much_work_is_a_stutter() {
        // Frames of `period` with this much work each, all in milliseconds.
        let run = |frames: &[(u64, u64)]| {
            let mut measure = Measure::default();
            measure.add(threads(&["Audio"]));
            measure.add(names(&["Block", "Fill"]));
            let mut time = 0;
            measure.add(events(0, &[(0, mark(0))]));
            for (period, work) in frames {
                let end = (*period).max(*work);
                let frame = [(time, begin(1)), (time + work, END), (time + end, mark(0))];
                measure.add(events(0, &frame));
                time += end;
            }
            let stutter = measure.take_stutter();
            assert_eq!(measure.take_stutter(), None);
            stutter.map(|one| (one.thread, one.series, one.begin.0 / MS, one.work / MS))
        };
        let steady = vec![(10, 3); 150];
        let with = |more: &[(u64, u64)]| run(&[&*steady, more].concat());
        // Longer than usual, but in time.
        assert_eq!(with(&[(10, 9)]), None);
        let expected = Some(("Audio".to_owned(), "Block".to_owned(), 1_510, 30));
        assert_eq!(with(&[(10, 9), (10, 30), (10, 13)]), expected);
        // Nobody knows what is usual at the start.
        assert_eq!(run(&[(10, 3), (10, 90), (10, 3)]), None);
        // A pause without work is not one.
        assert_eq!(with(&[(5_000, 3)]), None);
        // As fast as possible: only what is much slower than the rest.
        let fast = |last| run(&[&vec![(4, 4); 150][..], &[(4, last)]].concat());
        assert_eq!((fast(7), fast(20).unwrap().3), (None, 20));
    }

    #[test]
    fn many_threads_and_deep_zones_do_not_fill_the_memory() {
        let mut measure = Measure::default();
        measure.add(names(&["Job", "Work"]));
        let count = 3 * MAX_THREADS as u32;
        for id in 0..count {
            measure.add(Chunk::Threads(vec![ThreadDef {
                id: ThreadId(id),
                name: "Worker".to_owned(),
            }]));
            let time = 10 * u64::from(id);
            let work = [(time, mark(0)), (time + 1, begin(1)), (time + 3, END)];
            measure.add(events(id, &work));
            measure.add(events(id, &[(time + 5, mark(0))]));
        }
        assert_eq!(measure.threads.len(), MAX_THREADS);
        let summary = measure.summary();
        assert_eq!(summary.series.len(), 1);
        assert_eq!(summary.series[0].count, u64::from(count));
        assert_eq!(summary.series[0].work.unwrap().average, 2 * MS);

        let mut measure = Measure::default();
        let depth = MAX_DEPTH as u64 + 500;
        let begins: Vec<_> = (0..depth).map(|time| (time, begin(0))).collect();
        measure.add(events(0, &begins));
        assert_eq!(measure.threads[&ThreadId(0)].open.len(), MAX_DEPTH);
        let ends: Vec<_> = (depth..2 * depth).map(|time| (time, END)).collect();
        measure.add(events(0, &ends));
        let zones = measure.summary().zones;
        assert_eq!(
            (zones[0].count, zones[0].total),
            (1_000, (2 * depth - 1) * MS)
        );
    }

    #[test]
    fn it_agrees_with_the_exact_statistics_of_a_whole_trace() {
        let mut file = Vec::new();
        let config = crate::demo::DemoConfig::default();
        crate::demo::write_demo(&mut file, config).unwrap();
        let mut reader = TraceReader::new(&file[..]).unwrap();
        let mut measure = Measure::default();
        while let Some(chunk) = reader.next_chunk().unwrap() {
            measure.add(chunk);
        }
        let summary = measure.summary();
        let trace = crate::load(&file[..]).unwrap();
        for series in &trace.frame_series {
            let exact = frame_stats(series).unwrap();
            let name = &trace.name(series.name).text;
            let found = summary.series.iter().find(|one| one.series == *name);
            let found = found.unwrap();
            assert_eq!(found.count, exact.count as u64);
            assert_eq!(
                (found.time.average, found.time.longest),
                (exact.mean, exact.max)
            );
            for (found, exact) in [(found.time.p95, exact.p95), (found.time.p99, exact.p99)] {
                assert!(
                    (exact..=exact + exact / 32).contains(&found),
                    "{found} {exact}"
                );
            }
        }
        let exact = top_consumers(&trace, trace.range(), None);
        assert_eq!(summary.zones.len(), TOP_ZONES);
        for (found, exact) in summary.zones.iter().zip(exact) {
            assert_eq!(found.name, trace.name(exact.name).text);
            let times = (found.own, found.total, found.count);
            assert_eq!(times, (exact.self_time, exact.total, exact.count));
        }
    }
}
