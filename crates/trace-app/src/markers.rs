//! Places in a recording that the user has given a name, and the lists of them in files.

use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::{Context, Result, bail};
use egui::Color32;
use trace_core::TimeRange;
use trace_format::Timestamp;

use crate::format::{duration, harmless};
use crate::input::{self, read_all};
use crate::language::{tr, trf};
use crate::output;

/// Bright, so that they stand out from the muted zones.
pub(crate) const PALETTE: [Color32; 6] = [
    Color32::from_rgb(255, 210, 80),
    Color32::from_rgb(90, 200, 250),
    Color32::from_rgb(240, 110, 170),
    Color32::from_rgb(120, 220, 120),
    Color32::from_rgb(255, 150, 70),
    Color32::from_rgb(180, 150, 255),
];

/// More would only slow down drawing.
pub(crate) const MAX_MARKERS: usize = 1_000;
/// The longest name in characters.
pub(crate) const MAX_NAME: usize = 100;
/// The largest list that is read, in bytes.
const MAX_FILE: u64 = 1 << 20;

/// A named place in a recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Marker {
    pub(crate) name: String,
    /// Both ends are the same for a single moment.
    pub(crate) range: TimeRange,
    pub(crate) color: Color32,
    /// Tells all markers of the program apart, also those of other recordings.
    pub(crate) id: u32,
}

/// The markers of one recording.
#[derive(Clone, Debug, Default)]
pub(crate) struct Markers {
    /// Sorted by their start.
    list: Vec<Marker>,
    /// Every change goes to this file. `None` if the recording itself is not in a file either.
    pub(crate) file: Option<PathBuf>,
    /// How many there have been, for the next colour.
    count: u32,
    /// The marker that was added last, whose name the user can type at once.
    pub(crate) fresh: Option<u32>,
}

impl Markers {
    pub(crate) fn list(&self) -> &[Marker] {
        &self.list
    }

    pub(crate) fn get_mut(&mut self, position: usize) -> Option<&mut Marker> {
        self.list.get_mut(position)
    }

    /// Adds a marker with a name and a colour that are free. False if there are too many already.
    pub(crate) fn add(&mut self, range: TimeRange) -> bool {
        // A deleted one leaves a gap, but no two get the same name.
        let number = |marker: &Marker| {
            ["Marker ", "Marke "]
                .iter()
                .find_map(|word| marker.name.strip_prefix(word))?
                .parse()
                .ok()
        };
        let highest = self.list.iter().filter_map(number).max().unwrap_or(0_u32);
        let number = highest.saturating_add(1);
        let color = PALETTE[self.count as usize % PALETTE.len()];
        let id = self.insert(trf!("Marker {number}", "Marke {number}"), range, color);
        self.fresh = id.or(self.fresh);
        id.is_some()
    }

    /// Returns the id of the new marker.
    fn insert(&mut self, name: String, range: TimeRange, color: Color32) -> Option<u32> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        if self.list.len() >= MAX_MARKERS {
            return None;
        }
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let marker = Marker {
            name,
            range,
            color,
            id,
        };
        self.count = self.count.wrapping_add(1);
        let position = self
            .list
            .partition_point(|other| other.range.start <= range.start);
        self.list.insert(position, marker);
        Some(id)
    }

    pub(crate) fn delete(&mut self, position: usize) {
        if position < self.list.len() {
            self.list.remove(position);
        }
    }

    /// Reads the list that belongs to the trace at `path`. Without one there are no markers yet.
    pub(crate) fn of_trace(path: &Path) -> Result<Self> {
        let file = file_for(path);
        let list = match input::open(&file) {
            Err(error) if error.kind() == ErrorKind::NotFound => Self::default(),
            opened => opened.map_err(Into::into).and_then(read).with_context(|| {
                trf!(
                        "The markers in \"{}\" could not be read and will not be changed. Repair \
                         or rename that file, then open the recording again",
                        "Die Marken in \"{}\" ließen sich nicht lesen und werden nicht geändert. \
                         Repariere diese Datei oder benenne sie um und öffne die Aufnahme dann noch \
                         einmal",
                    file.display()
                )
            })?,
        };
        Ok(Self {
            file: Some(file),
            ..list
        })
    }
}

impl Marker {
    /// Changes to the colour after this one.
    pub(crate) fn next_color(&mut self) {
        let position = PALETTE.iter().position(|color| *color == self.color);
        self.color = PALETTE[position.map_or(0, |position| (position + 1) % PALETTE.len())];
    }
}

/// What a name may be: one line that is not endless.
pub(crate) fn clean_name(text: &str) -> String {
    text.chars().take(MAX_NAME).map(harmless).collect()
}

/// Where the markers of the trace at `path` are kept: right next to it.
pub(crate) fn file_for(path: &Path) -> PathBuf {
    let ending = path.extension();
    if ending.is_some_and(|ending| ending.eq_ignore_ascii_case("trace")) {
        return path.with_extension("markers.csv");
    }
    let mut name = path.as_os_str().to_owned();
    name.push(".markers.csv");
    name.into()
}

const NAME: &str = "Name";
const START: &str = "Exact start";
const LENGTH: &str = "Exact duration";
const COLOR: &str = "Colour";

/// Writes a list that spreadsheets can open, replacing an existing one. An empty list has no file.
pub(crate) fn store(path: &Path, list: &[Marker]) -> Result<()> {
    if list.is_empty() {
        return match fs::remove_file(path) {
            Err(error) if error.kind() != ErrorKind::NotFound => {
                Err(error).with_context(|| format!("\"{}\"", path.display()))
            }
            _ => Ok(()),
        };
    }
    output::create_file(path, true, |mut file| {
        Ok(file.write_all(text_of(list).as_bytes())?)
    })
}

/// Renames a list that belongs to something else, so that a new one can take its place.
pub(crate) fn set_aside(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let free = (1_u32..).map(|number| path.with_extension(format!("old{number}.csv")));
    let mut free = free.filter(|name| !name.exists());
    let name = free
        .next()
        .context(tr!("there is no free name", "es ist kein Name frei"))?;
    fs::rename(path, name).with_context(|| format!("\"{}\"", path.display()))
}

/// Whether spreadsheets take the text for a formula and run it, perhaps behind signs that were put
/// in front by [`as_text`].
fn looks_like_formula(text: &str) -> bool {
    let text = text.trim_start_matches('\'');
    text.starts_with(['=', '+', '-', '@'])
}

/// With the sign in front that makes it a text in spreadsheets.
fn as_text(name: &str) -> String {
    let sign = if looks_like_formula(name) { "'" } else { "" };
    format!("{sign}{name}")
}

/// The opposite of [`as_text`].
fn from_text(cell: &str) -> &str {
    let name = cell.strip_prefix('\'');
    name.filter(|name| looks_like_formula(name)).unwrap_or(cell)
}

fn text_of(list: &[Marker]) -> String {
    // Spreadsheets need the first sign to recognise UTF-8. German ones do not split at a comma. The
    // unit makes the numbers text: otherwise Excel would round them as soon as it saves the list.
    let mut text = format!("\u{feff}{NAME};Start;Duration;{START};{LENGTH};{COLOR}\r\n");
    for marker in list {
        let name = as_text(&marker.name);
        let name = if name.contains([';', ',', '"', '\t']) {
            format!("\"{}\"", name.replace('"', "\"\""))
        } else {
            name
        };
        let (start, length) = (marker.range.start.0, marker.range.duration());
        let [red, green, blue, _] = marker.color.to_array();
        text.push_str(&format!(
            "{name};{};{};{start} ns;{length} ns;#{red:02X}{green:02X}{blue:02X}\r\n",
            duration(start),
            duration(length),
        ));
    }
    text
}

fn read(file: File) -> Result<Markers> {
    let text = String::from_utf8(read_all(file, MAX_FILE)?);
    parse(&text.context(tr!(
        "the text is not UTF-8; in Excel save it as \"CSV UTF-8\"",
        "der Text ist nicht UTF-8; speichere ihn in Excel als \"CSV UTF-8\""
    ))?)
}

fn parse(text: &str) -> Result<Markers> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // Other programs may have saved it with another sign between the columns.
    let first = text.lines().next().unwrap_or_default();
    let separator = [';', '\t', ',']
        .into_iter()
        .find(|sign| first.contains(*sign));
    let mut rows = split(text, separator.unwrap_or(';')).into_iter();
    let titles = rows.next().unwrap_or_default();
    let column = |title: &str| titles.iter().position(|text| text.trim() == title);
    let (Some(name), Some(start)) = (column(NAME), column(START)) else {
        bail!(trf!(
            "the columns \"{NAME}\" and \"{START}\" are missing",
            "die Spalten \"{NAME}\" und \"{START}\" fehlen"
        ));
    };
    let (length, color) = (column(LENGTH), column(COLOR));
    let mut markers = Markers::default();
    for (index, row) in rows.enumerate() {
        if row.iter().all(|cell| cell.trim().is_empty()) {
            continue;
        }
        let cell = |column: usize| row.get(column).map_or("", |cell| cell.trim());
        let number = |column: usize| {
            let text = cell(column);
            let number = text.trim_end_matches("ns").trim_end().parse::<u64>();
            number.with_context(|| {
                trf!(
                    "row {}: \"{text}\" is not a whole number",
                    "Zeile {}: \"{text}\" ist keine ganze Zahl",
                    index + 2
                )
            })
        };
        let start = number(start)?;
        let length = length.map_or(Ok(0), number)?;
        let range = TimeRange {
            start: Timestamp(start),
            end: Timestamp(start.saturating_add(length)),
        };
        let color = color.and_then(|column| parse_color(cell(column)));
        let color = color.unwrap_or(PALETTE[0]);
        let added = markers.insert(clean_name(from_text(cell(name))), range, color);
        if added.is_none() {
            bail!(trf!(
                "there are more than {MAX_MARKERS} markers",
                "es sind mehr als {MAX_MARKERS} Marken"
            ));
        }
    }
    Ok(markers)
}

fn parse_color(text: &str) -> Option<Color32> {
    let digits = text.strip_prefix('#').filter(|text| text.len() == 6)?;
    let value = u32::from_str_radix(digits, 16).ok()?;
    let [_, red, green, blue] = value.to_be_bytes();
    Some(Color32::from_rgb(red, green, blue))
}

/// Splits text into rows and cells. Cells in quotes may contain everything.
fn split(text: &str, separator: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '"' if quoted && letters.peek() == Some(&'"') => {
                letters.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            _ if quoted => cell.push(letter),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            _ if letter == separator => row.push(std::mem::take(&mut cell)),
            _ => cell.push(letter),
        }
    }
    row.push(cell);
    rows.push(row);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::tests::Folder;

    fn range(start: u64, end: u64) -> TimeRange {
        TimeRange {
            start: Timestamp(start),
            end: Timestamp(end),
        }
    }

    fn names(markers: &Markers) -> Vec<&str> {
        markers.list().iter().map(|one| &*one.name).collect()
    }

    #[test]
    fn a_name_is_never_a_formula_in_a_spreadsheet() {
        let names = ["=1+1", "-5 ms", "+", "@a", "'=x", "'quoted'", "a=b", "=a;b"];
        let mut markers = Markers::default();
        for (time, name) in (0..).zip(names) {
            markers.insert(name.to_owned(), range(time, time), PALETTE[0]);
        }
        let text = text_of(markers.list());
        for line in text.lines() {
            let cell = line.trim_start_matches(['\u{feff}', '"']);
            assert!(!cell.starts_with(['=', '+', '-', '@']), "{line}");
        }
        let read = parse(&text).unwrap();
        assert_eq!(self::names(&read), names);
    }

    #[test]
    fn markers_are_sorted_and_names_are_free() {
        let mut markers = Markers::default();
        for start in [50, 10, 30] {
            assert!(markers.add(range(start, start)));
        }
        assert_eq!(names(&markers), ["Marker 2", "Marker 3", "Marker 1"]);
        markers.delete(2);
        markers.delete(7);
        markers.add(range(0, 5));
        assert_eq!(names(&markers), ["Marker 4", "Marker 2", "Marker 3"]);
        let fresh = markers
            .list()
            .iter()
            .find(|one| Some(one.id) == markers.fresh);
        assert_eq!(fresh.unwrap().name, "Marker 4");
        while markers.add(range(1, 1)) {}
        assert_eq!(markers.list().len(), MAX_MARKERS);
    }

    #[test]
    fn a_list_survives_its_file() {
        let folder = Folder::new("markers");
        let trace = folder.0.join("Größe 1.trace");
        let mut markers = Markers::of_trace(&trace).unwrap();
        assert!(markers.list().is_empty());
        let file = markers.file.clone().unwrap();
        assert_eq!(file, folder.0.join("Größe 1.markers.csv"));
        for (name, start, end) in [
            ("Ruckler; \"hier\", ü", 1_500_000, 4_000_000),
            ("", 0, 0),
            ("Ende", u64::MAX - 1, u64::MAX),
        ] {
            markers.add(range(start, end));
            let position = markers
                .list
                .iter()
                .position(|one| one.range.start.0 == start);
            let marker = markers.get_mut(position.unwrap()).unwrap();
            marker.name = name.to_owned();
            marker.next_color();
        }
        store(&file, markers.list()).unwrap();
        let read = Markers::of_trace(&trace).unwrap();
        let plain = |markers: &Markers| -> Vec<_> {
            let list = markers.list().iter();
            list.map(|one| (one.name.clone(), one.range, one.color))
                .collect()
        };
        assert_eq!(plain(&read), plain(&markers));

        store(&file, &[]).unwrap();
        store(&file, &[]).unwrap();
        assert_eq!(folder.files(), 0);
    }

    #[test]
    fn the_file_is_easy_to_read_in_a_spreadsheet() {
        let mut markers = Markers::default();
        markers.add(range(1_500_000, 4_000_000));
        let expected = "\u{feff}Name;Start;Duration;Exact start;Exact duration;Colour\r\n\
                        Marker 1;1.50 ms;2.50 ms;1500000 ns;2500000 ns;#FFD250\r\n";
        assert_eq!(text_of(markers.list()), expected);
    }

    #[test]
    fn lists_of_other_programs_are_read() {
        let markers = parse("\"Exact start\",Name\n7,\"a, \"\"b\"\"\"\n\n3,\"x\ny\"").unwrap();
        assert_eq!(names(&markers), ["x y", "a, \"b\""]);
        assert_eq!(markers.list()[1].range, range(7, 7));
    }

    #[test]
    fn a_damaged_list_is_an_error_and_stays() {
        let folder = Folder::new("markers-damaged");
        let trace = folder.0.join("a.trace");
        let file = file_for(&trace);
        let mut long = "Name;Exact start\n".to_owned();
        long.push_str(&"a;1\n".repeat(MAX_MARKERS + 1));
        for bytes in [
            &b""[..],
            b"Name;Exact start\na;1,5E+11",
            b"Name;Exact start\na;-1",
            b"Name;Exact start\nGr\xF6\xDFe;1",
            long.as_bytes(),
        ] {
            fs::write(&file, bytes).unwrap();
            let error = Markers::of_trace(&trace).unwrap_err();
            assert!(format!("{error:#}").contains("a.markers.csv"));
        }
    }

    #[test]
    fn a_list_is_set_aside_without_replacing_another() {
        let folder = Folder::new("markers-aside");
        let path = folder.0.join("a.markers.csv");
        set_aside(&path).unwrap();
        for text in ["one", "two"] {
            fs::write(&path, text).unwrap();
            set_aside(&path).unwrap();
        }
        assert!(!path.exists());
        let read = |name| fs::read_to_string(folder.0.join(name)).unwrap();
        assert_eq!(read("a.markers.old1.csv"), "one");
        assert_eq!(read("a.markers.old2.csv"), "two");
    }

    #[test]
    fn only_the_ending_of_a_trace_is_replaced() {
        let name = |path: &str| file_for(Path::new(path)).to_str().unwrap().to_owned();
        assert_eq!(name("a.TRACE"), "a.markers.csv");
        assert_eq!(name("run 1.5"), "run 1.5.markers.csv");
    }
}
