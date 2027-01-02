//! Reading whole files without ever filling the memory.

use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result};
use std::path::Path;

use crate::language::tr;

/// Reads the file at `path`. It is an error if it has more than `max` bytes, even if it only grows
/// while it is read.
pub(crate) fn read_file(path: &Path, max: u64) -> Result<Vec<u8>> {
    read_all(open(path)?, max)
}

/// Opens the file at `path`. Anything else is an error, because reading a pipe can wait forever.
pub(crate) fn open(path: &Path) -> Result<File> {
    check(path)?;
    File::open(path)
}

/// Opens a file that is only there to be locked, and creates it if it is missing. Anything else
/// than a file is an error.
pub(crate) fn open_lock(path: &Path) -> Result<File> {
    match check(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false).open(path)
}

fn check(path: &Path) -> Result<()> {
    if std::fs::metadata(path)?.is_file() {
        return Ok(());
    }
    let problem = tr!("this is not a normal file", "das ist keine normale Datei");
    Err(Error::new(ErrorKind::InvalidInput, problem))
}

/// Reads to the end. It is an error if there are more than `max` bytes.
pub(crate) fn read_all(input: impl Read, max: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(max.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        let problem = tr!("the file is too large", "die Datei ist zu groß");
        return Err(Error::new(ErrorKind::FileTooLarge, problem));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_more_than_allowed_is_read() {
        assert_eq!(read_all(&b"1234"[..], 4).unwrap(), b"1234");
        // This one never ends.
        let error = read_all(std::io::repeat(0), 4).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::FileTooLarge);
    }

    #[test]
    fn only_files_are_read() {
        let folder = std::env::temp_dir();
        for error in [read_file(&folder, 4).err(), open_lock(&folder).err()] {
            assert_eq!(error.unwrap().kind(), ErrorKind::InvalidInput);
        }
    }

    /// Windows has these in every folder. Reading from a console or a serial port waits forever.
    #[cfg(windows)]
    #[test]
    fn devices_are_not_read() {
        let folder = std::env::temp_dir();
        for name in ["CON", "CONIN$", "NUL", "COM1", "aux", r"\\.\pipe\nobody"] {
            assert!(read_file(Path::new(name), 4).is_err(), "{name}");
            assert!(open_lock(Path::new(name)).is_err(), "{name}");
            // Newer versions of Windows take this for a normal name, which does not exist.
            assert!(read_file(&folder.join(name), 4).is_err(), "{name}");
        }
    }
}
