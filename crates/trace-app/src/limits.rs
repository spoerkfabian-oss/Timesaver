//! Limits for the length of frames, and which frames were too long.

use std::collections::BTreeMap;

use trace_format::FrameId;

use crate::document::Document;

/// The limits of the user and what is over them in the shown trace.
#[derive(Debug, Default)]
pub(crate) struct Limits {
    /// In nanoseconds, by the name of the frames. So a limit also counts for the next recording.
    by_name: BTreeMap<String, u64>,
    /// For each frame series: the frames over its limit, in order. Prepared once, because there
    /// can be very many.
    too_long: Vec<Vec<FrameId>>,
}

impl Limits {
    /// All limits, by the name of the frames.
    pub(crate) fn by_name(&self) -> &BTreeMap<String, u64> {
        &self.by_name
    }

    /// Takes over the limits that were kept.
    pub(crate) fn restore(&mut self, limits: BTreeMap<String, u64>) {
        self.by_name = limits;
    }

    /// Removes a limit by its name. [`Limits::update`] has to follow if a trace is shown.
    pub(crate) fn forget(&mut self, name: &str) {
        self.by_name.remove(name);
    }

    /// Sets or removes the limit of this frame series and all others with the same name.
    pub(crate) fn set(&mut self, document: &Document, series: usize, limit: Option<u64>) {
        let Some(name) = document.series_name(series) else {
            return;
        };
        match limit {
            Some(limit) => _ = self.by_name.insert(name.to_owned(), limit),
            None => _ = self.by_name.remove(name),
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
        self.by_name.get(document.series_name(series)?).copied()
    }

    /// The frames of a series that are over its limit, in order.
    pub(crate) fn too_long(&self, series: usize) -> &[FrameId] {
        self.too_long.get(series).map_or(&[], Vec::as_slice)
    }
}
