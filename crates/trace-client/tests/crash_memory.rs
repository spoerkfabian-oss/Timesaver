//! The crash memory with real sessions: a program that crashes, and the real-time rules.
//!
//! The settings count for the whole process, so these tests have a file of their own.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, thread};

use allocation_counter::measure;
use trace_client::{
    Config, Session, disable_crash_memory, enable_crash_memory_in, frame_mark, save_recent, zone,
};
use trace_core::{TraceBuilder, read_parts};
use trace_format::{Ending, Recording, list_recordings};

/// Tells the test program that it is the one that has to crash, and where.
const CRASH_IN: &str = "TIMESAVER_TEST_CRASH_IN";

fn folder(name: &str) -> PathBuf {
    let name = format!("timesaver-crash-{name}-{}", std::process::id());
    let folder = env::temp_dir().join(name);
    let _ = fs::remove_dir_all(&folder);
    folder
}

/// Nobody listens there: the listener is gone as soon as its port is known.
fn session() -> Session {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    Session::connect(address, Config::default()).unwrap()
}

/// The recordings, once there are `count` that nobody writes any more.
fn wait_for_finished(folder: &Path, count: usize) -> Vec<Recording> {
    loop {
        let mut list = list_recordings(folder).unwrap();
        list.retain(|one| !one.is_running());
        if list.len() >= count {
            return list;
        }
        thread::yield_now();
    }
}

#[test]
fn a_crash_leaves_the_recording() {
    if let Some(folder) = env::var_os(CRASH_IN) {
        crash(Path::new(&folder));
    }
    let folder = folder("abort");
    let status = Command::new(env::current_exe().unwrap())
        .args(["--exact", "a_crash_leaves_the_recording"])
        .env(CRASH_IN, &folder)
        .output()
        .unwrap()
        .status;
    assert!(!status.success());

    // What the program saved, and what the crash left.
    let list = wait_for_finished(&folder, 2);
    let endings = list.iter().map(|recording| {
        let files = recording.parts.iter().map(|path| {
            let bytes = fs::read(path).unwrap();
            std::io::Cursor::new(bytes)
        });
        let mut builder = TraceBuilder::default();
        let ending = read_parts(files, |chunk| builder.add(chunk)).unwrap();
        let trace = builder.finish(ending);
        assert_eq!(trace.program.as_ref().unwrap().name, "Crashing");
        let zones = &trace.threads[0].zones;
        let names: Vec<_> = zones
            .iter()
            .map(|zone| &*trace.name(zone.name).text)
            .collect();
        assert_eq!(names, ["Before", "Hanging"]);
        assert_eq!([zones[0].unfinished, zones[1].unfinished], [false, true]);
        ending
    });
    let mut endings: Vec<_> = endings.collect();
    endings.sort_by_key(|ending| *ending == Ending::Clean);
    assert_eq!(endings, [Ending::CutOff, Ending::Clean]);
    fs::remove_dir_all(folder).unwrap();
}

fn crash(folder: &Path) -> ! {
    trace_client::set_program("Crashing", "1");
    enable_crash_memory_in(folder);
    let session = session();
    assert!(session.handle().keeps_crash_memory());
    session.handle().register_thread("Main");
    {
        zone!("Before");
    }
    zone!("Hanging");
    save_recent();
    // The events are on disk as soon as the copy is there.
    wait_for_finished(folder, 1);
    std::process::abort();
}

#[test]
fn recording_for_the_crash_memory_does_not_allocate() {
    if env::var_os(CRASH_IN).is_some() {
        return;
    }
    let folder = folder("allocation");
    enable_crash_memory_in(&folder);
    let session = session();
    session.handle().register_thread("Main");
    assert!(session.handle().is_connected());
    let info = measure(|| {
        for _ in 0..1_000 {
            zone!("Work");
            frame_mark!();
            save_recent();
        }
    });
    assert_eq!((info.count_total, info.count_current), (0, 0));

    // A panic is a crash too, even though the session is dropped.
    let saved = wait_for_finished(&folder, 1).len();
    let panicking = thread::spawn(move || {
        let _session = session;
        panic!("this panic belongs to the test");
    });
    assert!(panicking.join().is_err());
    let list = list_recordings(&folder).unwrap();
    assert!(list.len() > saved && list.iter().all(|one| !one.is_running()));

    disable_crash_memory();
    let session = self::session();
    assert!(!session.handle().keeps_crash_memory());
    drop(session);
    assert_eq!(list_recordings(&folder).unwrap(), list);
    fs::remove_dir_all(folder).unwrap();
}
