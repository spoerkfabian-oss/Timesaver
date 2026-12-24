//! The real window.

use std::path::PathBuf;

use anyhow::{Result, anyhow};
use egui::vec2;

use crate::app::App;
use crate::loading::Dialogs;

/// The name of the program in the title bar.
pub const TITLE: &str = "Timesaver";

/// Opens the window and returns when it is closed.
pub fn run(file: Option<PathBuf>) -> Result<()> {
    let viewport = egui::ViewportBuilder::default()
        .with_title(TITLE)
        .with_icon(icon()?)
        .with_inner_size(vec2(1280.0, 720.0))
        .with_min_inner_size(vec2(640.0, 400.0));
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
            };
            let mut app = App::new(&creation.egui_ctx, Some(dialogs));
            app.start_updates();
            if let Some(file) = file {
                app.open(file);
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
        .add_filter("Traces", &["trace"])
        .add_filter("All files", &["*"])
        .pick_file()
}

fn pick_save() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .add_filter("Traces", &["trace"])
        .set_file_name("recording.trace")
        .save_file()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_icon_has_four_bytes_per_pixel() {
        let icon = super::icon().unwrap();
        assert_eq!((icon.width, icon.height), (256, 256));
        assert_eq!(icon.rgba.len(), 256 * 256 * 4);
    }
}
