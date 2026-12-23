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
         move 1 x\nopen no-such.trace\nscreenshot {}\nquit\nstate\n",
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
    assert_eq!(answers.len(), 10, "{answers:?}");
    assert!(answers[3].contains("trace=Some(\"Demo\")"), "{answers:?}");
    for (answer, start) in answers.iter().zip([
        "ok",
        "ok",
        "ok",
        "ok",
        "error unknown command",
        "error there is no button",
        "error \"x\" is not a number",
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
