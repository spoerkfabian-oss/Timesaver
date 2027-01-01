//! Limits for the length of frames, and which frames were too long.

use std::collections::BTreeMap;

use trace_format::FrameId;

use crate::document::Document;
use crate::language::trf;

/// Limits in nanoseconds.
pub(crate) type ByFrames = BTreeMap<Frames, u64>;

/// Which frames a limit is for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Frames {
    /// The name of the program. `None` is for all programs, and for recordings without a name.
    pub(crate) program: Option<String>,
    /// The name of the frame series.
    pub(crate) name: String,
}

impl Frames {
    fn of(document: &Document, series: usize) -> Option<Self> {
        let program = document.trace.program.as_ref();
        let program = program.map(|program| program.name.trim());
        Some(Self {
            program: program.filter(|name| !name.is_empty()).map(str::to_owned),
            name: document.series_name(series)?.to_owned(),
        })
    }

    /// The same frames in all programs.
    fn anywhere(&self) -> Self {
        Self {
            program: None,
            name: self.name.clone(),
        }
    }

    /// Ready to show.
    pub(crate) fn title(&self) -> String {
        match &self.program {
            Some(program) => format!("{program}: {}", self.name),
            None => trf!("All programs: {}", "Alle Programme: {}", self.name),
        }
    }
}

/// The limits of the user and what is over them in the shown trace.
#[derive(Debug, Default)]
pub(crate) struct Limits {
    /// By names, so a limit also counts for the next recording.
    all: ByFrames,
    /// For each frame series: the frames over its limit, in order. Prepared once, because there
    /// can be very many.
    too_long: Vec<Vec<FrameId>>,
}

impl Limits {
    /// All limits.
    pub(crate) fn all(&self) -> &ByFrames {
        &self.all
    }

    /// Takes over the limits that were kept.
    pub(crate) fn restore(&mut self, limits: ByFrames) {
        self.all = limits;
    }

    /// Removes a limit. [`Limits::update`] has to follow if a trace is shown.
    pub(crate) fn forget(&mut self, frames: &Frames) {
        self.all.remove(frames);
    }

    /// Sets the limit of this frame series, also for other recordings of the program, or removes
    /// the one that counts for it.
    pub(crate) fn set(&mut self, document: &Document, series: usize, limit: Option<u64>) {
        let Some(frames) = Frames::of(document, series) else {
            return;
        };
        match limit {
            Some(limit) => _ = self.all.insert(frames, limit),
            None => {
                self.all.remove(&frames.anywhere());
                self.all.remove(&frames);
            }
        }
        self.update(document);
    }

    /// Looks for the frames that are too long. Needed for every new trace.
    pub(crate) fn update(&mut self, document: &Document) {
        let all = document.trace.frame_series.iter().zip(&document.frames);
        let too_long = all.enumerate().map(|(position, (series, index))| {
            let limit = self.of(document, position)?;
            Some(index.as_ref()?.longer_than(series, limit))
        });
        self.too_long = too_long.map(Option::unwrap_or_default).collect();
    }

    /// The limit of a frame series in nanoseconds.
    pub(crate) fn of(&self, document: &Document, series: usize) -> Option<u64> {
        let frames = Frames::of(document, series)?;
        let limit = self.all.get(&frames);
        limit.or_else(|| self.all.get(&frames.anywhere())).copied()
    }

    /// Whether there is a limit for these frames in all programs.
    pub(crate) fn is_everywhere(&self, document: &Document, series: usize) -> bool {
        let frames = Frames::of(document, series);
        frames.is_some_and(|frames| self.all.contains_key(&frames.anywhere()))
    }

    /// The frames of a series that are over its limit, in order.
    pub(crate) fn too_long(&self, series: usize) -> &[FrameId] {
        self.too_long.get(series).map_or(&[], Vec::as_slice)
    }
}
