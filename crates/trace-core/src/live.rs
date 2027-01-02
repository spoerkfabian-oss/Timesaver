//! Summaries of a trace while it is still arriving, one per second of trace time.
//!
//! Feed the chunks of one live connection to [`LiveStats::add`] as they come; it hands back a
//! [`SecondReport`] for every second that is complete. A second counts as complete once events
//! two seconds later have arrived, because threads deliver their events at different times
//! (each at least every 0.25 s). [`LiveStats::finish`] gives the rest.
//!
//! Seconds without any event are left out: a viewer that connects to a program that has run for
//! an hour starts with the hour it connected in, not with an hour of empty lines.

use std::collections::{BTreeMap, HashMap};

use trace_format::{Chunk, EventKind, StringId, ThreadId, Timestamp};

use crate::frames::is_spike;
use crate::measure::MAX_DEPTH;

const SECOND: u64 = 1_000_000_000;
/// Seconds are reported once the trace is this far past their end.
const SETTLE_SECONDS: u64 = 2;
/// How many zone names a report lists.
pub const TOP_ZONES: usize = 5;

/// One frame series (frame marks of one name on one thread) within one second.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameLine {
    /// The name of the series, such as "Frame" or "Audio block".
    pub series: String,
    /// The thread that marked it.
    pub thread: String,
    /// Frames that ended in this second.
    pub count: usize,
    /// Median duration, in nanoseconds.
    pub median: u64,
    /// Longest duration, in nanoseconds.
    pub max: u64,
    /// Frames that [`is_spike`] finds too long, compared with the median of this second.
    pub spikes: usize,
}

/// Time spent in zones of one name within one second.
#[derive(Clone, Debug, PartialEq)]
pub struct ZoneLine {
    /// The zone's name.
    pub name: String,
    /// Sum of the zones that ended in this second, in nanoseconds. Nested zones of the same name
    /// count twice; a zone longer than a second counts fully in the second it ended in.
    pub total: u64,
    /// How many ended in this second.
    pub count: usize,
}

/// What happened in one second of trace time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SecondReport {
    /// Counted from the start of the recording: second 0 is the first.
    pub second: u64,
    /// Sorted by thread and series name.
    pub frames: Vec<FrameLine>,
    /// The names with the most time, at most [`TOP_ZONES`], most time first.
    pub top_zones: Vec<ZoneLine>,
    /// The last value of every counter that changed in this second, sorted by name.
    pub counters: Vec<(String, f64)>,
    /// Events lost in this second because a buffer was full.
    pub dropped: u64,
}

#[derive(Default)]
struct Second {
    frames: HashMap<(StringId, ThreadId), Vec<u64>>,
    zones: HashMap<StringId, (u64, usize)>,
    counters: HashMap<StringId, f64>,
    dropped: u64,
}

#[derive(Default)]
struct ThreadState {
    name: String,
    /// Begins of the zones that are still open, outermost first.
    open: Vec<(StringId, Timestamp)>,
    /// How many zones are open beyond [`MAX_DEPTH`].
    deeper: usize,
    last_mark: HashMap<StringId, Timestamp>,
}

/// Turns the chunks of one live connection into reports. Keeps only the seconds not yet reported.
#[derive(Default)]
pub struct LiveStats {
    texts: HashMap<StringId, String>,
    threads: HashMap<ThreadId, ThreadState>,
    seconds: BTreeMap<u64, Second>,
    /// Seconds before this one are reported.
    next_report: u64,
    latest: Timestamp,
}

impl LiveStats {
    /// Takes the next chunk; returns the seconds that are complete now, oldest first.
    pub fn add(&mut self, chunk: Chunk) -> Vec<SecondReport> {
        match chunk {
            Chunk::Strings(strings) => {
                for string in strings {
                    self.texts.insert(string.id, string.text);
                }
            }
            Chunk::Threads(threads) => {
                for thread in threads {
                    self.threads.entry(thread.id).or_default().name = thread.name;
                }
            }
            Chunk::Events(block) => {
                // Lost events are blamed on the second of the block's first event.
                if let Some(first) = block.events.first() {
                    let second = self.second(first.time);
                    second.dropped = second.dropped.saturating_add(block.dropped);
                } else if block.dropped > 0 {
                    let latest = self.latest;
                    let second = self.second(latest);
                    second.dropped = second.dropped.saturating_add(block.dropped);
                }
                for event in &block.events {
                    self.latest = self.latest.max(event.time);
                    self.add_event(block.thread, event.time, event.kind);
                }
            }
            Chunk::Program(_) => {}
            Chunk::End(time) => self.latest = self.latest.max(time),
        }
        let complete = (self.latest.0 / SECOND).saturating_sub(SETTLE_SECONDS);
        self.reports_before(complete)
    }

    /// The seconds not reported yet, for when the connection has ended.
    pub fn finish(mut self) -> Vec<SecondReport> {
        let after_last = self.latest.0 / SECOND + 1;
        self.reports_before(after_last)
    }

    fn second(&mut self, time: Timestamp) -> &mut Second {
        // Late events of a second already reported go to the oldest open one.
        let second = (time.0 / SECOND).max(self.next_report);
        self.seconds.entry(second).or_default()
    }

    fn add_event(&mut self, thread: ThreadId, time: Timestamp, kind: EventKind) {
        let state = self.threads.entry(thread).or_default();
        match kind {
            EventKind::ZoneBegin { .. } if state.open.len() >= MAX_DEPTH => state.deeper += 1,
            EventKind::ZoneBegin { name } => state.open.push((name, time)),
            EventKind::ZoneEnd if state.deeper > 0 => state.deeper -= 1,
            EventKind::ZoneEnd => {
                // An end without a begin belongs to a zone begun before this connection.
                if let Some((name, begin)) = state.open.pop() {
                    let zone = self.second(time).zones.entry(name).or_default();
                    zone.0 = zone.0.saturating_add(time.0.saturating_sub(begin.0));
                    zone.1 += 1;
                }
            }
            EventKind::FrameMark { name } => {
                if let Some(previous) = state.last_mark.insert(name, time) {
                    let duration = time.0.saturating_sub(previous.0);
                    let frames = self.second(time).frames.entry((name, thread));
                    frames.or_default().push(duration);
                }
            }
            EventKind::Counter { name, value } => {
                self.second(time).counters.insert(name, value);
            }
        }
    }

    fn reports_before(&mut self, end: u64) -> Vec<SecondReport> {
        let mut reports = Vec::new();
        while let Some(entry) = self.seconds.first_entry() {
            if *entry.key() >= end {
                break;
            }
            let (second, data) = entry.remove_entry();
            reports.push(self.report(second, data));
        }
        self.next_report = self.next_report.max(end);
        reports
    }

    fn report(&self, second: u64, data: Second) -> SecondReport {
        let text = |id: &StringId| {
            self.texts
                .get(id)
                .cloned()
                .unwrap_or_else(|| "?".to_owned())
        };
        let thread = |id: &ThreadId| match self.threads.get(id) {
            Some(state) if !state.name.is_empty() => state.name.clone(),
            _ => format!("Thread {}", id.0),
        };
        let mut frames: Vec<FrameLine> = data
            .frames
            .into_iter()
            .map(|((series, id), mut durations)| {
                durations.sort_unstable();
                // The lower middle one, as in `DurationStats`.
                let median = durations[(durations.len() - 1) / 2];
                FrameLine {
                    series: text(&series),
                    thread: thread(&id),
                    count: durations.len(),
                    median,
                    max: durations.last().copied().unwrap_or_default(),
                    spikes: durations.iter().filter(|&&d| is_spike(d, median)).count(),
                }
            })
            .collect();
        frames.sort_by(|a, b| (&a.thread, &a.series).cmp(&(&b.thread, &b.series)));

        let mut zones: Vec<ZoneLine> = data
            .zones
            .into_iter()
            .map(|(name, (total, count))| ZoneLine {
                name: text(&name),
                total,
                count,
            })
            .collect();
        zones.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.name.cmp(&b.name)));
        zones.truncate(TOP_ZONES);

        let mut counters: Vec<(String, f64)> = data
            .counters
            .into_iter()
            .map(|(name, value)| (text(&name), value))
            .collect();
        counters.sort_by(|a, b| a.0.cmp(&b.0));

        SecondReport {
            second,
            frames,
            top_zones: zones,
            counters,
            dropped: data.dropped,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trace_format::{Event, EventBlock, StringDef, ThreadDef};

    const MS: u64 = 1_000_000;

    fn strings(texts: &[&str]) -> Chunk {
        let defs = texts.iter().enumerate().map(|(id, text)| StringDef {
            id: StringId(id as u32),
            text: (*text).to_owned(),
            color: None,
        });
        Chunk::Strings(defs.collect())
    }

    fn events(thread: u32, dropped: u64, events: &[(u64, EventKind)]) -> Chunk {
        let events = events.iter().map(|&(time, kind)| Event {
            time: Timestamp(time),
            kind,
        });
        Chunk::Events(EventBlock {
            thread: ThreadId(thread),
            dropped,
            events: events.collect(),
        })
    }

    fn mark(time: u64) -> (u64, EventKind) {
        (time, EventKind::FrameMark { name: StringId(0) })
    }

    fn start() -> LiveStats {
        let mut live = LiveStats::default();
        assert!(
            live.add(strings(&["Frame", "Physics", "Audio", "Load"]))
                .is_empty()
        );
        let threads = vec![ThreadDef {
            id: ThreadId(0),
            name: "Main".to_owned(),
        }];
        assert!(live.add(Chunk::Threads(threads)).is_empty());
        live
    }

    #[test]
    fn a_second_is_reported_once_the_trace_is_two_seconds_further() {
        let mut live = start();
        // Frames every 10 ms during second 0, with one of 50 ms.
        let mut marks: Vec<_> = (0..=90).map(|i| mark(i * 10 * MS)).collect();
        marks.push(mark(950 * MS));
        assert!(live.add(events(0, 0, &marks)).is_empty());
        assert!(live.add(events(0, 0, &[mark(2_500 * MS)])).is_empty());
        let reports = live.add(events(0, 3, &[mark(3_000 * MS)]));
        assert_eq!(reports.len(), 1);
        let [frame] = &reports[0].frames[..] else {
            panic!("{reports:?}")
        };
        assert_eq!((&*frame.series, &*frame.thread), ("Frame", "Main"));
        assert_eq!(
            (frame.count, frame.median, frame.max, frame.spikes),
            (91, 10 * MS, 50 * MS, 1)
        );

        let rest = live.finish();
        let seconds: Vec<_> = rest.iter().map(|r| r.second).collect();
        // Second 1 had no event.
        assert_eq!(seconds, [2, 3]);
        // The frame from 0.95 s to 2.5 s ended in second 2.
        assert_eq!(rest[0].frames[0].max, 1_550 * MS);
        assert_eq!(rest[1].dropped, 3);
    }

    #[test]
    fn absurd_numbers_of_lost_events_do_no_harm() {
        let mut live = start();
        for block in [&[mark(0)][..], &[]] {
            for _ in 0..2 {
                assert!(live.add(events(0, u64::MAX, block)).is_empty());
            }
        }
        assert_eq!(live.finish()[0].dropped, u64::MAX);
    }

    #[test]
    fn zones_counters_and_late_events_are_summed_up() {
        let mut live = start();
        let physics = EventKind::ZoneBegin { name: StringId(1) };
        let audio = EventKind::ZoneBegin { name: StringId(2) };
        let end = EventKind::ZoneEnd;
        let load = |value| EventKind::Counter {
            name: StringId(3),
            value,
        };
        let block = [
            // An end whose begin came before this connection.
            (MS, end),
            (2 * MS, physics),
            (3 * MS, audio),
            (4 * MS, end),
            (8 * MS, end),
            (9 * MS, load(0.25)),
            (10 * MS, load(0.5)),
        ];
        assert!(live.add(events(0, 0, &block)).is_empty());
        assert_eq!(live.add(events(0, 0, &[mark(5_000 * MS)])).len(), 1);
        // Second 0 is reported; a late event of it goes to second 3.
        assert!(live.add(events(0, 0, &[(20 * MS, load(0.75))])).is_empty());
        let rest = live.finish();
        assert_eq!(rest[0].second, 3);
        assert_eq!(rest[0].counters, [("Load".to_owned(), 0.75)]);
    }

    #[test]
    fn zones_that_never_end_do_not_fill_the_memory() {
        let mut live = start();
        let begin = EventKind::ZoneBegin { name: StringId(1) };
        let begins = vec![(MS, begin); 2 * MAX_DEPTH];
        live.add(events(0, 0, &begins));
        assert_eq!(live.threads[&ThreadId(0)].open.len(), MAX_DEPTH);
        // The ends still belong to the right begins.
        live.add(events(
            0,
            0,
            &vec![(2 * MS, EventKind::ZoneEnd); MAX_DEPTH + 1],
        ));
        assert_eq!(live.finish()[0].top_zones[0].count, 1);
    }

    #[test]
    fn a_late_viewer_and_a_wild_timestamp_give_no_flood_of_empty_seconds() {
        let mut live = start();
        // The program has run for five minutes when the viewer connects.
        assert!(live.add(events(0, 0, &[mark(300_000 * MS)])).is_empty());
        assert!(live.add(events(0, 0, &[mark(300_010 * MS)])).is_empty());
        let reports = live.add(events(0, 0, &[mark(u64::MAX / 2)]));
        let seconds: Vec<_> = reports.iter().map(|r| r.second).collect();
        assert_eq!(seconds, [300]);
        assert_eq!(live.finish().len(), 1);
    }

    #[test]
    fn spikes_follow_the_same_rule_as_the_window() {
        let mut live = start();
        // Frames of 10, 10, 10, 15 and 16 ms: only the last is over 1.5 times the median.
        let marks = [0, 10, 20, 30, 45, 61].map(|time| mark(time * MS));
        live.add(events(0, 0, &marks));
        assert_eq!(live.finish()[0].frames[0].spikes, 1);

        // With an even number of frames the median is the lower middle one, as in the window.
        let mut live = start();
        live.add(events(0, 0, &[0, 10, 30].map(|time| mark(time * MS))));
        let frame = &live.finish()[0].frames[0];
        assert_eq!((frame.median, frame.spikes), (10 * MS, 1));
    }

    #[test]
    fn a_thread_without_a_name_gets_its_number() {
        let mut live = start();
        live.add(events(5, 0, &[mark(0), mark(MS)]));
        assert_eq!(live.finish()[0].frames[0].thread, "Thread 5");
    }

    #[test]
    fn the_top_zones_are_ordered_by_time() {
        let mut live = start();
        let zone = |name, begin: u64, end: u64| {
            [
                (
                    begin,
                    EventKind::ZoneBegin {
                        name: StringId(name),
                    },
                ),
                (end, EventKind::ZoneEnd),
            ]
        };
        let block = [zone(1, 0, 3), zone(2, 3, 10), zone(1, 10, 12)].concat();
        live.add(events(0, 0, &block));
        let report = &live.finish()[0];
        let zones: Vec<_> = report
            .top_zones
            .iter()
            .map(|z| (&*z.name, z.total, z.count))
            .collect();
        assert_eq!(zones, [("Audio", 7, 1), ("Physics", 5, 2)]);
        assert!(report.frames.is_empty());
    }
}
