//! Reading whole files without ever filling the memory.

use std::fs::File;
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
    if !std::fs::metadata(path)?.is_file() {
        let problem = tr!("this is not a normal file", "das ist keine normale Datei");
        return Err(Error::new(ErrorKind::InvalidInput, problem));
    }
    File::open(path)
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
        let error = read_file(&std::env::temp_dir(), 4).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
    }
}
