//! The "Help" menu, and the line about a newer version of the program.

use egui::{ProgressBar, Ui};

use crate::state::Action;
use crate::update::{BUILD, Step, UpdateAction, Updates};

pub(super) fn menu(ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.menu_button("Help", |ui| {
        if ui.button("Learn Timesaver (F1)").clicked() {
            actions.push(Action::Read(Some(0)));
        }
        ui.weak(match BUILD {
            Some(build) => format!("Timesaver build {build}"),
            None => "Timesaver, built by hand".to_owned(),
        });
        if ui.button("Check for updates").clicked() {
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
            ui.label("Looking for updates…");
        }
        Step::Offered(offer) => {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!("Build {} is out", offer.build));
                ui.label(format!("(you have {}).", offer.current));
                ui.weak(&offer.notes);
                button(ui, "Download update", UpdateAction::Download);
                button(ui, "Later", UpdateAction::Later);
            });
        }
        Step::Downloading(offer, progress) => {
            ui.horizontal(|ui| {
                ui.label(format!("Downloading build {}…", offer.build));
                let bar = ProgressBar::new(progress.part(offer)).show_percentage();
                ui.add(bar.desired_width(200.0).corner_radius(0.0));
                button(ui, "Cancel", UpdateAction::Later);
            });
        }
        Step::Ready(package) => {
            ui.horizontal_wrapped(|ui| {
                ui.label(package.kind.announcement());
                button(ui, "Restart and update", UpdateAction::Install);
                button(ui, "Later", UpdateAction::Later);
            });
        }
        Step::Installing => {
            ui.label("Closing…");
        }
    }
}
