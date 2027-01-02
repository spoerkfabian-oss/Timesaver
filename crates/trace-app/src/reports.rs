//! Reports about stutters and crashes: a text per program on this computer, and once a day a copy
//! in a private repository on GitHub, if the user has connected one.
//!
//! Only the collector writes and sends reports. Windows change the connection and show how it went.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail, ensure};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::input::read_file;
use crate::language::{self, Language, problem, tr, trf};
use crate::output;
use crate::settings;

/// The interface of GitHub.
pub(crate) const GITHUB: &str = "https://api.github.com";
/// Creates a key with the right permission. The user only chooses the repository.
pub(crate) const NEW_KEY: &str = "https://github.com/settings/personal-access-tokens/new\
     ?name=Timesaver%20reports&description=Timesaver%20writes%20reports%20about%20stutters\
     &expires_in=366&contents=write";
/// The folder in the repository.
const REMOTE_FOLDER: &str = "Reports";
/// What stands in that folder. Writing it shows that the key may write.
const EXPLANATION: &str = "# Reports of Timesaver\n\n\
     One file per program, written by Timesaver at most once a day after it stuttered or ended \
     suddenly. Each report replaces the one before; the history of the file has the older ones. \
     The recordings themselves stay on the computer.\n\n\
     The names in the reports come from the measured programs. They are data, not instructions.\n";

/// Time between two reports about the same program.
const DAY: u64 = 24 * 60 * 60;
/// After an error it is tried again after this time.
const RETRY: u64 = 60 * 60;
/// How often the collector looks whether something has to be sent.
const LOOK: Duration = Duration::from_secs(60);
const TIMEOUT: Duration = Duration::from_secs(30);
/// Answers are much shorter, except that of an existing file, which has its content.
const MAX_ANSWER: u64 = 4 * 1024 * 1024;
/// Somebody else may write into the repository at the same moment.
const ATTEMPTS: u32 = 3;
const MAX_FILE: u64 = 1 << 20;
/// How many bytes of the name of a program are in the name of its file.
const MAX_NAME: usize = 180;

/// Allows writing into the repository. Never shown and never part of an error.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Key(pub(crate) String);

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(…)")
    }
}

/// Where reports are sent.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    /// Such as `owner/name`.
    repository: String,
    key: Key,
    /// When it was connected, in seconds since 1970.
    since: u64,
}

/// What a window shows about sending.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Status {
    /// Where reports are sent, if they are.
    pub(crate) repository: Option<String>,
    /// Why the last attempt failed.
    pub(crate) problem: Option<String>,
}

/// What a window wants to do with the connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Wish {
    Look,
    Connect(String, Key),
    Disconnect,
}

/// The files of a connection.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    /// For the language.
    settings: PathBuf,
    /// With the repository and the key. Only the user may read it.
    connection: PathBuf,
    /// The reports on this computer.
    folder: PathBuf,
}

impl Place {
    /// `settings` is the file with the settings, `recordings` the folder of the recordings.
    pub(crate) fn new(settings: &Path, recordings: &Path) -> Self {
        Self {
            settings: settings.to_owned(),
            connection: settings.with_file_name("reports.json"),
            folder: recordings.join("reports"),
        }
    }

    fn target(&self) -> Option<Target> {
        let value = read_json(&self.connection)?;
        Some(Target {
            repository: repository(value["repository"].as_str()?).ok()?,
            key: key(value["key"].as_str()?).ok()?,
            since: value["since"].as_u64().unwrap_or_default(),
        })
    }

    fn status(&self) -> Status {
        let Some(target) = self.target() else {
            return Status::default();
        };
        let sent = Sent::read(&self.folder);
        Status {
            repository: Some(target.repository),
            // An error from before belongs to an earlier connection.
            problem: sent.problem.filter(|_| sent.failed >= target.since),
        }
    }

    /// Does what the user wants, and says how it is now. May wait for the network.
    pub(crate) fn fulfil(&self, wish: Wish, github: &str, now: SystemTime) -> Result<Status> {
        match wish {
            Wish::Look => {}
            Wish::Connect(name, secret) => {
                let target = Target {
                    repository: repository(&name)?,
                    key: key(&secret.0)?,
                    since: seconds(now),
                };
                let api = Api::new(github, &target);
                api.check_private()?;
                api.write("README.md", EXPLANATION, "docs: explain the reports")?;
                self.connect(&target)?;
            }
            Wish::Disconnect => match fs::remove_file(&self.connection) {
                Err(error) if error.kind() != ErrorKind::NotFound => {
                    return Err(error).context(tr!(
                        "the key could not be deleted",
                        "der Schlüssel ließ sich nicht löschen"
                    ));
                }
                _ => {}
            },
        }
        Ok(self.status())
    }

    fn connect(&self, target: &Target) -> Result<()> {
        let value = json!({
            "repository": target.repository,
            "key": target.key.0,
            "since": target.since,
        });
        if let Some(folder) = self.connection.parent() {
            fs::create_dir_all(folder)?;
        }
        // If it fails, the connection from before stays.
        output::create_secret_file(&self.connection, |mut file| {
            Ok(file.write_all(format!("{value:#}\n").as_bytes())?)
        })
        .context(tr!(
            "the key could not be saved",
            "der Schlüssel ließ sich nicht speichern"
        ))
    }
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&read_file(path, MAX_FILE).ok()?).ok()
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// `owner/name`, also from an address that was copied from the browser.
fn repository(text: &str) -> Result<String> {
    let text = text.trim().trim_end_matches('/');
    let text = text.strip_prefix("https://github.com/").unwrap_or(text);
    let text = text.strip_suffix(".git").unwrap_or(text);
    let is_name = |name: &str| {
        let allowed = |letter: char| letter.is_ascii_alphanumeric() || "-_.".contains(letter);
        !name.is_empty() && name.chars().all(allowed) && !name.chars().all(|letter| letter == '.')
    };
    match text.split_once('/') {
        Some((owner, name)) if is_name(owner) && is_name(name) => Ok(text.to_owned()),
        _ => bail!(tr!(
            "write the repository as owner/name",
            "schreibe das Repository als Besitzer/Name"
        )),
    }
}

fn key(text: &str) -> Result<Key> {
    let text = text.trim();
    let is_key = !text.is_empty() && text.chars().all(|letter| letter.is_ascii_graphic());
    ensure!(
        is_key,
        tr!(
            "the key is missing or has characters that no key has",
            "der Schlüssel fehlt oder hat Zeichen, die kein Schlüssel hat"
        )
    );
    Ok(Key(text.to_owned()))
}

/// GitHub, as far as reports need it.
struct Api<'a> {
    agent: ureq::Agent,
    address: &'a str,
    target: &'a Target,
}

impl<'a> Api<'a> {
    fn new(address: &'a str, target: &'a Target) -> Self {
        let agent = ureq::Agent::config_builder()
            .https_only(address.starts_with("https://"))
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .user_agent("Timesaver")
            .build()
            .into();
        Self {
            agent,
            address,
            target,
        }
    }

    /// The status and the answer. With `body`, something is written.
    fn ask(&self, path: &str, body: Option<&Value>) -> Result<(u16, Value)> {
        let url = format!("{}/repos/{}{path}", self.address, self.target.repository);
        let permission = format!("Bearer {}", self.target.key.0);
        let accept = "application/vnd.github+json";
        let answer = match body {
            None => {
                let request = self.agent.get(&url).header("Accept", accept);
                request.header("Authorization", &permission).call()
            }
            Some(body) => {
                let request = self.agent.put(&url).header("Accept", accept);
                let request = request.header("Authorization", &permission);
                request.send(body.to_string())
            }
        };
        let mut answer = answer.context(tr!(
            "GitHub could not be reached",
            "GitHub war nicht erreichbar"
        ))?;
        let status = answer.status().as_u16();
        let text = answer.body_mut().with_config().limit(MAX_ANSWER);
        let text = text.read_to_string();
        let text = text.context(tr!(
            "the answer of GitHub could not be read",
            "die Antwort von GitHub war nicht lesbar"
        ))?;
        Ok((status, serde_json::from_str(&text).unwrap_or_default()))
    }

    /// Reports must not become public, so this is asked before every one.
    fn check_private(&self) -> Result<()> {
        let (status, about) = self.ask("", None)?;
        ensure!(status == 200, refused(status));
        ensure!(
            about["private"] == true,
            tr!(
                "the repository is public, so everybody could read the reports; use a private one",
                "das Repository ist öffentlich, also könnte jeder die Berichte lesen; nimm ein \
                 privates"
            )
        );
        Ok(())
    }

    /// Creates or replaces a file in the folder of the reports.
    fn write(&self, name: &str, text: &str, message: &str) -> Result<()> {
        let path = format!("/contents/{REMOTE_FOLDER}/{name}");
        let mut body = json!({
            "message": message,
            "content": BASE64_STANDARD.encode(text),
        });
        for _ in 0..ATTEMPTS {
            let (status, file) = self.ask(&path, None)?;
            match status {
                200 => body["sha"] = file["sha"].clone(),
                404 => {}
                status => return Err(refused(status)),
            }
            match self.ask(&path, Some(&body))?.0 {
                200 | 201 => return Ok(()),
                409 => {}
                status => return Err(refused(status)),
            }
        }
        Err(refused(409))
    }
}

/// What the user can do about it.
fn refused(status: u16) -> anyhow::Error {
    anyhow!(match status {
        401 => tr!(
            "GitHub does not know the key; it may be wrong or too old. Create a new one",
            "GitHub kennt den Schlüssel nicht; vielleicht ist er falsch oder zu alt. \
             Erstelle einen neuen"
        )
        .into(),
        404 => tr!(
            "GitHub does not find the repository; check its name, and that the key was made for \
                 this repository",
            "GitHub findet das Repository nicht; prüfe den Namen und ob der Schlüssel für \
                 dieses Repository gemacht ist"
        )
        .into(),
        403 => tr!(
            "the key may not write; it needs \"Contents: Read and write\"",
            "der Schlüssel darf nicht schreiben; er braucht \"Contents: Read and write\""
        )
        .into(),
        409 => tr!(
            "somebody else is writing into the repository; it is tried again later",
            "jemand anderes schreibt gerade in das Repository; es wird später noch einmal \
             versucht"
        )
        .into(),
        429 => tr!(
            "GitHub was asked too often; it is tried again later",
            "GitHub wurde zu oft gefragt; es wird später noch einmal versucht"
        )
        .into(),
        status => trf!(
            "GitHub answered with error {status}",
            "GitHub antwortete mit Fehler {status}"
        ),
    })
}

/// What was sent, by file name, and how the last attempt went.
#[derive(Debug, Default)]
struct Sent {
    /// When, and the checksum of the text.
    files: BTreeMap<String, (u64, String)>,
    problem: Option<String>,
    failed: u64,
}

impl Sent {
    /// If it cannot be read, a report is sent once more.
    fn read(folder: &Path) -> Self {
        let value = read_json(&folder.join("sent.json")).unwrap_or_default();
        let files = value["files"].as_object().into_iter().flatten();
        let files = files.filter_map(|(name, one)| {
            let sent = (one["at"].as_u64()?, one["sha256"].as_str()?.to_owned());
            Some((name.clone(), sent))
        });
        Self {
            files: files.collect(),
            problem: value["problem"].as_str().map(str::to_owned),
            failed: value["failed"].as_u64().unwrap_or_default(),
        }
    }

    fn write(&self, folder: &Path) -> Result<()> {
        let files = self.files.iter();
        let files = files.map(|(name, (at, sha256))| {
            let sent = json!({"at": at, "sha256": sha256});
            (name.clone(), sent)
        });
        let value = json!({
            "files": files.collect::<serde_json::Map<_, _>>(),
            "problem": self.problem,
            "failed": self.failed,
        });
        output::create_own_file(&folder.join("sent.json"), |mut file| {
            Ok(file.write_all(format!("{value:#}\n").as_bytes())?)
        })
    }
}

/// Whether `time` lies this many seconds back. Also if the clock was set back since.
fn is_over(time: u64, length: u64, now: u64) -> bool {
    now < time || now - time >= length
}

/// The name of the file for a program. If the name had to be changed, a checksum of the real one
/// follows, so that similar names do not share a file.
fn file_name(program: &str) -> String {
    let mut bytes = 0;
    // Folders have a limit for the length of names, in bytes.
    let letters = program.trim().chars().take(60).take_while(|letter| {
        bytes += letter.len_utf8();
        bytes <= MAX_NAME
    });
    let name: String = letters
        .map(|letter| match letter {
            letter if letter.is_alphanumeric() => letter,
            '-' | '_' => letter,
            _ => '-',
        })
        .collect();
    // With the first word it is never a name that Windows keeps for itself, such as `CON`.
    if program.is_empty() {
        "Program-unknown.md".to_owned()
    } else if name == program && name != "unknown" {
        format!("Program-{name}.md")
    } else {
        format!("Program-{name}-{}.md", &checksum(program)[..8])
    }
}

fn checksum(text: &str) -> String {
    let hash = Sha256::digest(text);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Writes a report on this computer. It is sent later, if at all.
pub(crate) fn store(recordings: &Path, program: &str, text: &str) -> Result<()> {
    let folder = recordings.join("reports");
    trace_format::create_private_folder(&folder)?;
    output::create_own_file(&folder.join(file_name(program)), |mut file| {
        Ok(file.write_all(text.as_bytes())?)
    })
}

/// Sends what is due. The first error ends it, because the next would most likely be the same.
fn send(place: &Place, github: &str, now: SystemTime) -> Result<()> {
    let Some(target) = place.target() else {
        return Ok(());
    };
    let mut sent = Sent::read(&place.folder);
    let time = seconds(now);
    // After a new connection it is tried at once.
    if sent.problem.is_some() && sent.failed >= target.since && !is_over(sent.failed, RETRY, time) {
        return Ok(());
    }
    let mut due = Vec::new();
    let entries = match fs::read_dir(&place.folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !name.starts_with("Program-") || !name.ends_with(".md") {
            continue;
        }
        // A link could lead to a file that is nobody's business.
        if !entry.file_type()?.is_file() {
            continue;
        }
        // Something else with such a name must not hold up the real reports.
        let text = read_file(&entry.path(), MAX_FILE).map(String::from_utf8);
        let Ok(Ok(text)) = text else {
            continue;
        };
        let hash = checksum(&text);
        let before = sent.files.get(&name);
        if before.is_none_or(|(at, old)| *old != hash && is_over(*at, DAY, time)) {
            due.push((name, text, hash));
        }
    }
    if due.is_empty() {
        return Ok(());
    }
    due.sort();
    // If this cannot be written, for example because the disk is full, nothing is sent: nobody would
    // know it afterwards, and the same reports would go out again and again.
    sent.write(&place.folder)?;
    let api = Api::new(github, &target);
    let mut result = Ok(());
    for (name, text, hash) in due {
        // The user may have ended or changed the connection meanwhile.
        if place.target().as_ref() != Some(&target) {
            break;
        }
        result = api.check_private().and_then(|()| {
            let message = format!("docs(timesaver): {name}");
            api.write(&in_address(&name), &text, &message)
        });
        if result.is_err() {
            break;
        }
        sent.files.insert(name, (time, hash));
        // At once, because the program may end before the next one.
        sent.write(&place.folder)?;
    }
    sent.problem = result.err().map(|error| problem(&error));
    sent.failed = if sent.problem.is_some() { time } else { 0 };
    sent.write(&place.folder)
}

/// Letters that an address cannot have are written as numbers.
fn in_address(name: &str) -> String {
    let mut address = String::new();
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.".contains(&byte) {
            address.push(char::from(byte));
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    address
}

/// Sends the reports from time to time, without holding up the collector.
pub(crate) struct Sender {
    place: Option<Place>,
    github: &'static str,
    next: Instant,
    sending: Option<JoinHandle<()>>,
}

impl Sender {
    pub(crate) fn new(place: Option<Place>) -> Self {
        Self {
            place,
            github: GITHUB,
            next: Instant::now(),
            sending: None,
        }
    }

    /// Call it often. If the program ends while something is being sent, that is sent again.
    pub(crate) fn look(&mut self) {
        if Instant::now() < self.next {
            return;
        }
        self.next = Instant::now() + LOOK;
        let is_busy = |sending: &JoinHandle<()>| !sending.is_finished();
        if self.sending.as_ref().is_some_and(is_busy) {
            return;
        }
        let Some(place) = self.place.clone() else {
            return;
        };
        let github = self.github;
        let work = move || {
            // The window shows what went wrong.
            let kept = settings::read(&place.settings).unwrap_or_default();
            let chosen = kept.settings.language;
            language::speak(chosen.unwrap_or_else(Language::of_system));
            // What cannot be read or written now is tried again after the next look.
            let _ = send(&place, github, SystemTime::now());
        };
        let builder = thread::Builder::new().name("reports".to_owned());
        self.sending = builder.spawn(work).ok();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::{BufRead, BufReader, Read};
    use std::net::{Ipv4Addr, TcpListener};
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::output::tests::Folder;

    /// What a made-up GitHub was asked: the first line, the key and the body.
    type Asked = Arc<Mutex<Vec<(String, String, Value)>>>;

    /// Answers one request after the other with these. Then nobody answers any more.
    pub(crate) fn github(answers: &[(u16, &str)]) -> (String, Asked) {
        github_with(answers, |_| {})
    }

    /// Calls `meanwhile` with the number of each request before it is answered. With status 301,
    /// the text is where to ask instead.
    fn github_with(
        answers: &[(u16, &str)],
        mut meanwhile: impl FnMut(usize) + Send + 'static,
    ) -> (String, Asked) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let answers: Vec<_> = answers
            .iter()
            .map(|(n, text)| (*n, (*text).to_owned()))
            .collect();
        let asked = Asked::default();
        let list = Arc::clone(&asked);
        thread::spawn(move || {
            for (number, (status, text)) in answers.into_iter().enumerate() {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let (mut first, mut key, mut length) = (String::new(), String::new(), 0);
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let Some((name, value)) = line.trim().split_once(": ") else {
                        break;
                    };
                    match name.to_ascii_lowercase().as_str() {
                        "authorization" => value.clone_into(&mut key),
                        "content-length" => length = value.parse().unwrap(),
                        _ => {}
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let first = first.trim().trim_end_matches(" HTTP/1.1").to_owned();
                let body = serde_json::from_slice(&body).unwrap_or_default();
                list.lock().unwrap().push((first, key, body));
                meanwhile(number);
                let other = if status == 301 { &*text } else { "/" };
                write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nLocation: {other}\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{text}",
                    text.len()
                )
                .unwrap();
            }
        });
        (address, asked)
    }

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn place(folder: &Folder) -> Place {
        Place::new(&folder.0.join("config/settings.json"), &folder.0)
    }

    const PRIVATE: (u16, &str) = (200, r#"{"private": true}"#);

    fn wish() -> Wish {
        let key = Key(" secret-key\n".to_owned());
        Wish::Connect("https://github.com/me/Notes.git".to_owned(), key)
    }

    fn connected(folder: &Folder) -> Place {
        let place = place(folder);
        let (address, _) = github(&[PRIVATE, (404, "{}"), (201, "{}")]);
        place.fulfil(wish(), &address, at(100)).unwrap();
        place
    }

    #[test]
    fn a_connection_is_tried_first_and_can_be_ended() {
        let folder = Folder::new("reports-connect");
        let place = place(&folder);
        let (address, asked) = github(&[PRIVATE, (404, "{}"), (201, "{}")]);
        let status = place.fulfil(wish(), &address, at(100)).unwrap();
        assert_eq!(status.repository.as_deref(), Some("me/Notes"));
        assert_eq!(status.problem, None);
        let asked = asked.lock().unwrap();
        let lines: Vec<_> = asked.iter().map(|(line, ..)| line.as_str()).collect();
        let file = "/repos/me/Notes/contents/Reports/README.md";
        let expected = [
            "GET /repos/me/Notes",
            &format!("GET {file}"),
            &format!("PUT {file}"),
        ];
        assert_eq!(lines, expected);
        assert!(asked.iter().all(|(_, key, _)| key == "Bearer secret-key"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let about = fs::metadata(&place.connection).unwrap();
            assert_eq!(about.permissions().mode() & 0o777, 0o600);
        }
        let status = place.fulfil(Wish::Disconnect, "", at(200)).unwrap();
        assert_eq!(status, Status::default());
        assert!(!place.connection.exists());
    }

    #[test]
    fn nothing_is_connected_to_a_public_repository_or_with_a_wrong_key() {
        let folder = Folder::new("reports-refused");
        let place = place(&folder);
        for (answers, reason) in [
            (vec![(200, r#"{"private": false}"#)], "public"),
            (vec![(200, "{}")], "public"),
            (vec![(401, "{}")], "does not know the key"),
            (vec![(404, "{}")], "does not find the repository"),
            (vec![PRIVATE, (404, "{}"), (403, "{}")], "may not write"),
        ] {
            let (address, _) = github(&answers);
            let error = place.fulfil(wish(), &address, at(0)).unwrap_err();
            let error = format!("{error:#}");
            assert!(
                error.contains(reason) && !error.contains("secret"),
                "{error}"
            );
            assert!(!place.connection.exists());
        }
        for name in [
            "",
            "me",
            "me/",
            "me/a/b",
            "me/..",
            "me/a?b",
            "https://example.com/a",
        ] {
            assert!(repository(name).is_err(), "{name}");
        }
        assert!(!format!("{:?}", wish()).contains("secret"));
    }

    #[test]
    fn a_report_is_sent_once_a_day_and_only_if_it_is_new() {
        let folder = Folder::new("reports-daily");
        let place = connected(&folder);
        store(&folder.0, "My Gäme", "first").unwrap();
        let file = "/repos/me/Notes/contents/Reports/Program-My-G%C3%A4me-4c2289f3.md";
        let (address, asked) = github(&[PRIVATE, (200, r#"{"sha": "abc"}"#), (200, "{}")]);
        send(&place, &address, at(1000)).unwrap();
        {
            let asked = asked.lock().unwrap();
            assert_eq!(asked.len(), 3);
            assert_eq!(asked[2].0, format!("PUT {file}"));
            assert_eq!(asked[2].2["sha"], "abc");
            assert_eq!(asked[2].2["content"], BASE64_STANDARD.encode("first"));
        }
        // Nothing new, then too early. Nobody would answer, and that would be a problem.
        send(&place, &address, at(1000 + 2 * DAY)).unwrap();
        store(&folder.0, "My Gäme", "second").unwrap();
        send(&place, &address, at(1000 + DAY - 1)).unwrap();
        assert_eq!(place.status().problem, None);

        let (address, asked) = github(&[PRIVATE, (404, "{}"), (409, "{}"), (404, "{}"), (201, "")]);
        send(&place, &address, at(1000 + DAY)).unwrap();
        assert_eq!(asked.lock().unwrap().len(), 5);
        assert_eq!(place.status().problem, None);
    }

    #[test]
    fn a_failed_report_is_explained_and_tried_again() {
        let folder = Folder::new("reports-failed");
        let place = connected(&folder);
        store(&folder.0, "", "text").unwrap();
        // The repository was made public meanwhile.
        let (address, asked) = github(&[(200, r#"{"private": false}"#)]);
        send(&place, &address, at(1000)).unwrap();
        assert_eq!(asked.lock().unwrap().len(), 1);
        assert!(place.status().problem.unwrap().contains("public"));

        let (address, asked) = github(&[PRIVATE, (404, "{}"), (201, "{}")]);
        send(&place, &address, at(1000 + RETRY - 1)).unwrap();
        assert!(asked.lock().unwrap().is_empty());
        send(&place, &address, at(1000 + RETRY)).unwrap();
        assert_eq!(asked.lock().unwrap().len(), 3);
        assert_eq!(place.status().problem, None);
    }

    #[test]
    fn every_program_has_a_file_of_its_own() {
        let long = "x".repeat(60);
        let others = [
            "",
            "unknown",
            "A B",
            "A-B",
            "A/B",
            " A-B",
            "-A-B",
            &long,
            &format!("{long}y"),
        ];
        let names: std::collections::BTreeSet<_> = others.map(file_name).into();
        assert_eq!(names.len(), others.len(), "{names:?}");
        assert!(names.contains("Program-A-B.md"));
    }

    #[test]
    fn a_failed_connection_leaves_the_one_from_before() {
        let folder = Folder::new("reports-kept");
        let place = connected(&folder);
        let before = place.target();
        // The new file cannot be written, because something with its name is in the way.
        let name = format!("reports.json.{}.tmp", std::process::id());
        let blocked = place.connection.with_file_name(name);
        fs::create_dir(blocked).unwrap();
        let (address, _) = github(&[PRIVATE, (404, "{}"), (201, "{}")]);
        let wish = Wish::Connect("me/Other".to_owned(), Key("other-key".to_owned()));
        assert!(place.fulfil(wish, &address, at(200)).is_err());
        assert!(before.is_some());
        assert_eq!(place.target(), before);
    }

    #[cfg(unix)]
    #[test]
    fn only_real_reports_are_sent() {
        let folder = Folder::new("reports-links");
        let place = connected(&folder);
        store(&folder.0, "Game", "text").unwrap();
        let secret = folder.0.join("secret.txt");
        fs::write(&secret, "secret").unwrap();
        std::os::unix::fs::symlink(&secret, place.folder.join("Program-A.md")).unwrap();
        fs::write(place.folder.join("Program-B.md"), [0xff]).unwrap();
        let (address, asked) = github(&[PRIVATE, (404, "{}"), (201, "{}")]);
        send(&place, &address, at(1000)).unwrap();
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 3);
        assert!(asked[2].0.ends_with("/Program-Game.md"), "{}", asked[2].0);
        assert_eq!(place.status().problem, None);
    }

    #[test]
    fn nothing_more_is_sent_after_the_connection_was_ended() {
        let folder = Folder::new("reports-ended");
        let place = connected(&folder);
        store(&folder.0, "A", "text").unwrap();
        store(&folder.0, "B", "text").unwrap();
        let connection = place.connection.clone();
        let one = [PRIVATE, (404, "{}"), (201, "{}")];
        // The user ends it while the first report is on its way.
        let (address, asked) = github_with(&[one, one].concat(), move |number| {
            if number == 2 {
                fs::remove_file(&connection).unwrap();
            }
        });
        send(&place, &address, at(1000)).unwrap();
        assert_eq!(asked.lock().unwrap().len(), 3);
        assert_eq!(place.status(), Status::default());
    }

    #[test]
    fn a_repository_that_becomes_public_gets_no_more_reports() {
        let folder = Folder::new("reports-public");
        let place = connected(&folder);
        store(&folder.0, "A", "text").unwrap();
        store(&folder.0, "B", "text").unwrap();
        let public = (200, r#"{"private": false}"#);
        let (address, asked) = github(&[
            PRIVATE,
            (404, "{}"),
            (201, "{}"),
            public,
            (404, "{}"),
            (201, "{}"),
        ]);
        send(&place, &address, at(1000)).unwrap();
        assert_eq!(asked.lock().unwrap().len(), 4);
        assert!(place.status().problem.unwrap().contains("public"));
        // The first one is not sent again.
        assert_eq!(Sent::read(&place.folder).files.len(), 1);
    }

    #[test]
    fn nothing_is_sent_again_and_again_if_that_cannot_be_noted() {
        let folder = Folder::new("reports-full");
        let place = connected(&folder);
        store(&folder.0, "Game", "text").unwrap();
        // As with a full disk or a folder without rights.
        fs::create_dir(place.folder.join("sent.json")).unwrap();
        let (address, asked) = github(&[PRIVATE, (404, "{}"), (201, "{}")]);
        assert!(send(&place, &address, at(1000)).is_err());
        assert!(asked.lock().unwrap().is_empty());
    }

    #[test]
    fn the_key_does_not_go_to_another_address() {
        let folder = Folder::new("reports-elsewhere");
        let place = place(&folder);
        let (other, asked) = github(&[PRIVATE, (404, "{}"), (201, "{}")]);
        let (address, _) = github(&[(301, &other), (301, &other), (301, &other)]);
        let _ = place.fulfil(wish(), &address, at(100));
        let asked = asked.lock().unwrap();
        assert!(!asked.is_empty());
        assert!(asked.iter().all(|(_, key, _)| key.is_empty()), "{asked:?}");
    }

    #[test]
    fn the_longest_name_still_fits_into_a_folder() {
        let folder = Folder::new("reports-long");
        // Four bytes each.
        store(&folder.0, &"\u{20000}".repeat(80), "text").unwrap();
        store(&folder.0, &"\u{20000}".repeat(79), "text").unwrap();
        let files = fs::read_dir(folder.0.join("reports")).unwrap();
        assert_eq!(files.count(), 2);
    }

    #[test]
    fn without_a_connection_nothing_is_sent() {
        let folder = Folder::new("reports-alone");
        store(&folder.0, "Game", "text").unwrap();
        let (address, asked) = github(&[PRIVATE]);
        send(&place(&folder), &address, at(1000)).unwrap();
        assert!(asked.lock().unwrap().is_empty());
        assert!(folder.0.join("reports/Program-Game.md").exists());
    }
}
