//! The page with the markers: their names, and buttons to go to them.

use egui::text::CCursorRange;
use egui::{Button, Id, Label, Role, ScrollArea, TextEdit, Ui, WidgetInfo, vec2};

use crate::format::duration;
use crate::language::{tr, trf};
use crate::markers::{MAX_NAME, Marker};
use crate::state::{Action, State};

const NAME_WIDTH: f32 = 220.0;
const TIME_WIDTH: f32 = 80.0;

pub(super) fn show(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    let markers = &state.markers;
    ui.horizontal(|ui| {
        let button = ui.button(tr!("Add marker", "Marke setzen"));
        let help = tr!(
            "Marks the measured time, the clicked zone or the selected frame, or else the \
             middle of the view. The M key marks the place under the mouse",
            "Markiert die gemessene Zeit, die angeklickte Zone oder das gewählte Bild, \
             sonst die Mitte der Ansicht. Die Taste M markiert die Stelle unter der Maus"
        );
        if button.on_hover_text(help).clicked() {
            actions.push(Action::AddMarker(None));
        }
        if !markers.list().is_empty() {
            let button = ui.button(tr!("Save list…", "Liste speichern…"));
            let help = tr!(
                "Save a copy of this list that Excel and other spreadsheets can open",
                "Speichert eine Kopie dieser Liste, die Excel und andere Tabellenprogramme \
                 öffnen können"
            );
            if button.on_hover_text(help).clicked() {
                actions.push(Action::PickList);
            }
        }
        let name = markers.file.as_ref().and_then(|file| file.file_name());
        let text = match name {
            Some(name) => trf!("Kept in {}", "Gespeichert in {}", name.display()),
            None if state.can_be_saved() => tr!(
                "Click \"Save…\" to keep the recording with its markers",
                "Klicke auf \"Speichern…\", um die Aufnahme mit ihren Marken zu behalten"
            )
            .to_owned(),
            None => tr!(
                "Not kept. \"Save list…\" makes a copy",
                "Nicht gespeichert. \"Liste speichern…\" macht eine Kopie"
            )
            .to_owned(),
        };
        if !markers.list().is_empty() {
            ui.add(Label::new(text).truncate());
        }
    });
    if markers.list().is_empty() {
        ui.label(tr!(
            "Mark a place and give it a name to find it again: move the mouse there and press M. \
                 Measure a stretch of time first to mark all of it.",
            "Markiere eine Stelle und gib ihr einen Namen, um sie wiederzufinden: Fahre \
                 mit der Maus dorthin und drücke M. Miss vorher eine Zeitspanne, um sie ganz \
                 zu markieren."
        ));
        return;
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for (position, marker) in markers.list().iter().enumerate() {
            let fresh = markers.fresh == Some(marker.id);
            ui.push_id(marker.id, |ui| row(position, marker, fresh, ui, actions));
        }
    });
}

fn row(position: usize, marker: &Marker, fresh: bool, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        let color = Button::new("").fill(marker.color);
        let color = ui.add(color.min_size(vec2(22.0, 22.0)));
        color.widget_info(|| {
            WidgetInfo::labeled(Role::Button, true, tr!("Change colour", "Farbe wechseln"))
        });
        if color
            .on_hover_text(tr!("Change the colour", "Farbe wechseln"))
            .clicked()
        {
            actions.push(Action::ColorMarker(position));
        }

        let mut name = marker.name.clone();
        let field = TextEdit::singleline(&mut name)
            .char_limit(MAX_NAME)
            .desired_width(NAME_WIDTH);
        let mut output = field.show(ui);
        let field = &output.response;
        super::keep_escape(ui, field);
        if field.changed() {
            actions.push(Action::RenameMarker(position, name));
        }
        // Once, so that the user can leave the field.
        let focused = Id::unique("focused marker");
        if fresh && ui.data(|data| data.get_temp(focused)) != Some(marker.id) {
            ui.data_mut(|data| data.insert_temp(focused, marker.id));
            field.request_focus();
            field.scroll_to_me(None);
            // The first letter replaces the name that the program has chosen.
            let all = CCursorRange::select_all(&output.galley);
            output.state.cursor.set_char_range(Some(all));
            output.state.store(ui.ctx(), field.id);
        }

        let length = marker.range.duration();
        let length = if length == 0 {
            String::new()
        } else {
            duration(length)
        };
        for (text, help) in [
            (
                duration(marker.range.start.0),
                tr!(
                    "Start: the time on the ruler",
                    "Beginn: die Zeit auf dem Lineal"
                ),
            ),
            (length, tr!("Duration", "Dauer")),
        ] {
            let label = Label::new(text).truncate();
            ui.add_sized(vec2(TIME_WIDTH, 22.0), label)
                .on_hover_text(help);
        }
        for (text, action) in [
            (tr!("Show", "Zeigen"), Action::ShowMarker(position)),
            (tr!("Delete", "Löschen"), Action::DeleteMarker(position)),
        ] {
            let button = ui.button(text);
            // For screen readers, which do not see the row.
            let label = format!("{text} {}", marker.name);
            button.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
            if button.clicked() {
                actions.push(action);
            }
        }
    });
}
