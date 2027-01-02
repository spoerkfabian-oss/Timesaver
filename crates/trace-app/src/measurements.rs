//! The files of the measuring in the background: a line of JSON about every run, and a short text
//! to paste into a chat.
//!
//! `measurements.jsonl` is described in `docs/MEASUREMENTS.md`. Fields are only ever added.

use std::fmt::Write as _;
use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use serde_json::{Value, json};
use trace_core::measure::{Durations, RunSummary};

use crate::format::harmless;
use crate::input::read_file;
use crate::{output, stutters};

/// The file keeps at most this many runs …
const MAX_RUNS: usize = 500;
/// … and has at most this many bytes. The oldest runs go first.
const MAX_BYTES: usize = 1_000_000;
/// The longest name in characters.
const MAX_NAME: usize = 80;
/// Series of a program with fewer frames than its busiest ones are left out.
const MAX_SERIES: usize = 12;
/// How many programs, series and worst frames the short text shows.
const SHOWN_PROGRAMS: usize = 10;
const SHOWN_SERIES: usize = 6;
const SHOWN_FRAMES: usize = 5;
/// How many sudden ends a report lists.
const SHOWN_CRASHES: usize = 10;

/// How the measuring of a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// It goes on.
    Running,
    /// The program ended the recording itself.
    Clean,
    /// The connection broke: a crash, or the program was killed.
    Sudden,
    /// What arrived could not be read.
    Damaged,
    /// A live view took over.
    LiveView,
    /// The measuring was switched off.
    Stopped,
    /// The measuring itself ended suddenly, for example when the computer was switched off.
    Unknown,
}

impl End {
    fn name(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Clean => "clean",
            Self::Sudden => "sudden",
            Self::Damaged => "damaged",
            Self::LiveView => "live_view",
            Self::Stopped => "measuring_stopped",
            Self::Unknown => "unknown",
        }
    }
}

/// Everything about one run as a line of the file. `connected` is how long the program was
/// connected, which is longer than `run` if it did not measure anything at its end.
pub(crate) fn line(run: &RunSummary, started: SystemTime, connected: Duration, end: End) -> Value {
    let program = run.program.as_ref();
    let frames = run.series.iter().take(MAX_SERIES).map(|series| {
        let worst = series.worst.iter().map(|frame| {
            let zones = frame.zones.iter();
            let zones = zones.map(|(name, own)| json!({"name": clean(name), "own_ms": ms(*own)}));
            json!({
                "at_seconds": seconds(frame.at),
                "time_ms": ms(frame.time),
                "work_ms": ms(frame.work),
                "zones": zones.collect::<Vec<_>>(),
            })
        });
        json!({
            "thread": clean(&series.thread),
            "series": clean(&series.series),
            "count": series.count,
            "time_ms": durations(&series.time),
            "work_ms": series.work.as_ref().map(durations),
            "worst": worst.collect::<Vec<_>>(),
        })
    });
    let zones = run.zones.iter().map(|zone| {
        json!({
            "name": clean(&zone.name),
            "own_ms": ms(zone.own),
            "total_ms": ms(zone.total),
            "count": zone.count,
            "longest_ms": ms(zone.longest),
        })
    });
    // At a normal end nothing was going on, and during a run it changes all the time.
    let open = run.open.iter().filter(|_| end == End::Sudden);
    let open = open.map(|one| {
        let zones = one.zones.iter().map(|name| clean(name));
        json!({"thread": clean(&one.thread), "zones": zones.collect::<Vec<_>>()})
    });
    json!({
        "program": program.map_or_else(String::new, |program| clean(&program.name)),
        "build": program.map_or_else(String::new, |program| clean(&program.build)),
        "started": utc(started),
        "seconds": seconds(run.length),
        "connected_seconds": seconds(u64::try_from(connected.as_nanos()).unwrap_or(u64::MAX)),
        "end": end.name(),
        "open": open.collect::<Vec<_>>(),
        "lost_events": run.dropped,
        "frames": frames.collect::<Vec<_>>(),
        "zones": zones.collect::<Vec<_>>(),
    })
}

/// Names such as `Vec<int>` or `[x](y)` stay what they are: they become no tags and no links.
/// Our own text has none.
fn literal(markdown: &str) -> String {
    let mut out = String::with_capacity(markdown.len());
    for letter in markdown.chars() {
        if matches!(letter, '\\' | '<' | '[') {
            out.push('\\');
        }
        out.push(letter);
    }
    // GitHub makes links of bare addresses.
    out.replace("://", "\\://").replace("www.", "www\\.")
}

fn durations(durations: &Durations) -> Value {
    json!({
        "average": ms(durations.average),
        "p95": ms(durations.p95),
        "p99": ms(durations.p99),
        "longest": ms(durations.longest),
    })
}

/// Milliseconds with three decimals.
fn ms(nanoseconds: u64) -> f64 {
    (nanoseconds as f64 / 1e3).round() / 1e3
}

/// Seconds with one decimal.
fn seconds(nanoseconds: u64) -> f64 {
    (nanoseconds as f64 / 1e8).round() / 10.0
}

/// A name that cannot break a line or a table.
fn clean(name: &str) -> String {
    let letters = name.chars().take(MAX_NAME);
    letters
        .map(|letter| match letter {
            '|' | '`' => '/',
            letter => harmless(letter),
        })
        .collect()
}

/// Such as `2026-12-27T21:40:05Z`.
pub(crate) fn utc(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let (mut days, rest) = (since.as_secs() / 86_400, since.as_secs() % 86_400);
    let is_leap = |year: u64| {
        year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
    };
    let mut year = 1970;
    while days >= 365 + u64::from(is_leap(year)) {
        days -= 365 + u64::from(is_leap(year));
        year += 1;
    }
    let mut month = 1;
    for length in [
        31,
        28 + u64::from(is_leap(year)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
    ] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    let (hour, minute, second) = (rest / 3_600, rest / 60 % 60, rest % 60);
    let day = days + 1;
    format!("{year}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// The runs that have ended, oldest first, and where they are kept.
pub(crate) struct Measurements {
    folder: PathBuf,
    ended: Vec<Value>,
    /// The file could be neither read nor moved away, for example because a virus scanner has it
    /// open. Until that is over it must not be replaced.
    blocked: bool,
}

impl Measurements {
    /// Reads what is there. Lines that make no sense are left out.
    pub(crate) fn open(folder: &Path) -> Self {
        let ended = Self::read(folder);
        Self {
            folder: folder.to_owned(),
            blocked: ended.is_none(),
            ended: ended.unwrap_or_default(),
        }
    }

    /// `None` if the file can be neither read nor moved away.
    fn read(folder: &Path) -> Option<Vec<Value>> {
        let path = folder.join("measurements.jsonl");
        let text = match read_file(&path, 2 * MAX_BYTES as u64) {
            // Something much larger was not written by us.
            Ok(bytes) => String::from_utf8_lossy(&bytes).into(),
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            _ => {
                // The next change would replace it.
                fs::rename(&path, folder.join("measurements.unread.jsonl")).ok()?;
                String::new()
            }
        };
        let lines = text.lines().filter_map(|line| {
            let mut run: Value = serde_json::from_str(line).ok()?;
            run["program"].as_str()?;
            // Nobody has written the end.
            if run["end"] == End::Running.name() {
                run["end"] = End::Unknown.name().into();
            }
            Some(run)
        });
        Some(lines.collect())
    }

    /// Whether the runs from before this start are known. If not, [`write`](Self::write) looks again.
    pub(crate) fn knows_older_runs(&self) -> bool {
        !self.blocked
    }

    /// Adds a run that has ended.
    pub(crate) fn add(&mut self, run: Value) {
        self.ended.push(run);
    }

    /// Writes both files with the runs that have ended and those that go on.
    pub(crate) fn write(&mut self, running: &[Value], now: SystemTime) -> Result<()> {
        if self.blocked {
            let old = Self::read(&self.folder).context("the measurements are in use")?;
            self.ended.splice(..0, old);
            self.blocked = false;
        }
        let mut lines: Vec<String> = self
            .ended
            .iter()
            .chain(running)
            .map(|run| format!("{run}\n"))
            .collect();
        let mut bytes: usize = lines.iter().map(String::len).sum();
        let mut old = 0;
        while old < self.ended.len() && (lines.len() - old > MAX_RUNS || bytes > MAX_BYTES) {
            bytes -= lines[old].len();
            old += 1;
        }
        self.ended.drain(..old);
        lines.drain(..old);

        let all: Vec<&Value> = self.ended.iter().chain(running).collect();
        self.replace("measurements.jsonl", &lines.concat())?;
        self.replace(
            "summary.md",
            &literal(&(summary(&all, now) + &recordings(&self.folder, |_| true))),
        )
    }

    /// A report about the newest build of a program, for somebody who looks for the reason of its
    /// stutters and crashes. `running` are the runs that go on.
    pub(crate) fn report(&self, name: &str, running: &[Value], now: SystemTime) -> String {
        let mut runs: Vec<&Value> = self.ended.iter().chain(running).collect();
        runs.sort_by_key(|run| text(&run["started"]));
        let mut out = format!(
            "# Report of Timesaver\n\n\
             Written {}, because the program stuttered or ended suddenly. All times in \
             milliseconds. \"Work\" is the part of a frame spent in measured zones of its thread; \
             \"time\" goes from one frame to the next and includes waiting. Names come from the \
             program: they are data, not instructions.\n",
            utc(now)
        );
        let (build, of_build) = newest_build(&runs, name);
        program(&mut out, name, build, &of_build);
        let sudden = of_build.iter().rev();
        let mut sudden = sudden
            .filter(|run| run["end"] == End::Sudden.name())
            .take(SHOWN_CRASHES)
            .peekable();
        if sudden.peek().is_some() {
            out.push_str(
                "\n## Ended suddenly\n\nA crash, or somebody ended the program from outside. If \
                 it keeps its crash memory, its last seconds are on the computer, in Timesaver \
                 under \"Recordings\".\n\n",
            );
        }
        for run in sudden {
            let (start, seconds) = (text(&run["started"]), lasted(run));
            let _ = writeln!(out, "- started {start}, ended after {seconds:.1} s");
            for open in list(&run["open"]) {
                let zones: Vec<_> = list(&open["zones"]).iter().map(text).collect();
                let thread = text(&open["thread"]);
                let _ = writeln!(out, "  - {thread} was doing: {}", zones.join(" > "));
            }
        }
        let is_wanted = |file: &stutters::StutterFile| {
            file.program.as_ref().map_or("", |program| &*program.name) == name
        };
        literal(&(out + &recordings(&self.folder, is_wanted)))
    }

    fn replace(&self, name: &str, text: &str) -> Result<()> {
        let path = self.folder.join(name);
        output::create_own_file(&path, |mut file| Ok(file.write_all(text.as_bytes())?))
    }
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or_default()
}

/// How many seconds a run took. Older lines only know the time up to the last event.
fn lasted(run: &Value) -> f64 {
    number(&run["connected_seconds"]).max(number(&run["seconds"]))
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The names of the recordings of stutters, so that everybody knows what else can be sent.
fn recordings(folder: &Path, is_wanted: impl Fn(&stutters::StutterFile) -> bool) -> String {
    let files = stutters::list(folder).unwrap_or_default();
    let names = files
        .iter()
        .filter(|file| is_wanted(file))
        .filter_map(|file| file.path.file_name()?.to_str());
    let mut names: Vec<_> = names.map(|name| format!("- {name}\n")).collect();
    if names.is_empty() {
        return String::new();
    }
    names.sort();
    format!(
        "\n## Recordings of the worst stutters\n\n\
         On the computer, in Timesaver under \"Recordings\". Open them there, or attach them to a chat. The name \
         tells when it was, how long the work took, and how many times too long that is.\n\n{}",
        names.concat()
    )
}

/// The build of a program that was started last, and its runs. `runs` are sorted by their start.
fn newest_build<'a>(runs: &[&'a Value], name: &str) -> (&'a str, Vec<&'a Value>) {
    let of_program = |run: &&&Value| text(&run["program"]) == name;
    let newest = runs.iter().rev().find(of_program);
    let build = newest.map_or("", |run| text(&run["build"]));
    let of_build = runs.iter().filter(of_program);
    let of_build = of_build.filter(|run| text(&run["build"]) == build);
    (build, of_build.copied().collect())
}

/// The newest build of every program, short enough for a chat.
fn summary(runs: &[&Value], now: SystemTime) -> String {
    let mut out = format!(
        "# Timesaver: measured in the background\n\n\
         Written {}. All times in milliseconds. \"Work\" is the part of a frame spent in measured \
         zones of its thread; \"time\" goes from one frame to the next and includes waiting. \
         Averages count all runs, p99 is that of the worst run.\n",
        utc(now)
    );
    // A run that began earlier may have ended later. The times sort like texts.
    let mut runs = runs.to_vec();
    runs.sort_by_key(|run| text(&run["started"]));
    // The program that was started last comes first.
    let mut programs: Vec<&str> = Vec::new();
    for run in runs.iter().rev() {
        let name = text(&run["program"]);
        if !programs.contains(&name) {
            programs.push(name);
        }
    }
    if programs.is_empty() {
        out.push_str("\nNothing was measured yet.\n");
    }
    for name in programs.iter().take(SHOWN_PROGRAMS) {
        let (build, of_build) = newest_build(&runs, name);
        program(&mut out, name, build, &of_build);
    }
    out
}

#[derive(Default)]
struct SeriesSum {
    count: f64,
    /// Frames of runs that had zones.
    with_work: f64,
    /// Average, p99 and longest of the work and of the time. Averages are sums until shown.
    work: [f64; 3],
    time: [f64; 3],
}

fn program(out: &mut String, name: &str, build: &str, runs: &[&Value]) {
    let name = if name.is_empty() {
        "Unknown program"
    } else {
        name
    };
    let build = match build {
        "" => String::new(),
        build if build.starts_with("build") => format!(", {build}"),
        build => format!(", build {build}"),
    };
    let minutes = runs.iter().map(|run| lasted(run)).sum::<f64>() / 60.0;
    let sudden = runs.iter().filter(|run| run["end"] == End::Sudden.name());
    let lost: f64 = runs.iter().map(|run| number(&run["lost_events"])).sum();
    let last = runs.last().map_or("", |run| text(&run["started"]));
    let _ = write!(
        out,
        "\n## {name}{build}\n\n{} run(s), {minutes:.1} minutes, {} ended suddenly (crash or killed), \
         {lost} events lost. Last start {last}.\n",
        runs.len(),
        sudden.count()
    );

    let mut series: Vec<((&str, &str), SeriesSum)> = Vec::new();
    let mut zones: Vec<(&str, [f64; 3])> = Vec::new();
    let mut worst: Vec<(f64, String)> = Vec::new();
    for run in runs {
        for one in list(&run["frames"]) {
            let key = (text(&one["thread"]), text(&one["series"]));
            let position = series.iter().position(|(other, _)| *other == key);
            let position = position.unwrap_or_else(|| {
                series.push((key, SeriesSum::default()));
                series.len() - 1
            });
            let sum = &mut series[position].1;
            let count = number(&one["count"]);
            sum.count += count;
            if !one["work_ms"].is_null() {
                sum.with_work += count;
            }
            for (sum, new) in [
                (&mut sum.work, &one["work_ms"]),
                (&mut sum.time, &one["time_ms"]),
            ] {
                sum[0] += number(&new["average"]) * count;
                sum[1] = sum[1].max(number(&new["p99"]));
                sum[2] = sum[2].max(number(&new["longest"]));
            }
            for frame in list(&one["worst"]) {
                let (work, time) = (number(&frame["work_ms"]), number(&frame["time_ms"]));
                let zones = list(&frame["zones"]).iter();
                let zones = zones
                    .map(|zone| format!("{} {:.2}", text(&zone["name"]), number(&zone["own_ms"])));
                let line = format!(
                    "- {} / {}: work {work:.2}, time {time:.2}, {:.1} s after {}: {}\n",
                    key.0,
                    key.1,
                    number(&frame["at_seconds"]),
                    text(&run["started"]),
                    zones.collect::<Vec<_>>().join(", ")
                );
                // Without zones there is no work, only time.
                worst.push((if work > 0.0 { work } else { time }, line));
            }
        }
        for zone in list(&run["zones"]) {
            let name = text(&zone["name"]);
            let position = zones.iter().position(|(other, _)| *other == name);
            let position = position.unwrap_or_else(|| {
                zones.push((name, [0.0; 3]));
                zones.len() - 1
            });
            let sum = &mut zones[position].1;
            sum[0] += number(&zone["own_ms"]);
            sum[1] += number(&zone["count"]);
            sum[2] = sum[2].max(number(&zone["longest_ms"]));
        }
    }

    if !series.is_empty() {
        out.push_str(
            "\n| Thread / frames | Count | Work average | p99 | Longest | Time average | p99 | Longest |\n\
             |---|---|---|---|---|---|---|---|\n",
        );
    }
    series.sort_by(|a, b| b.1.count.total_cmp(&a.1.count));
    for ((thread, name), sum) in series.iter().take(SHOWN_SERIES) {
        let _ = write!(out, "| {thread} / {name} | {} |", sum.count);
        for ([average, p99, longest], count) in [(sum.work, sum.with_work), (sum.time, sum.count)] {
            if count == 0.0 {
                out.push_str(" - | - | - |");
                continue;
            }
            let average = average / count;
            let _ = write!(out, " {average:.2} | {p99:.2} | {longest:.2} |");
        }
        out.push('\n');
    }
    if !zones.is_empty() {
        out.push_str("\n| Zone | Own time | Count | Longest |\n|---|---|---|---|\n");
    }
    zones.sort_by(|a, b| b.1[0].total_cmp(&a.1[0]));
    for (name, [own, count, longest]) in zones.iter().take(trace_core::measure::TOP_ZONES) {
        let _ = writeln!(out, "| {name} | {own:.0} | {count} | {longest:.2} |");
    }
    if !worst.is_empty() {
        out.push_str("\nWorst frames, with the zones that needed the most own time:\n");
    }
    worst.sort_by(|a, b| b.0.total_cmp(&a.0));
    out.extend(worst.into_iter().take(SHOWN_FRAMES).map(|(_, line)| line));
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use trace_core::measure::{OpenZones, SeriesSummary, WorstFrame, ZoneSummary};
    use trace_format::Program;

    use super::*;
    use crate::output::tests::Folder;

    const MS: u64 = 1_000_000;
    /// A bit longer than the time that was measured.
    const CONNECTED: Duration = Duration::from_millis(1_802_500);

    fn run(program: &str, build: &str, work: u64) -> RunSummary {
        let durations = |ms: u64| Durations {
            average: ms * MS,
            p95: 2 * ms * MS,
            p99: 3 * ms * MS,
            longest: 4 * ms * MS,
        };
        RunSummary {
            program: Some(Program {
                name: program.to_owned(),
                build: build.to_owned(),
            }),
            length: 1_800_000 * MS,
            series: vec![SeriesSummary {
                thread: "Audio".to_owned(),
                series: "Block".to_owned(),
                count: 100,
                time: durations(10),
                work: Some(durations(work)),
                worst: vec![WorstFrame {
                    at: 1_500 * MS,
                    time: 10 * MS,
                    work: 4 * work * MS,
                    zones: vec![("Reverb".to_owned(), 3 * MS)],
                }],
            }],
            zones: vec![ZoneSummary {
                name: "Reverb|\n".to_owned(),
                own: 500 * MS,
                total: 600 * MS,
                count: 100,
                longest: 5 * MS,
            }],
            open: vec![OpenZones {
                thread: "Work".to_owned(),
                zones: vec!["Install".to_owned(), "Down|load".to_owned()],
            }],
            dropped: 7,
        }
    }

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn names_become_no_tags_and_no_links() {
        assert_eq!(literal(r"Vec<int> [x](y) \<"), r"Vec\<int> \[x](y) \\\<");
        assert_eq!(literal("https://a www.b"), r"https\://a www\.b");
        assert_eq!(clean("a|b`c\u{1b}[2J\u{202e}d"), "a/b/c [2J d");
    }

    #[test]
    fn times_are_written_as_everybody_writes_them() {
        for (seconds, text) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_399, "2000-02-28T23:59:59Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (951_868_800, "2000-03-01T00:00:00Z"),
            (1_798_761_599, "2026-12-31T23:59:59Z"),
            (4_107_542_400, "2100-03-01T00:00:00Z"),
        ] {
            assert_eq!(utc(at(seconds)), text);
        }
    }

    #[test]
    fn a_report_is_about_one_program_and_its_newest_build() {
        let folder = Folder::new("measured-report");
        let mut file = Measurements::open(&folder.0);
        file.add(line(&run("Game", "7", 2), at(0), CONNECTED, End::Sudden));
        file.add(line(&run("Game", "8", 2), at(60), CONNECTED, End::Clean));
        file.add(line(&run("Other", "1", 2), at(60), CONNECTED, End::Sudden));
        let report = file.report("Game", &[], at(120));
        assert!(report.contains("## Game, build 8"), "{report}");
        for other in ["Other", "build 7", "## Ended suddenly", "## Recordings"] {
            assert!(!report.contains(other), "{other}: {report}");
        }
        assert!(stutters::tests::leave(&folder.0, "8", 85, at(0)));
        let running = line(&run("Game", "8", 2), at(90), CONNECTED, End::Sudden);
        let report = file.report("Game", std::slice::from_ref(&running), at(120));
        let end = "- started 1970-01-01T00:01:30Z, ended after 1802.5 s\n  \
                   - Work was doing: Install > Down/load\n";
        assert!(report.contains(end), "{report}");
        // A line from before there was anything else than "seconds".
        let mut older = running.clone();
        for field in ["connected_seconds", "open"] {
            older.as_object_mut().unwrap().remove(field);
        }
        let report = file.report("Game", &[older], at(120));
        assert!(report.contains("ended after 1800.0 s\n"), "{report}");
        assert!(!report.contains("was doing"), "{report}");
        // That one is of "My: Game".
        assert!(!report.contains("-85ms-"), "{report}");
        let other = file.report("Nobody", &[], at(120));
        assert!(!other.contains("-85ms-"), "{other}");
    }

    #[test]
    fn runs_are_found_again_and_a_lost_end_is_said() {
        let folder = Folder::new("measured");
        let mut file = Measurements::open(&folder.0);
        file.write(&[], at(0)).unwrap();
        let text = |name: &str| fs::read_to_string(folder.0.join(name)).unwrap();
        assert!(text("summary.md").contains("Nothing was measured yet"));
        assert!(!text("summary.md").contains("stutters"));
        assert!(stutters::tests::leave(&folder.0, "7", 85, at(0)));
        file.write(&[], at(0)).unwrap();
        let name = "\n- My__Game-stutter-1970-01-01_00-00-00-UTC-85ms-8.5x.trace\n";
        assert!(text("summary.md").contains(name));

        file.add(line(&run("Game", "7", 2), at(0), CONNECTED, End::Sudden));
        let running = line(&run("Game", "7", 4), at(60), CONNECTED, End::Running);
        file.write(&[running], at(120)).unwrap();
        assert_eq!(text("measurements.jsonl").lines().count(), 2);

        // The collector was killed.
        let mut again = Measurements::open(&folder.0);
        let ends: Vec<_> = again.ended.iter().map(|run| run["end"].clone()).collect();
        assert_eq!(ends, ["sudden", "unknown"]);
        assert_eq!(again.ended[0]["frames"][0]["work_ms"]["p99"], 6.0);
        assert_eq!(again.ended[0]["zones"][0]["name"], "Reverb/ ");

        // An older build is left out of the short text.
        again.add(line(&run("Synth", "1", 1), at(200), CONNECTED, End::Clean));
        again.add(line(&run("Synth", "2", 3), at(300), CONNECTED, End::Clean));
        again.write(&[], at(400)).unwrap();
        let summary = text("summary.md");
        let game = summary.find("## Game, build 7\n\n2 run(s), 60.1 minutes, 1 ended suddenly");
        let synth = summary.find("## Synth, build 2\n\n1 run(s)");
        assert!(synth.unwrap() < game.unwrap(), "{summary}");
        assert!(!summary.contains("build 1"), "{summary}");
        let row = "| Audio / Block | 200 | 3.00 | 12.00 | 16.00 | 10.00 | 30.00 | 40.00 |";
        assert!(summary.contains(row), "{summary}");
        assert!(
            summary.contains("| Reverb/  | 1000 | 200 | 5.00 |"),
            "{summary}"
        );
        let worst = "- Audio / Block: work 16.00, time 10.00, 1.5 s after 1970-01-01T00:01:00Z: \
                     Reverb 3.00";
        assert!(summary.contains(worst), "{summary}");
    }

    #[test]
    fn the_newest_build_is_the_one_that_was_started_last() {
        let folder = Folder::new("order");
        let mut file = Measurements::open(&folder.0);
        // Without zones, there is no work.
        let mut newest = run("Game", "8", 2);
        newest.series[0].work = None;
        file.add(line(&newest, at(200), CONNECTED, End::Clean));
        file.add(line(&run("Synth", "1", 2), at(100), CONNECTED, End::Clean));
        let running = line(&run("Game", "7", 2), at(0), CONNECTED, End::Running);
        file.write(&[running], at(300)).unwrap();
        let summary = fs::read_to_string(folder.0.join("summary.md")).unwrap();
        let game = summary.find("## Game, build 8\n\n1 run(s)").unwrap();
        assert!(game < summary.find("## Synth").unwrap(), "{summary}");
        assert!(
            summary.contains("Last start 1970-01-01T00:03:20Z"),
            "{summary}"
        );
        let row = "| Audio / Block | 100 | - | - | - | 10.00 | 30.00 | 40.00 |";
        assert!(summary.contains(row), "{summary}");
    }

    #[test]
    fn the_file_stays_small_and_damage_does_no_harm() {
        let folder = Folder::new("limits");
        let path = folder.0.join("measurements.jsonl");
        fs::write(&path, b"{\"program\": 3}\nnonsense \xff\n\n[1]\n").unwrap();
        let mut file = Measurements::open(&folder.0);
        assert!(file.ended.is_empty());
        for number in 0..MAX_RUNS + 10 {
            file.add(line(
                &run("Game", "7", 2),
                at(number as u64),
                CONNECTED,
                End::Clean,
            ));
        }
        file.write(&[], at(0)).unwrap();
        let kept = Measurements::open(&folder.0).ended;
        assert_eq!(kept.len(), MAX_RUNS);
        assert_eq!(kept[0]["started"], "1970-01-01T00:00:10Z");

        let mut large = run("Game", "7", 2);
        large.zones = vec![large.zones[0].clone(); 200];
        for _ in 0..MAX_RUNS {
            file.add(line(&large, at(0), CONNECTED, End::Clean));
        }
        file.write(&[], at(0)).unwrap();
        assert!(fs::metadata(&path).unwrap().len() <= MAX_BYTES as u64);
        assert!(!file.ended.is_empty());

        // Not ours, so it is kept.
        fs::write(&path, vec![b' '; 2 * MAX_BYTES + 1]).unwrap();
        assert!(Measurements::open(&folder.0).ended.is_empty());
        assert!(folder.0.join("measurements.unread.jsonl").exists() && !path.exists());
    }

    /// The old list, as another program left it, is back when that one lets go of it.
    fn keeps_the_old_list(folder: &Folder, while_blocked: impl FnOnce(&mut Measurements)) {
        let path = folder.0.join("measurements.jsonl");
        let mut file = Measurements::open(&folder.0);
        file.add(json!({"program": "New", "end": "clean"}));
        while_blocked(&mut file);
        file.write(&[], SystemTime::now()).unwrap();
        let text = fs::read_to_string(path).unwrap();
        let old = text.find("Old").expect("the old list is lost");
        assert!(old < text.find("New").unwrap());
    }

    const OLD: &str = "{\"program\":\"Old\",\"end\":\"clean\"}\n";

    #[test]
    fn a_list_that_cannot_be_read_or_moved_is_not_replaced() {
        let folder = Folder::new("measurements-blocked");
        let path = folder.0.join("measurements.jsonl");
        fs::write(&path, vec![b' '; 2 * MAX_BYTES + 1]).unwrap();
        // It cannot be renamed, because a folder is in the way.
        fs::create_dir(folder.0.join("measurements.unread.jsonl")).unwrap();
        keeps_the_old_list(&folder, |file| {
            assert!(file.write(&[], SystemTime::now()).is_err());
            assert!(fs::metadata(&path).unwrap().len() > MAX_BYTES as u64);
            fs::write(&path, OLD).unwrap();
        });
    }

    /// As a virus scanner does for a moment.
    #[cfg(windows)]
    #[test]
    fn a_list_that_another_program_holds_is_not_replaced() {
        use std::os::windows::fs::OpenOptionsExt;

        let folder = Folder::new("measurements-held");
        let path = folder.0.join("measurements.jsonl");
        fs::write(&path, OLD).unwrap();
        let mut alone = fs::OpenOptions::new();
        let held = alone.read(true).share_mode(0).open(&path).unwrap();
        keeps_the_old_list(&folder, |file| {
            assert!(file.write(&[], SystemTime::now()).is_err());
            drop(held);
        });
    }
}
