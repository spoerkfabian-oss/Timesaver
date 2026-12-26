//! The crash memory: the latest events of a live session, in files that outlive the program.
//!
//! The background thread writes into one part file after the other and deletes the oldest, so no
//! crash handler is needed. Everything here runs on that thread, except [`save_recent`] and the
//! settings.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use trace_format::{
    Compression, Event, EventKind, OwnRecording, Program, StringDef, StringId, ThreadDef, ThreadId,
    Timestamp, TraceWriter, WriteError, prune_recordings, recordings_folder,
};

/// So many recordings of crashes stay in the folder, and as many that programs asked for, from all
/// programs together.
const KEPT_RECORDINGS: usize = 20;
/// Each of the two kinds takes at most this much space.
const KEPT_BYTES: u64 = 1024 * 1024 * 1024;
/// More calls of [`save_recent`] within this time are done together.
const SAVE_PAUSE: Duration = Duration::from_secs(10);
/// The begins at the start of a part are at most this much older than its first event.
const OPEN_ZONE_REACH: u64 = 1_000_000_000;

static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Counts the calls of [`save_recent`].
static REQUESTS: AtomicU64 = AtomicU64::new(0);

/// Keeps the last 30 to 60 seconds of every live session on disk, also while no viewer is open.
/// If the program crashes, the viewer lists them under "Recordings".
///
/// **Setup only**: call it once, before [`Session::live`](crate::Session::live). From then on the
/// threads record all the time, not only while a viewer is connected. Very busy programs keep
/// less: 10 million events are the limit. Finishing the session deletes the files, so finish it
/// before the program ends. The last 0.1 seconds before a crash may be missing.
pub fn enable_crash_memory() {
    if let Some(folder) = recordings_folder() {
        enable_crash_memory_in(folder);
    }
}

/// Like [`enable_crash_memory`], but in another folder. The viewer does not look there.
pub fn enable_crash_memory_in(folder: impl Into<PathBuf>) {
    *FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = Some(folder.into());
}

/// Sessions that start from now on have no crash memory. For a switch in the settings of a program:
/// finish the session, call this, and start a new one.
pub fn disable_crash_memory() {
    *FOLDER.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Keeps a copy of the crash memory as a recording of its own, for example after an error.
///
/// Follows the real-time rules: it only asks the background thread, which does it within about
/// 0.1 seconds or when the session finishes. Calls within 10 seconds are
/// done together. Does nothing without crash memory.
#[inline]
pub fn save_recent() {
    REQUESTS.fetch_add(1, Ordering::Relaxed);
}

/// How much is kept.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// At least this much time, unless there are too many events.
    pub(crate) span: Duration,
    /// A new part begins after this many events.
    pub(crate) events: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            span: Duration::from_secs(30),
            events: 10_000_000,
        }
    }
}

/// What the crash memory knows about a thread.
#[derive(Debug, Default)]
pub(crate) struct Saved {
    /// So many of the waiting events are in the files.
    pub(crate) events: usize,
    /// The names of the zones that are open after these events, outermost first.
    open: Vec<StringId>,
    last_time: Timestamp,
    reported_drops: u64,
}

/// A thread as the crash memory sees it.
pub(crate) struct ThreadView<'a> {
    pub(crate) id: ThreadId,
    pub(crate) name: &'a str,
    pub(crate) saved: &'a Saved,
}

/// What a part covers.
#[derive(Clone, Copy, Debug)]
struct Extent {
    number: u32,
    first: Timestamp,
    events: u64,
}

/// The files of a running session. Dropping it leaves them behind, as a crash does.
pub(crate) struct Memory {
    own: OwnRecording,
    folder: PathBuf,
    program: Program,
    limits: Limits,
    writer: TraceWriter<File>,
    current: Extent,
    finished: VecDeque<Extent>,
    /// How many names the current part has.
    names: usize,
    newest: Timestamp,
    /// Counts the calls of [`save_recent`].
    requests: &'static AtomicU64,
    /// How many of them are done.
    served: u64,
    /// When the latest was done.
    saved_at: Option<Timestamp>,
    /// The session is about to end, so nothing can be done later.
    hurry: bool,
}

impl Memory {
    /// The crash memory if the program has asked for it and the folder can be used.
    pub(crate) fn from_settings(program: &Program) -> Option<Self> {
        let folder = FOLDER.lock().unwrap_or_else(PoisonError::into_inner);
        let folder = folder.clone()?;
        Self::create(&folder, program, Limits::default(), &REQUESTS).ok()
    }

    pub(crate) fn create(
        folder: &Path,
        program: &Program,
        limits: Limits,
        requests: &'static AtomicU64,
    ) -> Result<Self, WriteError> {
        let own = OwnRecording::create(folder)?;
        // Only tidying up; whatever fails is tried again by the next program.
        let _ = prune_recordings(folder, KEPT_RECORDINGS, KEPT_BYTES);
        let writer = begin_part(&own, 1, program)?;
        Ok(Self {
            own,
            folder: folder.to_owned(),
            program: program.clone(),
            limits,
            writer,
            current: Extent {
                number: 1,
                first: Timestamp(0),
                events: 0,
            },
            finished: VecDeque::new(),
            names: 0,
            newest: Timestamp(0),
            requests,
            served: requests.load(Ordering::Relaxed),
            saved_at: None,
            hurry: false,
        })
    }

    #[cfg(test)]
    pub(crate) fn id(&self) -> trace_format::RecordingId {
        self.own.id()
    }

    /// Announces a new thread.
    pub(crate) fn add_thread(&mut self, id: ThreadId, name: &str) -> Result<(), WriteError> {
        let name = name.to_owned();
        self.writer.write_threads(&[ThreadDef { id, name }])
    }

    /// Writes the events that are new, and how many were dropped until now.
    pub(crate) fn write(
        &mut self,
        thread: ThreadId,
        names: &[StringDef],
        saved: &mut Saved,
        waiting: &[Event],
        dropped: u64,
    ) -> Result<(), WriteError> {
        let events = waiting.get(saved.events..).unwrap_or_default();
        let new_drops = dropped.wrapping_sub(saved.reported_drops);
        if let Some(first) = events.first() {
            if self.current.events == 0 {
                self.current.first = first.time;
            }
            self.current.first = self.current.first.min(first.time);
        }
        self.write_names(names)?;
        self.writer.write_events(thread, new_drops, events)?;
        self.current.events += events.len() as u64;
        for event in events {
            match event.kind {
                EventKind::ZoneBegin { name } => saved.open.push(name),
                EventKind::ZoneEnd => drop(saved.open.pop()),
                _ => {}
            }
            saved.last_time = event.time;
            self.newest = self.newest.max(event.time);
        }
        saved.events = waiting.len();
        saved.reported_drops = dropped;
        Ok(())
    }

    fn write_names(&mut self, names: &[StringDef]) -> Result<(), WriteError> {
        let new = names.get(self.names..).unwrap_or_default();
        self.writer.write_strings(new)?;
        self.names = names.len();
        Ok(())
    }

    /// Begins a new part if this one is full, and saves the recording if somebody has asked.
    /// Call it after all threads have written.
    pub(crate) fn turn_page<'a>(
        &mut self,
        names: &[StringDef],
        threads: impl Iterator<Item = ThreadView<'a>>,
    ) -> Result<(), WriteError> {
        let requests = self.requests.load(Ordering::Relaxed);
        let paused = |at| self.covered_since(at) < SAVE_PAUSE;
        let wanted = requests != self.served && (self.hurry || !self.saved_at.is_some_and(paused));
        let full = self.current.events >= self.limits.events
            || self.covered_since(self.current.first) >= self.limits.span;
        if self.current.events > 0 && (full || wanted) {
            self.begin_next(names, threads)?;
        }
        if wanted && !self.finished.is_empty() {
            self.served = requests;
            self.saved_at = Some(self.newest);
            // Without a copy the memory itself still works.
            let _ = self.save();
        }
        Ok(())
    }

    fn covered_since(&self, first: Timestamp) -> Duration {
        Duration::from_nanos(self.newest.0.saturating_sub(first.0))
    }

    fn begin_next<'a>(
        &mut self,
        names: &[StringDef],
        threads: impl Iterator<Item = ThreadView<'a>>,
    ) -> Result<(), WriteError> {
        let number = self.current.number.wrapping_add(1);
        let next = begin_part(&self.own, number, &self.program)?;
        std::mem::replace(&mut self.writer, next).finish(self.newest)?;
        self.finished.push_back(self.current);
        self.current = Extent {
            number,
            first: self.newest,
            events: 0,
        };
        self.names = 0;
        self.write_names(names)?;
        // A program that hangs in a zone for a long time must still show this zone.
        let reach = Timestamp(self.newest.0.saturating_sub(OPEN_ZONE_REACH));
        for ThreadView { id, name, saved } in threads {
            self.add_thread(id, name)?;
            let time = saved.last_time.max(reach);
            let begins = saved.open.iter().map(|&name| Event {
                time,
                kind: EventKind::ZoneBegin { name },
            });
            let begins: Vec<_> = begins.collect();
            self.writer.write_events(id, 0, &begins)?;
        }
        self.forget_oldest();
        Ok(())
    }

    /// Deletes parts as long as the finished ones after them are enough.
    fn forget_oldest(&mut self) {
        while let Some(second) = self.finished.get(1) {
            let events: u64 = self.finished.iter().skip(1).map(|part| part.events).sum();
            let enough = events >= self.limits.events
                || self.covered_since(second.first) >= self.limits.span;
            if !enough {
                break;
            }
            if let Some(oldest) = self.finished.pop_front() {
                // If that fails (a virus scanner may have it open), it goes with the recording.
                let _ = fs::remove_file(self.own.part_path(oldest.number));
            }
        }
    }

    /// Keeps the finished parts under another name.
    fn save(&self) -> Result<(), WriteError> {
        let copy = OwnRecording::create(&self.folder)?;
        let copied = self.finished.iter().try_for_each(|part| {
            let from = self.own.part_path(part.number);
            let to = copy.part_path(part.number);
            // A link takes no space and no time, but not every drive has them.
            fs::hard_link(&from, &to).or_else(|_| fs::copy(&from, &to).map(drop))
        });
        if let Err(error) = copied {
            for part in &self.finished {
                let _ = fs::remove_file(copy.part_path(part.number));
            }
            copy.discard();
            return Err(error.into());
        }
        drop(copy);
        let _ = prune_recordings(&self.folder, KEPT_RECORDINGS, KEPT_BYTES);
        Ok(())
    }

    /// The session is about to end: does at once what else would wait.
    pub(crate) fn hurry(&mut self) {
        self.hurry = true;
    }

    /// Deletes everything: the program has ended as it should, or the files cannot be written.
    pub(crate) fn discard(self) {
        let paths = self.finished.iter().chain([&self.current]);
        let numbers = paths.map(|part| part.number);
        // After an error there may be the beginning of the next part.
        let numbers = numbers.chain([self.current.number.wrapping_add(1)]);
        let paths: Vec<_> = numbers.map(|number| self.own.part_path(number)).collect();
        // Windows deletes no open files.
        drop(self.writer);
        for path in paths {
            let _ = fs::remove_file(path);
        }
        self.own.discard();
    }
}

fn begin_part(
    own: &OwnRecording,
    number: u32,
    program: &Program,
) -> Result<TraceWriter<File>, WriteError> {
    let file = File::create_new(own.part_path(number))?;
    let mut writer = TraceWriter::new(file, Compression::Lz4)?;
    writer.write_program(program)?;
    Ok(writer)
}
