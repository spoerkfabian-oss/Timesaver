//! Fast answers about the durations of a series of frames, even over millions of them.

use std::cmp::Reverse;
use std::ops::Range;

use trace_format::{FrameId, Timestamp};

use crate::stats::frame_stats;
use crate::{Frame, FrameSeries};

const BLOCK: usize = 64;

/// What is known about the durations of a series, prepared once.
#[derive(Clone, Debug)]
pub struct FrameIndex {
    /// The longest frame of every [`BLOCK`] frames.
    blocks: Vec<FrameId>,
    /// How long a typical frame takes: the median, in nanoseconds.
    pub typical: u64,
    /// The longest frame, or the first of them if several are equal.
    pub longest: Frame,
}

impl FrameIndex {
    /// Prepares the frames of `series`, or returns `None` if it has no complete frame.
    pub fn new(series: &FrameSeries) -> Option<Self> {
        let count = series.frames().len();
        let blocks: Vec<_> = (0..count)
            .step_by(BLOCK)
            .filter_map(|first| longest(series, ids(first..count.min(first + BLOCK))))
            .map(|frame| frame.id)
            .collect();
        Some(Self {
            typical: frame_stats(series)?.p50,
            longest: longest(series, blocks.iter().copied())?,
            blocks,
        })
    }

    /// The longest of the frames at these positions, or the first of them if several are equal.
    /// `series` must be the one given to [`new`](Self::new).
    pub fn longest_of(&self, series: &FrameSeries, frames: Range<usize>) -> Option<Frame> {
        let first_block = frames.start.div_ceil(BLOCK);
        let end_block = frames.end / BLOCK;
        if first_block >= end_block {
            return longest(series, ids(frames));
        }
        let before = ids(frames.start..first_block * BLOCK);
        let blocks = self.blocks.get(first_block..end_block).unwrap_or_default();
        let after = ids(end_block * BLOCK..frames.end);
        longest(series, before.chain(blocks.iter().copied()).chain(after))
    }

    /// All frames that took longer than `limit` nanoseconds, in order.
    /// `series` must be the one given to [`new`](Self::new).
    pub fn longer_than(&self, series: &FrameSeries, limit: u64) -> Vec<FrameId> {
        let count = series.frames().len();
        let too_long = |id: &FrameId| {
            let frame = series.frame(*id);
            frame.is_some_and(|frame| frame.range.duration() > limit)
        };
        let blocks = self.blocks.iter().enumerate();
        blocks
            .filter(|(_, longest)| too_long(longest))
            .flat_map(|(block, _)| ids(block * BLOCK..count.min((block + 1) * BLOCK)))
            .filter(too_long)
            .collect()
    }

    /// Whether a frame took clearly longer than a typical one, see [`is_spike`].
    pub fn is_spike(&self, duration: u64) -> bool {
        is_spike(duration, self.typical)
    }
}

/// Whether a frame took clearly longer than the `typical` one (the median): more than one and a
/// half times. The window and the live view share this rule.
pub fn is_spike(duration: u64, typical: u64) -> bool {
    duration > spike_limit(typical)
}

/// The longest duration that is not yet a spike, see [`is_spike`].
pub fn spike_limit(typical: u64) -> u64 {
    typical.saturating_add(typical / 2)
}

impl FrameSeries {
    /// How many frames have passed at `time`, with the part of the running one.
    pub fn position_at(&self, time: Timestamp) -> f64 {
        match self.frame_at(time) {
            Some(Frame { id, range }) => {
                let part = time.since(range.start) as f64 / range.duration() as f64;
                f64::from(id.0) + part
            }
            None if self.marks.first().is_some_and(|mark| *mark <= time) => {
                self.frames().len() as f64
            }
            None => 0.0,
        }
    }
}

fn ids(positions: Range<usize>) -> impl Iterator<Item = FrameId> {
    positions.map(|position| FrameId(position as u32))
}

fn longest(series: &FrameSeries, ids: impl Iterator<Item = FrameId>) -> Option<Frame> {
    ids.filter_map(|id| series.frame(id))
        .min_by_key(|frame| Reverse(frame.range.duration()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use trace_format::{StringId, ThreadId};

    fn series(marks: impl IntoIterator<Item = u64>) -> FrameSeries {
        FrameSeries {
            name: StringId(0),
            thread: ThreadId(0),
            marks: marks.into_iter().map(Timestamp).collect(),
        }
    }

    #[test]
    fn the_longest_frame_equals_a_full_search() {
        let mut time = 0;
        let series = series((0..1_000u64).map(|i| {
            time += i * 7_919 % 1_009 % 200;
            time
        }));
        let index = FrameIndex::new(&series).unwrap();
        let slow = |range: Range<usize>| longest(&series, ids(range));
        assert_eq!(Some(index.longest), slow(0..999));
        for start in (0..999).step_by(13) {
            for end in (start..=999).step_by(31) {
                let found = index.longest_of(&series, start..end);
                assert_eq!(found, slow(start..end), "{start}..{end}");
            }
        }
    }

    #[test]
    fn spikes_are_longer_than_one_and_a_half_typical_frames() {
        let index = FrameIndex::new(&series([0, 10, 20, 30, 45, 61])).unwrap();
        assert_eq!((index.typical, index.longest.id), (10, FrameId(4)));
        assert_eq!(
            [10, 15, 16].map(|d| index.is_spike(d)),
            [false, false, true]
        );
    }

    #[test]
    fn all_frames_over_a_limit_are_found_in_order() {
        // Durations 0, 1, … 6, 0, … over several blocks, the last one not full.
        let mut time = 0;
        let marks: Vec<u64> = (0..1_000)
            .map(|frame| {
                let start = time;
                time += frame % 7;
                start
            })
            .collect();
        let series = series(marks);
        let index = FrameIndex::new(&series).unwrap();
        for limit in 0..7 {
            let expected: Vec<_> = (0..999).filter(|id| u64::from(id % 7) > limit).collect();
            let found = index.longer_than(&series, limit);
            assert_eq!(found, expected.into_iter().map(FrameId).collect::<Vec<_>>());
        }
    }

    #[test]
    fn odd_series_are_no_problem() {
        assert!(FrameIndex::new(&series([])).is_none());
        assert!(FrameIndex::new(&series([5])).is_none());
        let index = FrameIndex::new(&series([5, 5, 5])).unwrap();
        assert_eq!((index.typical, index.is_spike(0)), (0, false));
        let index = FrameIndex::new(&series([0, u64::MAX])).unwrap();
        assert!(!index.is_spike(u64::MAX));
    }

    #[test]
    fn a_time_has_a_position_in_the_series() {
        let series = series([10, 20, 20, 40]);
        let at = |time| series.position_at(Timestamp(time));
        assert_eq!(
            [0, 10, 15, 20, 30, 40].map(at),
            [0.0, 0.0, 0.5, 2.0, 2.5, 3.0]
        );
        assert_eq!(at(u64::MAX), 3.0);
    }
}
