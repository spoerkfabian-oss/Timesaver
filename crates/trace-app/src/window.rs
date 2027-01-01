//! The real window.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use egui::vec2;

use crate::app::App;
use crate::args::DEFAULT_PORT;
use crate::collect;
use crate::language::{Language, tr};
use crate::loading::Dialogs;
use crate::settings;
use crate::signals::Signals;

/// The name of the program in the title bar.
pub const TITLE: &str = "Timesaver";

/// Opens the window and returns when it is closed.
pub fn run(file: Option<PathBuf>) -> Result<()> {
    // Right from the start, so that no other title bar is seen for a moment.
    let kept = settings::file().and_then(|file| settings::read(&file).ok());
    let system_frame = kept.as_ref().is_some_and(|kept| kept.settings.system_frame);
    let language = kept.and_then(|kept| kept.settings.language);
    let viewport = egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_icon(icon()?)
        .with_decorations(system_frame)
        .with_inner_size(vec2(1280.0, 748.0))
        .with_min_inner_size(vec2(640.0, 428.0));
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let start = eframe::run_native(
        TITLE,
        options,
        Box::new(|creation| {
            let dialogs = Dialogs {
                open: pick_file,
                save: pick_save,
                list: pick_list,
            };
            let mut app = App::new(&creation.egui_ctx, Some(dialogs));
            app.speak(Language::of_system(), language);
            if let Some(file) = file {
                app.open(file);
            }
            // After opening, which would remove a message about damaged settings.
            if let Some(file) = settings::file() {
                app.remember(file, &creation.egui_ctx);
            }
            app.start_updates();
            if let (Some(signals), true) = (Signals::of_user(), collect::can_start()) {
                app.start_measuring(signals, collect::start);
                app.own.address = Some((Ipv4Addr::LOCALHOST, DEFAULT_PORT).into());
            }
            Ok(Box::new(Window(app)))
        }),
    );
    start.map_err(|error| {
        // This error cannot be sent to other threads, which `anyhow` needs.
        anyhow!("{error}; the graphics driver may be missing or too old")
    })
}

struct Window(App);

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.0.ui(ui, frame.info().cpu_usage);
        if self.0.state.updates.quit {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

fn icon() -> Result<egui::IconData> {
    let image = include_bytes!("../assets/icon.png");
    let mut reader = png::Decoder::new(std::io::Cursor::new(image)).read_info()?;
    let mut rgba = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader.next_frame(&mut rgba)?;
    Ok(egui::IconData {
        rgba,
        width: info.width,
        height: info.height,
    })
}

fn pick_file() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter(tr!("Traces", "Aufnahmen"), &["trace"])
        .add_filter(tr!("All files", "Alle Dateien"), &["*"])
        .pick_file()
}

fn pick_save() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter(tr!("Traces", "Aufnahmen"), &["trace"])
        .set_file_name(tr!("recording.trace", "Aufnahme.trace"))
        .save_file()
        .map(|path| with_ending(path, "trace", Path::exists))
}

fn pick_list() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter(tr!("Tables", "Tabellen"), &["csv"])
        .set_file_name(tr!("markers.csv", "Marken.csv"))
        .save_file()
        .map(|path| with_ending(path, "csv", Path::exists))
}

/// Adds the ending if it is missing, because the open dialog lists only such files. Not all systems
/// do that. Never leads to a file that exists, because the dialog has not asked about it.
fn with_ending(path: PathBuf, ending: &str, exists: impl Fn(&Path) -> bool) -> PathBuf {
    if path
        .extension()
        .is_some_and(|end| end.eq_ignore_ascii_case(ending))
        || exists(&path)
    {
        return path;
    }
    let mut name = path.clone().into_os_string();
    name.push(".");
    name.push(ending);
    let name = PathBuf::from(name);
    if exists(&name) { path } else { name }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_file_gets_the_ending_unless_that_would_replace_another() {
        let name = |typed: &str, existing: &str| {
            let name = with_ending(typed.into(), "trace", |path| path == Path::new(existing));
            name.to_str().unwrap().to_owned()
        };
        assert_eq!(name("test", ""), "test.trace");
        assert_eq!(name("run 1.5", ""), "run 1.5.trace");
        assert_eq!(name("test.TRACE", ""), "test.TRACE");
        assert_eq!(name("test", "test.trace"), "test");
        // The user agreed to replace this one.
        assert_eq!(name("test", "test"), "test");
    }

    #[test]
    fn the_icon_has_four_bytes_per_pixel() {
        let icon = icon().unwrap();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }
}
