//! Runs the C++ test programs and reads what they wrote with the Rust crates.

use std::io::{ErrorKind, Read};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Output};
use std::thread::JoinHandle;
use std::{env, fs, thread};

use trace_core::{Trace, TraceBuilder, load, read_parts};
use trace_format::{
    Color, Compression, Ending, Event, EventKind, OwnRecording, Program, Recording, StringDef,
    StringId, ThreadDef, ThreadId, Timestamp, TraceWriter, list_recordings,
};

fn run(program: &str, args: &[&str]) -> Output {
    let output = Command::new(program).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "{program} {args:?}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn tests(args: &[&str]) -> Output {
    run(env!("TRACE_CPP_TESTS"), args)
}

/// Waits for the program to connect. A program that ends before it does fails the test instead of
/// leaving it waiting forever.
fn accept(listener: &TcpListener, program: &JoinHandle<Output>) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    loop {
        // Ask first: the program may connect and end right after a look at the listener.
        let ended = program.is_finished();
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).unwrap();
                return stream;
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                assert!(!ended, "the program ended too early");
                thread::yield_now();
            }
            Err(error) => panic!("{error}"),
        }
    }
}

/// A port where nobody listens: bound once, then let go.
fn free_port() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port().to_string()
}

/// A file name of our own that is removed at the end.
struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str) -> Self {
        Self(env::temp_dir().join(format!("trace-cpp-{}-{name}", std::process::id())))
    }

    fn text(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn the_cpp_encoder_writes_the_same_bytes_as_the_rust_writer() {
    let file = TempFile::new("encode.trace");
    tests(&["encode", file.text()]);
    let cpp = fs::read(&file.0).unwrap();

    let event = |time, kind| Event {
        time: Timestamp(time),
        kind,
    };
    let mut writer = TraceWriter::new(Vec::new(), Compression::None).unwrap();
    let program = Program {
        name: "ü".repeat(3000),
        build: "7".to_owned(),
    };
    writer.write_program(&program).unwrap();
    writer
        .write_strings(&[
            StringDef {
                id: StringId(0),
                text: "Frame".to_owned(),
                color: None,
            },
            StringDef {
                id: StringId(1),
                text: "Render".to_owned(),
                color: Some(Color {
                    r: 80,
                    g: 160,
                    b: 255,
                }),
            },
            StringDef {
                id: StringId(2),
                text: "ü".repeat(3000),
                color: None,
            },
        ])
        .unwrap();
    writer
        .write_threads(&[
            ThreadDef {
                id: ThreadId(0),
                name: "Main".to_owned(),
            },
            ThreadDef {
                id: ThreadId(1),
                name: "Audio".to_owned(),
            },
        ])
        .unwrap();
    let first = [
        event(100, EventKind::ZoneBegin { name: StringId(1) }),
        event(
            150,
            EventKind::Counter {
                name: StringId(0),
                value: 2.5,
            },
        ),
        event(90, EventKind::ZoneEnd),
        event(1000, EventKind::FrameMark { name: StringId(0) }),
    ];
    writer.write_events(ThreadId(0), 3, &first).unwrap();
    writer.write_events(ThreadId(1), 5, &[]).unwrap();
    let many: Vec<_> = (0..100_001)
        .map(|i| event(2000 + i * 3, EventKind::FrameMark { name: StringId(0) }))
        .collect();
    writer.write_events(ThreadId(0), 0, &many).unwrap();
    let rust = writer.finish(Timestamp(500_000)).unwrap();

    assert_eq!(cpp.len(), rust.len());
    let first_difference = cpp.iter().zip(&rust).position(|(a, b)| a != b);
    assert_eq!(first_difference, None);
}

#[test]
fn threads_of_a_cpp_program_end_up_in_one_trace() {
    let file = TempFile::new("record.trace");
    tests(&["record", file.text()]);
    let trace = load(&fs::read(&file.0).unwrap()[..]).unwrap();
    assert_eq!(trace.ending, Ending::Clean);
    assert_eq!(trace.dropped(), 0);
    let program = trace.program.as_ref().unwrap();
    assert_eq!((&*program.name, &*program.build), ("Grüße", "1.4"));
    let mut names: Vec<_> = trace.threads.iter().map(|t| t.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["Main", "Worker 0", "Worker 1", "Worker 2", "Worker 3"]
    );
    for thread in &trace.threads {
        let zones = if thread.name == "Main" { 1 } else { 10_000 };
        assert_eq!(thread.zones.len(), zones, "{}", thread.name);
    }
    let main = trace.threads.iter().find(|t| t.name == "Main").unwrap();
    // Still open at the end: it ends with the trace.
    assert!(main.zones[0].unfinished);
    let open = trace.name(main.zones[0].name);
    assert_eq!(open.text, "Open at the end");
    assert_eq!(open.color, Some(Color { r: 1, g: 2, b: 3 }));
    assert_eq!(trace.counters.len(), 1);
}

#[test]
fn a_second_start_in_cpp_does_not_touch_the_running_recording() {
    let file = TempFile::new("second.trace");
    tests(&["second", file.text()]);
    let trace = load(&fs::read(&file.0).unwrap()[..]).unwrap();
    assert_eq!(trace.ending, Ending::Clean);
}

#[test]
fn cpp_threads_registered_while_the_output_breaks_are_not_forgotten() {
    tests(&["lost", "-"]);
}

#[test]
fn a_full_cpp_buffer_drops_whole_zones() {
    let file = TempFile::new("overflow.trace");
    tests(&["overflow", file.text()]);
    let trace = load(&fs::read(&file.0).unwrap()[..]).unwrap();
    assert_eq!(trace.ending, Ending::Clean);
    assert!(trace.dropped() > 0, "a buffer of 16 must overflow");
    let thread = &trace.threads[0];
    assert!(thread.zones.iter().all(|zone| !zone.unfinished));
    assert!(!thread.zones.is_empty());
}

#[test]
fn recording_in_cpp_does_not_allocate() {
    let file = TempFile::new("noalloc.trace");
    tests(&["noalloc", file.text(), &free_port()]);
}

#[test]
fn a_cpp_program_streams_live_to_a_viewer() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let program = thread::spawn(move || tests(&["live", &port]));
    let mut viewer = accept(&listener, &program);
    let mut bytes = Vec::new();
    viewer.read_to_end(&mut bytes).unwrap();
    program.join().unwrap();

    let trace = load(&bytes[..]).unwrap();
    assert_eq!(trace.ending, Ending::Clean);
    // Without a chosen name it is that of the file.
    let program = trace.program.as_ref().unwrap();
    let file = PathBuf::from(env!("TRACE_CPP_TESTS"));
    let file = file.file_name().unwrap().to_str().unwrap();
    assert_eq!(program.name, file.trim_end_matches(env::consts::EXE_SUFFIX));
    assert_eq!(program.build, "");
    assert_eq!(trace.threads[0].name, "Main");
    assert_eq!(trace.threads[0].zones.len(), 2000);
    let zones = &trace.threads[0].zones;
    assert!(zones.iter().any(|z| trace.name(z.name).text == "Live"));
    assert_eq!(trace.frame_series[0].marks.len(), 1000);
}

#[test]
fn without_enable_timesaver_nothing_is_recorded() {
    let output = run(env!("TRACE_CPP_DISABLED"), &[]);
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "ok");
}

#[test]
fn a_cpp_program_reconnects_with_a_whole_trace_and_balanced_zones() {
    use trace_format::{Chunk, TraceReader};

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let program = thread::spawn(move || tests(&["reconnect", &port]));
    // The first viewer hangs up after the first events. Before them the program may not have noticed
    // the connection yet, and would wait for another one.
    let mut first = TraceReader::new(accept(&listener, &program)).unwrap();
    while !matches!(first.next_chunk().unwrap(), Some(Chunk::Events(_))) {}
    drop(first);
    let mut second = accept(&listener, &program);
    let mut bytes = Vec::new();
    second.read_to_end(&mut bytes).unwrap();
    program.join().unwrap();

    let mut reader = TraceReader::new(&bytes[..]).unwrap();
    let (mut threads, mut depth, mut after) = (0, 0i64, 0);
    let mut names = std::collections::HashMap::new();
    while let Some(chunk) = reader.next_chunk().unwrap() {
        match chunk {
            Chunk::Threads(new) => threads += new.len(),
            Chunk::Strings(strings) => names.extend(strings.into_iter().map(|s| (s.id, s.text))),
            Chunk::Events(block) => {
                for event in block.events {
                    match event.kind {
                        EventKind::ZoneBegin { name } => {
                            depth += 1;
                            after += usize::from(names[&name] == "After");
                        }
                        EventKind::ZoneEnd => depth -= 1,
                        _ => {}
                    }
                    // The zone begun for the first viewer does not end in this trace.
                    assert!(depth >= 0, "an end without a begin");
                }
            }
            Chunk::End(_) | Chunk::Program(_) => {}
        }
    }
    assert_eq!(reader.ending(), Some(Ending::Clean));
    assert_eq!((threads, depth, after), (1, 0, 100));
}

#[test]
fn threads_of_others_record_into_a_prepared_buffer() {
    let file = TempFile::new("adopt.trace");
    tests(&["adopt", file.text()]);
    let trace = load(&fs::read(&file.0).unwrap()[..]).unwrap();
    assert_eq!(trace.ending, Ending::Clean);
    let zones = |name: &str| -> Vec<&str> {
        let thread = trace.threads.iter().find(|t| t.name == name).unwrap();
        assert!(thread.zones.iter().all(|zone| !zone.unfinished), "{name}");
        let names = thread.zones.iter().map(|zone| trace.name(zone.name));
        names.map(|name| name.text.as_str()).collect()
    };
    assert_eq!(trace.threads.len(), 3);
    assert_eq!(zones("Audio"), ["Audio block"; 202]);
    assert_eq!(zones("Main"), ["Offline", "Still main"]);
    assert_eq!(zones("Tight"), ["Outer"]);
    assert!(trace.dropped() > 0, "the small buffer must overflow");
}

#[test]
fn a_cpp_program_may_end_without_finishing() {
    let file = TempFile::new("exit-ü.trace");
    // `tests` checks that the program ends normally. It adds the "-ü.trace" itself.
    tests(&["exit", file.text().strip_suffix("-ü.trace").unwrap()]);
    let trace = load(&fs::read(&file.0).unwrap()[..]).unwrap();
    assert_ne!(trace.ending, Ending::Clean);
}

#[test]
fn a_new_cpp_session_is_not_finished_by_the_old_one() {
    // A viewer that hangs up at once. Without one, each start could wait for its timeout on Windows.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    thread::spawn(move || listener.incoming().for_each(drop));
    tests(&["restart", &port]);
}

/// An empty folder that is removed at the end.
struct TempFolder(PathBuf);

impl TempFolder {
    fn new(name: &str) -> Self {
        let path = env::temp_dir().join(format!("trace-cpp-{}-{name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn text(&self) -> &str {
        self.0.to_str().unwrap()
    }

    fn recordings(&self) -> Vec<Recording> {
        list_recordings(&self.0).unwrap()
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs a program that has to die.
fn crash(args: &[&str]) {
    let output = Command::new(env!("TRACE_CPP_TESTS")).args(args).output();
    let output = output.unwrap();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
}

fn join(recording: &Recording) -> Trace {
    let files = recording
        .parts
        .iter()
        .map(|path| fs::File::open(path).unwrap());
    let mut builder = TraceBuilder::default();
    let files = files.map(std::io::BufReader::new);
    let ending = read_parts(files, |chunk| builder.add(chunk)).unwrap();
    builder.finish(ending)
}

/// The names of the zones of the only thread, and whether each has no end.
fn zones(trace: &Trace) -> Vec<(&str, bool)> {
    let zones = trace.threads[0].zones.iter();
    zones
        .map(|zone| (&*trace.name(zone.name).text, zone.unfinished))
        .collect()
}

#[test]
fn a_crash_of_a_cpp_program_leaves_its_recording() {
    // A name that a wrong code page would damage. The program adds the "-ü" itself.
    let folder = TempFolder::new("crash-ü");
    crash(&["crash", folder.text().strip_suffix("-ü").unwrap()]);
    let list = folder.recordings();
    assert_eq!(list.len(), 2);
    let mut finished: Vec<_> = list.iter().map(|one| one.summary().finished).collect();
    finished.sort();
    assert_eq!(finished, [false, true]);
    for recording in &list {
        assert!(!recording.is_running());
        let program = recording.summary().program.unwrap();
        assert_eq!((&*program.name, &*program.build), ("Crashing", "1"));
        let trace = join(recording);
        assert_eq!(zones(&trace), [("Before", false), ("Hanging", true)]);
    }
}

#[test]
fn old_parts_of_a_cpp_recording_go_and_open_zones_stay() {
    let folder = TempFolder::new("rotate");
    // The program creates the folder itself.
    fs::remove_dir(&folder.0).unwrap();
    crash(&["rotate", folder.text()]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&folder.0).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "others can look into it");
    }
    let list = folder.recordings();
    assert_eq!(list.len(), 1);
    let count = list[0].parts.len();
    assert!((2..=3).contains(&count), "{count} parts");
    let trace = join(&list[0]);
    let zones = zones(&trace);
    assert_eq!(zones[0], ("Outer", true));
    assert!(zones.len() > 1);
    // Only the last one can be cut off. Repeated zones would show up here.
    let inner = &zones[1..zones.len() - 1];
    assert!(inner.iter().all(|zone| *zone == ("Inner", false)));
}

#[test]
fn a_cpp_program_tidies_up_and_respects_the_locks_of_others() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    use std::time::{Duration, SystemTime};

    let folder = TempFolder::new("memory");
    let running = OwnRecording::create(&folder.0).unwrap();
    let end = TraceWriter::new(Vec::new(), Compression::Lz4).unwrap();
    let end = end.finish(Timestamp(300)).unwrap();
    let write = |name: String, age: u64, bytes: &[u8]| {
        let path = folder.0.join(name);
        fs::write(&path, bytes).unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        let time = SystemTime::now() - Duration::from_secs(1_000 + age);
        file.set_modified(time).unwrap();
    };
    // The oldest of all, but its program still runs.
    let kept = running.part_path(1);
    let kept = kept.file_name().unwrap().to_str().unwrap().to_owned();
    write(kept, 9_000, b"");
    write("7-1-0.4.trace".to_owned(), 8_000, &end);
    // No recording, so nobody may delete it.
    write("07-1-0.4.trace".to_owned(), 8_000, b"");
    for age in 0..23 {
        // The later the program began, the older the recording.
        write(format!("{}-1-0.1.trace", 100 + age), age, b"");
    }

    // Not a file, like a pipe, which would stop the program that looks into it. It does not count.
    fs::create_dir(folder.0.join("200-1-0.1.trace")).unwrap();

    let mut program = Command::new(env!("TRACE_CPP_TESTS"))
        .args(["memory", folder.text()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    let mut output = BufReader::new(program.stdout.take().unwrap());
    output.read_line(&mut line).unwrap();
    assert_eq!(line.trim(), "running");
    // Wait for the copy that it has asked for. While it is made, and while the program tidies up
    // after it, more locks are taken than those of the two that are running.
    let of_program = format!("-{}-", program.id());
    let own = loop {
        let mut list = folder.recordings();
        list.retain(|one| one.id.to_string().contains(&of_program));
        let copied = |one: &Recording| !one.is_running() && one.summary().finished;
        if list.len() == 2 && list.iter().any(copied) {
            break list.into_iter().find(|one| !copied(one)).unwrap();
        }
        thread::yield_now();
    };
    assert!(!own.delete().unwrap(), "it is in use");
    program.stdin.take().unwrap().write_all(b"\n").unwrap();
    assert!(program.wait().unwrap().success());

    let list = folder.recordings();
    assert!(list.iter().all(|one| one.id != own.id));
    let mut left: Vec<_> = list.iter().map(|one| one.id.to_string()).collect();
    // What the program has asked for itself stays too. It is the last one written.
    let copy = left.pop().unwrap();
    assert!(list.last().unwrap().summary().finished, "{copy}");
    left.sort_by_key(|id| id.split('-').next().unwrap().parse::<u64>().unwrap());
    let mut expected = vec!["7-1-0".to_owned()];
    expected.extend((100..120).map(|id| format!("{id}-1-0")));
    expected.push(running.id().to_string());
    assert_eq!(left, expected);
    assert!(folder.0.join("07-1-0.4.trace").exists());
}
