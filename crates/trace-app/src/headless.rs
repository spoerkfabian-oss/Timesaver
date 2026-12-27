//! Runs the program without a window, for tests and remote control. Input events are the same as
//! in the real window. Time is made up, so that everything is repeatable.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{
    ClippedPrimitive, ColorImage, Context, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit,
    PointerButton, Pos2, RawInput, Rect, Role, TouchPhase, Vec2, ViewportId, accesskit, pos2,
};

use crate::app::App;
use crate::raster::{Textures, paint};

const FRAME_SECONDS: f64 = 1.0 / 60.0;
/// Animations are over after this many frames.
const MAX_FRAMES: u32 = 120;

/// The program without a window.
pub(crate) struct Headless {
    pub(crate) ctx: Context,
    pub(crate) app: App,
    size: Vec2,
    scale: f32,
    time: f64,
    textures: Textures,
    picture: Vec<ClippedPrimitive>,
    /// What the window was told to do, for tests.
    #[cfg(test)]
    pub(crate) commands: Vec<egui::ViewportCommand>,
    /// What a screen reader would see.
    nodes: Vec<(accesskit::NodeId, accesskit::Node)>,
}

impl Headless {
    pub(crate) fn new(size: Vec2, scale: f32) -> Self {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut headless = Self {
            app: App::new(&ctx, None),
            ctx,
            size,
            scale,
            time: 0.0,
            textures: Textures::default(),
            picture: Vec::new(),
            #[cfg(test)]
            commands: Vec::new(),
            nodes: Vec::new(),
        };
        headless.settle();
        headless
    }

    /// Changes the size of the window in points, and how many pixels a point has.
    pub(crate) fn resize(&mut self, size: Vec2, scale: f32) {
        self.size = size;
        self.scale = scale;
        self.settle();
    }

    /// Gives the program some input events in one frame. Returns whether it wants another frame.
    pub(crate) fn frame(&mut self, events: Vec<Event>, dropped: Option<PathBuf>) -> bool {
        self.time += FRAME_SECONDS;
        let mut input = RawInput {
            // Larger points mean that fewer fit into the window.
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                self.size / self.ctx.zoom_factor(),
            )),
            time: Some(self.time),
            predicted_dt: FRAME_SECONDS as f32,
            events,
            ..Default::default()
        };
        if let Some(path) = dropped {
            input.dropped_files.push(Arc::new(Dropped(path)));
        }
        if let Some(viewport) = input.viewports.get_mut(&ViewportId::ROOT) {
            viewport.native_pixels_per_point = Some(self.scale);
        }
        let app = &mut self.app;
        let output = self.ctx.run_ui(input, |ui| app.ui(ui, None));
        self.textures.update(output.textures_delta);
        self.picture = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        if let Some(update) = output.platform_output.accesskit_update {
            self.nodes = update.nodes;
        }
        let root = output.viewport_output.get(&ViewportId::ROOT);
        #[cfg(test)]
        if let Some(root) = root {
            self.commands.extend(root.commands.iter().cloned());
        }
        root.is_some_and(|viewport| viewport.repaint_delay.is_zero())
    }

    /// Gives the program events, one frame each, and waits for all animations.
    pub(crate) fn input(&mut self, events: impl IntoIterator<Item = Event>) {
        for event in events {
            self.frame(vec![event], None);
        }
        self.settle();
    }

    fn settle(&mut self) {
        // The first frame may not know yet that another one is needed.
        self.frame(Vec::new(), None);
        for _ in 0..MAX_FRAMES {
            if !self.frame(Vec::new(), None) {
                break;
            }
        }
    }

    pub(crate) fn move_to(&mut self, pos: Pos2) {
        self.input([Event::PointerMoved(pos)]);
    }

    pub(crate) fn click(&mut self, pos: Pos2, times: u32) {
        let press = [true, false].map(|pressed| button(PointerButton::Primary, pos, pressed));
        let mut events = vec![Event::PointerMoved(pos)];
        for _ in 0..times {
            events.extend(press.clone());
        }
        self.input(events);
        // So that the next click is not taken for a double click.
        self.time += 1.0;
    }

    pub(crate) fn drag(&mut self, from: Pos2, to: Pos2) {
        self.drag_with(PointerButton::Primary, from, to);
    }

    pub(crate) fn drag_with(&mut self, which: PointerButton, from: Pos2, to: Pos2) {
        const STEPS: u8 = 5;
        let mut events = vec![Event::PointerMoved(from), button(which, from, true)];
        events.extend((1..=STEPS).map(|step| {
            let part = f32::from(step) / f32::from(STEPS);
            Event::PointerMoved(from + (to - from) * part)
        }));
        events.push(button(which, to, false));
        self.input(events);
        self.time += 1.0;
    }

    /// Turns the wheel at `pos` by a number of steps.
    pub(crate) fn scroll(&mut self, pos: Pos2, steps: Vec2) {
        self.input([Event::PointerMoved(pos), wheel(steps)]);
    }

    pub(crate) fn key(&mut self, modifiers: Modifiers, key: Key) {
        self.input([true, false].map(|pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        }));
    }

    /// Types text into the field that has the focus.
    pub(crate) fn write(&mut self, text: &str) {
        self.input(text.chars().map(|letter| Event::Text(letter.into())));
    }

    /// Drops a file into the window.
    pub(crate) fn drop_file(&mut self, path: PathBuf) {
        self.frame(Vec::new(), Some(path));
    }

    /// Waits until loading is done.
    pub(crate) fn wait(&mut self) {
        self.app.finish_loading();
        self.settle();
    }

    /// The middle of the button with this text.
    pub(crate) fn button(&self, label: &str) -> Option<Pos2> {
        let (_, node) = self
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::Button && node.label() == Some(label))?;
        let bounds = node.bounds()?;
        Some(pos2(
            ((bounds.x0 + bounds.x1) / 2.0) as f32,
            ((bounds.y0 + bounds.y1) / 2.0) as f32,
        ))
    }

    #[cfg(test)]
    pub(crate) fn height(&self) -> f32 {
        self.size.y
    }

    /// Where a text is, for tests of the layout.
    #[cfg(test)]
    pub(crate) fn place(&self, text: &str) -> Option<Rect> {
        let mut nodes = self.nodes.iter().map(|(_, node)| node);
        let node = nodes.find(|node| node.label().or(node.value()) == Some(text))?;
        let bounds = node.bounds()?;
        Some(Rect::from_min_max(
            pos2(bounds.x0 as f32, bounds.y0 as f32),
            pos2(bounds.x1 as f32, bounds.y1 as f32),
        ))
    }

    /// All texts that a screen reader would read.
    #[cfg(test)]
    pub(crate) fn texts(&self) -> Vec<&str> {
        let nodes = self.nodes.iter();
        nodes
            .filter_map(|(_, node)| node.label().or(node.value()))
            .collect()
    }

    pub(crate) fn screenshot(&self) -> ColorImage {
        let [width, height] = (self.size * self.scale).round().into();
        let size = [width as usize, height as usize];
        let scale = self.scale * self.ctx.zoom_factor();
        paint(&self.picture, &self.textures, size, scale)
    }
}

fn button(button: PointerButton, pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// Turns the mouse wheel by a number of steps.
pub(crate) fn wheel(steps: Vec2) -> Event {
    Event::MouseWheel {
        unit: MouseWheelUnit::Line,
        delta: steps,
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Modifiers::NONE,
    }
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|error| error.to_string())
    }
}
