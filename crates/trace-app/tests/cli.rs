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
    use std::io::{BufRead, BufReader, Read};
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

    let shown = TcpStream::connect(&address).unwrap();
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
