//! Connects the state, the user interface and the background work.

use std::path::PathBuf;

use egui::{Context, Ui};

use crate::loading::{Dialogs, Loader};
use crate::state::{Action, State, Work};
use crate::ui;
use crate::update::UpdateAction;

/// The program without the window around it, so that it also runs in tests and without a screen.
pub(crate) struct App {
    pub(crate) state: State,
    pub(crate) loader: Loader,
}

impl App {
    pub(crate) fn new(ctx: &Context, dialogs: Option<Dialogs>) -> Self {
        ui::look::apply(ctx);
        let repaint = ctx.clone();
        Self {
            state: State::default(),
            loader: Loader::new(move || repaint.request_repaint(), dialogs),
        }
    }

    /// Runs one frame of the user interface. `cpu_seconds` is how long the last one took.
    pub(crate) fn ui(&mut self, ui: &mut Ui, cpu_seconds: Option<f32>) {
        while let Some(action) = self.loader.poll() {
            self.act(action);
        }
        let dropped = ui.input(|input| input.raw.dropped_files.first().cloned());
        if let Some(file) = dropped {
            self.open(file.path().to_owned());
        }
        for action in ui::show(&self.state, ui, cpu_seconds) {
            self.act(action);
            // Show the result at once, not only when the mouse moves again.
            ui.ctx().request_repaint();
        }
    }

    pub(crate) fn open(&mut self, path: PathBuf) {
        self.act(Action::Open(path));
    }

    /// Compares what is shown with another recording.
    pub(crate) fn open_before(&mut self, path: PathBuf) {
        self.act(Action::OpenBefore(path));
    }

    /// Looks for a newer version of the program.
    pub(crate) fn start_updates(&mut self) {
        self.act(Action::Update(UpdateAction::Start));
    }

    /// Saves the recording that is shown, replacing an existing file.
    pub(crate) fn save(&mut self, path: PathBuf) {
        self.act(Action::Save(path));
    }

    /// Waits until nothing is being loaded, analysed, searched, saved or updated any more.
    pub(crate) fn finish_loading(&mut self) {
        while self.state.loading.is_some()
            || self.state.listing()
            || self.state.analysing()
            || self.state.searching()
            || self.state.comparison.work != Work::Nothing
            || self.state.saving.is_some()
            || self.state.storing > 0
            || self.state.updates.busy()
        {
            let Some(action) = self.loader.wait() else {
                return;
            };
            self.act(action);
        }
    }

    pub(crate) fn act(&mut self, action: Action) {
        if let Some(effect) = self.state.apply(action) {
            self.loader.run(effect);
        }
        while let Some(effect) = self.state.next_effect() {
            self.loader.run(effect);
        }
    }
}

/// What was marked while a recording was being saved is written when that is done, also if the
/// window closes meanwhile.
impl Drop for App {
    fn drop(&mut self) {
        loop {
            let actions = self.loader.finish_saving();
            if actions.is_empty() {
                return;
            }
            for action in actions {
                self.act(action);
            }
        }
    }
}
