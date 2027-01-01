//! The book that explains the program: chapters on the left, short texts with pictures on the right.

mod chapters;
mod chapters_de;
mod pictures;

use egui::{Align, Grid, Key, Label, Layout, Modifiers, RichText, ScrollArea, Ui};

use self::chapters::{Block, Chapter, Try};
use super::look;
use crate::language::{tr, trf};
use crate::state::{Action, State};

const LIST_WIDTH: f32 = 170.0;
/// Longer lines are tiring to read.
const TEXT_WIDTH: f32 = 600.0;

/// The chapters in the language of the window.
fn chapters() -> &'static [Chapter] {
    tr!(chapters::CHAPTERS, chapters_de::CHAPTERS)
}

pub(super) fn show(chapter: usize, state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    let Some(open) = chapters().get(chapter) else {
        return;
    };
    let area = look::top_area(ui).outer_margin(0.0);
    area.show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        ui.horizontal(|ui| {
            ui.strong(tr!("Learn Timesaver", "Timesaver lernen"));
            ui.weak(trf!(
                "Chapter {} of {}",
                "Kapitel {} von {}",
                chapter + 1,
                chapters().len()
            ));
            if ui
                .button(tr!("Close", "Schließen"))
                .on_hover_text(tr!("Esc key", "Taste Esc"))
                .clicked()
            {
                actions.push(Action::Read(None));
            }
        });
        ui.separator();
        ui.horizontal_top(|ui| {
            // Scroll areas take the direction from outside, which is sideways here.
            let down = Layout::top_down(Align::Min);
            ScrollArea::vertical()
                .id_salt("chapters")
                .max_width(LIST_WIDTH)
                .show(ui, |ui| {
                    ui.with_layout(down, |ui| {
                        ui.set_width(LIST_WIDTH);
                        for (position, one) in chapters().iter().enumerate() {
                            let title = format!("{}  {}", position + 1, one.title);
                            if ui.selectable_label(position == chapter, title).clicked() {
                                actions.push(Action::Read(Some(position)));
                            }
                        }
                    });
                });
            ui.separator();
            // Each chapter begins at its top.
            ScrollArea::vertical()
                .id_salt(("chapter", chapter))
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.with_layout(down, |ui| {
                        ui.set_max_width(TEXT_WIDTH.min(ui.available_width() - 10.0));
                        ui.heading(open.title);
                        for block in open.blocks {
                            ui.add_space(4.0);
                            draw(block, state, ui, actions);
                        }
                        ui.add_space(12.0);
                        turn(chapter, ui, actions);
                        ui.add_space(12.0);
                    });
                });
        });
    });
}

fn draw(block: &Block, state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    match block {
        Block::Text(text) => _ = ui.label(*text),
        Block::Title(text) => {
            ui.add_space(4.0);
            ui.strong(*text);
        }
        Block::Steps(steps) => {
            for (position, step) in steps.iter().enumerate() {
                point(&format!("{}.", position + 1), step, ui);
            }
        }
        Block::Points(points) => {
            for text in *points {
                point("•", text, ui);
            }
        }
        Block::Table(rows) => {
            let grid = Grid::new(rows.as_ptr()).num_columns(2).spacing([18.0, 5.0]);
            grid.show(ui, |ui| {
                for (left, right) in *rows {
                    ui.add(Label::new(RichText::new(*left).strong()).extend());
                    ui.add(Label::new(*right).wrap());
                    ui.end_row();
                }
            });
        }
        Block::Code(text) => {
            let frame = egui::Frame::new()
                .fill(look::colors(ui).sunken)
                .inner_margin(8.0);
            frame.show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.add(Label::new(RichText::new(*text).monospace()).wrap());
            });
        }
        Block::Picture(picture) => pictures::draw(picture, ui),
        Block::Try(what) => {
            let (text, action) = match what {
                Try::Demo => (
                    tr!("Show me the demo", "Zeig mir die Demo"),
                    Action::LoadDemo,
                ),
                // Starting again would throw away what is being recorded.
                Try::Live if state.live.is_some() => (
                    tr!("Back to the program", "Zurück zum Programm"),
                    Action::Read(None),
                ),
                Try::Live => (
                    tr!("Watch a program now", "Jetzt einem Programm zusehen"),
                    Action::StartLive,
                ),
                Try::Recordings => (
                    tr!("Look for recordings", "Nach Aufnahmen sehen"),
                    Action::OpenRecordings,
                ),
            };
            if ui.button(text).clicked() {
                actions.push(action);
            }
        }
    }
}

/// A line that begins with a number or a dot and is indented.
fn point(sign: &str, text: &str, ui: &mut Ui) {
    ui.horizontal_top(|ui| {
        ui.add_sized([18.0, 16.0], Label::new(sign));
        ui.add(Label::new(text).wrap());
    });
}

/// The buttons to the chapters before and after.
fn turn(chapter: usize, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        let before = chapter.checked_sub(1);
        for (word, position) in [
            (tr!("Back", "Zurück"), before),
            (tr!("Next", "Weiter"), chapter.checked_add(1)),
        ] {
            let Some(position) = position else { continue };
            if let Some(one) = chapters().get(position)
                && ui.button(format!("{word}: {}", one.title)).clicked()
            {
                actions.push(Action::Read(Some(position)));
            }
        }
    });
}

/// The keys while the book is open.
pub(super) fn keys(chapter: usize, ui: &Ui, actions: &mut Vec<Action>) {
    let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
    if pressed(Key::Escape) {
        actions.push(Action::Read(None));
    } else if pressed(Key::ArrowRight) && chapter + 1 < chapters().len() {
        actions.push(Action::Read(Some(chapter + 1)));
    } else if pressed(Key::ArrowLeft) && chapter > 0 {
        actions.push(Action::Read(Some(chapter - 1)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::Headless;
    use egui::vec2;

    /// All texts of a chapter.
    fn texts(blocks: &[Block]) -> Vec<&'static str> {
        let mut all = Vec::new();
        for block in blocks {
            match *block {
                Block::Text(text) | Block::Title(text) => all.push(text),
                Block::Steps(list) | Block::Points(list) => all.extend(list),
                Block::Table(rows) => all.extend(rows.iter().flat_map(|(a, b)| [*a, *b])),
                Block::Code(_) | Block::Picture(_) | Block::Try(_) => {}
            }
        }
        all
    }

    #[test]
    fn every_button_that_the_book_names_exists() {
        const SOURCES: [&str; 12] = [
            include_str!("toolbar.rs"),
            include_str!("analysis.rs"),
            include_str!("search.rs"),
            include_str!("recordings.rs"),
            include_str!("changes.rs"),
            include_str!("limit.rs"),
            include_str!("markers.rs"),
            include_str!("update.rs"),
            include_str!("tables.rs"),
            include_str!("details.rs"),
            include_str!("flame.rs"),
            include_str!("settings.rs"),
        ];
        let mut count = 0;
        let all = chapters::CHAPTERS.iter().chain(chapters_de::CHAPTERS);
        for text in all.flat_map(|chapter| texts(chapter.blocks)) {
            for name in text.split('"').skip(1).step_by(2) {
                let found = SOURCES.iter().any(|source| {
                    // The tests at the end of a file prove nothing.
                    let source = source.split("#[cfg(test)]").next().unwrap_or("");
                    source.contains(&format!("\"{name}\""))
                        // With a number behind it.
                        || source.contains(&format!("\"{name} ({{"))
                });
                assert!(found, "there is no \"{name}\"");
                count += 1;
            }
        }
        assert!(count > 40);
    }

    #[test]
    fn the_german_book_has_the_same_parts() {
        let parts = |chapter: &Chapter| -> Vec<_> {
            let part = |block: &Block| match block {
                Block::Text(_) => ("text", 1),
                Block::Title(_) => ("title", 1),
                Block::Steps(list) => ("steps", list.len()),
                Block::Points(list) => ("points", list.len()),
                Block::Table(rows) => ("table", rows.len()),
                Block::Code(code) => ("code", code.lines().count()),
                Block::Picture(_) => ("picture", 1),
                Block::Try(_) => ("try", 1),
            };
            chapter.blocks.iter().map(part).collect()
        };
        let all = |book: &[Chapter]| book.iter().map(parts).collect::<Vec<_>>();
        assert_eq!(all(chapters_de::CHAPTERS), all(chapters::CHAPTERS));
    }

    #[test]
    fn the_book_opens_and_makes_room_for_what_is_asked_for() {
        let mut program = Headless::new(vec2(1280.0, 720.0), 1.0);
        assert!(program.app.state.book.is_none());
        program.click(program.button("Help").unwrap(), 1);
        program.click(program.button("Learn Timesaver (F1)").unwrap(), 1);
        assert_eq!(program.app.state.book, Some(0));

        program.click(program.button("Next: Look around").unwrap(), 1);
        assert_eq!(program.app.state.book, Some(1));
        program.click(program.button("Back: First steps").unwrap(), 1);
        program.click(program.button("Show me the demo").unwrap(), 1);
        program.wait();
        assert!(program.app.state.book.is_none());
        assert!(program.app.state.document.is_some());

        // The keys belong to the book while it covers the timeline.
        let view = program.app.state.view;
        program.key(Modifiers::NONE, Key::F1);
        assert!(program.button("Show all").is_none());
        program.key(Modifiers::NONE, Key::ArrowRight);
        program.key(Modifiers::NONE, Key::M);
        assert_eq!(program.app.state.book, Some(1));
        program.key(Modifiers::NONE, Key::Escape);
        assert!(program.app.state.book.is_none());
        assert_eq!(program.app.state.view, view);
        assert!(program.app.state.markers.list().is_empty());
        assert!(program.button("Show all").is_some());

        program.key(Modifiers::NONE, Key::F1);
        program.click(program.button("Recordings").unwrap(), 1);
        assert!(program.app.state.book.is_none());
        assert!(program.app.state.recordings.is_some());
    }

    #[test]
    fn a_running_recording_survives_the_book() {
        let mut program = Headless::new(vec2(1280.0, 720.0), 1.0);
        program.app.state = crate::state::tests::with_live();
        let live = chapters()
            .iter()
            .position(|chapter| chapter.title == "Watch a program live");
        assert!(program.app.state.apply(Action::Read(live)).is_none());
        program.wait();
        assert!(program.button("Watch a program now").is_none());
        program.click(program.button("Back to the program").unwrap(), 1);
        assert!(program.app.state.book.is_none());
        assert!(program.app.state.live.is_some());
        assert!(program.app.state.document.is_some());

        // Looking at the newest moment again closes the book too.
        assert!(program.app.state.apply(Action::Read(live)).is_none());
        assert!(program.app.state.apply(Action::Follow).is_none());
        assert!(program.app.state.book.is_none());
    }

    #[test]
    fn all_chapters_fit_into_every_window() {
        for size in [vec2(640.0, 400.0), vec2(1280.0, 720.0)] {
            let mut program = Headless::new(size, 1.0);
            program.key(Modifiers::NONE, Key::F1);
            for (position, chapter) in chapters().iter().enumerate() {
                assert_eq!(program.app.state.book, Some(position));
                let mut above = 0.0;
                for block in chapter.blocks {
                    let mut lowest = above;
                    for text in texts(std::slice::from_ref(block)) {
                        let place = program.place(text).unwrap_or_else(|| panic!("no {text}"));
                        assert!(place.left() > LIST_WIDTH, "{text} at {place}");
                        assert!(place.right() < size.x, "{text} at {place}");
                        assert!(place.top() >= above, "{text} at {place}");
                        lowest = place.bottom().max(lowest);
                    }
                    above = lowest;
                }
                program.key(Modifiers::NONE, Key::ArrowRight);
            }
            // There is nothing after the last one.
            assert_eq!(program.app.state.book, Some(chapters().len() - 1));
        }
    }
}
