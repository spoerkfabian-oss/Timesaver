//! Where the crash memory keeps its recordings, and how to find them again.
//!
//! The layout is described in `docs/FORMAT.md`. Programs write here; the viewer lists and deletes.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::reader::{END_LEN, ends_properly};
use crate::{Chunk, Program, TraceReader};

/// The folder of the current user, or `None` if the system does not name one.
pub fn recordings_folder() -> Option<PathBuf> {
    let variable = |name| {
        let path = PathBuf::from(std::env::var_os(name)?);
        path.is_absolute().then_some(path)
    };
    if cfg!(windows) {
        return Some(variable("LOCALAPPDATA")?.join("TimesaverRecordings"));
    }
    let state = variable("XDG_STATE_HOME");
    let state = state.or_else(|| Some(variable("HOME")?.join(".local/state")))?;
    Some(state.join("timesaver").join("recordings"))
}

/// Creates the folder if it is missing. Then only the current user can look into it, because
/// recordings tell what somebody does. An existing folder stays as it is.
pub fn create_private_folder(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

/// Whether opening `path` could wait forever or do something strange, as with a pipe or a device.
fn is_special(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|about| !about.is_file())
}

/// Tells recordings apart: seconds since 1970, process and a running number. Sorted by time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordingId {
    seconds: u64,
    process: u32,
    number: u32,
}

impl RecordingId {
    fn next() -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        Self {
            seconds: now.map_or(0, |now| now.as_secs()),
            process: std::process::id(),
            number: NUMBER.fetch_add(1, Ordering::Relaxed),
        }
    }

    fn parse(text: &str) -> Option<Self> {
        let mut fields = text.split('-');
        let id = Self {
            seconds: fields.next()?.parse().ok()?,
            process: fields.next()?.parse().ok()?,
            number: fields.next()?.parse().ok()?,
        };
        // Only the exact spelling, so that no other file is ever taken for a recording.
        (fields.next().is_none() && id.to_string() == text).then_some(id)
    }

    fn lock_path(self, folder: &Path) -> PathBuf {
        folder.join(format!("{self}.lock"))
    }
}

impl std::fmt::Display for RecordingId {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}-{}-{}", self.seconds, self.process, self.number)
    }
}

/// A recording that this process is writing. The system gives the lock back when the process
/// ends, however that happens.
#[derive(Debug)]
pub struct OwnRecording {
    id: RecordingId,
    folder: PathBuf,
    _lock: File,
}

impl OwnRecording {
    /// Creates the folder if needed and begins a recording without parts.
    pub fn create(folder: &Path) -> io::Result<Self> {
        create_private_folder(folder)?;
        let mut attempts = 0;
        loop {
            let id = RecordingId::next();
            attempts += 1;
            let mut options = OpenOptions::new();
            let result = options
                .write(true)
                .create_new(true)
                .open(id.lock_path(folder))
                .and_then(|lock| Ok(lock.try_lock().map(|()| lock)?));
            match result {
                Ok(lock) => {
                    return Ok(Self {
                        id,
                        folder: folder.to_owned(),
                        _lock: lock,
                    });
                }
                // Another program may be looking at the new file at this moment.
                Err(error) if attempts == 3 => return Err(error),
                Err(_) => {}
            }
        }
    }

    /// Which recording it is.
    pub fn id(&self) -> RecordingId {
        self.id
    }

    /// The path of the part `number`. Later parts have higher numbers.
    pub fn part_path(&self, number: u32) -> PathBuf {
        self.folder.join(format!("{}.{number}.trace", self.id))
    }

    /// Ends the recording without keeping it. Its parts must be closed and gone.
    pub fn discard(self) {
        let path = self.id.lock_path(&self.folder);
        drop(self);
        // What stays is an empty file that `list_recordings` ignores.
        let _ = fs::remove_file(path);
    }
}

/// A recording in the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recording {
    /// Which recording it is.
    pub id: RecordingId,
    /// Its files, oldest first, without those before a gap.
    pub parts: Vec<PathBuf>,
    /// The size of all its files.
    pub bytes: u64,
    /// When something was written the last time.
    pub written: Option<SystemTime>,
    /// All its files except the lock.
    files: Vec<PathBuf>,
    lock: PathBuf,
}

struct PartFile {
    path: PathBuf,
    bytes: u64,
    written: Option<SystemTime>,
}

/// All recordings in `folder`, including those that are still being written.
/// The one that was written last comes last: a program that ran for days may have crashed just now.
/// Other files are ignored. A missing folder has none.
pub fn list_recordings(folder: &Path) -> io::Result<Vec<Recording>> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut found: BTreeMap<RecordingId, BTreeMap<u32, PartFile>> = BTreeMap::new();
    for entry in entries {
        // Files may disappear while we look.
        let Ok(entry) = entry else { continue };
        let name = entry.file_name();
        let Some((id, number)) = name.to_str().and_then(parse_part) else {
            continue;
        };
        let path = entry.path();
        if is_special(&path) {
            continue;
        }
        // The entry of the folder may be outdated on Windows.
        let metadata = fs::metadata(&path).ok();
        let bytes = metadata.as_ref().map_or(0, |metadata| metadata.len());
        let written = metadata.and_then(|metadata| metadata.modified().ok());
        let parts = found.entry(id).or_default();
        let file = PartFile {
            path,
            bytes,
            written,
        };
        parts.insert(number, file);
    }
    let recordings = found.into_iter().map(|(id, files)| {
        let mut parts = Vec::new();
        let mut expected = None;
        for (&number, file) in &files {
            if expected != Some(number) {
                parts.clear();
            }
            expected = number.checked_add(1);
            parts.push(file.path.clone());
        }
        Recording {
            id,
            parts,
            bytes: files.values().map(|file| file.bytes).sum(),
            written: files.values().filter_map(|file| file.written).max(),
            files: files.into_values().map(|file| file.path).collect(),
            lock: id.lock_path(folder),
        }
    });
    let mut recordings: Vec<_> = recordings.collect();
    recordings.sort_by_key(|recording| (recording.written, recording.id));
    Ok(recordings)
}

fn parse_part(name: &str) -> Option<(RecordingId, u32)> {
    let (id, number) = name.strip_suffix(".trace")?.split_once('.')?;
    let part: u32 = number.parse().ok()?;
    (part.to_string() == number).then_some((RecordingId::parse(id)?, part))
}

/// What a recording is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    /// The program that was recorded, if the files say so.
    pub program: Option<Program>,
    /// Whether the end is there. It is missing if the program ended suddenly or is still running.
    pub finished: bool,
}

impl Recording {
    /// Reads only the beginning and the end, so it is quick. What cannot be read is left out.
    pub fn summary(&self) -> Summary {
        let program = |path: &PathBuf| {
            let mut reader = TraceReader::new(BufReader::new(File::open(path).ok()?)).ok()?;
            match reader.next_chunk() {
                Ok(Some(Chunk::Program(program))) => Some(program),
                _ => None,
            }
        };
        Summary {
            program: self.parts.iter().find_map(program),
            finished: self.is_finished(),
        }
    }

    fn is_finished(&self) -> bool {
        let last = self.parts.last();
        last.is_some_and(|path| is_finished(path).unwrap_or(false))
    }

    /// Whether a running program still writes it.
    pub fn is_running(&self) -> bool {
        self.claim().is_none()
    }

    /// The lock, unless the program that writes the recording has it.
    fn claim(&self) -> Option<File> {
        if is_special(&self.lock) {
            return None;
        }
        let mut options = OpenOptions::new();
        let options = options.write(true).create(true).truncate(false);
        let lock = options.open(&self.lock).ok()?;
        lock.try_lock().ok()?;
        Some(lock)
    }

    /// Deletes it. Returns false, and deletes nothing, if a program still writes it.
    pub fn delete(&self) -> io::Result<bool> {
        let Some(lock) = self.claim() else {
            return Ok(false);
        };
        for file in &self.files {
            match fs::remove_file(file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        drop(lock);
        let _ = fs::remove_file(&self.lock);
        Ok(true)
    }
}

fn is_finished(path: &Path) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(END_LEN as u64)))?;
    let mut tail = Vec::new();
    // It may be growing.
    file.take(END_LEN as u64).read_to_end(&mut tail)?;
    Ok(ends_properly(&tail))
}

/// Deletes the oldest recordings until at most `count` with at most `bytes` together are left.
/// Recordings with and without an end are counted apart, so that a program that keeps many of its
/// own accord does not push out those of crashes. Those that are still being written do not count and are never touched.
pub fn prune_recordings(folder: &Path, count: usize, bytes: u64) -> io::Result<()> {
    let mut kinds = [(0, 0_u64); 2];
    for recording in list_recordings(folder)?.iter().rev() {
        if recording.is_running() {
            continue;
        }
        let (kept, size) = &mut kinds[usize::from(recording.is_finished())];
        *size = size.saturating_add(recording.bytes);
        if *kept < count && *size <= bytes {
            *kept += 1;
        } else {
            // From here on everything is older. A file that cannot be deleted now is tried again
            // next time.
            *size = u64::MAX;
            let _ = recording.delete();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Compression, Timestamp, TraceWriter};

    /// An empty folder of its own for each test.
    fn folder(name: &str) -> PathBuf {
        let name = format!("timesaver-recordings-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    #[test]
    fn parts_are_in_order_and_junk_is_ignored() {
        let folder = folder("order");
        assert_eq!(list_recordings(&folder).unwrap(), []);
        fs::create_dir_all(&folder).unwrap();
        for name in [
            // Written first, so it is the oldest.
            "9-7-0.1.trace",
            "50-7-0.9.trace",
            "50-7-0.10.trace",
            // Before a gap.
            "50-7-0.7.trace",
            "50-7-0.lock",
            "notes.txt",
            "50-7.1.trace",
            "50-7-0.x.trace",
            "50-7-0.08.trace",
            "050-7-0.8.trace",
        ] {
            fs::write(folder.join(name), "abc").unwrap();
        }
        // Not a file, like a pipe, which would stop the program that looks into it.
        fs::create_dir(folder.join("50-7-0.11.trace")).unwrap();
        let list = list_recordings(&folder).unwrap();
        let ids: Vec<_> = list.iter().map(|one| one.id.to_string()).collect();
        assert_eq!(ids, ["9-7-0", "50-7-0"]);
        let parts = ["50-7-0.9.trace", "50-7-0.10.trace"].map(|name| folder.join(name));
        assert_eq!(list[1].parts, parts);
        assert_eq!(list[1].bytes, 9);
        assert!(!list[1].is_running());
        // Deleting takes the parts before the gap too, and nothing else.
        assert!(list[1].delete().unwrap());
        assert_eq!(names(&folder).len(), 7);
        assert_eq!(list_recordings(&folder).unwrap().len(), 1);
        fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn others_cannot_look_into_a_new_folder() {
        use std::os::unix::fs::PermissionsExt;
        let folder = folder("private");
        OwnRecording::create(&folder).unwrap().discard();
        let mode = fs::metadata(&folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_late_crash_of_a_program_that_ran_long_is_the_newest() {
        let folder = folder("late");
        fs::create_dir_all(&folder).unwrap();
        let write = |id: &str, seconds: u64, finished: bool| {
            let mut bytes = Vec::new();
            if finished {
                let writer = TraceWriter::new(bytes, Compression::Lz4).unwrap();
                bytes = writer.finish(Timestamp(1)).unwrap();
            }
            fs::write(folder.join(format!("{id}.1.trace")), bytes).unwrap();
            let file = File::options()
                .write(true)
                .open(folder.join(format!("{id}.1.trace")));
            let time = UNIX_EPOCH + std::time::Duration::from_secs(seconds);
            file.unwrap().set_modified(time).unwrap();
        };
        let ids = || -> Vec<_> {
            let list = list_recordings(&folder).unwrap();
            list.iter().map(|one| one.id.to_string()).collect()
        };
        write("1-1-0", 1_000, false);
        write("2-1-0", 500, false);
        write("3-1-0", 600, false);
        assert_eq!(ids(), ["2-1-0", "3-1-0", "1-1-0"]);
        prune_recordings(&folder, 2, 100).unwrap();
        assert_eq!(ids(), ["3-1-0", "1-1-0"]);
        // What programs keep of their own accord never replaces a crash.
        for id in 4..8 {
            write(&format!("{id}-1-0"), 2_000 + id, true);
        }
        prune_recordings(&folder, 2, 100).unwrap();
        assert_eq!(ids(), ["3-1-0", "1-1-0", "6-1-0", "7-1-0"]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_summary_tells_the_program_and_whether_the_end_is_there() {
        let folder = folder("summary");
        fs::create_dir_all(&folder).unwrap();
        let program = Program {
            name: "Game".to_owned(),
            build: "7".to_owned(),
        };
        let summary = |end: u64, cut: usize| {
            let mut writer = TraceWriter::new(Vec::new(), Compression::Lz4).unwrap();
            writer.write_program(&program).unwrap();
            let mut bytes = writer.finish(Timestamp(end)).unwrap();
            bytes.truncate(bytes.len() - cut);
            fs::write(folder.join("5-1-0.1.trace"), bytes).unwrap();
            list_recordings(&folder).unwrap()[0].summary()
        };
        for end in [0, 200, u64::MAX] {
            let whole = summary(end, 0);
            assert!(whole.finished, "{end}");
            assert_eq!(whole.program.as_ref(), Some(&program));
            assert!(!summary(end, 1).finished, "{end}");
        }
        for junk in ["", "junk"] {
            fs::write(folder.join("5-1-0.1.trace"), junk).unwrap();
            let summary = list_recordings(&folder).unwrap()[0].summary();
            assert_eq!((summary.program, summary.finished), (None, false));
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_recording_in_use_cannot_be_deleted() {
        let folder = folder("lock");
        let own = OwnRecording::create(&folder).unwrap();
        fs::write(own.part_path(1), "abc").unwrap();
        let list = list_recordings(&folder).unwrap();
        assert_eq!(list[0].id, own.id());
        assert!(list[0].is_running());
        assert!(!list[0].delete().unwrap());
        assert!(own.part_path(1).exists());

        let path = own.part_path(1);
        drop(own);
        assert!(!list[0].is_running());
        assert!(list[0].delete().unwrap());
        assert!(!path.exists());
        assert_eq!(names(&folder), [""; 0]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_the_newest_finished_recordings_are_kept() {
        let folder = folder("prune");
        let own = OwnRecording::create(&folder).unwrap();
        fs::write(own.part_path(1), "abc").unwrap();
        for second in 1..=5 {
            fs::write(folder.join(format!("{second}-1-0.1.trace")), "abc").unwrap();
        }
        let seconds = || {
            let list = list_recordings(&folder).unwrap();
            let own = own.id();
            let others = list.iter().filter(|one| one.id != own);
            let seconds: Vec<_> = others.map(|one| one.id.seconds).collect();
            assert_eq!(list.len(), seconds.len() + 1);
            seconds
        };
        prune_recordings(&folder, 3, 100).unwrap();
        assert_eq!(seconds(), [3, 4, 5]);
        prune_recordings(&folder, 3, 6).unwrap();
        assert_eq!(seconds(), [4, 5]);
        // One that is too large alone must not make room for older ones.
        fs::write(folder.join("5-1-0.1.trace"), "abcdefgh").unwrap();
        prune_recordings(&folder, 3, 6).unwrap();
        assert_eq!(seconds(), [0; 0]);
        fs::remove_dir_all(folder).unwrap();
    }
}
