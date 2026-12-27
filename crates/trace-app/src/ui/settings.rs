//! The window with the settings. A change counts at once and is kept.

use egui::{Context, DragValue, Grid, Key, Modifiers, ScrollArea, Ui, Window, pos2};

use super::look;
use crate::format::duration;
use crate::settings::{BAR_HEIGHT, LIVE_SECONDS, PAGE_HEIGHT, SIZE, Settings};
use crate::state::{Action, State};

const WIDTH: f32 = 420.0;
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
        .default_pos(pos2(screen.right() - WIDTH - 40.0, screen.top() + 60.0))
        .constrain(true)
        .show(ctx, |ui| {
            ui.set_width(WIDTH.min(screen.width() - 30.0));
            ScrollArea::vertical()
                .max_height((screen.height() - 110.0).max(100.0))
                .show(ui, |ui| content(state, ui, actions));
        });
    if !open {
        actions.push(Action::OpenSettings(false));
    }
}

fn content(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.weak("They count at once, and also after the next start.");
    ui.add_space(4.0);
    let mut new = state.settings.clone();
    choices(&mut new, ui);
    if new != state.settings {
        actions.push(Action::Set(new));
    }
    ui.add_space(8.0);
    limits(state, ui, actions);
    ui.add_space(8.0);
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
    let grid = Grid::new("settings").num_columns(2).spacing([18.0, 8.0]);
    grid.show(ui, |ui| {
        ui.label("Size of everything")
            .on_hover_text("Also with Ctrl and + or −, Ctrl + 0 is normal");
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

        ui.label("Time in the live view")
            .on_hover_text("How much you see while Timesaver follows a program");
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

        ui.label("Height of the pages at the bottom")
            .on_hover_text("Top 10, Flame graph, Markers and the others");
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

        ui.label("Height of the bars")
            .on_hover_text("Flat bars show more at once. Below 14 they have no names");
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

        ui.label("At the start")
            .on_hover_text("\"Help\", \"Check for updates\" always works");
        ui.checkbox(&mut new.updates, "Look for a new version");
        ui.end_row();

        ui.label("At the top")
            .on_hover_text("The time that Timesaver itself needs for a picture");
        ui.checkbox(&mut new.drawing_time, "Show how long drawing takes");
        ui.end_row();
    });
}

fn number(ui: &mut Ui, field: DragValue) {
    let field = ui.add_sized([64.0, 22.0], field.update_while_editing(false));
    if field.lost_focus() {
        // Esc ends the typing, not the whole page.
        ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    }
    field.on_hover_text("Click to type a number, or drag to the side");
}

/// The limits that were set on the page "Limit". They count for all recordings.
fn limits(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.strong("Limits for frames");
    if state.limits.by_name().is_empty() {
        ui.weak("There are none. Set one on the page \"Limit\" of a recording; it is kept here.");
        return;
    }
    ui.weak("They count for every recording that has frames with this name.");
    for (name, limit) in state.limits.by_name() {
        ui.horizontal(|ui| {
            look::short_title(ui, name, NAME_WIDTH);
            ui.label(duration(*limit));
            let button = ui.button("Forget");
            let label = format!("Forget {name}");
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
            if button.clicked() {
                actions.push(Action::ForgetLimit(name.clone()));
            }
        });
    }
}
