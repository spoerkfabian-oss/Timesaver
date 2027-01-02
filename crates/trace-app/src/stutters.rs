//! Short recordings of the worst stutters, which the measuring in the background keeps.
//!
//! The name of a file tells everything that is needed to choose which ones to keep, so there is no
//! list that could disagree with the folder. See `docs/MEASUREMENTS.md`.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::io::{self, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::Result;
use trace_core::TimeRange;
use trace_core::measure::Stutter;
use trace_format::{
    Chunk, Compression, Program, StringDef, StringId, ThreadId, Timestamp, TraceReader,
    TraceWriter, WriteError,
};

use crate::format::duration;
use crate::input;
use crate::markers::{self, Marker, PALETTE};
use crate::output;

/// A recording begins this long before the stutter, in nanoseconds …
const BEFORE: u64 = 2_000_000_000;
/// … and goes on for this long after it.
const AFTER: u64 = 1_000_000_000;
/// So much of what a program sent last is in memory, in nanoseconds and bytes.
const REACH: u64 = 15_000_000_000;
const MAX_BYTES: usize = 8 << 20;
/// While a stutter waits for what comes after it, there may be this much.
const MAX_WAITING_BYTES: usize = 4 * MAX_BYTES;
/// The last events of a thread stay longer: it may hang, and they tell in what.
const LONGEST_HANG: u64 = 60_000_000_000;
/// More names of threads are only kept if there are events of them.
const MAX_THREADS: usize = 1_000;
/// So many recordings are kept for each program, and for all together.
const PER_PROGRAM: usize = 5;
const ALL: usize = 30;
/// Older ones are the first to make room.
const FRESH: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Events of one thread, as they are in a file.
struct Part {
    thread: ThreadId,
    first: Timestamp,
    last: Timestamp,
    bytes: Vec<u8>,
}

/// The last seconds of a running program.
#[derive(Default)]
pub(crate) struct Recent {
    program: Option<Program>,
    strings: BTreeMap<StringId, StringDef>,
    threads: BTreeMap<ThreadId, String>,
    /// More names of threads than this are worth a look at which are still needed.
    most_threads: usize,
    parts: VecDeque<Part>,
    bytes: usize,
    newest: Timestamp,
    /// When old parts were forgotten the last time.
    tidied: Timestamp,
    /// The worst stutter that has not been saved yet.
    waiting: Option<Stutter>,
    /// Stutters before this moment are in a recording, or were not bad enough.
    done: Timestamp,
}

impl Recent {
    /// Call [`save`](Self::save) after each chunk, which also forgets what is too old.
    pub(crate) fn add(&mut self, chunk: &Chunk) {
        match chunk {
            Chunk::Program(program) => self.program = Some(program.clone()),
            Chunk::Strings(strings) => {
                let strings = strings.iter().map(|string| (string.id, string.clone()));
                self.strings.extend(strings);
            }
            Chunk::Threads(threads) => {
                let threads = threads.iter().map(|one| (one.id, one.name.clone()));
                self.threads.extend(threads);
                // Not after every new one, because that takes long if all of them are needed.
                if self.threads.len() > self.most_threads.max(MAX_THREADS) {
                    let used: BTreeSet<_> = self.parts.iter().map(|part| part.thread).collect();
                    self.threads.retain(|id, _| used.contains(id));
                    self.most_threads = 2 * self.threads.len();
                }
            }
            Chunk::Events(block) => {
                let times = || block.events.iter().map(|event| event.time);
                let (Some(first), Some(last)) = (times().min(), times().max()) else {
                    return;
                };
                let bytes = without_header(Compression::Lz4, |writer| {
                    writer.write_events(block.thread, block.dropped, &block.events)
                });
                // It was just read, so it can be written.
                let Ok(bytes) = bytes else { return };
                self.newest = self.newest.max(last);
                self.bytes += bytes.len();
                self.parts.push_back(Part {
                    thread: block.thread,
                    first,
                    last,
                    bytes,
                });
            }
            Chunk::End(_) => {}
        }
    }

    /// Forgets what is too old or too much. Only after looking for a stutter in the newest events:
    /// what a thread did before it hung is old by then.
    fn forget(&mut self) {
        // Looking at all of them once a second is enough.
        let is_time = self.newest.since(self.tidied) >= 1_000_000_000;
        if !is_time && self.bytes <= MAX_BYTES {
            return;
        }
        self.tidied = self.newest;
        // Where the last two parts of each thread begin to count. Two, because the end of a hang
        // may arrive before the end of its frame.
        let mut latest: BTreeMap<ThreadId, [Timestamp; 2]> = BTreeMap::new();
        for part in &self.parts {
            let last = latest.entry(part.thread).or_default();
            *last = [last[1], part.last];
        }
        let needed = self.waiting.as_ref().map(|one| self.range(one).start);
        let (newest, bytes) = (self.newest, &mut self.bytes);
        // The oldest come first.
        self.parts.retain(|part| {
            let is_needed = needed.is_some_and(|start| part.last >= start);
            let is_latest =
                latest[&part.thread][0] <= part.last && newest.since(part.last) <= LONGEST_HANG;
            let keep = if is_needed || is_latest {
                *bytes <= MAX_WAITING_BYTES
            } else {
                *bytes <= MAX_BYTES && newest.since(part.last) <= REACH
            };
            if !keep {
                *bytes -= part.bytes.len();
            }
            keep
        });
    }

    /// Remembers a stutter until what comes after it has arrived too.
    pub(crate) fn stuttered(&mut self, stutter: Stutter) {
        let worst = self.waiting.as_ref().map_or(0.0, Stutter::times_too_long);
        if stutter.begin >= self.done && stutter.times_too_long() > worst {
            self.waiting = Some(stutter);
        }
    }

    /// Saves the waiting stutter if it is one of the worst, and if everything after it is there
    /// or nothing more will come. Returns whether there is a new file.
    pub(crate) fn save(&mut self, folder: &Path, ended: bool, now: SystemTime) -> Result<bool> {
        let saved = self.save_waiting(folder, ended, now);
        self.forget();
        saved
    }

    fn save_waiting(&mut self, folder: &Path, ended: bool, now: SystemTime) -> Result<bool> {
        let full = self.bytes >= MAX_WAITING_BYTES;
        let complete =
            |stutter: &mut Stutter| ended || full || self.newest.since(stutter.end) >= AFTER;
        let Some(stutter) = self.waiting.take_if(complete) else {
            return Ok(false);
        };
        self.done = stutter.end.max(self.newest);
        let is_in = |part: &Part| part.last >= stutter.begin && part.first <= stutter.end;
        if !self.parts.iter().any(is_in) {
            // Too much was measured. The numbers are still there.
            return Ok(false);
        }
        let program = self.program.clone().unwrap_or_default();
        let mut files = list(folder)?;
        if !is_wanted(&files, &program, tenths(&stutter), now) {
            return Ok(false);
        }
        let range = self.range(&stutter);
        let path = folder.join(name_of(&program, &stutter, now));
        output::create_file(&path, false, |mut file| {
            Ok(file.write_all(&self.file(range)?)?)
        })?;
        let marker = Marker {
            name: markers::clean_name(&format!(
                "Stutter: {} / {}, {} of work",
                stutter.thread,
                stutter.series,
                duration(stutter.work)
            )),
            range: TimeRange {
                start: stutter.begin,
                end: stutter.end,
            },
            color: PALETTE[0],
            id: 0,
        };
        // Without the marker, the recording still helps.
        let _ = markers::store(&markers::file_for(&path), &[marker]);
        files.extend(StutterFile::at(path.clone()));
        make_room(files, &path, &program, now);
        Ok(true)
    }

    fn range(&self, stutter: &Stutter) -> TimeRange {
        TimeRange {
            start: Timestamp(stutter.begin.0.saturating_sub(BEFORE)),
            end: Timestamp(stutter.end.0.saturating_add(AFTER)),
        }
    }

    /// The bytes of a trace with everything in this range.
    fn file(&self, range: TimeRange) -> Result<Vec<u8>, WriteError> {
        let parts = || {
            let parts = self.parts.iter();
            parts.filter(|part| part.last >= range.start && part.first <= range.end)
        };
        let mut writer = TraceWriter::new(Vec::new(), Compression::Lz4)?;
        if let Some(program) = &self.program {
            writer.write_program(program)?;
        }
        let strings: Vec<_> = self.strings.values().cloned().collect();
        writer.write_strings(&strings)?;
        let threads = self.threads.iter();
        let threads = threads.filter(|(id, _)| parts().any(|part| part.thread == **id));
        let threads: Vec<_> = threads
            .map(|(&id, name)| trace_format::ThreadDef {
                id,
                name: name.clone(),
            })
            .collect();
        writer.write_threads(&threads)?;
        for part in parts() {
            writer.output_mut().extend_from_slice(&part.bytes);
        }
        let end = parts().map(|part| part.last).max();
        writer.finish(end.unwrap_or(range.end))
    }
}

/// What `write` writes, to be put into a file that has a header already.
fn without_header(
    compression: Compression,
    write: impl FnOnce(&mut TraceWriter<Vec<u8>>) -> Result<(), WriteError>,
) -> Result<Vec<u8>, WriteError> {
    let mut writer = TraceWriter::new(Vec::new(), compression)?;
    writer.output_mut().clear();
    write(&mut writer)?;
    Ok(std::mem::take(writer.output_mut()))
}

/// A recording of a stutter in the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StutterFile {
    pub(crate) path: PathBuf,
    pub(crate) program: Option<Program>,
    /// How long it took, in milliseconds.
    pub(crate) milliseconds: u64,
    /// How many tenths of the limit the work was.
    tenths: u64,
    pub(crate) written: Option<SystemTime>,
    pub(crate) bytes: u64,
}

impl StutterFile {
    /// `None` for all other files.
    fn at(path: PathBuf) -> Option<Self> {
        let (milliseconds, tenths) = parse(path.file_name()?.to_str()?)?;
        let about = fs::metadata(&path).ok().filter(fs::Metadata::is_file)?;
        Some(Self {
            program: program_in(&path),
            path,
            milliseconds,
            tenths,
            written: about.modified().ok(),
            bytes: about.len(),
        })
    }

    fn is_fresh(&self, now: SystemTime) -> bool {
        let age = self.written.and_then(|time| now.duration_since(time).ok());
        age.unwrap_or_default() < FRESH
    }

    pub(crate) fn delete(&self) -> io::Result<()> {
        for path in [&self.path, &markers::file_for(&self.path)] {
            match fs::remove_file(path) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }
}

fn program_in(path: &Path) -> Option<Program> {
    let mut reader = TraceReader::new(BufReader::new(input::open(path).ok()?)).ok()?;
    match reader.next_chunk() {
        Ok(Some(Chunk::Program(program))) => Some(program),
        _ => None,
    }
}

/// Such as `Game-stutter-2026-12-31_17-43-40-UTC-85ms-5.2x.trace`.
fn name_of(program: &Program, stutter: &Stutter, now: SystemTime) -> String {
    let letters = program.name.chars().take(40);
    let name: String = letters
        .map(|letter| {
            if letter.is_alphanumeric() {
                letter
            } else {
                '_'
            }
        })
        .collect();
    let name = if name.is_empty() { "Program" } else { &name };
    let time = crate::measurements::utc(now);
    let time = time
        .trim_end_matches('Z')
        .replace(':', "-")
        .replace('T', "_");
    let milliseconds = (stutter.work as f64 / 1e6).round();
    let tenths = tenths(stutter);
    let (whole, rest) = (tenths / 10, tenths % 10);
    format!("{name}-stutter-{time}-UTC-{milliseconds}ms-{whole}.{rest}x.trace")
}

fn tenths(stutter: &Stutter) -> u64 {
    (stutter.times_too_long() * 10.0).round() as u64
}

/// How many milliseconds the stutter took and how many tenths of the limit that is.
fn parse(name: &str) -> Option<(u64, u64)> {
    let (_, rest) = name.strip_suffix("x.trace")?.split_once("-stutter-")?;
    let (_, numbers) = rest.split_once("-UTC-")?;
    let (milliseconds, times) = numbers.split_once("ms-")?;
    let (whole, rest) = times.split_once('.')?;
    let rest: u64 = rest.parse().ok().filter(|rest| *rest < 10)?;
    let whole: u64 = whole.parse().ok()?;
    Some((
        milliseconds.parse().ok()?,
        whole.checked_mul(10)?.checked_add(rest)?,
    ))
}

/// Whether the name is that of a recording of a stutter.
pub(crate) fn is_stutter(path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    name.and_then(parse).is_some()
}

/// All recordings of stutters in the folder.
pub(crate) fn list(folder: &Path) -> io::Result<Vec<StutterFile>> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    // Files may disappear while we look.
    let paths = entries.filter_map(|entry| Some(entry.ok()?.path()));
    Ok(paths.filter_map(StutterFile::at).collect())
}

/// Whether a file counts against new ones of this program. An old one, or one of an earlier
/// build, says little about how the program is now.
fn counts(file: &StutterFile, program: &Program, now: SystemTime) -> bool {
    file.program.as_ref().map_or("", |one| &*one.build) == program.build && file.is_fresh(now)
}

fn is_of(file: &StutterFile, program: &Program) -> bool {
    file.program.as_ref().map_or("", |one| &*one.name) == program.name
}

fn is_wanted(files: &[StutterFile], program: &Program, tenths: u64, now: SystemTime) -> bool {
    let same = files.iter().filter(|file| is_of(file, program));
    let worse = same.filter(|file| counts(file, program, now) && file.tenths >= tenths);
    worse.count() < PER_PROGRAM
}

/// Deletes what is too much: of this program, and then the oldest of all.
/// The new one stays in any case: the clock may have been changed.
fn make_room(files: Vec<StutterFile>, new: &Path, program: &Program, now: SystemTime) {
    let (mut same, mut all): (Vec<_>, Vec<_>) =
        files.into_iter().partition(|file| is_of(file, program));
    same.sort_by(|a, b| {
        let key = |file: &StutterFile| Reverse((file.path == new, counts(file, program, now)));
        let worst_first = b.tenths.cmp(&a.tenths);
        key(a).cmp(&key(b)).then(worst_first)
    });
    let too_many = same.split_off(same.len().min(PER_PROGRAM));
    all.extend(same);
    all.sort_by_key(|file| Reverse((file.path == new, file.written)));
    let oldest = all.split_off(all.len().min(ALL));
    for file in too_many.iter().chain(&oldest) {
        // Somebody may have it open. Then it is tried again with the next one.
        let _ = file.delete();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use trace_core::load_file;
    use trace_format::{Event, EventBlock, EventKind, ThreadDef};

    use super::*;
    use crate::output::tests::Folder;

    const MS: u64 = 1_000_000;

    fn at(ms: u64) -> Event {
        let name = StringId(1);
        Event {
            time: Timestamp(ms * MS),
            kind: EventKind::FrameMark { name },
        }
    }

    /// A program that has sent a mark on two threads every 100 ms until now.
    fn running(build: &str, until: u64) -> Recent {
        let mut recent = Recent::default();
        recent.add(&Chunk::Program(Program {
            name: "My: Game".to_owned(),
            build: build.to_owned(),
        }));
        recent.add(&Chunk::Strings(vec![StringDef {
            id: StringId(1),
            text: "Frame".to_owned(),
            color: None,
        }]));
        let threads = ["Main", "Audio"].iter().zip(0..);
        let threads = threads.map(|(name, id)| ThreadDef {
            id: ThreadId(id),
            name: (*name).to_owned(),
        });
        recent.add(&Chunk::Threads(threads.collect()));
        go_on(&mut recent, 0, until);
        recent
    }

    fn go_on(recent: &mut Recent, from: u64, until: u64) {
        for ms in (from..until).step_by(100) {
            for thread in [0, 1] {
                recent.add(&Chunk::Events(EventBlock {
                    thread: ThreadId(thread),
                    dropped: 0,
                    events: vec![at(ms)],
                }));
                recent.forget();
            }
        }
    }

    fn stutter(begin: u64, work: u64) -> Stutter {
        Stutter {
            thread: "Main".to_owned(),
            series: "Frame".to_owned(),
            begin: Timestamp(begin * MS),
            end: Timestamp((begin + work) * MS),
            work: work * MS,
            limit: 10 * MS,
        }
    }

    /// Leaves a recording of a stutter with this much work behind.
    pub(crate) fn leave(folder: &Path, build: &str, work: u64, now: SystemTime) -> bool {
        let mut recent = running(build, 5_000);
        recent.stuttered(Stutter {
            // The next mark.
            end: Timestamp(4_100 * MS),
            ..stutter(4_000, work)
        });
        recent.save(folder, true, now).unwrap()
    }

    fn works(folder: &Path) -> Vec<u64> {
        let files = list(folder).unwrap();
        let mut works: Vec<_> = files.iter().map(|file| file.milliseconds).collect();
        works.sort_unstable();
        works
    }

    #[test]
    fn the_seconds_around_the_worst_stutter_are_saved() {
        let folder = Folder::new("stutter-seconds");
        let now = SystemTime::UNIX_EPOCH;
        let mut recent = running("7", 10_000);
        recent.stuttered(stutter(9_700, 20));
        recent.stuttered(stutter(9_800, 85));
        recent.stuttered(stutter(9_900, 30));
        // What comes after it is not there yet.
        assert!(!recent.save(&folder.0, false, now).unwrap());
        go_on(&mut recent, 10_000, 12_000);
        assert!(recent.save(&folder.0, false, now).unwrap());
        // The others are in the same recording.
        recent.stuttered(stutter(9_900, 30));
        assert!(!recent.save(&folder.0, true, now).unwrap());

        let files = list(&folder.0).unwrap();
        let [file] = &*files else { panic!("{files:?}") };
        let name = file.path.file_name().unwrap().to_str().unwrap();
        let expected = "My__Game-stutter-1970-01-01_00-00-00-UTC-85ms-8.5x.trace";
        assert_eq!((name, file.milliseconds, file.tenths), (expected, 85, 85));
        assert_eq!(file.program.as_ref().unwrap().build, "7");

        let trace = load_file(&file.path).unwrap();
        assert_eq!(trace.ending, trace_format::Ending::Clean);
        let threads: Vec<_> = trace.threads.iter().map(|one| &*one.name).collect();
        assert_eq!(threads, ["Main", "Audio"]);
        for frames in &trace.frame_series {
            let (first, last) = (frames.marks[0], *frames.marks.last().unwrap());
            assert_eq!((first.0 / MS, last.0 / MS), (7_800, 10_800));
        }
        let markers = markers::Markers::of_trace(&file.path).unwrap();
        let marker = &markers.list()[0];
        assert_eq!(marker.range.start, Timestamp(9_800 * MS));
        assert_eq!(marker.name, "Stutter: Main / Frame, 85.00 ms of work");
        file.delete().unwrap();
        assert_eq!(folder.files(), 0);
    }

    #[test]
    fn only_the_worst_of_the_newest_build_stay() {
        let folder = Folder::new("stutter-worst");
        let now = SystemTime::now();
        for work in [50, 20, 40, 30, 60] {
            assert!(leave(&folder.0, "7", work, now));
        }
        // Not as bad as the others.
        assert!(!leave(&folder.0, "7", 20, now));
        assert!(leave(&folder.0, "7", 45, now));
        assert_eq!(works(&folder.0), [30, 40, 45, 50, 60]);
        // Another build begins anew, and those of the old one make room.
        assert!(leave(&folder.0, "8", 15, now));
        assert_eq!(works(&folder.0), [15, 40, 45, 50, 60]);
        // So do old ones.
        for file in list(&folder.0).unwrap() {
            let file = fs::File::options().write(true).open(file.path).unwrap();
            file.set_modified(now - 2 * FRESH).unwrap();
        }
        assert!(leave(&folder.0, "8", 12, now));
        assert_eq!(works(&folder.0), [12, 40, 45, 50, 60]);
    }

    /// Times that cannot be compressed well.
    fn much(recent: &mut Recent, from: u64, until: u64) {
        let mut random = 1_u64;
        for ms in (from..until).step_by(100) {
            let mut time = ms * MS;
            let events = (0..200_000).map(|_| {
                random = random
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
                time += random >> 55;
                Event {
                    time: Timestamp(time),
                    ..at(0)
                }
            });
            recent.add(&Chunk::Events(EventBlock {
                thread: ThreadId(0),
                dropped: 0,
                events: events.collect(),
            }));
            recent.forget();
        }
    }

    #[test]
    fn a_busy_program_does_not_push_out_a_waiting_stutter() {
        let folder = Folder::new("stutter-busy");
        let mut recent = running("7", 0);
        much(&mut recent, 0, 5_000);
        assert!(recent.bytes <= MAX_BYTES && recent.bytes > MAX_BYTES / 2);
        let start = recent.parts.front().unwrap().first;
        assert!(start.0 > 1_000 * MS, "not enough to forget anything");
        recent.stuttered(stutter(4_900, 85));
        much(&mut recent, 5_000, 6_200);
        assert!(recent.bytes > MAX_BYTES && recent.bytes <= MAX_WAITING_BYTES);
        assert!(recent.save(&folder.0, false, SystemTime::now()).unwrap());
        let trace = load_file(&list(&folder.0).unwrap()[0].path).unwrap();
        assert!(trace.start <= start.max(Timestamp(3_000 * MS)));

        // Nothing is left of this one.
        recent.done = Timestamp(0);
        recent.stuttered(stutter(10, 900));
        assert!(!recent.save(&folder.0, true, SystemTime::now()).unwrap());
    }

    #[test]
    fn a_program_that_measures_too_much_is_saved_early() {
        let folder = Folder::new("stutter-early");
        let mut recent = running("7", 1_000);
        recent.stuttered(stutter(900, 85));
        recent.bytes = MAX_WAITING_BYTES;
        assert!(recent.save(&folder.0, false, SystemTime::now()).unwrap());
    }

    #[test]
    fn a_long_hang_still_shows_what_hung() {
        // Alone, and while another thread goes on and sends a lot.
        for busy in [false, true] {
            let folder = Folder::new("stutter-hang");
            let mut recent = running("7", 1_000);
            let event = |ms, kind| Event {
                time: Timestamp(ms * MS),
                kind,
            };
            let send = |recent: &mut Recent, event| {
                recent.add(&Chunk::Events(EventBlock {
                    thread: ThreadId(1),
                    dropped: 0,
                    events: vec![event],
                }));
            };
            let name = StringId(1);
            send(&mut recent, event(1_000, EventKind::ZoneBegin { name }));
            recent.forget();
            if busy {
                much(&mut recent, 1_000, 6_000);
                go_on(&mut recent, 6_000, 6_100);
                // The other one has not sent anything since.
                recent
                    .parts
                    .retain(|part| part.thread.0 == 0 || part.last.0 < 6_000 * MS);
                recent.bytes = recent.parts.iter().map(|part| part.bytes.len()).sum();
            }
            send(&mut recent, event(41_000, EventKind::ZoneEnd));
            recent.forget();
            send(&mut recent, event(41_001, EventKind::FrameMark { name }));
            recent.stuttered(stutter(950, 40_050));
            assert!(recent.save(&folder.0, true, SystemTime::now()).unwrap());
            let trace = load_file(&list(&folder.0).unwrap()[0].path).unwrap();
            let zones: Vec<_> = trace.threads.iter().flat_map(|one| &*one.zones).collect();
            assert_eq!(zones.len(), 1, "{busy}");
            assert_eq!(zones[0].end.since(zones[0].start), 40_000 * MS);
        }
    }

    #[test]
    fn memory_and_names_have_limits() {
        let recent = running("7", 60_000);
        let oldest = recent.parts.front().unwrap().last;
        assert!((44_000 * MS..45_000 * MS).contains(&oldest.0), "{oldest:?}");
        let sum: usize = recent.parts.iter().map(|part| part.bytes.len()).sum();
        assert_eq!(recent.bytes, sum);
        for name in [
            "a.trace",
            "a-stutter-b.trace",
            "x-stutter-t-UTC-5ms-1.25x.trace",
        ] {
            assert_eq!(parse(name), None, "{name}");
        }
    }
}
