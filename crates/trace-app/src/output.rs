//! Creating files without ever leaving a half-written one behind.

use crate::language::{tr, trf};
use std::fs::{self, File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// Creates the file at `path` with the content that `write` gives it.
///
/// An existing file is an error unless `replace` is set. It is replaced only once the new content
/// is complete. If anything fails, everything is as it was before.
pub(crate) fn create_file(
    path: &Path,
    replace: bool,
    write: impl FnOnce(File) -> Result<()>,
) -> Result<()> {
    // Follow links, so that the file behind a link is replaced and not the link.
    let real_path = replace.then(|| fs::canonicalize(path).ok()).flatten();
    let target = real_path.as_deref().unwrap_or(path);
    create(path, target, replace, OpenOptions::new(), write)
}

/// Like [`create_file`] with `replace`, for files that only Timesaver writes. If there is a link, it
/// is replaced, and the file behind it stays as it is: nobody has chosen that one.
pub(crate) fn create_own_file(path: &Path, write: impl FnOnce(File) -> Result<()>) -> Result<()> {
    create(path, path, true, OpenOptions::new(), write)
}

/// Like [`create_file`] with `replace`, but nobody except the user can ever read the file.
pub(crate) fn create_secret_file(
    path: &Path,
    write: impl FnOnce(File) -> Result<()>,
) -> Result<()> {
    let options = OpenOptions::new();
    // On Windows the folder of the user has such rights already.
    #[cfg(unix)]
    let options = {
        let mut options = options;
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options
    };
    create(path, path, true, options, write)
}

/// `named` is what the user knows, `path` is what is written.
fn create(
    named: &Path,
    path: &Path,
    replace: bool,
    mut options: OpenOptions,
    write: impl FnOnce(File) -> Result<()>,
) -> Result<()> {
    let name = named.display();
    let existing = fs::symlink_metadata(path);
    if replace && existing.is_ok_and(|about| !about.is_file() && !about.is_symlink()) {
        bail!(trf!(
            "\"{name}\" is not a normal file; choose another name",
            "\"{name}\" ist keine normale Datei; wähle einen anderen Namen"
        ));
    }
    let target = if replace {
        temporary_name(path)
    } else {
        path.to_owned()
    };
    let file = match options.write(true).create_new(true).open(&target) {
        Err(error) if error.kind() == ErrorKind::AlreadyExists && !replace => {
            bail!("\"{name}\" already exists; choose another name or add --force to replace it")
        }
        file => file.with_context(|| {
            trf!(
                "\"{name}\" could not be created; check that you may write to this folder",
                "\"{name}\" ließ sich nicht anlegen; prüfe, ob du in diesen Ordner schreiben \
                 darfst"
            )
        })?,
    };
    let result = write(file).and_then(|()| {
        if replace {
            fs::rename(&target, path).context(tr!(
                "the old file could not be replaced",
                "die alte Datei ließ sich nicht ersetzen"
            ))?;
        }
        Ok(())
    });
    if result.is_err() {
        // The first error is the interesting one.
        let _ = fs::remove_file(&target);
    }
    result.with_context(|| format!("\"{name}\""))
}

/// A name in the same folder, because files can only be renamed within one drive.
fn temporary_name(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    name.into()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    /// An empty folder that is removed at the end.
    pub(crate) struct Folder(pub(crate) PathBuf);

    impl Folder {
        pub(crate) fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("trace-{}-{name}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        pub(crate) fn files(&self) -> usize {
            fs::read_dir(&self.0).unwrap().count()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_then_fail(mut file: File) -> Result<()> {
        file.write_all(b"half")?;
        bail!("disk full")
    }

    #[test]
    fn a_failed_write_leaves_everything_as_it_was() {
        let folder = Folder::new("failed-write");
        let path = folder.0.join("a.trace");
        assert!(create_file(&path, false, write_then_fail).is_err());
        assert_eq!(folder.files(), 0);

        fs::write(&path, "old").unwrap();
        assert!(create_file(&path, true, write_then_fail).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert_eq!(folder.files(), 1);
    }

    #[test]
    fn existing_files_are_replaced_only_on_request() {
        let folder = Folder::new("replace");
        let path = folder.0.join("a.trace");
        let write = |mut file: File| Ok(file.write_all(b"new")?);
        fs::write(&path, "old").unwrap();
        assert!(create_file(&path, false, write).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old");
        create_file(&path, true, write).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(folder.files(), 1);
        assert!(create_file(&folder.0, true, write).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_stays_and_its_file_is_replaced() {
        let folder = Folder::new("link");
        let (real, link) = (folder.0.join("real"), folder.0.join("link"));
        fs::write(&real, "old").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        create_file(&link, true, |mut file| Ok(file.write_all(b"new")?)).unwrap();
        assert!(link.is_symlink());
        assert_eq!(fs::read(&real).unwrap(), b"new");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_place_of_an_own_file_is_replaced() {
        let folder = Folder::new("own-link");
        let other = folder.0.join("other.txt");
        fs::write(&other, "precious").unwrap();
        let write = |mut file: File| Ok(file.write_all(b"new")?);
        for target in [other.clone(), folder.0.join("missing")] {
            let own = folder.0.join("own.md");
            let _ = fs::remove_file(&own);
            std::os::unix::fs::symlink(target, &own).unwrap();
            create_own_file(&own, write).unwrap();
            assert!(!own.is_symlink());
            assert_eq!(fs::read(&own).unwrap(), b"new");
        }
        assert_eq!(fs::read(&other).unwrap(), b"precious");
        assert!(!folder.0.join("missing").exists());
    }
}
