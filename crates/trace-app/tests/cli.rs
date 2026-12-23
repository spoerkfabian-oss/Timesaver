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
