//! Connects the state, the user interface and the background work.

use std::path::PathBuf;

use egui::{Context, ThemePreference, Ui, ViewportCommand};
use trace_client::{counter, frame_mark, zone};

use crate::language::{self, Language, problem, trf};
use crate::loading::{Dialogs, Loader, StartCollector};
use crate::own::Own;
use crate::settings::{self, Look, Settings};
use crate::signals::Signals;
use crate::state::{Action, State, Work};
use crate::ui;
use crate::update::UpdateAction;

/// The program without the window around it, so that it also runs in tests and without a screen.
pub(crate) struct App {
    pub(crate) state: State,
    pub(crate) loader: Loader,
    /// The size of everything that the window was last told.
    size: f32,
    /// Whether the window was last told that the system draws its title bar.
    system_frame: bool,
    /// Spoken until the user chooses one.
    system_language: Language,
    /// The recording of this window itself.
    pub(crate) own: Own,
}

impl App {
    pub(crate) fn new(ctx: &Context, dialogs: Option<Dialogs>) -> Self {
        ui::look::apply(ctx);
        let repaint = ctx.clone();
        Self {
            state: State::default(),
            size: ctx.zoom_factor(),
            system_frame: false,
            system_language: Language::default(),
            own: Own::default(),
            loader: Loader::new(move || repaint.request_repaint(), dialogs),
        }
    }

    /// Runs one frame of the user interface. `cpu_seconds` is how long the last one took.
    pub(crate) fn ui(&mut self, ui: &mut Ui, cpu_seconds: Option<f32>) {
        // The live view must not show itself: every picture would make another one necessary.
        let is_on = self.state.measuring == Some(true) && self.state.settings.measure_itself;
        let wanted = is_on && self.state.live.is_none();
        self.own.agree(wanted);
        self.loader.workers = self.own.workers();
        self.picture(ui, cpu_seconds);
        if let Some(seconds) = cpu_seconds {
            counter!("Whole picture ms", f64::from(seconds) * 1e3);
        }
        frame_mark!();
    }

    fn picture(&mut self, ui: &mut Ui, cpu_seconds: Option<f32>) {
        zone!("Picture");
        self.agree_on_language();
        while let Some(action) = self.loader.poll() {
            zone!("Take over results");
            self.act(action);
        }
        self.agree_on_size(ui.ctx());
        self.agree_on_look(ui.ctx());
        let system = self.state.settings.system_frame;
        if self.system_frame != system {
            self.system_frame = system;
            let command = ViewportCommand::Decorations(system);
            ui.ctx().send_viewport_cmd(command);
        }
        let dropped = ui.input(|input| input.raw.dropped_files.first().cloned());
        if let Some(file) = dropped {
            self.open(file.path().to_owned());
        }
        for action in ui::show(&self.state, ui, cpu_seconds) {
            zone!("Do what the user wants");
            self.act(action);
            // Show the result at once, not only when the mouse moves again.
            ui.ctx().request_repaint();
        }
    }

    /// Keeps the settings in this file from now on, and takes over what it contains.
    pub(crate) fn remember(&mut self, file: PathBuf, ctx: &Context) {
        let kept = settings::read(&file).map_err(|error| {
            trf!(
                "The settings in \"{}\" could not be read ({}). All are as at the first \
                     start; the next change renames that file.",
                "Die Einstellungen in \"{}\" ließen sich nicht lesen ({}). Alle sind \
                     wie beim ersten Start; die nächste Änderung benennt diese Datei um.",
                file.display(),
                problem(&error)
            )
        });
        self.loader.settings = Some(file);
        self.act(Action::Remembered(kept));
        // Before the first picture, which would flash in the other look.
        self.agree_on_look(ctx);
    }

    /// Call it first, so that already the first message is in the right language.
    pub(crate) fn speak(&mut self, system: Language, chosen: Option<Language>) {
        self.system_language = system;
        self.state.settings.language = chosen;
        self.agree_on_language();
    }

    /// Everything on this thread, and what it starts, speaks the chosen language from now on.
    fn agree_on_language(&self) {
        let chosen = self.state.settings.language;
        let language = chosen.unwrap_or(self.system_language);
        language::speak(language);
        self.loader.speak(language);
    }

    fn agree_on_look(&self, ctx: &Context) {
        let look = match self.state.settings.look {
            Look::Dark => ThemePreference::Dark,
            Look::Light => ThemePreference::Light,
            Look::System => ThemePreference::System,
        };
        if ctx.options(|options| options.theme_preference) != look {
            ctx.set_theme(look);
            // A picture that is being drawn still has the old look.
            ctx.request_repaint();
        }
    }

    /// Ctrl with + and - changes the size without asking us, so both sides are compared.
    fn agree_on_size(&mut self, ctx: &Context) {
        let shown = ctx.zoom_factor();
        if shown != self.size {
            self.size = shown;
            self.act(Action::Set(Settings {
                size: shown,
                ..self.state.settings.clone()
            }));
        }
        if self.state.settings.size != self.size {
            self.size = self.state.settings.size;
            ctx.set_zoom_factor(self.size);
        }
    }

    pub(crate) fn open(&mut self, path: PathBuf) {
        self.act(Action::Open(path));
    }

    /// Compares what is shown with another recording.
    pub(crate) fn open_before(&mut self, path: PathBuf) {
        self.act(Action::OpenBefore(path));
    }

    /// Looks for a newer version of the program, unless the user has switched that off.
    pub(crate) fn start_updates(&mut self) {
        self.act(Action::Update(if self.state.settings.updates {
            UpdateAction::Start
        } else {
            UpdateAction::TidyUp
        }));
    }

    /// Measures all programs in the background from now on, unless the user has switched that off.
    pub(crate) fn start_measuring(&mut self, signals: Signals, start: StartCollector) {
        self.loader.background = Some((signals, start));
        self.act(Action::Measure(None));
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
            || self.state.reason.is_calculating()
            || self.state.searching()
            || self.state.comparison.work != Work::Nothing
            || self.state.saving.is_some()
            || self.state.storing > 0
            || self.state.switching > 0
            || self.state.reports_busy
            || self.state.settings_storing.is_some()
            || self.state.updates.busy()
        {
            let Some(action) = self.loader.wait() else {
                return;
            };
            self.act(action);
        }
    }

    pub(crate) fn act(&mut self, action: Action) {
        let effect = self.state.apply(action);
        // Before the work begins, whose messages come from other threads.
        self.agree_on_language();
        if let Some(effect) = effect {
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
