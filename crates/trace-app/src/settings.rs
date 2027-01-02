//! What the user has chosen for the window, and the file that keeps it.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde_json::{Map, Value, json};

use crate::input::read_file;
use crate::language::Language;
use crate::limits::{ByFrames, Frames};
use crate::output;

/// How large everything is drawn, 1 is normal.
pub(crate) const SIZE: RangeInclusive<f32> = 0.5..=3.0;
/// How many seconds the live view shows.
pub(crate) const LIVE_SECONDS: RangeInclusive<f64> = 0.01..=60.0;
/// Height of the pages below the timeline.
pub(crate) const PAGE_HEIGHT: RangeInclusive<f32> = 120.0..=1000.0;
/// Height of a bar in the timeline.
pub(crate) const BAR_HEIGHT: RangeInclusive<f64> = 6.0..=60.0;
/// Our own file is much smaller. Something larger is not a list of settings.
const MAX_BYTES: u64 = 1 << 20;

/// Light text on a dark ground, or the other way round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Look {
    #[default]
    Dark,
    Light,
    /// As the rest of the computer.
    System,
}

impl Look {
    const ALL: [(Self, &str); 3] = [
        (Self::Dark, "dark"),
        (Self::Light, "light"),
        (Self::System, "system"),
    ];

    fn name(self) -> &'static str {
        let mut all = Self::ALL.iter();
        all.find(|(look, _)| *look == self)
            .map_or("", |(_, name)| name)
    }

    fn of_name(name: &str) -> Option<Self> {
        let mut all = Self::ALL.iter();
        all.find(|(_, one)| *one == name).map(|(look, _)| *look)
    }
}

impl Language {
    const ALL: [(Self, &str); 2] = [(Self::English, "en"), (Self::German, "de")];

    fn name(self) -> &'static str {
        let mut all = Self::ALL.iter();
        all.find(|(language, _)| *language == self)
            .map_or("", |(_, name)| name)
    }

    fn of_name(name: &str) -> Option<Self> {
        let mut all = Self::ALL.iter();
        all.find(|(_, one)| *one == name)
            .map(|(language, _)| *language)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Settings {
    /// `None` until the user has chosen one. Then it is that of the computer.
    pub(crate) language: Option<Language>,
    pub(crate) look: Look,
    pub(crate) size: f32,
    pub(crate) live_seconds: f64,
    pub(crate) page_height: f32,
    pub(crate) bar_height: f64,
    /// Look for a newer version when the program starts.
    pub(crate) updates: bool,
    /// The system draws the title bar and its buttons, not this program.
    pub(crate) system_frame: bool,
    /// Show at the top how long drawing takes.
    pub(crate) drawing_time: bool,
    /// The measuring in the background also gets this program.
    pub(crate) measure_itself: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: None,
            look: Look::Dark,
            size: 1.0,
            live_seconds: 1.0,
            page_height: 240.0,
            bar_height: 20.0,
            updates: true,
            system_frame: false,
            drawing_time: true,
            measure_itself: false,
        }
    }
}

impl Settings {
    /// With every number in its range.
    pub(crate) fn within_limits(self) -> Self {
        Self {
            size: self.size.clamp(*SIZE.start(), *SIZE.end()),
            live_seconds: self
                .live_seconds
                .clamp(*LIVE_SECONDS.start(), *LIVE_SECONDS.end()),
            page_height: self
                .page_height
                .clamp(*PAGE_HEIGHT.start(), *PAGE_HEIGHT.end()),
            bar_height: self
                .bar_height
                .clamp(*BAR_HEIGHT.start(), *BAR_HEIGHT.end()),
            ..self
        }
    }
}

/// Everything in the file: the settings and the limits for frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Kept {
    pub(crate) settings: Settings,
    pub(crate) limits: ByFrames,
}

/// Where the file is on this computer.
pub(crate) fn file() -> Option<PathBuf> {
    let folder = |name| {
        let path = PathBuf::from(std::env::var_os(name)?);
        path.is_absolute().then_some(path)
    };
    let folder = if cfg!(windows) {
        folder("APPDATA")?.join("Timesaver")
    } else {
        folder("XDG_CONFIG_HOME")
            .or_else(|| Some(folder("HOME")?.join(".config")))?
            .join("timesaver")
    };
    Some(folder.join("settings.json"))
}

/// Reads the file. Without one, everything is as at the first start.
pub(crate) fn read(path: &Path) -> Result<Kept> {
    let text = match read_file(path, MAX_BYTES) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Kept::default()),
        text => text?,
    };
    let values: Map<String, Value> = serde_json::from_slice(&text)?;
    let normal = Settings::default();
    // What is missing or makes no sense is as at the first start.
    let number = |name: &str| values.get(name).and_then(Value::as_f64);
    let switch = |name: &str| values.get(name).and_then(Value::as_bool);
    let look = values.get("look").and_then(Value::as_str);
    let language = |name: &str| {
        let text = values.get(name).and_then(Value::as_str);
        text.and_then(Language::of_name)
    };
    // `build-31` wrote "language" even if nobody had chosen one. Then it was English.
    let old = language("language").filter(|language| *language != Language::English);
    let settings = Settings {
        language: language("chosen_language").or(old),
        look: look.and_then(Look::of_name).unwrap_or(normal.look),
        size: number("size").map_or(normal.size, |size| size as f32),
        live_seconds: number("live_seconds").unwrap_or(normal.live_seconds),
        page_height: number("page_height").map_or(normal.page_height, |height| height as f32),
        bar_height: number("bar_height").unwrap_or(normal.bar_height),
        updates: switch("look_for_updates").unwrap_or(normal.updates),
        system_frame: switch("system_title_bar").unwrap_or(normal.system_frame),
        drawing_time: switch("show_drawing_time").unwrap_or(normal.drawing_time),
        measure_itself: switch("measure_itself").unwrap_or(normal.measure_itself),
    };
    // Older versions only know those for all programs.
    let object = |name: &str| values.get(name).and_then(Value::as_object);
    let mut limits = ByFrames::new();
    let mut add = |program: Option<&String>, all: &Map<String, Value>| {
        for (name, limit) in all {
            if let Some(limit) = limit.as_u64() {
                let frames = Frames {
                    program: program.cloned(),
                    name: name.clone(),
                };
                limits.insert(frames, limit);
            }
        }
    };
    if let Some(all) = object("limits_ns") {
        add(None, all);
    }
    for (program, all) in object("program_limits_ns").into_iter().flatten() {
        if let Some(all) = all.as_object() {
            add(Some(program), all);
        }
    }
    Ok(Kept {
        settings: settings.within_limits(),
        limits,
    })
}

impl Kept {
    /// Puts what has changed from `before` to `self` into what is in the file now. Another window
    /// may have written it meanwhile.
    fn merged_into(&self, before: &Self, mut file: Self) -> Self {
        let (new, old) = (&self.settings, &before.settings);
        let into = &mut file.settings;
        if new.language != old.language {
            into.language = new.language;
        }
        if new.look != old.look {
            into.look = new.look;
        }
        if new.size != old.size {
            into.size = new.size;
        }
        if new.live_seconds != old.live_seconds {
            into.live_seconds = new.live_seconds;
        }
        if new.page_height != old.page_height {
            into.page_height = new.page_height;
        }
        if new.bar_height != old.bar_height {
            into.bar_height = new.bar_height;
        }
        if new.updates != old.updates {
            into.updates = new.updates;
        }
        if new.system_frame != old.system_frame {
            into.system_frame = new.system_frame;
        }
        if new.drawing_time != old.drawing_time {
            into.drawing_time = new.drawing_time;
        }
        if new.measure_itself != old.measure_itself {
            into.measure_itself = new.measure_itself;
        }
        for frames in before.limits.keys().chain(self.limits.keys()) {
            match self.limits.get(frames) {
                limit if limit == before.limits.get(frames) => {}
                Some(limit) => _ = file.limits.insert(frames.clone(), *limit),
                None => _ = file.limits.remove(frames),
            }
        }
        file
    }
}

/// Writes what has changed since `before`, and creates the folder if needed. A damaged file is
/// renamed, so that nothing in it is lost.
pub(crate) fn store(path: &Path, before: &Kept, now: &Kept) -> Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).with_context(|| format!("\"{}\"", folder.display()))?;
    }
    // Another window must not write between reading and writing. Without a lock, which some
    // network drives do not have, it is still most unlikely.
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    let lock = options.open(path.with_extension("lock"));
    let _lock = lock.and_then(|file| file.lock().map(|()| file));
    let kept = match read(path) {
        Ok(file) => now.merged_into(before, file),
        Err(_) => {
            fs::rename(path, path.with_extension("damaged.json"))
                .with_context(|| format!("\"{}\"", path.display()))?;
            now.clone()
        }
    };
    let mut limits: BTreeMap<&str, u64> = BTreeMap::new();
    let mut of_programs: BTreeMap<&str, BTreeMap<&str, u64>> = BTreeMap::new();
    for (frames, limit) in &kept.limits {
        let all = match &frames.program {
            Some(program) => of_programs.entry(program).or_default(),
            None => &mut limits,
        };
        all.insert(&frames.name, *limit);
    }
    let settings = &kept.settings;
    let values = json!({
        "chosen_language": settings.language.map(Language::name),
        "look": settings.look.name(),
        "size": settings.size,
        "live_seconds": settings.live_seconds,
        "page_height": settings.page_height,
        "bar_height": settings.bar_height,
        "look_for_updates": settings.updates,
        "system_title_bar": settings.system_frame,
        "show_drawing_time": settings.drawing_time,
        "measure_itself": settings.measure_itself,
        "limits_ns": limits,
        "program_limits_ns": of_programs,
    });
    output::create_file(path, true, |mut file| {
        Ok(file.write_all(format!("{values:#}\n").as_bytes())?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::tests::Folder;

    fn frames(program: Option<&str>, name: &str) -> Frames {
        Frames {
            program: program.map(str::to_owned),
            name: name.to_owned(),
        }
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("timesaver-{name}-{}", std::process::id()));
        // Left over from a crashed test.
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn everything_is_found_again() {
        let folder = folder("settings");
        let path = folder.join("deeper").join("settings.json");
        assert_eq!(read(&path).unwrap(), Kept::default());
        let kept = Kept {
            settings: Settings {
                language: Some(Language::English),
                look: Look::Light,
                size: 1.25,
                live_seconds: 2.5,
                page_height: 300.0,
                bar_height: 27.5,
                updates: false,
                system_frame: true,
                drawing_time: false,
                measure_itself: true,
            },
            limits: BTreeMap::from([
                (frames(None, "Audio \"Block\" ü"), 5_333_333),
                (frames(Some("Musiton"), "Audio \"Block\" ü"), 1),
                (frames(Some("Ungine"), "Frame"), 2),
            ]),
        };
        store(&path, &Kept::default(), &kept).unwrap();
        assert_eq!(read(&path).unwrap(), kept);
        store(&path, &kept, &Kept::default()).unwrap();
        assert_eq!(read(&path).unwrap(), Kept::default());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn two_windows_keep_the_changes_of_each_other() {
        let folder = folder("two-windows");
        let path = folder.join("settings.json");
        let [frame, old] = ["Frame", "Old"].map(|name| frames(None, name));
        let audio = frames(Some("Musiton"), "Audio");
        let start = Kept {
            settings: Settings::default(),
            limits: BTreeMap::from([(frame.clone(), 20), (old.clone(), 1)]),
        };
        store(&path, &Kept::default(), &start).unwrap();
        let mut first = start.clone();
        first.limits.insert(audio.clone(), 5);
        first.limits.remove(&old);
        first.settings.live_seconds = 3.0;
        store(&path, &start, &first).unwrap();
        let mut second = start.clone();
        second.settings.size = 1.5;
        second.limits.insert(frame.clone(), 30);
        store(&path, &start, &second).unwrap();
        let both = read(&path).unwrap();
        assert_eq!((both.settings.size, both.settings.live_seconds), (1.5, 3.0));
        let limits = [(audio, 5), (frame, 30)];
        assert_eq!(both.limits, BTreeMap::from(limits));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_damaged_file_does_no_harm() {
        let folder = folder("damaged-settings");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.json");
        fs::write(&path, "{\"size\": ").unwrap();
        assert!(read(&path).is_err());
        store(&path, &Kept::default(), &Kept::default()).unwrap();
        assert_eq!(read(&path).unwrap(), Kept::default());
        let old = fs::read_to_string(folder.join("settings.damaged.json")).unwrap();
        assert_eq!(old, "{\"size\": ");
        fs::write(
            &path,
            r#"{"look": "pink", "size": 1e300, "live_seconds": -4, "page_height": "tall", "look_for_updates": 0,
                "unknown": 1, "limits_ns": {"Frame": -1, "Tick": 7},
                "program_limits_ns": {"Game": 3, "Other": {"Frame": "a", "Tick": 8}}}"#,
        )
        .unwrap();
        let kept = read(&path).unwrap();
        assert_eq!(kept.settings.size, *SIZE.end());
        assert_eq!(kept.settings.live_seconds, *LIVE_SECONDS.start());
        assert_eq!(kept.settings.page_height, 240.0);
        assert!(kept.settings.updates);
        assert_eq!(
            kept.limits,
            BTreeMap::from([
                (frames(None, "Tick"), 7),
                (frames(Some("Other"), "Tick"), 8)
            ])
        );
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn two_windows_that_store_at_the_same_time_lose_nothing() {
        let folder = Folder::new("settings-two-windows");
        let path = folder.0.join("settings.json");
        let all = |window: u64| (0..50).map(move |step| (window, step));
        std::thread::scope(|scope| {
            for window in 0..2 {
                let path = &path;
                scope.spawn(move || {
                    for (window, step) in all(window) {
                        let mut now = Kept::default();
                        let name = format!("{window}-{step}");
                        now.limits.insert(frames(None, &name), 1);
                        store(path, &Kept::default(), &now).unwrap();
                    }
                });
            }
        });
        assert_eq!(read(&path).unwrap().limits.len(), 100);
    }
}
