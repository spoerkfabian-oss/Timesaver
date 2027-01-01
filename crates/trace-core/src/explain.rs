//! Why a frame took longer than the frames around it.

use std::collections::HashMap;

use trace_format::{StringId, ThreadId, ZoneId};

use crate::frames::is_spike;
use crate::{Frame, FrameSeries, Thread, TimeRange, Trace};

/// So many frames before and after a frame tell what is usual.
const NEIGHBOURS: usize = 16;
/// With fewer nobody knows what is usual.
const FEWEST: usize = 3;
/// How many causes are given.
const CAUSES: usize = 2;

/// What is different in a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Explanation {
    /// How long the frame took, in nanoseconds.
    pub duration: u64,
    /// How long the normal frames around it took: the median.
    pub usual: u64,
    /// What took longer on the thread of the frame, the worst first. Empty if the frame is not
    /// longer than usual, or if everything took a little longer.
    pub causes: Vec<Cause>,
    /// What took much longer on another thread meanwhile. The frame may have waited for it.
    pub elsewhere: Option<Cause>,
}

/// Work that took longer than usual.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cause {
    /// What it was.
    pub work: Work,
    /// The thread it was on.
    pub thread: ThreadId,
    /// How long it took in this frame, without the zones inside it.
    pub time: u64,
    /// How long it usually takes: the median.
    pub usual: u64,
}

/// What a thread did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// The zones with a name.
    Zones {
        /// The name, as a [`group`](crate::Name::group).
        name: StringId,
        /// The longest of them in this frame.
        longest: ZoneId,
        /// How many began in this frame.
        count: u64,
        /// How many begin in a usual frame.
        usual_count: u64,
    },
    /// Time outside of all zones: the thread waited, or did something that is not measured.
    Outside,
}

impl Explanation {
    /// Whether the frame took clearly longer than usual: by more than a tenth.
    pub fn is_longer(&self) -> bool {
        self.excess() > self.usual / 10
    }

    fn excess(&self) -> u64 {
        self.duration.saturating_sub(self.usual)
    }
}

impl Cause {
    fn excess(&self) -> u64 {
        self.time.saturating_sub(self.usual)
    }
}

/// Compares a frame of the series with the normal ones around it. `None` if there are not enough
/// of them.
pub fn explain(trace: &Trace, series: &FrameSeries, frame: Frame) -> Option<Explanation> {
    let mut frames = neighbours(series, frame);
    if frames.len() < FEWEST {
        return None;
    }
    let usual = median(frames.iter().map(|range| range.duration()).collect());
    let position = frames.partition_point(|range| range.start < frame.range.start);
    frames.insert(position, frame.range);
    let mut explanation = Explanation {
        duration: frame.range.duration(),
        usual,
        causes: Vec::new(),
        elsewhere: None,
    };
    if !explanation.is_longer() {
        return Some(explanation);
    }
    let excess = explanation.excess();
    for thread in &trace.threads {
        let mut causes = causes(trace, thread, &frames, position);
        if thread.id == series.thread {
            causes.retain(|cause| cause.excess() >= excess / 5);
            causes.truncate(CAUSES);
            explanation.causes = causes;
            continue;
        }
        // In a longer time other threads do more, also if they are as fast as always.
        let share = explanation.duration as f64 / usual.max(1) as f64;
        let over = |cause: &Cause| {
            let expected = cause.usual as f64 * share;
            cause.time.saturating_sub(expected as u64)
        };
        let worst = causes
            .into_iter()
            .filter(|cause| matches!(cause.work, Work::Zones { .. }))
            .max_by_key(over)
            .filter(|cause| over(cause) >= excess / 2);
        let before = explanation.elsewhere.as_ref().map_or(0, over);
        if let Some(worst) = worst.filter(|worst| over(worst) > before) {
            explanation.elsewhere = Some(worst);
        }
    }
    Some(explanation)
}

/// The nearest frames before and after this one that are no stutters themselves, in order. What is
/// normal is told by the frames nearby: those of a menu say nothing about the game after it.
fn neighbours(series: &FrameSeries, frame: Frame) -> Vec<TimeRange> {
    let count = series.frames().len();
    let here = (frame.id.0 as usize).min(count);
    let from = here.saturating_sub(NEIGHBOURS);
    let to = here.saturating_add(NEIGHBOURS + 1).min(count);
    let mut near: Vec<_> = (from..to)
        .filter(|position| *position != here)
        .map(|position| TimeRange {
            start: series.marks[position],
            end: series.marks[position + 1],
        })
        .collect();
    let typical = median(near.iter().map(|range| range.duration()).collect());
    near.retain(|range| {
        let duration = range.duration();
        duration >= typical / 2 && !is_spike(duration, typical)
    });
    near
}

/// What the zones with one name did in each of the frames.
struct Sums {
    /// Time and number of zones, for each frame.
    frames: Vec<(u64, u64)>,
    /// The longest zone in the frame in question, and its time there.
    longest: Option<(ZoneId, u64)>,
}

/// What took longer on a thread in the frame at `position` than in the others, the worst first.
/// `frames` are in order and do not overlap.
fn causes(trace: &Trace, thread: &Thread, frames: &[TimeRange], position: usize) -> Vec<Cause> {
    let mut names: HashMap<StringId, Sums> = HashMap::new();
    let mut outside: Vec<_> = frames.iter().map(|range| range.duration()).collect();
    let end = frames.last().map(|range| range.end).unwrap_or_default();
    let begun = thread.zones.partition_point(|zone| zone.start < end);
    for (index, zone) in thread.zones.iter().enumerate().take(begun) {
        let first = frames.partition_point(|range| range.end <= zone.start);
        for (at, range) in frames.iter().enumerate().skip(first) {
            if zone.start < range.start && zone.end <= range.start {
                break;
            }
            let time = zone.end.min(range.end).since(zone.start.max(range.start));
            let sums = names
                .entry(trace.name(zone.name).group)
                .or_insert_with(|| Sums {
                    frames: vec![(0, 0); frames.len()],
                    longest: None,
                });
            sums.frames[at].0 = sums.frames[at].0.saturating_add(time);
            sums.frames[at].1 += u64::from(zone.start >= range.start);
            if at == position && sums.longest.is_none_or(|(_, longest)| time > longest) {
                let id = ZoneId {
                    thread: thread.id,
                    index: index as u32,
                };
                sums.longest = Some((id, time));
            }
            // The time of a zone does not count for the one around it.
            let parent = zone.parent.and_then(|parent| trace.zone(parent));
            let around = match parent {
                Some(parent) => names
                    .get_mut(&trace.name(parent.name).group)
                    .map(|sums| &mut sums.frames[at].0),
                None => outside.get_mut(at),
            };
            if let Some(around) = around {
                *around = around.saturating_sub(time);
            }
        }
    }
    let usual = |all: Vec<u64>| {
        let others = all.iter().enumerate().filter(|(at, _)| *at != position);
        median(others.map(|(_, value)| *value).collect())
    };
    let zones = names.into_iter().filter_map(|(name, sums)| {
        let (time, count) = sums.frames[position];
        Some(Cause {
            work: Work::Zones {
                name,
                longest: sums.longest?.0,
                count,
                usual_count: usual(sums.frames.iter().map(|one| one.1).collect()),
            },
            thread: thread.id,
            time,
            usual: usual(sums.frames.iter().map(|one| one.0).collect()),
        })
    });
    let mut causes: Vec<_> = zones.collect();
    causes.push(Cause {
        work: Work::Outside,
        thread: thread.id,
        time: outside[position],
        usual: usual(outside),
    });
    causes.retain(|cause| cause.excess() > 0);
    let order = |cause: &Cause| match cause.work {
        Work::Zones { longest, .. } => longest.index,
        Work::Outside => u32::MAX,
    };
    causes.sort_by_key(|cause| (std::cmp::Reverse(cause.excess()), order(cause)));
    causes
}

fn median(mut values: Vec<u64>) -> u64 {
    values.sort_unstable();
    values.get(values.len() / 2).copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use trace_format::{
        Chunk, Ending, Event, EventBlock, EventKind, FrameId, StringDef, Timestamp,
    };

    use super::*;
    use crate::TraceBuilder;
    use crate::demo::{DemoConfig, Spike, spike_in_frame, write_demo};
    use crate::load;

    fn why(trace: &Trace, number: u32) -> Option<Explanation> {
        let series = &trace.frame_series[0];
        let frame = series.frames().nth(number as usize).unwrap();
        explain(trace, series, frame)
    }

    fn name<'a>(trace: &'a Trace, cause: &Cause) -> &'a str {
        match cause.work {
            Work::Zones { name, .. } => &trace.name(name).text,
            Work::Outside => "outside",
        }
    }

    #[test]
    fn every_stutter_of_the_demo_is_explained() {
        let bytes = write_demo(Vec::new(), DemoConfig::default()).unwrap();
        let trace = load(&bytes[..]).unwrap();
        for frame in 0..600 {
            let explanation = why(&trace, frame).unwrap();
            let Some(spike) = spike_in_frame(frame) else {
                assert!(!explanation.is_longer() && explanation.causes.is_empty());
                continue;
            };
            assert!(explanation.is_longer());
            let first = explanation.causes[0];
            let elsewhere = explanation.elsewhere.map(|cause| name(&trace, &cause));
            match spike {
                Spike::TextureLoad => {
                    assert_eq!(name(&trace, &first), "Load Texture");
                    assert_eq!((first.usual, elsewhere), (0, None));
                }
                Spike::PhysicsOverload => {
                    assert_eq!(name(&trace, &first), "Wait for Physics");
                    assert_eq!(elsewhere, Some("Narrow Phase"));
                }
            }
            let Work::Zones { longest, .. } = first.work else {
                panic!()
            };
            assert_eq!(trace.zone(longest).unwrap().duration(), first.time);
        }
    }

    /// Frames of 10 ms with a zone of 4 ms. In each of them happens what `special` says instead:
    /// zones as begin and end in milliseconds, and the length of the frame.
    fn frames(count: u64, special: (u64, &[(u64, u64)], u64)) -> Trace {
        let normal: (&[_], _) = (&[(0, 4)], 10);
        let frame = |number| match number == special.0 {
            true => (special.1, special.2),
            false => normal,
        };
        frames_of((0..count).map(frame))
    }

    fn frames_of<'a>(all: impl Iterator<Item = (&'a [(u64, u64)], u64)>) -> Trace {
        const MS: u64 = 1_000_000;
        let mut events = vec![(0, EventKind::FrameMark { name: StringId(1) })];
        let mut start = 0;
        for (zones, length) in all {
            for (begin, end) in zones {
                let name = StringId(2);
                events.push((start + begin, EventKind::ZoneBegin { name }));
                events.push((start + end, EventKind::ZoneEnd));
            }
            start += length;
            events.push((start, EventKind::FrameMark { name: StringId(1) }));
        }
        let mut builder = TraceBuilder::default();
        let names = [(1, "Frame"), (2, "Work")];
        let names = names.map(|(id, text)| StringDef {
            id: StringId(id),
            text: text.to_owned(),
            color: None,
        });
        builder.add(Chunk::Strings(names.to_vec())).unwrap();
        let events = events.into_iter().map(|(time, kind)| Event {
            time: Timestamp(time * MS),
            kind,
        });
        builder
            .add(Chunk::Events(EventBlock {
                thread: ThreadId(0),
                dropped: 0,
                events: events.collect(),
            }))
            .unwrap();
        builder.finish(Ending::Clean)
    }

    #[test]
    fn more_zones_and_time_outside_of_zones_are_told_apart() {
        const MS: u64 = 1_000_000;
        let trace = frames(20, (7, &[(0, 4), (5, 9), (10, 14)], 30));
        let explanation = why(&trace, 7).unwrap();
        assert_eq!(
            (explanation.duration, explanation.usual),
            (30 * MS, 10 * MS)
        );
        let [outside, work] = explanation.causes[..] else {
            panic!("{explanation:?}")
        };
        assert_eq!(outside.work, Work::Outside);
        assert_eq!((outside.time, outside.usual), (18 * MS, 6 * MS));
        assert!(matches!(
            work.work,
            Work::Zones {
                count: 3,
                usual_count: 1,
                ..
            }
        ));
        assert_eq!((work.time, work.usual), (12 * MS, 4 * MS));
        assert_eq!(why(&trace, 8).unwrap().causes, []);
    }

    #[test]
    fn frames_are_compared_with_those_nearby() {
        let menu = (0..600).map(|_| (&[(0, 1)][..], 2));
        let game = (0..300).map(|_| (&[(0, 20)][..], 33));
        let stutter = || [(&[(0, 7)][..], 8)].into_iter();
        let trace = frames_of(menu.clone().chain(stutter()).chain(menu).chain(game));
        assert!(!why(&trace, 1_400).unwrap().is_longer());
        let explanation = why(&trace, 600).unwrap();
        assert_eq!(
            (explanation.duration, explanation.usual),
            (8_000_000, 2_000_000)
        );
        assert_eq!(explanation.causes.len(), 1);
    }

    #[test]
    fn without_normal_frames_around_it_nothing_is_said() {
        let trace = frames(3, (1, &[(0, 20)], 30));
        assert_eq!(why(&trace, 1), None);
        assert!(why(&frames(4, (1, &[(0, 20)], 30)), 1).is_some());
        // A number that does not exist.
        let series = &trace.frame_series[0];
        let mut frame = series.frames().next().unwrap();
        frame.id = FrameId(u32::MAX);
        explain(&trace, series, frame);
    }
}
