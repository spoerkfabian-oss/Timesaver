//! An opened trace with everything prepared for drawing.

use std::collections::HashMap;

use egui::Color32;
use trace_core::frames::FrameIndex;
use trace_core::timeline::{CounterIndex, Lanes};
use trace_core::{Counter, FrameSeries, Name, Thread, TimeRange, Trace, Zone};
use trace_format::{Ending, Program, StringId, ThreadId, Timestamp, ZoneId};

use crate::color;
use crate::format::one_line;
use crate::language::tr;
use crate::markers::Markers;
use crate::recording::Recording;

/// Height of the line with the name of a thread or counter.
pub(crate) const TITLE_HEIGHT: f64 = 22.0;
/// Height of the strip that shows the frames of a thread.
pub(crate) const FRAMES_HEIGHT: f64 = 16.0;
/// Height of the curve of a counter.
pub(crate) const CURVE_HEIGHT: f64 = 40.0;
/// Space below each row.
const GAP: f64 = 8.0;

/// How many frames of the first series are shown after opening.
const FIRST_FRAMES: usize = 5;

/// An opened trace with everything prepared for drawing.
#[derive(Debug)]
pub(crate) struct Document {
    /// Where it came from, for the user.
    pub(crate) title: String,
    /// Name and build of the measured program, if the trace says so.
    pub(crate) program: Option<String>,
    pub(crate) trace: Trace,
    /// For each thread.
    pub(crate) lanes: Vec<Lanes>,
    /// Names of the threads, ready to show.
    pub(crate) thread_names: Vec<String>,
    labels: HashMap<StringId, Label>,
    unknown_label: Label,
    /// The position of the first frame series of each thread that has one.
    first_series: HashMap<ThreadId, usize>,
    /// Number of zones of all threads.
    pub(crate) zones: usize,
    /// Number of lost events of all threads.
    pub(crate) dropped: u64,
    /// For each counter.
    pub(crate) counters: Vec<CounterIndex>,
    /// For each frame series; `None` without a complete frame.
    pub(crate) frames: Vec<Option<FrameIndex>>,
    rows: Vec<Row>,
    /// Where the next row would be.
    end: Place,
    /// The bytes of a live recording, to save it. `None` for an opened trace and the demo.
    pub(crate) recording: Option<Recording>,
    /// The markers that were kept with the opened file, or an error text. The state has the current
    /// ones.
    pub(crate) markers: Result<Markers, String>,
    /// What the user wants to see first, if that is known.
    pub(crate) focus: Option<TimeRange>,
}

/// How a name is shown. Prepared once, because it is needed for every bar.
#[derive(Clone, Debug)]
pub(crate) struct Label {
    pub(crate) text: String,
    pub(crate) color: Color32,
}

impl Label {
    fn new(name: &Name) -> Self {
        Self {
            text: one_line(&name.text),
            color: color::of_name(name),
        }
    }
}

/// What a row shows, as a position in the lists of the trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Content {
    Thread(usize),
    Counter(usize),
}

/// A row of the timeline.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Row {
    place: Place,
    pub(crate) content: Content,
}

impl Row {
    /// Distance from the top of the first row, if a lane of zones is this high.
    pub(crate) fn top(&self, lane: f64) -> f64 {
        self.place.top(lane)
    }
}

/// What is above something. The user chooses the height of a lane, so lanes are counted.
#[derive(Clone, Copy, Debug, Default)]
struct Place {
    lanes: usize,
    rest: f64,
}

impl Place {
    fn top(self, lane: f64) -> f64 {
        self.lanes as f64 * lane + self.rest
    }
}

/// Name and build of a program, for the user.
pub(crate) fn program_title(program: Option<&Program>) -> String {
    let name = program.map_or("", |program| program.name.trim());
    let build = program.map_or("", |program| program.build.trim());
    let name = if name.is_empty() {
        tr!("Unnamed program", "Programm ohne Namen")
    } else {
        name
    };
    one_line(format!("{name} {build}").trim_end())
}

impl Document {
    /// How many times the older half of this recording was forgotten. Positions of zones and
    /// frames are only the same in versions with the same number.
    pub(crate) fn cuts(&self) -> u32 {
        self.recording
            .as_ref()
            .map_or(0, |recording| recording.cuts)
    }

    pub(crate) fn new(title: String, trace: Trace) -> Self {
        let lanes: Vec<_> = trace.threads.iter().map(Lanes::new).collect();
        let mut first_series = HashMap::new();
        for (position, series) in trace.frame_series.iter().enumerate() {
            first_series.entry(series.thread).or_insert(position);
        }
        let mut rows = Vec::new();
        let mut place = Place::default();
        for (index, (thread, lanes)) in trace.threads.iter().zip(&lanes).enumerate() {
            rows.push(Row {
                place,
                content: Content::Thread(index),
            });
            let frames = first_series.get(&thread.id).map_or(0.0, |_| FRAMES_HEIGHT);
            place.lanes += lanes.depths();
            place.rest += TITLE_HEIGHT + frames + GAP;
        }
        for index in 0..trace.counters.len() {
            rows.push(Row {
                place,
                content: Content::Counter(index),
            });
            place.rest += TITLE_HEIGHT + CURVE_HEIGHT + GAP;
        }
        Self {
            title,
            program: trace.program.as_ref().map(|one| program_title(Some(one))),
            thread_names: trace.threads.iter().map(|t| one_line(&t.name)).collect(),
            labels: trace
                .names()
                .map(|(id, name)| (id, Label::new(name)))
                .collect(),
            unknown_label: Label::new(trace.unknown_name()),
            zones: trace.threads.iter().map(|thread| thread.zones.len()).sum(),
            dropped: trace.dropped(),
            counters: trace.counters.iter().map(CounterIndex::new).collect(),
            frames: trace.frame_series.iter().map(FrameIndex::new).collect(),
            trace,
            lanes,
            first_series,
            rows,
            end: place,
            recording: None,
            markers: Ok(Markers::default()),
            focus: None,
        }
    }

    /// Height of all rows together, if a lane of zones is this high.
    pub(crate) fn height(&self, lane: f64) -> f64 {
        self.end.top(lane)
    }

    /// The rows that touch the stretch from `top` to `bottom`.
    pub(crate) fn rows_between(&self, top: f64, bottom: f64, lane: f64) -> &[Row] {
        let first = self.rows.partition_point(|row| row.top(lane) <= top);
        let end = self.rows.partition_point(|row| row.top(lane) < bottom);
        self.rows.get(first.saturating_sub(1)..end).unwrap_or(&[])
    }

    /// Where the thing at the distance `top` goes when lanes change their height from `old` to `new`.
    pub(crate) fn moved(&self, top: f64, old: f64, new: f64) -> f64 {
        let Some(row) = self.rows_between(top, top + 1.0, old).first() else {
            return top;
        };
        let (head, lanes) = match row.content {
            Content::Thread(index) => {
                let lanes = self.lanes.get(index).map_or(0, Lanes::depths);
                let thread = self.trace.threads.get(index);
                let frames = thread.and_then(|thread| self.series_of(thread.id));
                let frames = frames.map_or(0.0, |_| FRAMES_HEIGHT);
                (TITLE_HEIGHT + frames, lanes as f64)
            }
            Content::Counter(_) => (TITLE_HEIGHT + CURVE_HEIGHT, 0.0),
        };
        let inside = top - row.top(old);
        let above = ((inside - head) / old).clamp(0.0, lanes);
        row.top(new) + inside + above * (new - old)
    }

    /// The distance of a zone's lane from the top of the first row.
    pub(crate) fn top_of(&self, id: ZoneId, lane: f64) -> Option<f64> {
        let (thread, zone) = self.zone(id)?;
        // The threads are the first rows.
        let row = self.rows.get(self.trace.thread_position(id.thread)?)?;
        let frames = self.series_of(thread.id).map_or(0.0, |_| FRAMES_HEIGHT);
        Some(row.top(lane) + TITLE_HEIGHT + frames + f64::from(zone.depth) * lane)
    }

    /// How to show a name.
    pub(crate) fn label(&self, name: StringId) -> &Label {
        self.labels.get(&name).unwrap_or(&self.unknown_label)
    }

    /// The first frame series that this thread marked.
    pub(crate) fn series_of(&self, thread: ThreadId) -> Option<&FrameSeries> {
        self.trace
            .frame_series
            .get(*self.first_series.get(&thread)?)
    }

    /// The position of the series that is number `series` in `other`, an earlier version of this
    /// trace.
    pub(crate) fn same_series(&self, other: &Self, series: usize) -> Option<usize> {
        let series = other.trace.frame_series.get(series)?;
        let text = &other.trace.name(series.name).text;
        let mut all = self.trace.frame_series.iter();
        all.position(|new| new.thread == series.thread && self.trace.name(new.name).text == *text)
    }

    /// The unchanged name of a frame series.
    pub(crate) fn series_name(&self, series: usize) -> Option<&str> {
        let series = self.trace.frame_series.get(series)?;
        Some(&self.trace.name(series.name).text)
    }

    /// The name of a thread, ready to show.
    pub(crate) fn thread_name(&self, id: ThreadId) -> Option<&str> {
        let position = self.trace.thread_position(id)?;
        Some(self.thread_names.get(position)?)
    }

    /// A zone and its thread.
    pub(crate) fn zone(&self, id: ZoneId) -> Option<(&Thread, &Zone)> {
        Some((self.trace.thread(id.thread)?, self.trace.zone(id)?))
    }

    /// The frames that a zone is measured against: those of its own thread, else the main ones.
    pub(crate) fn series_for_zone(&self, id: ZoneId) -> Option<&FrameSeries> {
        self.series_of(id.thread)
            .or(self.trace.frame_series.first())
    }

    /// The part that is shown after opening: the first frames, or everything without frames. If the
    /// end is missing, the last frames, because the program may have crashed there.
    pub(crate) fn first_view(&self) -> TimeRange {
        if let Some(range) = self.focus {
            // With what was before and after it.
            let around = range.duration() / 2;
            return TimeRange {
                start: Timestamp(range.start.0.saturating_sub(around)),
                end: Timestamp(range.end.0.saturating_add(around)),
            };
        }
        let series = self.trace.frame_series.first();
        let marks = series.map_or(&[][..], |series| &series.marks);
        if self.trace.ending == Ending::CutOff && !marks.is_empty() {
            let all = self.trace.range();
            let start = marks[marks.len().saturating_sub(FIRST_FRAMES)];
            return TimeRange { start, ..all };
        }
        match (marks.first(), marks.get(FIRST_FRAMES).or(marks.last())) {
            (Some(&start), Some(&end)) if start < end => TimeRange { start, end },
            _ => self.trace.range(),
        }
    }

    pub(crate) fn counter(&self, index: usize) -> Option<(&Counter, &CounterIndex)> {
        Some((self.trace.counters.get(index)?, self.counters.get(index)?))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use trace_core::demo::{DemoConfig, write_demo};
    use trace_core::load;

    pub(crate) fn demo() -> Document {
        let config = DemoConfig {
            seed: 1,
            frames: 100,
        };
        let bytes = write_demo(Vec::new(), config).unwrap();
        Document::new("Demo".to_owned(), load(&bytes[..]).unwrap())
    }

    #[test]
    fn rows_are_found_by_height() {
        let document = demo();
        let contents = |top, bottom| -> Vec<_> {
            let rows = document.rows_between(top, bottom, 20.0).iter();
            rows.map(|row| row.content).collect()
        };
        assert_eq!(contents(0.0, 1.0), [Content::Thread(0)]);
        // Render has a title, a frame strip and three lanes.
        let physics = TITLE_HEIGHT + FRAMES_HEIGHT + 3.0 * 20.0 + GAP;
        assert_eq!(contents(physics, physics + 1.0), [Content::Thread(1)]);
        assert_eq!(
            contents(physics - 1.0, physics + 1.0),
            [Content::Thread(0), Content::Thread(1)]
        );
        assert_eq!(contents(0.0, 1e9).len(), 6);
        assert_eq!(
            contents(document.height(20.0) - 1.0, 1e9),
            [Content::Counter(2)]
        );
    }

    #[test]
    fn the_first_view_shows_five_frames() {
        let document = demo();
        let range = document.first_view();
        let marks = &document.trace.frame_series[0].marks;
        assert_eq!((range.start, range.end), (marks[0], marks[5]));

        let mut document = demo();
        document.trace.ending = Ending::CutOff;
        let range = document.first_view();
        let marks = &document.trace.frame_series[0].marks;
        assert_eq!(range.start, marks[marks.len() - 5]);
        assert_eq!(range.end, document.trace.end);
    }

    #[test]
    fn zones_use_the_frames_of_their_thread() {
        let document = demo();
        let name = |thread: usize| {
            let id = ZoneId {
                thread: document.trace.threads[thread].id,
                index: 0,
            };
            let series = document.series_for_zone(id).unwrap();
            &*document.trace.name(series.name).text
        };
        assert_eq!([0, 1, 2].map(name), ["Frame", "Frame", "Audio Block"]);
    }
}
