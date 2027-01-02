//! The window with the settings. A change counts at once and is kept.

use egui::{
    Context, DragValue, Grid, Id, Label, OpenUrl, RichText, ScrollArea, TextEdit, TextStyle, Ui,
    Window, pos2, vec2,
};

use super::look;
use crate::format::duration;
use crate::language::{self, Language, tr, trf};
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
    Window::new(tr!("Settings", "Einstellungen"))
        // Not the title, which changes with the language.
        .id(Id::unique("settings window"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_pos(pos2(screen.right() - WIDTH - 60.0, screen.top() + 80.0))
        .constrain(true)
        .show(ctx, |ui| {
            larger(ui);
            let width = WIDTH.min(screen.width() - 40.0).max(60.0);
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
    ui.weak(tr!(
        "They count at once, and also after the next start.",
        "Sie gelten sofort und auch nach dem nächsten Start."
    ));
    ui.add_space(4.0);
    let mut new = state.settings.clone();
    choices(&mut new, ui);
    if new != state.settings {
        actions.push(Action::Set(new));
    }
    if let Some(mut on) = state.measuring {
        ui.add_space(16.0);
        ui.strong(tr!("Measuring in the background", "Messen im Hintergrund"));
        let text = tr!(
            "Measure all programs, also while this window is closed",
            "Alle Programme messen, auch wenn dieses Fenster zu ist"
        );
        if ui.checkbox(&mut on, text).changed() {
            actions.push(Action::Measure(Some(on)));
        }
        let mut own = state.settings.measure_itself;
        let text = tr!(
            "Measure Timesaver itself too",
            "Auch Timesaver selbst messen"
        );
        let button = ui.add_enabled_ui(on, |ui| ui.checkbox(&mut own, text));
        if button.inner.changed() {
            actions.push(Action::Set(Settings {
                measure_itself: own,
                ..state.settings.clone()
            }));
        }
        ui.weak(tr!(
            "Keeps numbers and the worst stutters on this computer. See \"Recordings\". \
                 Creative Hub has the same switch.",
            "Zahlen und die schlimmsten Ruckler bleiben auf diesem Computer. Siehe \
                 \"Aufnahmen\". Creative Hub hat denselben Schalter."
        ));
        ui.add_space(16.0);
        reports(state, ui, actions);
    }
    ui.add_space(16.0);
    limits(state, ui, actions);
    ui.add_space(16.0);
    let normal = Settings {
        // Otherwise the way back could not be read.
        language: state.settings.language,
        ..Settings::default()
    };
    let button = ui.add_enabled_ui(state.settings != normal, |ui| {
        ui.button(tr!("Back to normal", "Zurücksetzen"))
            .on_hover_text(tr!(
                "Everything above except the language and the limits",
                "Alles hier oben, außer der Sprache und den Grenzen"
            ))
    });
    if button.inner.clicked() {
        actions.push(Action::Set(normal));
    }
}

fn choices(new: &mut Settings, ui: &mut Ui) {
    // In a narrow window the choices stand below the names.
    let columns = if ui.available_width() < WIDTH - 10.0 {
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
            tr!("Size of everything", "Größe von allem"),
            tr!(
                "Also with Ctrl and + or −, Ctrl + 0 is normal",
                "Auch mit Strg und + oder −, Strg + 0 ist normal"
            ),
        );
        let mut percent = new.size * 100.0;
        // Buttons only, because a field to drag would run away from the mouse.
        ui.horizontal(|ui| {
            for (sign, step) in [
                (tr!("Smaller", "Kleiner"), -10.0),
                (tr!("Larger", "Größer"), 10.0),
            ] {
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
            tr!("Language", "Sprache"),
            tr!("Auf Deutsch: \"Deutsch\"", "In English: \"English\""),
        );
        ui.horizontal(|ui| {
            for (name, language) in [
                ("English", Language::English),
                ("Deutsch", Language::German),
            ] {
                if ui
                    .selectable_label(language::spoken() == language, name)
                    .clicked()
                {
                    new.language = Some(language);
                }
            }
        });
        ui.end_row();

        title(
            ui,
            columns,
            tr!("Look", "Aussehen"),
            tr!(
                "Light is easier to read in bright rooms",
                "Hell liest sich in hellen Räumen leichter"
            ),
        );
        ui.horizontal(|ui| {
            for (name, look) in [
                (tr!("Dark", "Dunkel"), Look::Dark),
                (tr!("Light", "Hell"), Look::Light),
                (tr!("Like the system", "Wie das System"), Look::System),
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
            tr!("Time in the live view", "Zeit in der Live-Ansicht"),
            tr!(
                "How much you see while Timesaver follows a program",
                "So viel siehst du, während Timesaver einem Programm folgt"
            ),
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
            for (name, seconds) in [(tr!("0.1 s", "0,1 s"), 0.1), ("1 s", 1.0), ("5 s", 5.0)] {
                ui.selectable_value(&mut new.live_seconds, seconds, name);
            }
        });
        ui.end_row();

        title(
            ui,
            columns,
            tr!("Height of the pages at the bottom", "Höhe der Seiten unten"),
            tr!(
                "Top 10, Flame graph, Markers and the others",
                "Top 10, Flammenbild, Marken und die anderen"
            ),
        );
        ui.horizontal(|ui| {
            number(
                ui,
                DragValue::new(&mut new.page_height)
                    .range(PAGE_HEIGHT)
                    .speed(1.0)
                    .max_decimals(0),
            );
            for (name, height) in [
                (tr!("Low", "Klein"), 160.0),
                (tr!("Normal", "Normal"), 240.0),
                (tr!("High", "Groß"), 400.0),
            ] {
                ui.selectable_value(&mut new.page_height, height, name);
            }
        });
        ui.end_row();

        title(
            ui,
            columns,
            tr!("Height of the bars", "Höhe der Balken"),
            tr!(
                "Flat bars show more at once. Below 14 they have no names",
                "Flache zeigen mehr. Unter 14 stehen keine Namen darin"
            ),
        );
        ui.horizontal(|ui| {
            number(
                ui,
                DragValue::new(&mut new.bar_height)
                    .range(BAR_HEIGHT)
                    .speed(0.2)
                    .max_decimals(0),
            );
            for (name, height) in [
                (tr!("Flat", "Flach"), 12.0),
                (tr!("Usual", "Üblich"), 20.0),
                (tr!("Tall", "Hoch"), 30.0),
            ] {
                ui.selectable_value(&mut new.bar_height, height, name);
            }
        });
        ui.end_row();

        title(
            ui,
            columns,
            tr!("At the start", "Beim Start"),
            tr!(
                "\"Help\", \"Check for updates\" always works",
                "\"Hilfe\", \"Nach Updates suchen\" geht immer"
            ),
        );
        ui.checkbox(
            &mut new.updates,
            tr!("Look for a new version", "Nach einer neuen Version suchen"),
        );
        ui.end_row();

        title(
            ui,
            columns,
            tr!("At the top", "Ganz oben"),
            tr!(
                "The time that Timesaver itself needs for a picture",
                "Die Zeit, die Timesaver selbst für ein Bild braucht"
            ),
        );
        ui.checkbox(
            &mut new.drawing_time,
            tr!("Show how long drawing takes", "Dauer des Zeichnens zeigen"),
        );
        ui.end_row();

        title(
            ui,
            columns,
            tr!("Title bar", "Titelleiste"),
            tr!(
                "Try this if the window cannot be moved or resized well",
                "Hilft, wenn sich das Fenster schlecht verschieben lässt"
            ),
        );
        ui.checkbox(
            &mut new.system_frame,
            tr!("Use the one of the system", "Die des Systems nehmen"),
        );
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

/// Reads a number as people type it: also with a comma or with the unit.
fn typed(text: &str) -> Option<f64> {
    let text = text.trim().trim_end_matches('s').trim_end();
    let number: f64 = text.replace(',', ".").parse().ok()?;
    number.is_finite().then_some(number)
}

fn number(ui: &mut Ui, field: DragValue) {
    let field = field.update_while_editing(false).custom_parser(typed);
    let field = ui.add_sized([80.0, 28.0], field);
    super::keep_escape(ui, &field);
    field.on_hover_text(tr!(
        "Click to type a number, or drag to the side",
        "Klicke, um eine Zahl zu tippen, oder ziehe zur Seite"
    ));
}

/// Where reports about stutters and crashes go.
fn reports(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.strong(tr!(
        "Send reports about stutters and crashes",
        "Berichte über Ruckler und Abstürze senden"
    ));
    if let Some(repository) = &state.reports.repository {
        ui.horizontal(|ui| {
            ui.label(tr!("Reports go to", "Berichte gehen an"));
            look::short_title(ui, repository, NAME_WIDTH);
            if ui
                .button(tr!("Stop sending", "Nicht mehr senden"))
                .clicked()
            {
                actions.push(Action::Reports(Wish::Disconnect));
            }
        });
        ui.weak(tr!(
            "At most one per program and day, with names and times, no files. They are also in the \
                 folder \"reports\" next to the recordings.",
            "Höchstens einer pro Programm und Tag, mit Namen und Zeiten, ohne Dateien. Sie \
                 liegen auch im Ordner \"reports\" neben den Aufnahmen."
        ));
        if let Some(problem) = &state.reports.problem {
            let text = trf!(
                "The last report was not sent: {problem}.",
                "Der letzte Bericht wurde nicht gesendet: {problem}."
            );
            ui.colored_label(ui.visuals().error_fg_color, text);
        }
    } else {
        connect(state, ui, actions);
    }
    if let Some(error) = &state.reports_error {
        let text = trf!(
            "That did not work: {error}.",
            "Das hat nicht geklappt: {error}."
        );
        ui.colored_label(ui.visuals().error_fg_color, text);
    }
}

/// The fields for a new connection. What is typed stays only as long as the program runs.
fn connect(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.weak(
        tr!("Reports are only kept on this computer now, in the folder \"reports\" next to the \
             recordings. To send them once a day to a private repository on GitHub, create a key for \
             only this repository and put it in here.", "Berichte bleiben jetzt nur auf diesem Computer, im Ordner \"reports\" neben \
             den Aufnahmen. Um sie einmal am Tag an ein privates Repository auf GitHub zu \
             senden, erstelle einen Schlüssel nur für dieses Repository und trage ihn hier \
             ein."),
    );
    let id = Id::unique("connect reports");
    let (mut repository, mut key): (String, String) =
        ui.data(|data| data.get_temp(id)).unwrap_or_default();
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(tr!("Create a key", "Schlüssel erstellen"))
            .on_hover_text(NEW_KEY)
            .clicked()
        {
            ui.ctx().open_url(OpenUrl::new_tab(NEW_KEY));
        }
        ui.label(tr!("Repository", "Repository"));
        let field = TextEdit::singleline(&mut repository);
        let field = ui.add(field.hint_text("owner/name").desired_width(170.0));
        super::keep_escape(ui, &field);
        ui.label(tr!("Key", "Schlüssel"));
        let field = TextEdit::singleline(&mut key).password(true);
        let field = ui.add(field.desired_width(170.0));
        super::keep_escape(ui, &field);
        let is_ready = !state.reports_busy && !repository.is_empty() && !key.is_empty();
        let text = if state.reports_busy {
            tr!("Trying…", "Wird versucht …")
        } else {
            tr!("Connect", "Verbinden")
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
    ui.strong(tr!("Limits for frames", "Grenzen für Bilder"));
    if state.limits.all().is_empty() {
        ui.weak(tr!(
            "There are none. Set one on the page \"Limit\" of a recording; it is kept here.",
            "Es gibt keine. Setze eine auf der Seite \"Grenze\" einer Aufnahme; sie wird \
             hier behalten."
        ));
        return;
    }
    ui.weak(tr!(
        "They count for every recording of the program that is named.",
        "Sie gelten für jede Aufnahme des genannten Programms."
    ));
    for (frames, limit) in state.limits.all() {
        let name = frames.title();
        ui.horizontal(|ui| {
            look::short_title(ui, &name, NAME_WIDTH);
            ui.label(duration(*limit));
            let button = ui.button(tr!("Forget", "Vergessen"));
            let label = trf!("Forget {name}", "{name} vergessen");
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            if button.clicked() {
                actions.push(Action::ForgetLimit(frames.clone()));
            }
        });
    }
}
