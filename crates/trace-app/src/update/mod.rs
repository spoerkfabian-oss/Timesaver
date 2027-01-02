//! The program updates itself. Every push to `main` publishes a release `build-<n>` on GitHub with
//! one file per kind of installation. The program compares its own number with the newest release,
//! downloads the file for this copy, and a small script installs it once the program has ended.

mod download;
mod install;
mod steps;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::language::{tr, trf};

pub(crate) use download::Progress;
pub(crate) use steps::{Step, UpdateAction, UpdateEffect, Updates};

/// The build number, which only builds of the "Installers" workflow have.
pub(crate) const BUILD: Option<&str> = option_env!("TIMESAVER_BUILD");

/// Where the newest release is described. The trial in a container (see `packaging/README.md`)
/// compiles in another address.
const NEWEST: &str = match option_env!("TIMESAVER_UPDATE_URL") {
    Some(url) => url,
    None => "https://api.github.com/repos/spoerkfabian-oss/Timesaver/releases/latest",
};

/// Where the Linux packages install the program.
const LINUX_FOLDER: &str = "/opt/timesaver";
/// dpkg has this file while the `.deb` is installed.
const DEB_LIST: &str = "/var/lib/dpkg/info/timesaver.list";
/// openSUSE has rpm packages too, but not this program, and its packages have other names.
const DNF: &str = "/usr/bin/dnf";

/// How this copy was installed, if it can update itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Windows, an unpacked folder.
    Portable,
    /// Windows, with an uninstaller.
    Setup,
    /// Debian, Ubuntu, Zorin, Mint.
    Deb,
    /// Fedora.
    Rpm,
}

impl Kind {
    /// The file of a release for this kind. The Creative Hub knows these names too.
    fn file_name(self) -> &'static str {
        match self {
            Self::Portable => "Timesaver-portable.zip",
            Self::Setup => "Timesaver-setup.exe",
            Self::Deb => "Timesaver-linux-amd64.deb",
            Self::Rpm => "Timesaver-linux-x86_64.rpm",
        }
    }

    /// What happens when the user installs the update.
    pub(crate) fn announcement(self) -> &'static str {
        match self {
            Self::Portable | Self::Setup => {
                tr!(
                    "Timesaver closes, installs the update and starts again.",
                    "Timesaver schließt sich, installiert das Update und startet neu."
                )
            }
            Self::Deb | Self::Rpm => {
                tr!(
                    "Timesaver closes and asks for your password. Installing takes about a minute, \
                     then Timesaver starts again.",
                    "Timesaver schließt sich und fragt nach deinem Passwort. Das Installieren dauert \
                     etwa eine Minute, dann startet Timesaver neu."
                )
            }
        }
    }

    fn on_windows(folder: &Path) -> Self {
        if folder.join("uninstall.exe").exists() {
            Self::Setup
        } else {
            Self::Portable
        }
    }

    fn on_linux(folder: &Path, deb: bool, dnf: bool) -> Option<Self> {
        if folder != Path::new(LINUX_FOLDER) {
            None
        } else if deb {
            Some(Self::Deb)
        } else {
            dnf.then_some(Self::Rpm)
        }
    }
}

/// Facts about the running copy.
#[derive(Clone, Debug)]
pub(crate) struct Installation {
    build: Option<u64>,
    kind: Option<Kind>,
    /// The program that is started after the update.
    program: PathBuf,
    /// Where downloads go. Only the user may write there, because the file is installed with
    /// administrator rights.
    work: Option<PathBuf>,
    newest: String,
}

impl Installation {
    pub(crate) fn detect() -> Self {
        let folder = std::env::current_exe()
            .ok()
            .and_then(|program| program.parent().map(Path::to_owned));
        let kind = folder.as_deref().and_then(|folder| {
            if cfg!(windows) {
                Some(Kind::on_windows(folder))
            } else {
                let exists = |path| Path::new(path).exists();
                Kind::on_linux(folder, exists(DEB_LIST), exists(DNF))
            }
        });
        let program = format!("timesaver{}", std::env::consts::EXE_SUFFIX);
        Self {
            build: BUILD.and_then(|build| build.parse().ok()),
            kind,
            program: folder.unwrap_or_default().join(program),
            work: work_folder(),
            newest: NEWEST.to_owned(),
        }
    }
}

fn work_folder() -> Option<PathBuf> {
    let cache = if cfg!(windows) {
        std::env::temp_dir()
    } else {
        // Never the shared /tmp.
        let folder = |name| std::env::var_os(name).map(PathBuf::from);
        folder("XDG_CACHE_HOME")
            .filter(|path| path.is_absolute())
            .or_else(|| Some(folder("HOME")?.join(".cache")))
            .filter(|path| path.is_absolute())?
    };
    Some(cache.join("timesaver-update"))
}

/// A newer build with a file for this copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Offer {
    pub(crate) build: u64,
    /// The build that runs now.
    pub(crate) current: u64,
    /// What has changed, in one line.
    pub(crate) notes: String,
    kind: Kind,
    url: String,
    size: u64,
    /// In lower case hexadecimal.
    sha256: String,
}

/// A downloaded and checked update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Package {
    pub(crate) kind: Kind,
    file: PathBuf,
}

const NOTES_LENGTH: usize = 100;
/// The files have about 10 MB. Something enormous would only fill the disk.
const MAX_SIZE: u64 = 1 << 30;

/// Compares the newest release with the running build. `Ok(None)` means that there is nothing new.
fn compare(json: &str, current: u64, kind: Kind) -> Result<Option<Offer>, String> {
    let unreadable = || {
        tr!(
            "the answer of GitHub could not be read",
            "die Antwort von GitHub war nicht lesbar"
        )
    };
    let release: Value = serde_json::from_str(json).map_err(|_| unreadable())?;
    let build = release["tag_name"]
        .as_str()
        .and_then(|tag| tag.strip_prefix("build-")?.parse().ok())
        .ok_or_else(unreadable)?;
    if build <= current {
        return Ok(None);
    }
    let mut assets = release["assets"].as_array().ok_or_else(unreadable)?.iter();
    let Some(asset) = assets.find(|asset| asset["name"] == kind.file_name()) else {
        return Err(trf!(
            "build {build} is out, but has no file for this system yet",
            "Build {build} ist da, hat aber noch keine Datei für dieses System"
        ));
    };
    let sha256 = asset["digest"]
        .as_str()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .ok_or_else(|| {
            trf!(
                "build {build} has no checksum, so it cannot be installed safely",
                "Build {build} hat keine Prüfsumme und lässt sich daher nicht sicher installieren"
            )
        })?;
    let notes = release["body"].as_str().unwrap_or_default();
    Ok(Some(Offer {
        build,
        current,
        notes: notes
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(NOTES_LENGTH)
            .collect(),
        kind,
        url: asset["browser_download_url"]
            .as_str()
            .ok_or_else(unreadable)?
            .to_owned(),
        size: asset["size"]
            .as_u64()
            .filter(|size| *size <= MAX_SIZE)
            .ok_or_else(unreadable)?,
        sha256: sha256.to_ascii_lowercase(),
    }))
}

#[cfg(test)]
mod release_tests {
    use super::*;

    fn release(build: u64, name: &str, digest: &str) -> String {
        format!(
            r#"{{"tag_name": "build-{build}", "body": "feat: faster\n\nMore", "assets": [
                {{"name": "other", "size": 1, "digest": null, "browser_download_url": "x"}},
                {{"name": "{name}", "size": 5, "digest": {digest},
                  "browser_download_url": "https://example.org/file"}}]}}"#
        )
    }

    #[test]
    fn a_newer_release_is_offered() {
        let json = release(12, "Timesaver-setup.exe", r#""sha256:ABcd""#);
        let offer = compare(&json, 11, Kind::Setup).unwrap().unwrap();
        assert_eq!((offer.build, offer.current, offer.size), (12, 11, 5));
        assert_eq!((&*offer.notes, &*offer.sha256), ("feat: faster", "abcd"));
        assert_eq!(offer.url, "https://example.org/file");
        for current in [12, 13] {
            assert_eq!(compare(&json, current, Kind::Setup), Ok(None));
        }
    }

    #[test]
    fn a_release_without_file_or_checksum_is_not_offered() {
        let json = release(12, "Timesaver-setup.exe", r#""sha256:ab""#);
        let error = compare(&json, 1, Kind::Deb).unwrap_err();
        assert!(error.contains("no file for this system"), "{error}");
        for digest in ["null", r#""md5:ab""#] {
            let json = release(12, "Timesaver-setup.exe", digest);
            let error = compare(&json, 1, Kind::Setup).unwrap_err();
            assert!(error.contains("no checksum"), "{error}");
        }
        for json in ["", "[]", r#"{"tag_name": "v1.0"}"#] {
            assert!(compare(json, 1, Kind::Setup).is_err(), "{json}");
        }
    }

    #[test]
    fn the_kind_of_installation_is_recognised() {
        let folder = std::env::temp_dir().join(format!("trace-app-kind-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(Kind::on_windows(&folder), Kind::Portable);
        std::fs::write(folder.join("uninstall.exe"), "").unwrap();
        assert_eq!(Kind::on_windows(&folder), Kind::Setup);
        std::fs::remove_dir_all(&folder).unwrap();

        let packaged = Path::new(LINUX_FOLDER);
        assert_eq!(Kind::on_linux(packaged, true, true), Some(Kind::Deb));
        assert_eq!(Kind::on_linux(packaged, false, true), Some(Kind::Rpm));
        assert_eq!(Kind::on_linux(packaged, false, false), None);
        assert_eq!(Kind::on_linux(&folder, true, true), None);
    }
}
