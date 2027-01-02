//! Plays whole updates through: a small server on this computer instead of GitHub, clicks in the
//! window, and the real scripts.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use std::{env, fs, thread};

use egui::{pos2, vec2};
use sha2::{Digest, Sha256};

use super::{Installation, Kind, Offer, Package, Step, UpdateAction, Updates};
use crate::headless::Headless;
use crate::state::Action;

/// A folder with a difficult name that is deleted at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let name = format!("trace-app {name} Jürgen's ’{}", std::process::id());
        let folder = env::temp_dir().join(name);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn installation(&self, kind: Kind, newest: String) -> Installation {
        let folder = self.0.join("program");
        fs::create_dir_all(&folder).unwrap();
        Installation {
            build: Some(11),
            kind: Some(kind),
            program: folder.join(format!("timesaver{}", env::consts::EXE_SUFFIX)),
            work: Some(self.0.join("work")),
            newest,
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Answers requests until the test program ends. Returns the address.
fn serve(pages: impl FnOnce(&str) -> HashMap<&'static str, Vec<u8>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let pages = pages(&address);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = BufReader::new(stream.unwrap());
            let mut request = String::new();
            stream.read_line(&mut request).unwrap();
            let mut line = String::from(" ");
            while !line.trim_end().is_empty() || line == " " {
                line.clear();
                stream.read_line(&mut line).unwrap();
            }
            let path = request.split(' ').nth(1).unwrap_or_default();
            let (status, body) = match pages.get(path) {
                Some(page) => ("200 OK", &page[..]),
                None => ("404 Not Found", &b""[..]),
            };
            let length = body.len();
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
            );
            // The program may have hung up.
            let _ = stream.get_mut().write_all(head.as_bytes());
            let _ = stream.get_mut().write_all(body);
        }
    });
    address
}

/// A server with one release, whose file has the contents `sent` but the checksum of `promised`.
fn release(kind: Kind, promised: &[u8], sent: &[u8]) -> String {
    let checksum = Sha256::digest(promised);
    let checksum: String = checksum.iter().map(|byte| format!("{byte:02x}")).collect();
    serve(|address| {
        let json = format!(
            r#"{{"tag_name": "build-12", "body": "fix: many things", "assets": [{{
                "name": "{}", "size": {}, "digest": "sha256:{checksum}",
                "browser_download_url": "{address}/file"}}]}}"#,
            kind.file_name(),
            promised.len(),
        );
        HashMap::from([("/newest", json.into_bytes()), ("/file", sent.to_vec())])
    }) + "/newest"
}

fn click(program: &mut Headless, label: &str) {
    let button = program.button(label);
    program.click(button.unwrap_or_else(|| panic!("no button {label}")), 1);
}

fn shows(program: &Headless, text: &str) -> bool {
    program.texts().iter().any(|shown| shown.contains(text))
}

/// Opens the window of a copy and clicks until the update is downloaded or has failed.
fn download(installation: Installation) -> Headless {
    let mut program = Headless::new(vec2(1000.0, 700.0), 1.0);
    program.app.loader.installation = Arc::new(installation);
    click(&mut program, "Help");
    click(&mut program, "Check for updates");
    program.wait();
    assert!(shows(&program, "Build 12 is out"), "{:?}", program.texts());
    assert!(shows(&program, "fix: many things"));
    click(&mut program, "Download update");
    program.wait();
    program
}

fn updates(program: &Headless) -> &Updates {
    &program.app.state.updates
}

fn package(program: &Headless) -> &Package {
    match &updates(program).step {
        Step::Ready(package) => package,
        step => panic!("{step:?}, {:?}", updates(program).notice),
    }
}

/// A process that has ended already.
fn ended_process() -> u32 {
    let mut child = Command::new(env!("CARGO"))
        .arg("--version")
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    child.wait().unwrap();
    child.id()
}

#[test]
fn a_damaged_download_is_not_installed() {
    let folder = Folder::new("damaged");
    for sent in [&b"gopd"[..], b"goo", b"good and more"] {
        let newest = release(Kind::Setup, b"good", sent);
        let program = download(folder.installation(Kind::Setup, newest));
        let notice = updates(&program).notice.as_ref().unwrap();
        assert!(notice.contains("The update failed"), "{notice}");
        assert!(program.button("Restart and update").is_none());
        let left = fs::read_dir(folder.0.join("work/build-12")).unwrap();
        assert_eq!(left.count(), 0);
    }
}

#[test]
fn problems_of_a_wanted_check_are_explained() {
    let folder = Folder::new("problems");
    let nothing = serve(|_| HashMap::new()) + "/newest";
    let normal = folder.installation(Kind::Setup, nothing);
    let by_hand = Installation {
        build: None,
        ..normal.clone()
    };
    let unpacked = Installation {
        kind: None,
        ..normal.clone()
    };
    for (installation, expected) in [
        (normal, "nothing has been published yet"),
        (by_hand, "built by hand"),
        (unpacked, "cannot update itself"),
    ] {
        let mut program = Headless::new(vec2(1000.0, 700.0), 1.0);
        program.app.loader.installation = Arc::new(installation);
        program.app.start_updates();
        program.wait();
        assert_eq!(updates(&program).notice, None);
        click(&mut program, "Help");
        click(&mut program, "Check for updates");
        program.wait();
        assert!(shows(&program, expected), "{:?}", program.texts());
        click(&mut program, "OK");
        assert!(!shows(&program, expected));
    }
}

#[test]
fn a_failed_update_is_reported_once_and_old_files_are_deleted() {
    let folder = Folder::new("tidy");
    let nothing = serve(|_| HashMap::new()) + "/newest";
    let installation = folder.installation(Kind::Deb, nothing);
    let work = folder.0.join("work");
    for name in ["build-10", "build-11", "build-12"] {
        fs::create_dir_all(work.join(name)).unwrap();
        fs::write(work.join(name).join("file"), "").unwrap();
    }
    fs::write(work.join("failed"), "disk full").unwrap();
    let start = |installation: &Installation| {
        let mut program = Headless::new(vec2(1000.0, 700.0), 1.0);
        program.app.loader.installation = Arc::new(installation.clone());
        program.app.start_updates();
        program.wait();
        program
    };
    let program = start(&installation);
    assert!(shows(
        &program,
        "The last update was not installed (disk full)."
    ));
    assert!(!shows(&start(&installation), "The last update"));
    // Build 12 may still be waiting for the password.
    let left = || -> Vec<_> {
        let entries = fs::read_dir(&work).unwrap();
        entries.map(|entry| entry.unwrap().file_name()).collect()
    };
    assert_eq!(left(), ["build-12"]);
    let later = SystemTime::now() + Duration::from_secs(25 * 60 * 60);
    assert_eq!(installation.tidy_up_at(later), None);
    assert!(left().is_empty());
}

/// The window would look for updates forever, without a word.
#[cfg(unix)]
#[test]
fn a_pipe_in_place_of_the_reason_stops_nothing() {
    let folder = Folder::new("pipe");
    let installation = folder.installation(Kind::Deb, String::new());
    let work = folder.0.join("work");
    fs::create_dir_all(&work).unwrap();
    let made = Command::new("mkfifo").arg(work.join("failed")).status();
    assert!(made.unwrap().success());
    assert!(installation.tidy_up().is_some());
    assert!(!work.join("failed").exists());
}

#[test]
fn a_download_without_end_or_with_an_absurd_size_stops() {
    let folder = Folder::new("endless");
    // The server promises more than it sends, and keeps the connection open.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let open = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let head = "HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\nhalf";
        stream.write_all(head.as_bytes()).unwrap();
        // Until the program hangs up.
        while stream.read(&mut [0; 1024]).is_ok_and(|count| count > 0) {}
    });
    let offer = Offer {
        build: 12,
        current: 11,
        notes: String::new(),
        kind: Kind::Setup,
        url: address,
        size: 1000,
        sha256: String::new(),
    };
    let installation = folder.installation(Kind::Setup, "http://127.0.0.1:1".to_owned());
    let result = installation.download(&offer, &super::Progress::default(), &|| {});
    assert!(format!("{:#}", result.unwrap_err()).contains("broke off"));
    open.join().unwrap();

    let json = |size: u64| {
        format!(
            r#"{{"tag_name": "build-12", "assets": [{{"name": "Timesaver-setup.exe",
                "size": {size}, "digest": "sha256:00", "browser_download_url": "x"}}]}}"#
        )
    };
    assert!(super::compare(&json(1 << 20), 11, Kind::Setup).is_ok());
    assert!(super::compare(&json(u64::MAX), 11, Kind::Setup).is_err());
}

#[test]
fn a_download_that_is_gone_is_not_installed() {
    let folder = Folder::new("gone");
    let newest = release(Kind::Setup, b"good", b"good");
    let mut program = download(folder.installation(Kind::Setup, newest));
    fs::remove_file(&package(&program).file).unwrap();
    click(&mut program, "Restart and update");
    program.wait();
    assert!(shows(&program, "download it again"));
    assert!(!updates(&program).quit);
}

#[test]
fn later_hides_the_offer() {
    let folder = Folder::new("later");
    let newest = release(Kind::Setup, b"good", b"good");
    let mut program = download(folder.installation(Kind::Setup, newest));
    package(&program);
    click(&mut program, "Later");
    assert!(program.button("Restart and update").is_none());
    // The window ends when the script waits for it.
    assert!(!updates(&program).quit);
    let started = Action::Update(UpdateAction::Started(Ok(())));
    assert!(program.app.state.apply(started).is_none());
    assert!(updates(&program).quit);
}

#[cfg(unix)]
#[test]
fn linux_packages_are_installed_and_the_program_starts_again() {
    use std::os::unix::fs::PermissionsExt;

    let write = |path: PathBuf, script: &str| {
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    for (kind, expected) in [
        (
            Kind::Deb,
            "apt-get -o DPkg::Lock::Timeout=300 install -y --no-install-recommends ",
        ),
        (Kind::Rpm, "dnf install -y "),
    ] {
        let folder = Folder::new(kind.file_name());
        let newest = release(kind, b"package", b"package");
        let installation = folder.installation(kind, newest);
        let program = download(installation.clone());
        assert!(shows(&program, "asks for your password"));
        let package = package(&program);
        assert_eq!(fs::read(&package.file).unwrap(), b"package");
        let work = folder.0.join("work");
        let mode = fs::metadata(&work).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);

        write(installation.program.clone(), "echo started $1");
        for (result, failed, collecting) in [(0, false, true), (126, true, false)] {
            write(
                folder.0.join("pkexec"),
                &format!("echo \"$@\"; exit {result}"),
            );
            let mut command = installation
                .command(package, ended_process(), collecting)
                .unwrap();
            let system = env::var("PATH").unwrap();
            command.env("PATH", format!("{}:{system}", folder.0.display()));
            // Waits for the program too, because it has the same output.
            let output = command.output().unwrap();
            let output = String::from_utf8(output.stdout).unwrap();
            let mut lines: Vec<_> = output.lines().map(str::trim_end).collect();
            assert_eq!(
                lines.remove(0),
                format!("{expected}{}", package.file.display())
            );
            // Both start at the same time.
            lines.sort_unstable();
            let started = ["started", "started --collect"];
            assert_eq!(lines, started[..1 + usize::from(collecting)]);
            assert_eq!(work.join("failed").exists(), failed);
        }
    }
}

/// The scripts for Windows look for other programs called `timesaver`, so one test at a time.
#[cfg(windows)]
fn alone() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(windows)]
#[test]
fn a_portable_folder_gets_the_new_files() {
    let _alone = alone();
    let folder = Folder::new("portable");
    let new = folder.0.join("new");
    fs::create_dir_all(new.join("inner")).unwrap();
    // A harmless program that ends at once.
    let harmless = PathBuf::from(env::var_os("SystemRoot").unwrap()).join(r"System32\hostname.exe");
    fs::copy(&harmless, new.join("timesaver.exe")).unwrap();
    fs::write(new.join("build.txt"), "12\n").unwrap();
    fs::write(new.join("inner").join("file"), "new").unwrap();
    let zip = folder.0.join("new.zip");
    let mut pack = super::install::powershell();
    let script = folder.0.join("pack.ps1");
    fs::write(
        &script,
        "param($from, $to)\r\nCompress-Archive -Path (Join-Path $from '*') -DestinationPath $to\r\n",
    )
    .unwrap();
    pack.arg(&script).args([&new, &zip]);
    assert!(pack.status().unwrap().success());
    let zip = fs::read(zip).unwrap();

    let newest = release(Kind::Portable, &zip, &zip);
    let installation = folder.installation(Kind::Portable, newest);
    let target = folder.0.join("program");
    fs::write(target.join("build.txt"), "11\n").unwrap();
    fs::write(target.join("mine"), "stays").unwrap();
    let program = download(installation.clone());
    let package = package(&program);
    let mut install = installation
        .command(package, ended_process(), false)
        .unwrap();
    let result = install.status().unwrap();
    let failed = folder.0.join("work").join("failed");
    assert_eq!(fs::read_to_string(&failed).ok(), None);
    assert!(result.success());
    let read = |name: &str| fs::read_to_string(target.join(name)).unwrap();
    assert_eq!(read("build.txt"), "12\n");
    assert_eq!(
        (read("inner/file"), read("mine")),
        ("new".into(), "stays".into())
    );

    fs::write(&package.file, "no archive").unwrap();
    let mut install = installation
        .command(package, ended_process(), false)
        .unwrap();
    assert!(install.status().unwrap().success());
    assert!(failed.exists());
    assert_eq!(read("build.txt"), "12\n");
}

#[cfg(windows)]
#[test]
fn a_setup_that_fails_is_noticed() {
    let _alone = alone();
    let folder = Folder::new("setup");
    let harmless = PathBuf::from(env::var_os("SystemRoot").unwrap()).join(r"System32\hostname.exe");
    // It does not know the options of the setup and reports an error.
    let setup = fs::read(&harmless).unwrap();
    let installation = folder.installation(Kind::Setup, release(Kind::Setup, &setup, &setup));
    fs::copy(&harmless, &installation.program).unwrap();
    let program = download(installation.clone());
    let mut install = installation
        .command(package(&program), ended_process(), false)
        .unwrap();
    assert!(install.status().unwrap().success());
    assert!(folder.0.join("work").join("failed").exists());
}

#[cfg(windows)]
#[test]
fn nothing_is_installed_while_another_window_is_open() {
    let _alone = alone();
    let folder = Folder::new("open");
    let system = PathBuf::from(env::var_os("SystemRoot").unwrap()).join("System32");
    // Waits for a very long time, under the name of the program.
    let other = folder.0.join("timesaver.exe");
    fs::copy(system.join("PING.EXE"), &other).unwrap();
    let installation = folder.installation(Kind::Portable, release(Kind::Portable, b"zip", b"zip"));
    fs::copy(system.join("hostname.exe"), &installation.program).unwrap();
    let program = download(installation.clone());
    let mut other = Command::new(other)
        .args(["-t", "127.0.0.1"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut install = installation
        .command(package(&program), ended_process(), false)
        .unwrap();
    let result = install.status();
    let still_open = other.try_wait().unwrap().is_none();
    other.kill().unwrap();
    other.wait().unwrap();
    assert!(result.unwrap().success() && still_open);
    let work = folder.0.join("work");
    assert!(work.join("failed").exists() && !work.join("files").exists());
}

#[test]
fn the_download_bar_is_square() {
    let mut program = Headless::new(vec2(700.0, 200.0), 1.0);
    let offer = Offer {
        build: 12,
        current: 11,
        notes: String::new(),
        kind: Kind::Portable,
        url: String::new(),
        size: 1,
        sha256: String::new(),
    };
    program.app.state.updates.step = Step::Downloading(offer, Arc::default());
    program.move_to(pos2(690.0, 190.0));
    let image = program.screenshot();
    let ground = program.ctx.global_style().visuals.extreme_bg_color;
    let bar: Vec<_> = (0..image.pixels().len())
        .filter(|&i| image.pixels()[i] == ground)
        .map(|i| (i % image.width(), i / image.width()))
        .collect();
    let right = bar.iter().map(|(x, _)| *x).max().unwrap();
    let top = bar.iter().map(|(_, y)| *y).min().unwrap();
    assert!(bar.contains(&(right, top)));
}
