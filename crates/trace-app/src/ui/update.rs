//! The "Help" menu, and the line about a newer version of the program.

use egui::{ProgressBar, Ui};

use crate::language::{tr, trf};
use crate::state::Action;
use crate::update::{BUILD, Step, UpdateAction, Updates};

pub(super) fn menu(ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.menu_button(tr!("Help", "Hilfe"), |ui| {
        if ui
            .button(tr!("Learn Timesaver (F1)", "Timesaver lernen (F1)"))
            .clicked()
        {
            actions.push(Action::Read(Some(0)));
        }
        ui.weak(match BUILD {
            Some(build) => format!("Timesaver build {build}"),
            None => tr!("Timesaver, built by hand", "Timesaver, von Hand gebaut").to_owned(),
        });
        if ui
            .button(tr!("Check for updates", "Nach Updates suchen"))
            .clicked()
        {
            actions.push(Action::Update(UpdateAction::Check));
        }
    });
}

/// Shows nothing unless there is something to say.
pub(super) fn show(updates: &Updates, ui: &mut Ui, actions: &mut Vec<Action>) {
    let mut button = |ui: &mut Ui, label: &str, action: UpdateAction| {
        if ui.button(label).clicked() {
            actions.push(Action::Update(action));
        }
    };
    if let Some(notice) = &updates.notice {
        ui.horizontal_wrapped(|ui| {
            ui.label(notice);
            button(ui, "OK", UpdateAction::CloseNotice);
        });
    }
    match &updates.step {
        Step::Idle | Step::Checking { wanted: false } => {}
        Step::Checking { wanted: true } => {
            ui.label(tr!("Looking for updates…", "Suche nach Updates …"));
        }
        Step::Offered(offer) => {
            ui.horizontal_wrapped(|ui| {
                ui.strong(trf!("Build {} is out", "Build {} ist da", offer.build));
                ui.label(trf!("(you have {}).", "(du hast {}).", offer.current));
                ui.weak(&offer.notes);
                button(
                    ui,
                    tr!("Download update", "Update laden"),
                    UpdateAction::Download,
                );
                button(ui, tr!("Later", "Später"), UpdateAction::Later);
            });
        }
        Step::Downloading(offer, progress) => {
            ui.horizontal(|ui| {
                ui.label(trf!(
                    "Downloading build {}…",
                    "Build {} wird geladen …",
                    offer.build
                ));
                let bar = ProgressBar::new(progress.part(offer)).show_percentage();
                ui.add(bar.desired_width(200.0).corner_radius(0.0));
                button(ui, tr!("Cancel", "Abbrechen"), UpdateAction::Later);
            });
        }
        Step::Ready(package) => {
            ui.horizontal_wrapped(|ui| {
                ui.label(package.kind.announcement());
                button(
                    ui,
                    tr!("Restart and update", "Neu starten und aktualisieren"),
                    UpdateAction::Install,
                );
                button(ui, tr!("Later", "Später"), UpdateAction::Later);
            });
        }
        Step::Installing => {
            ui.label(tr!("Closing…", "Wird geschlossen …"));
        }
    }
}
