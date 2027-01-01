//! The language of the window. Every text stands in the code in all languages, side by side, so
//! that none can be forgotten.

use std::cell::Cell;
use std::io::ErrorKind;

use egui::style::NumberFormatter;
use trace_core::{LoadError, TooLarge};
use trace_format::{ReadError, WriteError};

/// A language that the window can speak.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Language {
    #[default]
    English,
    German,
}

thread_local! {
    /// For each thread, because messages also come from threads that work for the window.
    static SPOKEN: Cell<Language> = const { Cell::new(Language::English) };
}

/// Sets the language of this thread.
pub(crate) fn speak(language: Language) {
    SPOKEN.set(language);
}

/// The language of this thread.
pub(crate) fn spoken() -> Language {
    SPOKEN.get()
}

/// A text in English and in German.
macro_rules! tr {
    ($english:expr, $german:expr $(,)?) => {
        match $crate::language::spoken() {
            $crate::language::Language::English => $english,
            $crate::language::Language::German => $german,
        }
    };
}

/// Like `format!`, in English and in German.
macro_rules! trf {
    ($english:literal, $german:literal $(, $values:expr)* $(,)?) => {
        match $crate::language::spoken() {
            $crate::language::Language::English => format!($english $(, $values)*),
            $crate::language::Language::German => format!($german $(, $values)*),
        }
    };
}

pub(crate) use {tr, trf};

/// A text that does not change, for the lists in the book.
#[derive(Clone, Copy)]
pub(crate) struct Both {
    pub(crate) english: &'static str,
    pub(crate) german: &'static str,
}

impl Both {
    pub(crate) fn text(self) -> &'static str {
        tr!(self.english, self.german)
    }
}

/// A number with the decimal sign of the language.
pub(crate) fn decimal(number: String) -> String {
    tr!(number, number.replace('.', ","))
}

/// For the numbers that the user can change.
pub(crate) fn number_formatter() -> NumberFormatter {
    // The language is asked for with every number.
    NumberFormatter::new(|number, decimals| {
        decimal(egui::emath::format_with_decimals_in_range(number, decimals))
    })
}

/// What went wrong, and why.
pub(crate) fn problem(error: &anyhow::Error) -> String {
    let all: Vec<_> = error.chain().map(one_problem).collect();
    all.join(": ")
}

fn one_problem(error: &(dyn std::error::Error + 'static)) -> String {
    let english = error.to_string();
    tr!(english, in_german(error).map_or(english, str::to_owned))
}

/// The errors of the other crates, which speak English only.
fn in_german(error: &(dyn std::error::Error + 'static)) -> Option<&'static str> {
    if let Some(LoadError::Read(error)) = error.downcast_ref() {
        return in_german(error);
    }
    if let Some(error) = error.downcast_ref::<ReadError>() {
        return Some(match error {
            ReadError::NotATrace => {
                "das ist keine .trace-Datei, oder ihr Anfang ist beschädigt; wähle eine andere \
                 Datei"
            }
            ReadError::TooNew => {
                "diese Aufnahme stammt von einer neueren Version; aktualisiere Timesaver, um sie \
                 zu öffnen"
            }
            ReadError::Io(_) => {
                "die Aufnahme ließ sich nicht lesen; prüfe die Datei und versuche es noch einmal"
            }
        });
    }
    if error.is::<TooLarge>() || matches!(error.downcast_ref(), Some(LoadError::TooLarge(_))) {
        return Some("diese Aufnahme ist zu groß; nimm eine kürzere Zeit auf");
    }
    if error.is::<WriteError>() {
        return Some(
            "die Aufnahme ließ sich nicht schreiben; prüfe den freien Platz und den Ordner",
        );
    }
    let error: &std::io::Error = error.downcast_ref()?;
    // Others have been given a text by us.
    error.raw_os_error()?;
    match error.kind() {
        ErrorKind::NotFound => Some("nicht gefunden"),
        ErrorKind::PermissionDenied => Some("keine Berechtigung"),
        ErrorKind::StorageFull => Some("der Datenträger ist voll"),
        ErrorKind::AddrInUse => Some("schon in Benutzung"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use anyhow::Context as _;

    use super::*;

    #[test]
    fn errors_are_told_in_the_language() {
        let missing = || {
            let error = std::fs::read("/no/such/file").unwrap_err();
            Err::<(), _>(error).context("outside").unwrap_err()
        };
        let too_new = || anyhow::Error::from(LoadError::from(ReadError::TooNew));
        for error in [missing(), too_new()] {
            assert_eq!(problem(&error), format!("{error:#}"));
        }
        speak(Language::German);
        assert_eq!(problem(&missing()), "outside: nicht gefunden");
        assert!(problem(&too_new()).starts_with("diese Aufnahme stammt"));
        assert_eq!(decimal("1.5".to_owned()), "1,5");
        speak(Language::English);
        assert_eq!(decimal("1.5".to_owned()), "1.5");
    }
}
