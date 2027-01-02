//! Installs a downloaded update. A running program cannot be replaced, so a script waits until it
//! has ended, installs, and starts the program again.

use std::fs;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, ensure};

use crate::input::read_file;
use crate::language::{tr, trf};
use crate::output;
use crate::signals::Signals;

use super::{Installation, Kind, Package};

/// The script leaves this file behind if installing failed, on Windows with the reason inside.
const FAILED: &str = "failed";
const MAX_REASON: u64 = 64 * 1024;
/// Files of an update that is still waiting for the password are younger than this.
const OLD: Duration = Duration::from_secs(24 * 60 * 60);
/// On Windows, how long other windows of the program have to close.
const OTHERS_SECONDS: u32 = 15;

impl Installation {
    /// The folder for downloads. Creates it, for this user only.
    pub(super) fn private_work_folder(&self) -> Result<&Path> {
        let folder = self.work.as_deref().context(tr!(
            "there is no folder for downloads, because HOME is not set",
            "es gibt keinen Ordner zum Laden, weil HOME nicht gesetzt ist"
        ))?;
        let create = || {
            fs::create_dir_all(folder)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
            }
            std::io::Result::Ok(())
        };
        create().with_context(|| {
            trf!(
                "{} cannot be used",
                "{} lässt sich nicht benutzen",
                folder.display()
            )
        })?;
        Ok(folder)
    }

    /// Deletes what earlier updates left behind. Returns the reason if the last one failed, which
    /// can be empty.
    pub(crate) fn tidy_up(&self) -> Option<String> {
        self.tidy_up_at(SystemTime::now())
    }

    pub(super) fn tidy_up_at(&self, now: SystemTime) -> Option<String> {
        // A copy without a number does not update itself. It must not touch the files of one that
        // does.
        let (Some(work), Some(current)) = (&self.work, self.build) else {
            return None;
        };
        let failed = work.join(FAILED);
        let reason = match read_file(&failed, MAX_REASON) {
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            // Without the reason it still failed.
            reason => Some(reason.unwrap_or_default()),
        };
        // If it cannot be deleted, the message comes again.
        let _ = fs::remove_file(&failed);
        for entry in fs::read_dir(work).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let build = name.to_str().and_then(|name| name.strip_prefix("build-"));
            let installed = build
                .and_then(|build| build.parse::<u64>().ok())
                .is_some_and(|build| build <= current);
            let age = entry.metadata().and_then(|data| data.modified());
            let old = age.is_ok_and(|age| now.duration_since(age).is_ok_and(|age| age > OLD));
            if installed || old {
                // What cannot be deleted now is deleted at the next start.
                let path = entry.path();
                let _ = fs::remove_dir_all(&path).or_else(|_| fs::remove_file(&path));
            }
        }
        reason.map(|reason| String::from_utf8_lossy(&reason).trim().to_owned())
    }

    /// Starts the script that installs `package` after this program has ended.
    pub(crate) fn install(&self, package: &Package) -> Result<()> {
        // Another window tidies up old downloads.
        ensure!(
            package.file.exists(),
            tr!(
                "the downloaded file is gone; download it again",
                "die geladene Datei ist weg; lade sie noch einmal"
            )
        );
        // The measuring in the background would keep the old program in use.
        let signals = Signals::of_user().filter(Signals::has_collector);
        let mut command = self.command(package, std::process::id(), signals.is_some())?;
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // The script goes on when this program and its terminal are gone.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
        }
        if let Some(signals) = &signals {
            // If it does not end, the script says why nothing was installed.
            let _ = signals.stop_collector();
        }
        let started = command.spawn();
        if started.is_err() && signals.is_some() {
            // The first error is the interesting one.
            let _ = Command::new(&self.program).arg("--collect").spawn();
        }
        started.context(tr!(
            "the installation could not be started",
            "die Installation ließ sich nicht starten"
        ))?;
        Ok(())
    }

    /// Writes the script. The command runs it. Afterwards the program starts, and also the
    /// measuring in the background if it was `collecting`.
    pub(super) fn command(
        &self,
        package: &Package,
        process: u32,
        collecting: bool,
    ) -> Result<Command> {
        let work = self.private_work_folder()?;
        let paths = Paths {
            file: text(&package.file)?,
            work: text(work)?,
            failed: text(&work.join(FAILED))?,
            program: text(&self.program)?,
            collecting,
            folder: text(self.program.parent().unwrap_or(Path::new("")))?,
        };
        let script = script(package.kind, &paths, process);
        let (path, mut command) = match package.kind {
            Kind::Portable | Kind::Setup => (work.join("install.ps1"), powershell()),
            Kind::Deb | Kind::Rpm => (work.join("install.sh"), Command::new("/bin/sh")),
        };
        let written =
            output::create_own_file(&path, |mut file| Ok(file.write_all(script.as_bytes())?));
        written.context(tr!(
            "the installation could not be prepared",
            "die Installation ließ sich nicht vorbereiten"
        ))?;
        command.arg(path).current_dir(work);
        Ok(command)
    }
}

/// Where the parts of an update are. All texts, because they become part of a script.
struct Paths {
    file: String,
    work: String,
    failed: String,
    program: String,
    collecting: bool,
    /// Where the program is installed.
    folder: String,
}

fn text(path: &Path) -> Result<String> {
    let text = path.to_str();
    let text = text.with_context(|| {
        trf!(
            "the name of {} is unusual",
            "der Name von {} ist ungewöhnlich",
            path.display()
        )
    })?;
    Ok(text.to_owned())
}

/// The full path, so that nothing in the current folder can take its place.
pub(super) fn powershell() -> Command {
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let program = PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let mut command = Command::new(program);
    command.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]);
    command
}

fn script(kind: Kind, paths: &Paths, process: u32) -> String {
    match kind {
        // Waits for a system update that is running, and does not bring back recommended packages
        // that the user has removed.
        Kind::Deb => linux(
            "apt-get -o DPkg::Lock::Timeout=300 install -y --no-install-recommends",
            paths,
            process,
        ),
        Kind::Rpm => linux("dnf install -y", paths, process),
        Kind::Portable => {
            let files = Path::new(&paths.work).join("files");
            let [file, files, folder] =
                [&paths.file, &*files.to_string_lossy(), &paths.folder].map(quote_powershell);
            // robocopy waits for files that are still in use. From 8 on its result means failure.
            let install = format!(
                "  if (Test-Path -LiteralPath {files}) {{ Remove-Item -LiteralPath {files} -Recurse -Force }}\r\n  \
                   Add-Type -AssemblyName System.IO.Compression.FileSystem\r\n  \
                   [IO.Compression.ZipFile]::ExtractToDirectory({file}, {files})\r\n  \
                   robocopy {files} {folder} /E /R:15 /W:1 /NFL /NDL /NJH /NJS | Out-Null\r\n  \
                   if ($LASTEXITCODE -ge 8) {{ throw \"robocopy: $LASTEXITCODE\" }}\r\n  \
                   Remove-Item -LiteralPath {files} -Recurse -Force\r\n"
            );
            windows(&install, paths, process)
        }
        Kind::Setup => {
            let file = quote_powershell(&paths.file);
            // Shows only its progress, and does not bring back a deleted icon on the desktop.
            let install = format!(
                "  $setup = Start-Process -FilePath {file} -ArgumentList '/P', '/NS' -Wait -PassThru\r\n  \
                   if ($setup.ExitCode -ne 0) {{ throw \"setup: $($setup.ExitCode)\" }}\r\n"
            );
            windows(&install, paths, process)
        }
    }
}

fn linux(install: &str, paths: &Paths, process: u32) -> String {
    let [file, failed, program] =
        [&paths.file, &paths.failed, &paths.program].map(|path| quote_shell(path));
    let collect = if paths.collecting {
        format!("{program} --collect &\n")
    } else {
        String::new()
    };
    // pkexec shows the password window of the system.
    format!(
        "#!/bin/sh\n\
         while kill -0 {process} 2>/dev/null; do sleep 0.2; done\n\
         pkexec {install} {file} || : > {failed}\n\
         {collect}{program} &\n"
    )
}

fn windows(install: &str, paths: &Paths, process: u32) -> String {
    let [failed, program] = [&paths.failed, &paths.program].map(|path| quote_powershell(path));
    let collect = if paths.collecting {
        format!("Start-Process -FilePath {program} -ArgumentList '--collect'\r\n")
    } else {
        String::new()
    };
    // Windows PowerShell takes a file without the mark at the beginning for an old encoding, and
    // would not find folders like "Jürgen".
    // The setup would end other windows without asking, and files in use cannot be replaced. So
    // nothing is installed while another Timesaver is open.
    format!(
        "\u{feff}$ErrorActionPreference = 'Stop'\r\n\
         $ProgressPreference = 'SilentlyContinue'\r\n\
         Wait-Process -Id {process} -ErrorAction SilentlyContinue\r\n\
         try {{\r\n  \
           $others = Get-Process -Name timesaver, trace-app -ErrorAction SilentlyContinue\r\n  \
           if ($others) {{ $others | Wait-Process -Timeout {OTHERS_SECONDS} }}\r\n\
         {install}}} catch {{\r\n  \
           [IO.File]::WriteAllText({failed}, \"$_\")\r\n\
         }}\r\n\
         {collect}Start-Process -FilePath {program}\r\n"
    )
}

fn quote_shell(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// PowerShell takes typographic quotation marks for normal ones.
fn quote_powershell(text: &str) -> String {
    let mut quoted = String::from("'");
    for letter in text.chars() {
        if matches!(letter, '\'' | '‘' | '’' | '‚' | '‛') {
            quoted.push(letter);
        }
        quoted.push(letter);
    }
    quoted + "'"
}
