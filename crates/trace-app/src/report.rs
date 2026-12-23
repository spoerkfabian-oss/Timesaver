//! The text that `trace-app stats` prints.

use std::fmt::{self, Write};

use trace_core::stats::{compare, frame_closest_to, frame_stats, longest_frame, top_consumers};
use trace_core::{FrameSeries, Trace};
use trace_format::Ending;

const ROWS: usize = 10;

/// Describes a whole trace.
pub(crate) fn report(trace: &Trace) -> String {
    let mut out = String::new();
    // Writing into a `String` cannot fail.
    let _ = write_report(&mut out, trace);
    out
}

fn write_report(out: &mut String, trace: &Trace) -> fmt::Result {
    match trace.ending {
        Ending::Clean => {}
        Ending::CutOff => writeln!(
            out,
            "WARNING: This trace was cut off (or is damaged). Everything before that is shown.\n"
        )?,
        Ending::Damaged => writeln!(
            out,
            "WARNING: Part of this trace is damaged. Everything before that is shown.\n"
        )?,
    }
    if trace.dropped() > 0 {
        writeln!(
            out,
            "WARNING: {} events were lost because a buffer was full. Times may be wrong;\n\
             record with a larger buffer (events_per_thread).\n",
            trace.dropped()
        )?;
    }

    writeln!(out, "Length: {}", duration(trace.end.0))?;
    writeln!(out, "\nThreads")?;
    for thread in &trace.threads {
        writeln!(out, "  {:<24} {:>9} zones", thread.name, thread.zones.len())?;
    }

    if !trace.frame_series.is_empty() {
        writeln!(
            out,
            "\n{:<18}{:>7}{:>11}{:>11}{:>11}{:>11}{:>11}{:>11}",
            "Frame times", "count", "min", "average", "p50", "p95", "p99", "max"
        )?;
    }
    for series in &trace.frame_series {
        let name = &trace.name(series.name).text;
        let Some(stats) = frame_stats(series) else {
            writeln!(out, "  {name:<16}{:>7}", 0)?;
            continue;
        };
        write!(out, "  {name:<16}{:>7}", stats.count)?;
        for time in [
            stats.min, stats.mean, stats.p50, stats.p95, stats.p99, stats.max,
        ] {
            write!(out, "{:>11}", duration(time))?;
        }
        writeln!(out)?;
    }

    writeln!(out, "\nTop {ROWS} time consumers (all threads)")?;
    writeln!(
        out,
        "  {:<24}{:>9}{:>13}{:>13}",
        "name", "count", "self", "with inner"
    )?;
    for consumer in top_consumers(trace, trace.range(), None).iter().take(ROWS) {
        writeln!(
            out,
            "  {:<24}{:>9}{:>13}{:>13}",
            trace.name(consumer.name).text,
            consumer.count,
            duration(consumer.self_time),
            duration(consumer.total)
        )?;
    }

    if let Some(series) = trace.frame_series.first() {
        write_slowest_frame(out, trace, series)?;
    }
    Ok(())
}

/// Shows what the slowest frame did differently from a typical one.
fn write_slowest_frame(out: &mut String, trace: &Trace, series: &FrameSeries) -> fmt::Result {
    let slowest = longest_frame(series);
    let typical = frame_stats(series).and_then(|stats| frame_closest_to(series, stats.p50));
    let (Some(slowest), Some(typical)) = (slowest, typical) else {
        return Ok(());
    };
    if slowest == typical {
        return Ok(());
    }
    writeln!(
        out,
        "\nSlowest frame: number {} at {} took {} (typical: number {} with {})",
        slowest.id.0,
        duration(slowest.range.start.0),
        duration(slowest.range.duration()),
        typical.id.0,
        duration(typical.range.duration())
    )?;
    writeln!(
        out,
        "  {:<24}{:>13}{:>13}",
        "largest differences", "slowest", "typical"
    )?;
    let differences = compare(trace, slowest.range, typical.range, Some(series.thread));
    for difference in differences.iter().take(5) {
        writeln!(
            out,
            "  {:<24}{:>13}{:>13}",
            trace.name(difference.name).text,
            duration(difference.first),
            duration(difference.second)
        )?;
    }
    Ok(())
}

/// Nanoseconds in a unit that is easy to read.
pub(crate) fn duration(nanoseconds: u64) -> String {
    let value = nanoseconds as f64;
    match nanoseconds {
        0..1_000 => format!("{nanoseconds} ns"),
        1_000..1_000_000 => format!("{:.1} µs", value / 1e3),
        1_000_000..1_000_000_000 => format!("{:.2} ms", value / 1e6),
        _ => format!("{:.2} s", value / 1e9),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trace_core::demo::{DemoConfig, write_demo};
    use trace_core::{TraceBuilder, load};
    use trace_format::{Chunk, EventBlock, ThreadId};

    #[test]
    fn durations_are_easy_to_read() {
        let texts = [999, 1_500, 16_670_000, 2_500_000_000].map(duration);
        assert_eq!(texts, ["999 ns", "1.5 µs", "16.67 ms", "2.50 s"]);
    }

    #[test]
    fn the_demo_report_explains_the_slowest_frame() {
        let config = DemoConfig {
            seed: 1,
            frames: 100,
        };
        let bytes = write_demo(Vec::new(), config).unwrap();
        let text = report(&load(&bytes[..]).unwrap());
        let (_, slowest) = text.split_once("Slowest frame: number 60 ").unwrap();
        assert!(slowest.lines().nth(2).unwrap().contains("Load Texture"));
        assert!(!text.contains("WARNING"));

        let cut = report(&load(&bytes[..bytes.len() - 5]).unwrap());
        assert!(cut.starts_with("WARNING: This trace was cut off"));
    }

    #[test]
    fn lost_events_are_mentioned() {
        let mut builder = TraceBuilder::default();
        let block = EventBlock {
            thread: ThreadId(0),
            dropped: 3,
            events: vec![],
        };
        builder.add(Chunk::Events(block)).unwrap();
        let text = report(&builder.finish(Ending::Clean));
        assert!(text.contains("3 events were lost"));
    }
}
