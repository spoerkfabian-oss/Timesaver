//! What the analysis panel shows. Calculated on another thread, because it can take a while.

use trace_core::explain::{Explanation, explain};
use trace_core::flame::Flame;
use trace_core::stats::{Consumer, Difference, compare, frame_stats, longest_frame, top_consumers};
use trace_core::{Frame, TimeRange, Trace};
use trace_format::{FrameId, StringId, ZoneId};

use crate::document::Document;

/// How many names the tables show.
pub(crate) const ROWS: usize = 10;

/// A frame of the open trace: positions in the list of series and in its frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FrameRef {
    pub(crate) series: usize,
    pub(crate) index: usize,
}

/// What to analyse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Question {
    /// The stretch of time that the user has marked. There is no selected frame then.
    pub(crate) range: Option<TimeRange>,
    /// The selected frame. Without it and without a stretch the question is about the whole trace.
    pub(crate) frame: Option<FrameRef>,
    /// The frame to compare the selected one with.
    pub(crate) other: Option<FrameRef>,
}

/// The pages of the analysis panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tab {
    Flame,
    Top,
    Compare,
    /// What has changed since another recording.
    Changes,
    /// Frames that were too long.
    Limit,
    /// Places that the user has given a name.
    Markers,
    /// All programs of the live view.
    Programs,
}

/// The answer to a [`Question`].
#[derive(Debug)]
pub(crate) struct Analysis {
    pub(crate) flame: Flame,
    /// All names, sorted by self time, longest first.
    pub(crate) top: Vec<Consumer>,
    /// `first` is the selected frame, `second` the other one. Empty unless both are chosen.
    pub(crate) differences: Vec<Difference>,
    /// For the first [`ROWS`] names of `top`: the longest zone with this name.
    pub(crate) longest: Vec<Option<ZoneId>>,
    /// The self times of all names together, in nanoseconds.
    pub(crate) self_time: f64,
    /// Two frames that are worth comparing. The first is the selected one, if there is one.
    /// `None` if two frames are already chosen, or if there are not enough.
    pub(crate) suggestion: Option<(FrameRef, FrameRef)>,
}

impl Analysis {
    pub(crate) fn new(document: &Document, question: Question) -> Self {
        let trace = &document.trace;
        let range = |frame: Option<FrameRef>| Some(document.frame(frame?)?.range);
        let selected = range(question.frame);
        let (differences, suggestion) = match (selected, range(question.other)) {
            (Some(first), Some(second)) => (compare(trace, first, second, None), None),
            _ => (Vec::new(), suggest(document, question.frame)),
        };
        let range = document.range_of(question);
        let top = top_consumers(trace, range, None);
        let shown = top.iter().take(ROWS).map(|consumer| consumer.name);
        Self {
            flame: Flame::new(trace, range),
            longest: longest_zones(trace, range, shown.collect()),
            self_time: top.iter().map(|consumer| consumer.self_time as f64).sum(),
            top,
            differences,
            suggestion,
        }
    }
}

/// The longest zone of each name within `range`; the first of them if several are equal.
/// As in [`top_consumers`], only the part inside the range counts.
fn longest_zones(trace: &Trace, range: TimeRange, names: Vec<StringId>) -> Vec<Option<ZoneId>> {
    let mut longest = vec![None; names.len()];
    for thread in &trace.threads {
        let begun = thread.zones.partition_point(|zone| zone.start < range.end);
        for (index, zone) in thread.zones.iter().enumerate().take(begun) {
            if zone.start < range.start && zone.end <= range.start {
                continue;
            }
            let name = trace.name(zone.name).group;
            let Some(position) = names.iter().position(|&shown| shown == name) else {
                continue;
            };
            let duration = zone.end.min(range.end).since(zone.start.max(range.start));
            if longest[position].is_none_or(|(_, best)| duration > best) {
                let id = ZoneId {
                    thread: thread.id,
                    index: index as u32,
                };
                longest[position] = Some((id, duration));
            }
        }
    }
    let ids = longest.into_iter().map(|found| Some(found?.0));
    ids.collect()
}

/// The selected frame, or else the longest one of the first series with two frames, and a typical frame of the
/// same series.
fn suggest(document: &Document, selected: Option<FrameRef>) -> Option<(FrameRef, FrameRef)> {
    let selected = selected.filter(|&frame| document.frame(frame).is_some());
    let all = &document.trace.frame_series;
    let number = match selected {
        Some(frame) => frame.series,
        // Two frames need three marks.
        None => all.iter().position(|series| series.marks.len() > 2)?,
    };
    let series = all.get(number)?;
    let frame = |id: FrameId| FrameRef {
        series: number,
        index: id.0 as usize,
    };
    let first = selected.or_else(|| Some(frame(longest_frame(series)?.id)))?;
    let median = frame_stats(series)?.p50;
    // Comparing a frame with itself would say nothing, so the first one is left out.
    let others = series.frames().filter(|other| frame(other.id) != first);
    let typical = others.min_by_key(|other| other.range.duration().abs_diff(median))?;
    Some((first, frame(typical.id)))
}

impl Document {
    /// A frame with its number and time.
    pub(crate) fn frame(&self, frame: FrameRef) -> Option<Frame> {
        let series = self.trace.frame_series.get(frame.series)?;
        // Not `frames().nth()`, which counts from the start. This is called for every picture.
        let start = *series.marks.get(frame.index)?;
        let end = *series.marks.get(frame.index.checked_add(1)?)?;
        Some(Frame {
            id: FrameId(frame.index as u32),
            range: TimeRange { start, end },
        })
    }

    /// Why this frame took so long, if there are enough others to compare with.
    pub(crate) fn explain(&self, frame: FrameRef) -> Option<Explanation> {
        let series = self.trace.frame_series.get(frame.series)?;
        let index = self.frames.get(frame.series)?.as_ref()?;
        explain(&self.trace, series, index, self.frame(frame)?)
    }

    /// The frame that is exactly what this recording was kept for.
    pub(crate) fn frame_in_focus(&self) -> Option<FrameRef> {
        let focus = self.focus?;
        let mut all = self.trace.frame_series.iter().enumerate();
        all.find_map(|(series, one)| {
            let index = one.marks.binary_search(&focus.start).ok()?;
            let frame = FrameRef { series, index };
            (self.frame(frame)?.range == focus).then_some(frame)
        })
    }

    /// The name and number of a frame, such as "Frame 12".
    pub(crate) fn frame_title(&self, frame: FrameRef) -> String {
        let series = self.trace.frame_series.get(frame.series);
        let name = series.map_or("Frame", |series| &self.label(series.name).text);
        format!("{name} {}", frame.index)
    }

    /// The time that the question is about.
    pub(crate) fn range_of(&self, question: Question) -> TimeRange {
        let frame = question.frame.and_then(|frame| self.frame(frame));
        let range = question.range.or(frame.map(|frame| frame.range));
        range.unwrap_or(self.trace.range())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::tests::demo;

    #[test]
    fn a_frame_is_a_part_of_the_trace() {
        let document = demo();
        let frame = |index| Some(FrameRef { series: 0, index });
        let all = Analysis::new(&document, Question::default());
        assert!(all.differences.is_empty());
        let question = Question {
            range: None,
            frame: frame(3),
            other: frame(4),
        };
        let one = Analysis::new(&document, question);
        assert!(!one.differences.is_empty());
        assert!(one.top[0].self_time < all.top[0].self_time);
        assert_eq!(
            document.range_of(question).start,
            document.trace.frame_series[0].marks[3]
        );
        assert_eq!(document.frame_title(frame(3).unwrap()), "Frame 3");
        assert!(document.frame(frame(100_000).unwrap()).is_none());
        let frames = &document.trace.frame_series[0];
        for index in [0, 7, frames.marks.len() - 2, frames.marks.len() - 1] {
            let expected = frames.frames().nth(index);
            assert_eq!(document.frame(frame(index).unwrap()), expected);
        }
    }

    #[test]
    fn the_longest_zone_of_a_name_lies_in_the_range() {
        let document = demo();
        let frame = Some(FrameRef {
            series: 0,
            index: 7,
        });
        let question = Question {
            frame,
            ..Question::default()
        };
        let range = document.range_of(question);
        let analysis = Analysis::new(&document, question);
        assert_eq!(analysis.longest.len(), analysis.top.len().min(ROWS));
        for (consumer, id) in analysis.top.iter().zip(&analysis.longest) {
            let zone = document.trace.zone(id.unwrap()).unwrap();
            assert_eq!(document.trace.name(zone.name).group, consumer.name);
            assert!(zone.start < range.end && zone.end > range.start);
            let inside = zone.end.min(range.end).since(zone.start.max(range.start));
            assert!(inside <= consumer.total);
            assert!(inside >= consumer.total / consumer.count);
        }
    }

    #[test]
    fn two_different_frames_of_one_series_are_suggested() {
        let document = demo();
        let series = &document.trace.frame_series[0];
        let longest = longest_frame(series).unwrap().id.0 as usize;
        let (first, typical) = suggest(&document, None).unwrap();
        assert_eq!((first.series, first.index), (0, longest));
        let median = frame_stats(series).unwrap().p50;
        assert_eq!(document.frame(typical).unwrap().range.duration(), median);
        // The typical frame itself is compared with another one.
        let (first, other) = suggest(&document, Some(typical)).unwrap();
        assert_eq!(first, typical);
        assert_ne!(other, typical);
    }
}
