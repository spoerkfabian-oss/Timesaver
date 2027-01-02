//! Runs the real program.

use std::path::PathBuf;
use std::process::Command;
use std::{env, fs};

/// Runs the program; returns whether it succeeded, its output and its error output.
fn run(args: &[&str]) -> (bool, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_trace-app"))
        .args(args)
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (
        output.status.success(),
        text(output.stdout),
        text(output.stderr),
    )
}

/// A file name of our own that is removed at the end.
struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str) -> Self {
        Self(env::temp_dir().join(format!("trace-app-{}-{name}", std::process::id())))
    }

    fn text(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        // It may never have been created.
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn a_demo_can_be_created_and_examined() {
    let file = TempFile::new("demo.trace");
    let (ok, out, _) = run(&["demo", file.text(), "--frames", "100"]);
    assert!(ok && out.contains("100 frames"), "{out}");

    let (ok, out, _) = run(&["stats", file.text()]);
    assert!(ok && out.contains("Render Thread"), "{out}");

    let before = fs::read(&file.0).unwrap();
    let (ok, _, error) = run(&["demo", file.text(), "--frames", "50"]);
    assert!(!ok && error.contains("--force"), "{error}");
    assert_eq!(fs::read(&file.0).unwrap(), before);
    let (ok, _, _) = run(&["demo", file.text(), "--frames", "50", "--force"]);
    assert!(ok);
    assert!(fs::read(&file.0).unwrap().len() < before.len());
}

#[test]
fn problems_give_an_error_message() {
    let file = TempFile::new("other.txt");
    fs::write(&file.0, "just some text").unwrap();
    let (ok, _, error) = run(&["stats", file.text()]);
    assert!(!ok && error.contains("not a .trace file"), "{error}");
    let (ok, _, error) = run(&["stats", "does-not-exist.trace"]);
    assert!(!ok && error.contains("could not be read"), "{error}");
    // The system's message appears once.
    assert_eq!(error.matches("os error").count(), 1, "{error}");
    assert!(!run(&["nonsense"]).0);
    assert!(run(&["--help"]).1.contains("Usage"));
}

#[test]
fn the_remote_control_makes_screenshots() {
    use std::io::Write;
    use std::process::Stdio;

    let picture = TempFile::new("picture.png");
    let script = format!(
        "size 400 300 2\nclick \"Load demo\"\nwait\nstate\nnonsense\nclick \"Missing\"\n\
         move 1 x\nscroll 1 1 1e38\nopen no-such.trace\nscreenshot {}\nquit\nstate\n",
        picture.text()
    );
    let mut program = Command::new(env!("CARGO_BIN_EXE_trace-app"))
        .arg("--remote-control")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = program.stdin.take().unwrap();
    input.write_all(script.as_bytes()).unwrap();
    drop(input);
    let output = program.wait_with_output().unwrap();
    assert!(output.status.success());
    let answers = String::from_utf8(output.stdout).unwrap();
    let answers: Vec<_> = answers.lines().collect();
    assert_eq!(answers.len(), 11, "{answers:?}");
    assert!(answers[3].contains("trace=Some(\"Demo\")"), "{answers:?}");
    for (answer, start) in answers.iter().zip([
        "ok",
        "ok",
        "ok",
        "ok",
        "error unknown command",
        "error there is no button",
        "error \"x\" is not a number",
        "error \"1e38\" is not a number",
        "error no-such.trace",
        "ok",
        "ok",
    ]) {
        assert!(answer.starts_with(start), "{answer} instead of {start}");
    }

    let file = fs::File::open(&picture.0).unwrap();
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .unwrap();
    let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut pixels).unwrap();
    assert_eq!((info.width, info.height), (800, 600));
    let colors: std::collections::HashSet<_> = pixels.chunks(4).collect();
    assert!(colors.len() > 50, "the picture is nearly empty");
}

#[test]
fn the_remote_control_explains_that_there_is_nothing_to_save() {
    use std::io::Write;
    use std::process::Stdio;

    let file = TempFile::new("nothing.trace");
    let mut program = Command::new(env!("CARGO_BIN_EXE_trace-app"))
        .arg("--remote-control")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = program.stdin.take().unwrap();
    let text = file.text();
    write!(
        input,
        "save {text}\nclick \"Load demo\"\nwait\nsave {text}\nsave\n"
    )
    .unwrap();
    drop(input);
    let output = program.wait_with_output().unwrap();
    let answers = String::from_utf8(output.stdout).unwrap();
    let answers: Vec<_> = answers.lines().collect();
    assert_eq!(answers.len(), 5, "{answers:?}");
    for position in [0, 3] {
        let answer = answers[position];
        assert!(
            answer.starts_with("error There is nothing to save"),
            "{answer}"
        );
    }
    assert_eq!(answers[4], "error the file name is missing");
    assert!(!file.0.exists());
}

#[test]
fn live_shows_a_running_program_and_saves_its_trace() {
    use std::io::{BufRead, BufReader, Read};
    use std::net::SocketAddr;
    use std::process::Stdio;
    use trace_client::{Config, Session, counter, frame_mark, zone};

    let file = TempFile::new("live.trace");
    let mut viewer = Command::new(env!("CARGO_BIN_EXE_trace-app"))
        .args(["live", "--port", "0", "--once", "--save", file.text()])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(viewer.stdout.take().unwrap());
    let mut first = String::new();
    out.read_line(&mut first).unwrap();
    let port: u16 = first
        .split_once("127.0.0.1:")
        .and_then(|(_, rest)| rest.split('.').next()?.parse().ok())
        .unwrap_or_else(|| panic!("no port in {first:?}"));

    let session =
        Session::connect(SocketAddr::from(([127, 0, 0, 1], port)), Config::default()).unwrap();
    session.handle().register_thread("Main");
    while !session.handle().is_connected() {
        std::thread::yield_now();
    }
    for _ in 0..10_000 {
        zone!("Update");
        counter!("Voices", 3.0);
        frame_mark!();
    }
    session.finish().unwrap();
    let mut rest = String::new();
    out.read_to_string(&mut rest).unwrap();
    assert!(viewer.wait().unwrap().success());
    assert!(rest.contains("Connected (connection 1)"), "{rest}");
    assert!(rest.contains("finished the recording"), "{rest}");

    assert!(rest.contains("Main / Frame: "), "{rest}");
    assert!(rest.contains("Counters: Voices = 3"), "{rest}");
    let (ok, stats, _) = run(&["stats", file.text()]);
    assert!(ok && stats.contains("10000 zones"), "{stats}");
}

#[test]
fn live_explains_a_port_in_use() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port().to_string();
    let (ok, _, error) = run(&["live", "--port", &port, "--once"]);
    assert!(!ok && error.contains("in use"), "{error}");
}

#[test]
fn the_viewer_and_the_client_agree_on_the_port() {
    let (_, help, _) = run(&["help"]);
    let port = trace_client::DEFAULT_PORT.to_string();
    assert!(help.contains(&port), "{help}");
}

#[test]
fn live_turns_a_second_program_away_while_one_is_shown() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::process::Stdio;

    let mut viewer = Command::new(env!("CARGO_BIN_EXE_trace-app"))
        .args(["live", "--port", "0", "--once"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = BufReader::new(viewer.stdout.take().unwrap());
    let mut first = String::new();
    out.read_line(&mut first).unwrap();
    let address = first
        .split_whitespace()
        .nth(2)
        .and_then(|text| text.strip_suffix('.'))
        .unwrap_or_else(|| panic!("no address in {first:?}"))
        .to_owned();

    let mut shown = TcpStream::connect(&address).unwrap();
    // The header of a trace, so that it may stay silent afterwards.
    let trace = include_bytes!("../../trace-format/tests/data/v1.trace");
    shown.write_all(&trace[..16]).unwrap();
    let mut connected = String::new();
    out.read_line(&mut connected).unwrap(); // empty line
    out.read_line(&mut connected).unwrap();
    assert!(connected.contains("connection 1"), "{connected}");
    let mut second = TcpStream::connect(&address).unwrap();
    // The viewer closes it: reading ends at once instead of waiting.
    assert_eq!(second.read(&mut [0; 16]).unwrap_or(0), 0);
    drop(shown);
    let mut rest = String::new();
    out.read_to_string(&mut rest).unwrap();
    assert!(viewer.wait().unwrap().success());
    assert!(!rest.contains("connection 2"), "{rest}");
}

#[test]
fn live_refuses_an_existing_save_file_before_listening() {
    let file = TempFile::new("exists.trace");
    fs::write(&file.0, "keep me").unwrap();
    let (ok, out, error) = run(&["live", "--port", "0", "--once", "--save", file.text()]);
    assert!(!ok && error.contains("--force"), "{error}");
    assert!(!out.contains("Listening"), "{out}");
    assert_eq!(fs::read(&file.0).unwrap(), b"keep me");
}

#[test]
fn live_lets_go_of_a_silent_connection() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::process::Stdio;

    let mut viewer = Command::new(env!("CARGO_BIN_EXE_trace-app"))
        .args(["live", "--port", "0"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(viewer.stdout.take().unwrap()).lines();
    let first = lines.next().unwrap().unwrap();
    let address = first.split_whitespace().nth(2).unwrap();
    let address: std::net::SocketAddr = address.trim_end_matches('.').parse().unwrap();

    let silent = TcpStream::connect(address).unwrap();
    let let_go = lines.any(|line| line.unwrap().contains("No trace arrived"));
    // The viewer may still turn away the first tries after that. A connection it keeps ends with it.
    let program = std::thread::spawn(move || {
        while let Ok(mut stream) = TcpStream::connect(address) {
            let trace = include_bytes!("../../trace-format/tests/data/v1.trace");
            let _ = stream.write_all(&trace[..16]);
            let _ = stream.read(&mut [0]);
        }
    });
    let mut next = lines
        .map(Result::unwrap)
        .filter(|line| line.contains("connection"));
    let found = next
        .next()
        .is_some_and(|line| line.contains("connection 2"));
    viewer.kill().unwrap();
    viewer.wait().unwrap();
    program.join().unwrap();
    drop(silent);
    assert!(let_go && found);
}
