//! Names that can be recorded without copying text.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use trace_format::Color;

/// The name of a zone, frame series or counter.
///
/// Threads record only its address; the background thread looks up the text.
#[derive(Debug)]
pub struct Name {
    text: &'static str,
    color: Option<Color>,
}

impl Name {
    /// A name known when the program is built. The macros do this for you.
    pub const fn new(text: &'static str) -> Self {
        Self { text, color: None }
    }

    /// Sets the colour of zones with this name.
    pub const fn with_color(self, r: u8, g: u8, b: u8) -> Self {
        Self {
            text: self.text,
            color: Some(Color { r, g, b }),
        }
    }

    /// A name known only while the program runs, such as the name of a plugin.
    ///
    /// **Setup only**: takes a lock and allocates. Each different name stays in memory until the
    /// program ends, so do not build names from changing values such as frame numbers.
    pub fn intern(text: &str, color: Option<Color>) -> &'static Self {
        static NAMES: Mutex<Option<HashMap<String, Vec<&'static Name>>>> = Mutex::new(None);
        let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
        let names = names.get_or_insert_default();
        let same_text = names.entry(text.to_owned()).or_default();
        if let Some(name) = same_text.iter().find(|name| name.color == color) {
            return name;
        }
        let text = same_text
            .first()
            .map_or_else(|| &*text.to_owned().leak(), |name| name.text);
        let name: &'static Self = Box::leak(Box::new(Self { text, color }));
        same_text.push(name);
        name
    }

    /// The text.
    pub fn text(&self) -> &'static str {
        self.text
    }

    /// The colour, if one was chosen.
    pub fn color(&self) -> Option<Color> {
        self.color
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_names_are_interned_once() {
        let red = Some(Color { r: 255, g: 0, b: 0 });
        let first = Name::intern("Reverb", None);
        let again = Name::intern(&String::from("Reverb"), None);
        let colored = Name::intern("Reverb", red);
        assert!(std::ptr::eq(first, again));
        assert!(!std::ptr::eq(first, colored));
        assert!(std::ptr::eq(colored, Name::intern("Reverb", red)));
        assert_eq!((colored.text(), colored.color()), ("Reverb", red));
    }
}
