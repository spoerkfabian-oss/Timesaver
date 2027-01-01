//! The window with the settings. A change counts at once and is kept.

use egui::{
    Context, DragValue, Grid, Id, Label, OpenUrl, RichText, ScrollArea, TextEdit, TextStyle, Ui,
    Window, pos2, vec2,
};

use super::look;
use crate::format::duration;
use crate::reports::{Key, NEW_KEY, Wish};
use crate::settings::{BAR_HEIGHT, LIVE_SECONDS, Look, PAGE_HEIGHT, SIZE, Settings};
use crate::state::{Action, State};

const WIDTH: f32 = 680.0;
/// The window has larger text than the rest, because there is room.
const TEXT: f32 = 15.0;
const HELP: f32 = 12.0;
/// Longer names are cut off.
const NAME_WIDTH: f32 = 260.0;

/// Draws the window over the others. Everything behind it stays visible and can be used.
pub(super) fn show(state: &State, ctx: &Context, actions: &mut Vec<Action>) {
    if !state.settings_open {
        return;
    }
    let mut open = true;
    let screen = ctx.content_rect();
    Window::new("Settings")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_pos(pos2(screen.right() - WIDTH - 60.0, screen.top() + 80.0))
        .constrain(true)
        .show(ctx, |ui| {
            larger(ui);
            let width = WIDTH.min(screen.width() - 40.0);
            ui.set_width(width);
            // At a large size not everything fits.
            let height = (screen.height() - 130.0).max(60.0);
            ScrollArea::both()
                .max_width(width)
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, true])
                .show(ui, |ui| content(state, ui, actions));
        });
    if !open {
        actions.push(Action::OpenSettings(false));
    }
}

fn larger(ui: &mut Ui) {
    let style = ui.style_mut();
    for text in [TextStyle::Body, TextStyle::Button] {
        if let Some(font) = style.text_styles.get_mut(&text) {
            font.size = TEXT;
        }
    }
    style.spacing.interact_size.y = 28.0;
    style.spacing.button_padding = vec2(12.0, 5.0);
    style.spacing.icon_width = 18.0;
}

fn content(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.weak("They count at once, and also after the next start.");
    ui.add_space(4.0);
    let mut new = state.settings.clone();
    choices(&mut new, ui);
    if new != state.settings {
        actions.push(Action::Set(new));
    }
    if let Some(mut on) = state.measuring {
        ui.add_space(16.0);
        ui.strong("Measuring in the background");
        let text = "Measure all programs, also while this window is closed";
        if ui.checkbox(&mut on, text).changed() {
            actions.push(Action::Measure(Some(on)));
        }
        let mut own = state.settings.measure_itself;
        let text = "Measure Timesaver itself too";
        let button = ui.add_enabled_ui(on, |ui| ui.checkbox(&mut own, text));
        if button.inner.changed() {
            actions.push(Action::Set(Settings {
                measure_itself: own,
                ..state.settings.clone()
            }));
        }
        ui.weak(
            "Keeps numbers and the worst stutters on this computer. See \"Recordings\". \
             Creative Hub has the same switch.",
        );
        ui.add_space(16.0);
        reports(state, ui, actions);
    }
    ui.add_space(16.0);
    limits(state, ui, actions);
    ui.add_space(16.0);
    let normal = Settings::default();
    let button = ui.add_enabled_ui(state.settings != normal, |ui| {
        ui.button("Back to normal")
            .on_hover_text("Everything above except the limits")
    });
    if button.inner.clicked() {
        actions.push(Action::Set(normal));
    }
}

fn choices(new: &mut Settings, ui: &mut Ui) {
    // In a narrow window the choices stand below the names.
    let columns = if ui.available_width() < WIDTH - 40.0 {
        1
    } else {
        2
    };
    let grid = Grid::new(("settings", columns))
        .num_columns(columns)
        .spacing([28.0, if columns == 1 { 6.0 } else { 14.0 }]);
    grid.show(ui, |ui| {
        // First, so that it is in view at every size.
        title(
            ui,
            columns,
            "Size of everything",
            "Also with Ctrl and + or −, Ctrl + 0 is normal",
        );
        let mut percent = new.size * 100.0;
        // Buttons only, because a field to drag would run away from the mouse.
        ui.horizontal(|ui| {
            for (sign, step) in [("Smaller", -10.0), ("Larger", 10.0)] {
                if ui.button(sign).clicked() {
                    percent = ((percent + step) / 10.0).round() * 10.0;
                }
            }
            ui.label(format!("{percent:.0} %"));
        });
        new.size = (percent / 100.0).clamp(*SIZE.start(), *SIZE.end());
        ui.end_row();

        title(
            ui,
            columns,
            "Look",
            "Light is easier to read in bright rooms",
        );
        ui.horizontal(|ui| {
            for (name, look) in [
                ("Dark", Look::Dark),
                ("Light", Look::Light),
                ("Like the system", Look::System),
            ] {
                // On Linux, the window is not told what the system looks like.
                if look != Look::System || cfg!(windows) {
                    ui.selectable_value(&mut new.look, look, name);
                }
            }
        });
        ui.end_row();

        title(
            ui,
            columns,
            "Time in the live view",
            "How much you see while Timesaver follows a program",
        );
        ui.horizontal(|ui| {
            number(
                ui,
                DragValue::new(&mut new.live_seconds)
                    .range(LIVE_SECONDS)
                    .speed(0.01)
                    .max_decimals(2)
                    .suffix(" s"),
            );
            for (name, seconds) in [("0.1 s", 0.1), ("1 s", 1.0), ("5 s", 5.0)] {
                ui.selectable_value(&mut new.live_seconds, seconds, name);
            }
        });
        ui.end_row();

        title(
            ui,
            columns,
            "Height of the pages at the bottom",
            "Top 10, Flame graph, Markers and the others",
        );
        ui.horizontal(|ui| {
            number(
                ui,
                DragValue::new(&mut new.page_height)
                    .range(PAGE_HEIGHT)
                    .speed(1.0)
                    .max_decimals(0),
            );
            for (name, height) in [("Low", 160.0), ("Normal", 240.0), ("High", 400.0)] {
                ui.selectable_value(&mut new.page_height, height, name);
            }
        });
        ui.end_row();

        title(
            ui,
            columns,
            "Height of the bars",
            "Flat bars show more at once. Below 14 they have no names",
        );
        ui.horizontal(|ui| {
            number(
                ui,
                DragValue::new(&mut new.bar_height)
                    .range(BAR_HEIGHT)
                    .speed(0.2)
                    .max_decimals(0),
            );
            for (name, height) in [("Flat", 12.0), ("Usual", 20.0), ("Tall", 30.0)] {
                ui.selectable_value(&mut new.bar_height, height, name);
            }
        });
        ui.end_row();

        title(
            ui,
            columns,
            "At the start",
            "\"Help\", \"Check for updates\" always works",
        );
        ui.checkbox(&mut new.updates, "Look for a new version");
        ui.end_row();

        title(
            ui,
            columns,
            "At the top",
            "The time that Timesaver itself needs for a picture",
        );
        ui.checkbox(&mut new.drawing_time, "Show how long drawing takes");
        ui.end_row();

        title(
            ui,
            columns,
            "Title bar",
            "Try this if the window cannot be moved or resized well",
        );
        ui.checkbox(&mut new.system_frame, "Use the one of the system");
        ui.end_row();
    });
}

/// The name of a setting with an explanation below.
fn title(ui: &mut Ui, columns: usize, name: &str, help: &str) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.add(Label::new(RichText::new(name).strong()).extend());
        ui.add(Label::new(RichText::new(help).weak().size(HELP)).extend());
    });
    if columns == 1 {
        ui.end_row();
    }
}

fn number(ui: &mut Ui, field: DragValue) {
    let field = ui.add_sized([80.0, 28.0], field.update_while_editing(false));
    super::keep_escape(ui, &field);
    field.on_hover_text("Click to type a number, or drag to the side");
}

/// Where reports about stutters and crashes go.
fn reports(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.strong("Send reports about stutters and crashes");
    if let Some(repository) = &state.reports.repository {
        ui.horizontal(|ui| {
            ui.label("Reports go to");
            look::short_title(ui, repository, NAME_WIDTH);
            if ui.button("Stop sending").clicked() {
                actions.push(Action::Reports(Wish::Disconnect));
            }
        });
        ui.weak(
            "At most one per program and day, with names and times, no files. They are also in the \
             folder \"reports\" next to the recordings.",
        );
        if let Some(problem) = &state.reports.problem {
            let text = format!("The last report was not sent: {problem}.");
            ui.colored_label(ui.visuals().error_fg_color, text);
        }
    } else {
        connect(state, ui, actions);
    }
    if let Some(error) = &state.reports_error {
        let text = format!("That did not work: {error}.");
        ui.colored_label(ui.visuals().error_fg_color, text);
    }
}

/// The fields for a new connection. What is typed stays only as long as the program runs.
fn connect(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.weak(
        "Reports are only kept on this computer now, in the folder \"reports\" next to the \
         recordings. To send them once a day to a private repository on GitHub, create a key for \
         only this repository and put it in here.",
    );
    let id = Id::unique("connect reports");
    let (mut repository, mut key): (String, String) =
        ui.data(|data| data.get_temp(id)).unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        if ui.button("Create a key").on_hover_text(NEW_KEY).clicked() {
            ui.ctx().open_url(OpenUrl::new_tab(NEW_KEY));
        }
        ui.label("Repository");
        let field = TextEdit::singleline(&mut repository);
        let field = ui.add(field.hint_text("owner/name").desired_width(170.0));
        super::keep_escape(ui, &field);
        ui.label("Key");
        let field = TextEdit::singleline(&mut key).password(true);
        let field = ui.add(field.desired_width(170.0));
        super::keep_escape(ui, &field);
        let is_ready = !state.reports_busy && !repository.is_empty() && !key.is_empty();
        let text = if state.reports_busy {
            "Trying…"
        } else {
            "Connect"
        };
        let button = ui.add_enabled_ui(is_ready, |ui| ui.button(text));
        if button.inner.clicked() {
            let key = Key(std::mem::take(&mut key));
            actions.push(Action::Reports(Wish::Connect(repository.clone(), key)));
        }
    });
    ui.data_mut(|data| data.insert_temp(id, (repository, key)));
}

/// The limits that were set on the page "Limit". They also count for later recordings.
fn limits(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.strong("Limits for frames");
    if state.limits.all().is_empty() {
        ui.weak("There are none. Set one on the page \"Limit\" of a recording; it is kept here.");
        return;
    }
    ui.weak("They count for every recording of the program that is named.");
    for (frames, limit) in state.limits.all() {
        let name = frames.title();
        ui.horizontal(|ui| {
            look::short_title(ui, &name, NAME_WIDTH);
            ui.label(duration(*limit));
            let button = ui.button("Forget");
            let label = format!("Forget {name}");
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            if button.clicked() {
                actions.push(Action::ForgetLimit(frames.clone()));
            }
        });
    }
}
