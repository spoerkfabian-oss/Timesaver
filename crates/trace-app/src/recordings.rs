//! The recordings that the crash memory of other programs has left behind, and those of stutters
//! that the measuring in the background has kept.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use trace_core::{TraceBuilder, read_parts};
use trace_format::{Recording, list_recordings};

use crate::document::{Document, program_title};
use crate::format::ago;
use crate::language::{problem, tr, trf};
use crate::markers::Markers;
use crate::recording::Spool;
use crate::stutters::{self, StutterFile};

/// Why a recording exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reason {
    /// The program still writes it.
    Running,
    /// The program has asked for it, for example after an error.
    Saved,
    /// The program crashed or was killed.
    Crash,
    /// The measuring in the background has seen a stutter of so many milliseconds.
    Stutter(u64),
}

/// Where a recording is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Files {
    Memory(Recording),
    Stutter(StutterFile),
}

/// A recording as the list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    files: Files,
    /// Name and build of the program.
    pub(crate) program: String,
    pub(crate) reason: Reason,
    /// How long ago it was written.
    pub(crate) age: String,
}

impl Files {
    fn written(&self) -> Option<SystemTime> {
        match self {
            Self::Memory(recording) => recording.written,
            Self::Stutter(file) => file.written,
        }
    }
}

impl Entry {
    fn new(files: Files, now: SystemTime) -> Self {
        let (program, reason) = match &files {
            Files::Memory(recording) => {
                let summary = recording.summary();
                let reason = match summary.finished {
                    _ if recording.is_running() => Reason::Running,
                    true => Reason::Saved,
                    false => Reason::Crash,
                };
                (summary.program, reason)
            }
            Files::Stutter(file) => (file.program.clone(), Reason::Stutter(file.milliseconds)),
        };
        let age = files.written().map(|time| {
            // The clock may have been changed.
            now.duration_since(time).unwrap_or_default().as_secs()
        });
        Self {
            program: program_title(program.as_ref()),
            reason,
            age: age.map_or_else(String::new, ago),
            files,
        }
    }

    /// Its first file, which tells it apart from the others.
    pub(crate) fn path(&self) -> Option<&Path> {
        match &self.files {
            Files::Memory(recording) => recording.parts.first().map(PathBuf::as_path),
            Files::Stutter(file) => Some(&file.path),
        }
    }

    /// The size of its files.
    pub(crate) fn bytes(&self) -> u64 {
        match &self.files {
            Files::Memory(recording) => recording.bytes,
            Files::Stutter(file) => file.bytes,
        }
    }
}

/// All recordings in the folder, the newest first.
pub(crate) fn list(folder: Option<&Path>, now: SystemTime) -> Result<Vec<Entry>> {
    let folder = folder.context(tr!(
        "the system names no folder for recordings",
        "das System nennt keinen Ordner für Aufnahmen"
    ))?;
    let problem = || {
        trf!(
            "the folder {} cannot be read",
            "der Ordner {} lässt sich nicht lesen",
            folder.display()
        )
    };
    let recordings = list_recordings(folder).with_context(problem)?;
    let stutters = stutters::list(folder).with_context(problem)?;
    let recordings = recordings.into_iter().map(Files::Memory);
    let mut entries: Vec<_> = recordings
        .chain(stutters.into_iter().map(Files::Stutter))
        .collect();
    entries.sort_by_key(Files::written);
    let entries = entries.into_iter().rev();
    Ok(entries.map(|one| Entry::new(one, now)).collect())
}

pub(crate) fn delete(entry: &Entry) -> Result<()> {
    let deleted = match &entry.files {
        Files::Memory(recording) => recording.delete(),
        Files::Stutter(file) => file.delete().map(|()| true),
    };
    if !deleted.with_context(|| {
        trf!(
            "the recording of {} is in use",
            "die Aufnahme von {} wird gerade benutzt",
            entry.program
        )
    })? {
        bail!(trf!(
            "{} is still running and writes this recording",
            "{} läuft noch und schreibt diese Aufnahme",
            entry.program
        ));
    }
    Ok(())
}

/// Loads a recording. It can be saved as one file afterwards.
pub(crate) fn open(entry: &Entry) -> Result<Document> {
    let parts = match &entry.files {
        Files::Memory(recording) => &*recording.parts,
        Files::Stutter(file) => std::slice::from_ref(&file.path),
    };
    // A running program deletes old parts meanwhile, so all are opened first.
    let files: Result<Vec<_>, _> = parts.iter().map(open_part).collect();
    let files = files.context(tr!(
        "the files are gone or cannot be read; look at the list again",
        "die Dateien sind weg oder nicht lesbar; sieh noch einmal in die Liste"
    ))?;
    let mut spool = Spool::new();
    let mut builder = TraceBuilder::default();
    let ending = read_parts(files, |chunk| {
        spool.add(&chunk);
        builder.add(chunk)
    })?;
    spool.end(ending);
    let mut document = Document::new(entry.program.clone(), builder.finish(ending));
    document.recording = spool.snapshot();
    if let Files::Stutter(file) = &entry.files {
        add_markers(&mut document, &file.path);
    }
    Ok(document)
}

/// Adds the markers next to the trace at `path`. That of a stutter is what the user wants to see.
pub(crate) fn add_markers(document: &mut Document, path: &Path) {
    document.markers = Markers::of_trace(path).map_err(|error| problem(&error));
    if stutters::is_stutter(path)
        && let Ok(markers) = &document.markers
    {
        document.focus = markers.list().first().map(|marker| marker.range);
    }
}

fn open_part(path: &PathBuf) -> std::io::Result<BufReader<File>> {
    File::open(path).map(BufReader::new)
}

#[cfg(test)]
pub(crate) mod tests {
    use trace_core::load_file;
    use trace_format::{
        Compression, Ending, Event, EventKind, OwnRecording, Program, StringDef, StringId,
        ThreadDef, ThreadId, Timestamp, TraceWriter,
    };

    use super::*;
    use crate::output::tests::Folder;

    /// Leaves a recording of two parts behind. The zone "Hanging" is open from the first one on.
    pub(crate) fn leave(folder: &Path, name: &str, finished: bool) -> OwnRecording {
        let own = OwnRecording::create(folder).unwrap();
        let begin = |time| Event {
            time: Timestamp(time),
            kind: EventKind::ZoneBegin { name: StringId(0) },
        };
        for part in [1, 2] {
            let file = File::create_new(own.part_path(part)).unwrap();
            let mut writer = TraceWriter::new(file, Compression::Lz4).unwrap();
            let program = Program {
                name: name.to_owned(),
                build: "7".to_owned(),
            };
            writer.write_program(&program).unwrap();
            let text = "Hanging".to_owned();
            let id = StringId(0);
            let name = StringDef {
                id,
                text,
                color: None,
            };
            writer.write_strings(&[name]).unwrap();
            let (id, name) = (ThreadId(0), "Main".to_owned());
            writer.write_threads(&[ThreadDef { id, name }]).unwrap();
            let time = u64::from(part) * 1_000_000;
            // The first one of the second part repeats the open zone.
            let inner = Event {
                time: Timestamp(time + 500_000),
                kind: EventKind::ZoneEnd,
            };
            let events = [begin(time), begin(time + 1), inner];
            writer.write_events(id, 0, &events).unwrap();
            if part == 1 || finished {
                writer.finish(Timestamp(time + 900_000)).unwrap();
            }
        }
        own
    }

    #[test]
    fn the_list_tells_why_there_is_a_recording() {
        let folder = Folder::new("recordings-list");
        drop(leave(&folder.0, "Crashed", false));
        drop(leave(&folder.0, "Saved", true));
        let running = leave(&folder.0, "Running", false);
        let entries = || list(Some(&folder.0), SystemTime::now()).unwrap();
        let mut found: Vec<_> = entries()
            .into_iter()
            .map(|entry| (entry.program, entry.reason, entry.age))
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0));
        let expected = [
            ("Crashed 7", Reason::Crash),
            ("Running 7", Reason::Running),
            ("Saved 7", Reason::Saved),
        ];
        assert_eq!(
            found,
            expected.map(|(name, reason)| (name.to_owned(), reason, "just now".to_owned()))
        );

        for entry in entries() {
            let running = entry.reason == Reason::Running;
            assert_eq!(delete(&entry).is_err(), running, "{}", entry.program);
        }
        assert_eq!(entries().len(), 1);
        drop(running);
        assert_eq!(entries()[0].reason, Reason::Crash);
        assert!(list(None, SystemTime::now()).is_err());
    }

    #[test]
    fn an_opened_recording_is_one_trace_that_can_be_saved() {
        let folder = Folder::new("recordings-open");
        drop(leave(&folder.0, "Game", false));
        let entry = list(Some(&folder.0), SystemTime::now()).unwrap().remove(0);
        let document = open(&entry).unwrap();
        let path = folder.0.join("saved.trace");
        crate::recording::save(&document, &path).unwrap();
        for trace in [&document.trace, &load_file(&path).unwrap()] {
            assert_eq!(trace.ending, Ending::CutOff);
            // The open zone is there once, with one inside in each part.
            let zones = trace.threads[0].zones.iter();
            let zones: Vec<_> = zones.map(|zone| (zone.start.0, zone.unfinished)).collect();
            assert_eq!(
                zones,
                [(1_000_000, true), (1_000_001, false), (2_000_001, false)]
            );
        }
        delete(&entry).unwrap();
        assert!(open(&entry).unwrap_err().to_string().contains("gone"));
    }
}
