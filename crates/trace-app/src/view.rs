//! Which part of the trace is on the screen, and the maths of zooming and moving.

use trace_core::TimeRange;
use trace_format::Timestamp;

/// The shortest time that can fill the window, in nanoseconds.
const MIN_SPAN: f64 = 100.0;
/// How far one can move past the ends, as a part of the trace length.
const MARGIN: f64 = 0.05;

/// The visible part of the time axis. Pixels count from the left edge of the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    /// The time at the left edge in nanoseconds. Negative before the start of the trace.
    pub(crate) start_ns: f64,
    /// How much time one pixel covers.
    pub(crate) ns_per_px: f64,
}

/// What limits the view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Limits {
    /// Where the trace begins, in nanoseconds.
    pub(crate) start_ns: f64,
    /// Length of the trace in nanoseconds.
    pub(crate) length_ns: f64,
    /// Width of the timeline in pixels.
    pub(crate) width_px: f64,
}

impl View {
    /// Shows `range` with a little space around it.
    pub(crate) fn of(range: TimeRange, limits: Limits) -> Self {
        let length = range.duration() as f64;
        let width = limits.width_px.max(1.0);
        let view = Self {
            start_ns: 0.0,
            ns_per_px: length * (1.0 + 2.0 * MARGIN) / width,
        };
        // A very short range fills only the middle.
        let ns_per_px = view.limited(limits).ns_per_px;
        let view = Self {
            start_ns: range.start.0 as f64 + (length - ns_per_px * width) / 2.0,
            ns_per_px,
        };
        view.limited(limits)
    }

    /// The nearest view that is not too small, too large or off the trace.
    pub(crate) fn limited(self, limits: Limits) -> Self {
        let width = limits.width_px.max(1.0);
        let margin = limits.length_ns * MARGIN;
        let whole = (limits.length_ns + 2.0 * margin).max(MIN_SPAN);
        let ns_per_px = self.ns_per_px.clamp(MIN_SPAN / width, whole / width);
        let first_start = limits.start_ns - margin;
        let last_start =
            (limits.start_ns + limits.length_ns + margin - ns_per_px * width).max(first_start);
        Self {
            start_ns: self.start_ns.clamp(first_start, last_start),
            ns_per_px,
        }
    }

    /// Makes everything `factor` times as wide. The time under `x` stays where it is.
    pub(crate) fn zoomed(self, factor: f64, x: f64, limits: Limits) -> Self {
        let time = self.time_at(x);
        // Limit the zoom first, or the time under the pointer would move at the limit.
        let zoomed = Self {
            ns_per_px: self.ns_per_px / factor,
            ..self
        };
        let ns_per_px = zoomed.limited(limits).ns_per_px;
        let view = Self {
            start_ns: time - x * ns_per_px,
            ns_per_px,
        };
        view.limited(limits)
    }

    /// Moves the contents to the right by `dx` pixels.
    pub(crate) fn moved(self, dx: f64, limits: Limits) -> Self {
        let view = Self {
            start_ns: self.start_ns - dx * self.ns_per_px,
            ..self
        };
        view.limited(limits)
    }

    /// The time at a pixel, in nanoseconds.
    pub(crate) fn time_at(self, x: f64) -> f64 {
        self.start_ns + x * self.ns_per_px
    }

    /// The pixel of a time. Exact for everything near the screen, even in long traces.
    pub(crate) fn x_of(self, time: Timestamp) -> f64 {
        (time.0 as f64 - self.start_ns) / self.ns_per_px
    }

    /// The visible times, rounded outwards.
    pub(crate) fn range(self, width_px: f64) -> TimeRange {
        // Casting limits negative numbers to 0.
        TimeRange {
            start: Timestamp(self.start_ns.floor() as u64),
            end: Timestamp((self.time_at(width_px).ceil() as u64).saturating_add(1)),
        }
    }
}

/// A round distance between ruler marks that are at least `min_px` apart: 1, 2 or 5 times a power
/// of ten nanoseconds.
pub(crate) fn ruler_step(ns_per_px: f64, min_px: f64) -> f64 {
    let min = (ns_per_px * min_px).max(1.0);
    let power = 10f64.powf(min.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .map(|factor| factor * power)
        .into_iter()
        .find(|step| *step >= min)
        .unwrap_or(10.0 * power)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Limits = Limits {
        start_ns: 0.0,
        length_ns: 1e9,
        width_px: 1_000.0,
    };

    fn view(start_ns: f64, ns_per_px: f64) -> View {
        View {
            start_ns,
            ns_per_px,
        }
    }

    #[test]
    fn the_time_under_the_pointer_stays() {
        let start = view(2e8, 1e5);
        for factor in [1.3, 0.8, 1e3, 1e9] {
            let zoomed = start.zoomed(factor, 400.0, LIMITS);
            assert!((zoomed.time_at(400.0) - start.time_at(400.0)).abs() < 1.0);
            assert_ne!(zoomed, start);
        }
    }

    #[test]
    fn the_view_never_leaves_the_trace() {
        let far = view(2e8, 1e5);
        assert_eq!(far.moved(1e9, LIMITS).start_ns, -5e7);
        let right = far.moved(-1e9, LIMITS);
        assert_eq!(right.time_at(1_000.0), 1.05e9);
        let all = far.zoomed(1e-9, 300.0, LIMITS);
        assert_eq!((all.start_ns, all.ns_per_px), (-5e7, 1.1e6));
        assert_eq!(far.zoomed(1e12, 300.0, LIMITS).ns_per_px, 0.1);
    }

    #[test]
    fn a_trace_that_begins_late_has_no_empty_stretch() {
        // An hour after the start of the program, for one second.
        let limits = Limits {
            start_ns: 3.6e12,
            ..LIMITS
        };
        let range = TimeRange {
            start: Timestamp(3_600_000_000_000),
            end: Timestamp(3_601_000_000_000),
        };
        let all = View::of(range, limits);
        assert!((all.x_of(range.start) - 45.45).abs() < 0.01);
        assert!((all.x_of(range.end) - 954.55).abs() < 0.01);
        assert_eq!(all.moved(1e9, limits), all);
    }

    #[test]
    fn odd_traces_and_windows_are_no_problem() {
        for length_ns in [0.0, 1.0, u64::MAX as f64] {
            for width_px in [0.0, 5.0] {
                let limits = Limits {
                    start_ns: 0.0,
                    length_ns,
                    width_px,
                };
                let range = TimeRange {
                    start: Timestamp(0),
                    end: Timestamp(length_ns as u64),
                };
                let view = View::of(range, limits).zoomed(2.0, 1.0, limits);
                assert!(view.start_ns.is_finite() && view.ns_per_px > 0.0);
                assert!(view.range(width_px).duration() > 0);
            }
        }
    }

    #[test]
    fn a_range_is_shown_with_space_around_it() {
        let range = TimeRange {
            start: Timestamp(100_000_000),
            end: Timestamp(200_000_000),
        };
        let view = View::of(range, LIMITS);
        assert!((view.x_of(range.start) - 45.45).abs() < 0.01);
        assert!((view.x_of(range.end) - 954.55).abs() < 0.01);

        let moment = TimeRange {
            start: Timestamp(500_000),
            end: Timestamp(500_000),
        };
        let view = View::of(moment, LIMITS);
        assert!((view.x_of(moment.start) - 500.0).abs() < 1.0);
    }

    #[test]
    fn ruler_steps_are_round() {
        assert_eq!(ruler_step(1e5, 100.0), 1e7);
        assert_eq!(ruler_step(1.1e5, 100.0), 2e7);
        assert_eq!(ruler_step(3e5, 100.0), 5e7);
        assert_eq!(ruler_step(0.001, 100.0), 1.0);
    }
}
