//! Uses the program like a person: with real mouse and key events.

use std::collections::BTreeSet;

use egui::{Key, Modifiers, PointerButton, Pos2, pos2, vec2};
use trace_format::{
    Chunk, Ending, Event, EventBlock, EventKind, StringDef, StringId, ThreadId, Timestamp, ZoneId,
};

use crate::analysis::{FrameRef, Tab};
use crate::document::{Document, FRAMES_HEIGHT, TITLE_HEIGHT};
use crate::headless::{Headless, wheel};
use crate::language::Language;
use crate::output::tests::Folder;
use crate::recordings::tests::leave;
use crate::settings::Settings;
use crate::state::{Action, State};

pub(super) const WIDTH: f32 = 1000.0;
pub(super) const HEIGHT: f32 = 700.0;

fn click_button(program: &mut Headless, label: &str) {
    let button = program.button(label);
    program.click(button.unwrap_or_else(|| panic!("no button {label}")), 1);
}

pub(super) fn with_demo() -> Headless {
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    click_button(&mut program, "Load demo");
    program.wait();
    program
}

pub(super) fn state(program: &Headless) -> &State {
    &program.app.state
}

pub(super) fn document(program: &Headless) -> &Document {
    state(program).document.as_ref().unwrap()
}

/// The first zone of the render thread with this name.
fn render_zone(program: &Headless, name: &str) -> ZoneId {
    let trace = &document(program).trace;
    let mut zones = trace.threads[0].zones.iter();
    let index = zones.position(|zone| trace.name(zone.name).text == name);
    ZoneId {
        thread: ThreadId(0),
        index: index.unwrap() as u32,
    }
}

/// The middle of a zone of the render thread, which is the first row.
fn middle(program: &Headless, id: ZoneId) -> Pos2 {
    let state = state(program);
    let (_, zone) = document(program).zone(id).unwrap();
    let x = (state.view.x_of(zone.start) + state.view.x_of(zone.end)) / 2.0;
    let lane =
        TITLE_HEIGHT + FRAMES_HEIGHT + (f64::from(zone.depth) + 0.5) * state.settings.bar_height;
    let top = f64::from(program.height() - super::details::HEIGHT) - state.height;
    pos2(x as f32, (top + lane - state.scroll) as f32)
}

pub(super) fn shows(program: &Headless, text: &str) -> bool {
    program.texts().iter().any(|shown| shown.contains(text))
}

#[test]
fn load_demo_shows_bars_in_their_colors() {
    let program = with_demo();
    assert!(shows(&program, "30006 zones"), "{:?}", program.texts());
    let image = program.screenshot();
    for name in ["Render Frame", "Shadows", "Present"] {
        let id = render_zone(&program, name);
        let document = document(&program);
        let expected = document.label(document.zone(id).unwrap().1.name).color;
        // Near the upper edge, where there is no text.
        let pos = middle(&program, id) - vec2(0.0, 8.0);
        let pixel = image.pixels()[pos.y as usize * image.width() + pos.x as usize];
        assert_eq!(pixel, expected, "{name}");
    }
}

#[test]
fn a_dropped_file_is_opened_and_a_bad_one_explained() {
    let mut program = with_demo();
    program.drop_file("no/such.trace".into());
    program.wait();
    assert!(shows(&program, "such.trace: the trace could not be read"));
    assert!(shows(&program, "30006 zones"));
    click_button(&mut program, "Close message");
    assert!(!shows(&program, "could not be read"));
}

#[test]
fn the_tooltip_explains_a_zone() {
    let mut program = with_demo();
    let shadows = middle(&program, render_zone(&program, "Shadows"));
    program.move_to(shadows);
    assert!(shows(&program, "Shadows"), "{:?}", program.texts());
    assert!(shows(&program, "ms"));
    assert!(shows(&program, "% of Frame 0"));
    program.move_to(pos2(WIDTH - 5.0, HEIGHT - 5.0));
    assert!(!shows(&program, "% of Frame 0"));
}

#[test]
fn a_click_pins_a_zone_and_escape_unpins_it() {
    let mut program = with_demo();
    let shadows = render_zone(&program, "Shadows");
    program.click(middle(&program, shadows), 1);
    assert_eq!(state(&program).pinned, Some(shadows));
    assert!(shows(&program, "Inside: Render Frame"));
    assert!(shows(&program, "Thread: Render Thread"));
    program.key(Modifiers::NONE, Key::Escape);
    assert_eq!(state(&program).pinned, None);

    program.click(middle(&program, shadows), 1);
    click_button(&mut program, "Unpin");
    assert_eq!(state(&program).pinned, None);

    program.click(middle(&program, shadows), 1);
    // The empty space at the very bottom of the timeline.
    let bottom = HEIGHT as f64 - 100.0;
    program.click(pos2(5.0, bottom as f32), 1);
    assert_eq!(state(&program).pinned, None);
}

#[test]
fn dragging_moves_the_view_and_pins_nothing() {
    let mut program = with_demo();
    let before = state(&program).view;
    let from = middle(&program, render_zone(&program, "Present"));
    program.drag(from, from - vec2(90.0, 0.0));
    let after = state(&program).view;
    assert_eq!(state(&program).pinned, None);
    let moved = (after.start_ns - before.start_ns) / before.ns_per_px;
    assert!((moved - 90.0).abs() < 0.5, "{moved}");
    assert_eq!(after.ns_per_px, before.ns_per_px);
}

#[test]
fn dragging_up_scrolls_the_threads() {
    let mut program = with_demo();
    program.resize(vec2(WIDTH, 372.0), 1.0);
    program.drag(pos2(500.0, 272.0), pos2(500.0, 222.0));
    assert_eq!(state(&program).scroll, 50.0);
}

#[test]
fn the_wheel_zooms_around_the_pointer() {
    let mut program = with_demo();
    let before = state(&program).view;
    program.scroll(pos2(300.0, 200.0), vec2(0.0, 3.0));
    let after = state(&program).view;
    assert!(after.ns_per_px < before.ns_per_px * 0.7);
    let moved = after.time_at(300.0) - before.time_at(300.0);
    assert!(moved.abs() < after.ns_per_px, "{moved}");

    program.scroll(pos2(300.0, 200.0), vec2(-2.0, 0.0));
    assert!(state(&program).view.start_ns > after.start_ns);
    assert_eq!(state(&program).view.ns_per_px, after.ns_per_px);
}

#[test]
fn a_double_click_fits_a_zone_and_home_shows_everything() {
    let mut program = with_demo();
    let shadows = render_zone(&program, "Shadows");
    program.click(middle(&program, shadows), 2);
    let (_, zone) = document(&program).zone(shadows).unwrap();
    let view = state(&program).view;
    let width = (zone.duration() as f64) / view.ns_per_px;
    assert!((width - f64::from(WIDTH) / 1.1).abs() < 2.0, "{width}");

    program.key(Modifiers::NONE, Key::Home);
    let view = state(&program).view;
    let end = document(&program).trace.end;
    assert!(view.start_ns < 0.0 && view.x_of(end) < f64::from(WIDTH));
}

#[test]
fn a_double_click_on_joined_zones_zooms_in_once() {
    let mut program = with_demo();
    click_button(&mut program, "Show all");
    let before = state(&program).view.ns_per_px;
    let meshes = middle(&program, render_zone(&program, "Draw Mesh"));
    program.move_to(meshes);
    assert!(shows(&program, "short zones"), "{:?}", program.texts());
    program.click(meshes, 1);
    assert_eq!(state(&program).view.ns_per_px, before);
    program.click(meshes, 2);
    assert!(state(&program).view.ns_per_px < before / 10.0);
    assert_eq!(state(&program).pinned, None);
}

#[test]
fn a_double_click_works_at_the_bottom_of_the_window() {
    let mut program = with_demo();
    // The lane with the shadows is the last visible one.
    program.resize(vec2(WIDTH, 328.0), 1.0);
    let shadows = render_zone(&program, "Shadows");
    let before = state(&program).view.ns_per_px;
    let pos = middle(&program, shadows);
    assert!(pos.y > 328.0 - super::details::HEIGHT - 30.0, "{pos}");
    program.click(pos, 2);
    assert!(state(&program).view.ns_per_px < before / 10.0);
    assert_eq!(state(&program).pinned, Some(shadows));
}

/// Opens a trace with zones on one thread, given as start and end.
pub(super) fn with_zones(name: &str, zones: &[(u64, u64)]) -> Headless {
    let mut builder = trace_core::TraceBuilder::default();
    let strings = vec![StringDef {
        id: StringId(1),
        text: name.to_owned(),
        color: None,
    }];
    let begin = EventKind::ZoneBegin { name: StringId(1) };
    let events = zones.iter().flat_map(|&(start, end)| {
        [(start, begin), (end, EventKind::ZoneEnd)].map(|(time, kind)| Event {
            time: Timestamp(time),
            kind,
        })
    });
    let block = EventBlock {
        thread: ThreadId(0),
        dropped: 0,
        events: events.collect(),
    };
    for chunk in [Chunk::Strings(strings), Chunk::Events(block)] {
        builder.add(chunk).unwrap();
    }
    let trace = builder.finish(Ending::Clean);
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    let document = Document::new("Test".to_owned(), trace);
    let old = program
        .app
        .state
        .apply(Action::Loaded(0, Ok(document.into())));
    assert!(old.is_none());
    program.key(Modifiers::NONE, Key::Home);
    program
}

/// The middle of the first lane of a trace without frames.
fn first_lane(program: &Headless) -> f32 {
    let top = f64::from(program.height() - super::details::HEIGHT) - state(program).height;
    (top + TITLE_HEIGHT + state(program).settings.bar_height / 2.0) as f32
}

#[test]
fn long_names_with_line_breaks_do_not_cover_the_window() {
    let name = "many words\n".repeat(300);
    let mut program = with_zones(&name, &[(0, 1_000)]);
    let height = state(&program).height;
    program.click(pos2(500.0, first_lane(&program)), 1);
    assert!(state(&program).pinned.is_some());
    assert_eq!(state(&program).height, height);
    assert!(program.button("Unpin").is_some());
}

#[test]
fn zones_without_a_duration_can_be_pinned() {
    let mut program = with_zones("Quick", &[(0, 10), (500, 500), (500, 500), (990, 1_000)]);
    let view = state(&program).view;
    let bar = pos2(view.x_of(Timestamp(500)) as f32 + 0.5, first_lane(&program));
    program.move_to(bar);
    assert!(
        shows(&program, "All at the same moment"),
        "{:?}",
        program.texts()
    );
    program.click(bar, 1);
    assert_eq!(state(&program).pinned.map(|zone| zone.index), Some(1));

    // It is marked, also without the pointer.
    program.move_to(pos2(5.0, HEIGHT - 100.0));
    let image = program.screenshot();
    let near =
        (0..4).map(|x| image.pixels()[bar.y as usize * image.width() + bar.x as usize - 2 + x]);
    assert!(near.into_iter().any(|pixel| pixel == egui::Color32::WHITE));
}

#[test]
fn keys_zoom_and_move() {
    let mut program = with_demo();
    let start = state(&program).view;
    program.key(Modifiers::NONE, Key::Plus);
    let zoomed = state(&program).view;
    assert!(zoomed.ns_per_px < start.ns_per_px);
    program.key(Modifiers::NONE, Key::ArrowRight);
    assert!(state(&program).view.start_ns > zoomed.start_ns);
}

#[test]
fn a_very_deep_trace_can_be_drawn() {
    use trace_format::{Compression, TraceWriter};

    let mut events: Vec<_> = (0..100_000)
        .map(|time| Event {
            time: Timestamp(time),
            kind: EventKind::ZoneBegin { name: StringId(1) },
        })
        .collect();
    events.extend((100_000..200_000).map(|time| Event {
        time: Timestamp(time),
        kind: EventKind::ZoneEnd,
    }));
    let mut writer = TraceWriter::new(Vec::new(), Compression::Lz4).unwrap();
    writer.write_events(ThreadId(0), 0, &events).unwrap();
    let bytes = writer.finish(Timestamp(200_000)).unwrap();

    let file = std::env::temp_dir().join(format!("trace-deep-{}.trace", std::process::id()));
    std::fs::write(&file, bytes).unwrap();
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    program.drop_file(file.clone());
    program.wait();
    std::fs::remove_file(file).unwrap();
    assert_eq!(state(&program).error, None);
    program.drag(pos2(500.0, 600.0), pos2(500.0, -1e6));
    assert!(state(&program).scroll > 900_000.0);
    assert!(shows(&program, "100000 zones"));
}

#[test]
fn live_shows_a_running_program_and_keeps_it_afterwards() {
    use trace_client::{Config, Session, frame_mark, zone};

    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    program.app.loader.set_port(0);
    click_button(&mut program, "Live");
    assert!(shows(&program, "Waiting for a program"));

    let address = program.app.loader.live_address().unwrap();
    let session = Session::connect(address, Config::default()).unwrap();
    // On a thread of its own, because the window records what it does itself.
    let (ask, asked) = std::sync::mpsc::channel::<()>();
    let (tell, told) = std::sync::mpsc::channel();
    let handle = session.handle().clone();
    std::thread::spawn(move || {
        handle.register_thread("Game");
        tell.send(()).unwrap();
        for () in asked {
            {
                zone!("Think");
                frame_mark!();
            }
            tell.send(()).unwrap();
        }
    });
    told.recv().unwrap();
    let wait = |program: &mut Headless, done: &dyn Fn(&Headless) -> bool| {
        while !done(program) {
            program.frame(Vec::new(), None);
            std::thread::yield_now();
        }
        program.key(Modifiers::NONE, Key::Escape);
    };
    while !session.handle().is_connected() {
        std::thread::yield_now();
    }
    let work = || {
        ask.send(()).unwrap();
        told.recv().unwrap();
    };
    work();
    wait(&mut program, &|program| state(program).document.is_some());
    assert!(shows(&program, "• Live"), "{:?}", program.texts());
    assert!(shows(&program, "1 zones"), "{:?}", program.texts());
    assert_eq!(&*document(&program).thread_names, ["Game"]);

    // Looking around stops following; the button starts it again.
    assert!(program.button("Follow").is_none());
    click_button(&mut program, "Show all");
    click_button(&mut program, "Follow");
    assert!(program.button("Follow").is_none());

    work();
    session.finish().unwrap();
    wait(&mut program, &|program| {
        !state(program).live.as_ref().unwrap().running
    });
    assert!(shows(&program, "2 zones") && shows(&program, "Waiting"));
    click_button(&mut program, "Stop live");
    wait(&mut program, &|program| state(program).live.is_none());
    assert!(shows(&program, "2 zones") && program.button("Live").is_some());

    // The recording can still be saved; there is no dialog without a window.
    assert!(program.button("Save…").is_some());
    let name = format!("trace-{}-ui.trace", std::process::id());
    let path = std::env::temp_dir().join(&name);
    program.app.save(path.clone());
    program.frame(Vec::new(), None);
    program.wait();
    let loaded = trace_core::load_file(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(loaded.threads[0].zones.len(), 2);
    assert!(shows(&program, &format!("Saved {name}")));

    click_button(&mut program, "Load demo");
    program.wait();
    assert!(program.button("Save…").is_none());
    assert!(!shows(&program, "Saved "));
}

#[test]
fn live_lists_several_programs_and_shows_the_one_that_is_clicked() {
    use trace_core::TraceBuilder;
    use trace_core::live::FrameLine;
    use trace_format::{Chunk, Program as Measured};

    use crate::stream::{Program, Status, Update};

    let program = |id, name: &str, frames| {
        let mut builder = TraceBuilder::default();
        let measured = Measured {
            name: name.to_owned(),
            build: "7".to_owned(),
        };
        builder.add(Chunk::Program(measured)).unwrap();
        let title = format!("{name} 7");
        let trace = builder.finish(trace_format::Ending::Clean);
        Program {
            id,
            name: name.to_owned(),
            connected: true,
            frames,
            dropped: 0,
            document: Some(Document::new(title.clone(), trace).into()),
            title,
        }
    };
    let line = |series: &str, median, spikes| FrameLine {
        series: series.to_owned(),
        thread: "Main".to_owned(),
        count: 60,
        median,
        max: 40_000_000,
        spikes,
    };
    let mut window = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    window.app.loader.set_port(0);
    click_button(&mut window, "Live");
    // Connected, but nothing recorded yet.
    let mut silent = program(1, "Synth", Vec::new());
    silent.document = None;
    let news = Update {
        status: Status::Running,
        programs: vec![silent],
    };
    window.app.act(Action::LiveUpdate(1, news));
    window.frame(Vec::new(), None);
    assert!(shows(&window, "waiting for data") && !shows(&window, "has ended"));

    let programs = vec![
        program(1, "Synth", vec![line("Audio block", 2_000_000, 0)]),
        program(2, "Game", vec![line("Frame", 16_000_000, 3)]),
        program(3, "Game", Vec::new()),
    ];
    let status = Status::Running;
    // The number of the request that "Live" has made.
    let news = Action::LiveUpdate(1, Update { status, programs });
    window.app.act(news);
    window.frame(Vec::new(), None);
    // The latest one is shown first.
    assert!(shows(&window, "• Live") && window.button("Show new recording").is_none());
    assert_eq!(state(&window).programs.shown, Some(3));

    click_button(&mut window, "Programs (3)");
    assert!(shows(&window, "Audio block"), "{:?}", window.texts());
    click_button(
        &mut window,
        "Synth 7: • Live, Audio block, typical 2.00 ms, longest 40.00 ms, 0 spikes",
    );
    assert_eq!(state(&window).programs.shown, Some(1));
    assert_eq!(document(&window).title, "Synth 7");
    // Two with the same name are told apart. The page stays open.
    click_button(
        &mut window,
        "Game 7 #2: • Live, –, typical –, longest –, 0 spikes",
    );
    assert_eq!(state(&window).programs.shown, Some(3));
    // Something else is opened: there is no list any more, and no empty page.
    click_button(&mut window, "Load demo");
    window.wait();
    assert_eq!(state(&window).tab, None);
}

#[test]
fn live_explains_a_port_in_use() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut program = with_demo();
    let port = taken.local_addr().unwrap().port();
    program.app.loader.set_port(port);
    click_button(&mut program, "Live");
    assert!(shows(&program, "cannot be used"), "{:?}", program.texts());
    assert!(shows(&program, "30006 zones") && program.button("Live").is_some());
}

/// Run with `cargo test --release -p trace-app --lib speed -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn speed_of_moving_and_zooming() {
    use trace_core::demo::{DemoConfig, write_demo};

    for frames in [2_100, 36_000] {
        let file = std::env::temp_dir().join(format!("trace-speed-{}.trace", std::process::id()));
        let config = DemoConfig { seed: 1, frames };
        write_demo(std::fs::File::create(&file).unwrap(), config).unwrap();
        let mut program = Headless::new(vec2(1920.0, 1080.0), 1.0);
        program.drop_file(file.clone());
        program.wait();
        std::fs::remove_file(file).unwrap();
        program.key(Modifiers::NONE, Key::Home);
        program.move_to(pos2(900.0, 200.0));

        let mut times: Vec<_> = (0..600)
            .map(|step| {
                let turn = if step < 300 { 0.3 } else { -0.3 };
                let start = std::time::Instant::now();
                program.frame(vec![wheel(vec2(0.2, turn))], None);
                start.elapsed()
            })
            .collect();
        times.sort();
        let zones = document(&program).zones;
        println!(
            "{zones} zones: median {:?}, p99 {:?}, max {:?}",
            times[300], times[594], times[599]
        );
    }
}

#[test]
fn the_smallest_window_still_shows_every_part() {
    let mut program = with_demo();
    program.resize(vec2(640.0, 428.0), 1.0);
    program.click(program.button("Compare").unwrap(), 1);
    program.wait();
    let choose = "Compare the longest with a typical frame";
    program.click(program.button(choose).unwrap(), 1);
    program.wait();
    assert!(state(&program).height >= 50.0, "{}", state(&program).height);
    program.click(program.button("Use whole trace").unwrap(), 1);
    assert_eq!(state(&program).question.frame, None);
}

fn search(program: &mut Headless, text: &str) {
    program.key(Modifiers::CTRL | Modifiers::COMMAND, Key::F);
    program.write(text);
    program.wait();
}

#[test]
fn the_search_highlights_the_hits_and_jumps_between_them() {
    let mut program = with_demo();
    search(&mut program, "shadow");
    let trace = &document(&program).trace;
    let named = |zone: &&trace_core::Zone| trace.name(zone.name).text == "Shadows";
    let count = trace.threads[0].zones.iter().filter(named).count();
    assert!(shows(&program, &format!("{count} hits")));

    let image = program.screenshot();
    let color = |name| {
        let id = render_zone(&program, name);
        let shown = document(&program);
        let pos = middle(&program, id) - vec2(0.0, 8.0);
        let pixel = image.pixels()[pos.y as usize * image.width() + pos.x as usize];
        let own = shown.label(shown.zone(id).unwrap().1.name).color;
        (pixel, own)
    };
    let (hit, own) = color("Shadows");
    assert_eq!(hit, own);
    let (other, own) = color("Present");
    assert_ne!(other, own);

    let first = render_zone(&program, "Shadows");
    program.key(Modifiers::NONE, Key::Enter);
    assert_eq!(state(&program).pinned, Some(first));
    assert!(shows(&program, &format!("1 of {count}")));
    // The field still has the focus.
    program.key(Modifiers::NONE, Key::Enter);
    assert!(shows(&program, &format!("2 of {count}")));
    program.key(Modifiers::SHIFT, Key::Enter);
    program.key(Modifiers::SHIFT, Key::Enter);
    assert!(shows(&program, &format!("{count} of {count}")));
    click_button(&mut program, "Next");
    assert_eq!(state(&program).pinned, Some(first));
    program.key(Modifiers::NONE, Key::Enter);
    assert!(shows(&program, &format!("2 of {count}")));
    click_button(&mut program, "Previous");
    click_button(&mut program, "Previous");
    assert!(shows(&program, &format!("{count} of {count}")));

    let pinned = state(&program).pinned;
    // The new text replaces the old one, wherever the cursor was.
    program.key(Modifiers::NONE, Key::Home);
    search(&mut program, "xyz");
    assert_eq!(state(&program).search.text, "xyz");
    assert!(shows(&program, "Nothing found"));
    program.key(Modifiers::NONE, Key::Escape);
    assert_eq!(state(&program).search.text, "");
    // Escape has only cleared the search.
    assert_eq!(state(&program).pinned, pinned);
    program.key(Modifiers::NONE, Key::Escape);
    assert_eq!(state(&program).pinned, None);
}

#[test]
fn keys_typed_into_the_search_do_not_move_the_view() {
    let mut program = with_demo();
    let before = state(&program).view;
    search(&mut program, "a+-");
    program.key(Modifiers::NONE, Key::Home);
    assert_eq!(state(&program).search.text, "a+-");
    assert_eq!(state(&program).view, before);
}

#[test]
fn a_short_hit_is_visible_in_the_whole_trace() {
    let mut program = with_demo();
    program.key(Modifiers::NONE, Key::Home);
    search(&mut program, "Shadows");
    let image = program.screenshot();
    let color = {
        let shown = document(&program);
        let id = render_zone(&program, "Shadows");
        shown.label(shown.zone(id).unwrap().1.name).color
    };
    let found = image.pixels().iter().filter(|&&pixel| pixel == color);
    assert!(found.count() > 1_000);
}

#[test]
fn before_and_after_shows_what_has_changed() {
    let folder = crate::output::tests::Folder::new("before");
    let file = |name: &str, seed| {
        let path = folder.0.join(name);
        let config = trace_core::demo::DemoConfig { seed, frames: 100 };
        let bytes = trace_core::demo::write_demo(Vec::new(), config).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let mut program = with_demo();
    click_button(&mut program, "Before/After");
    assert!(shows(&program, "See what became faster or slower"));
    program.app.open_before(file("old.trace", 7));
    program.wait();
    assert!(shows(&program, "Before: old.trace"));
    assert!(shows(&program, "30006 zones"));
    for unit in ["per Frame", "per Audio Block"] {
        assert!(shows(&program, unit), "{:?}", program.texts());
    }

    // A click on a row highlights the name.
    let row = |program: &Headless| {
        let texts = program.texts();
        let row = texts.iter().find(|text| text.starts_with("Shadows: "));
        row.unwrap().to_string()
    };
    let shadows = row(&program);
    click_button(&mut program, &shadows);
    program.wait();
    assert_eq!(state(&program).search.text, "Shadows");
    assert!(shows(&program, "600 hits"));

    click_button(&mut program, "Keep to compare");
    assert!(shows(&program, "This recording is kept"));
    program.drop_file(file("new.trace", 8));
    program.wait();
    assert!(shows(&program, "Before: Demo"));
    row(&program);
    click_button(&mut program, "Forget");
    assert!(shows(&program, "See what became faster or slower"));
}

#[test]
fn a_long_file_name_leaves_room_for_the_comparison() {
    let folder = crate::output::tests::Folder::new("long");
    let path = folder.0.join(format!("{}.trace", "very long ".repeat(12)));
    let config = trace_core::demo::DemoConfig {
        seed: 7,
        frames: 20,
    };
    let bytes = trace_core::demo::write_demo(Vec::new(), config).unwrap();
    std::fs::write(&path, bytes).unwrap();
    let mut program = with_demo();
    program.resize(vec2(640.0, 428.0), 1.0);
    click_button(&mut program, "Before/After");
    program.app.open_before(path);
    program.wait();
    assert!(shows(&program, "Before: very long"));
    let texts = program.texts();
    let row = texts.iter().find(|text| text.starts_with("Narrow Phase: "));
    for label in ["Forget", *row.unwrap()] {
        let position = program.button(label).unwrap();
        assert!(position.x < 600.0, "{label}: {position}");
    }
}

/// The position on the ruler of a time.
fn on_ruler(program: &Headless, time: Timestamp) -> Pos2 {
    let state = state(program);
    let top = f64::from(program.height() - super::details::HEIGHT) - state.height;
    let panel = if state.tab.is_some() { 240.0 } else { 0.0 };
    pos2(state.view.x_of(time) as f32, (top - panel - 10.0) as f32)
}

#[test]
fn dragging_on_the_ruler_measures_and_analyses_that_time() {
    let mut program = with_demo();
    let view = state(&program).view;
    let zone = render_zone(&program, "Shadows");
    let (start, end) = {
        let (_, zone) = document(&program).zone(zone).unwrap();
        (zone.start, zone.end)
    };
    // From right to left works too.
    let [from, to] = [end, start].map(|time| on_ruler(&program, time));
    program.drag(from, to);
    assert_eq!(state(&program).view, view);
    assert_eq!(state(&program).pinned, None);
    let range = state(&program).question.range.unwrap();
    let pixel = view.ns_per_px as u64 + 1;
    assert!(
        range.start.0.abs_diff(start.0) <= pixel,
        "{range:?} {start:?}"
    );
    assert!(range.end.0.abs_diff(end.0) <= pixel, "{range:?} {end:?}");

    click_button(&mut program, "Top 10");
    program.wait();
    assert!(shows(&program, "Marked time"));
    // Only what ran at that time.
    assert!(shows(&program, "Shadows: own time"));
    assert!(!shows(&program, "Present: own time"));

    // Escape first unpins, then removes the mark.
    program.click(middle_of(&program, zone), 1);
    assert_eq!(state(&program).pinned, Some(zone));
    program.key(Modifiers::NONE, Key::Escape);
    assert!(state(&program).question.range.is_some());
    program.key(Modifiers::NONE, Key::Escape);
    program.wait();
    assert_eq!(state(&program).question.range, None);
    assert!(shows(&program, "Whole trace"));
    assert!(shows(&program, "Present: own time"));
}

/// The middle of a zone of the render thread while the analysis panel is open.
fn middle_of(program: &Headless, id: ZoneId) -> Pos2 {
    middle(program, id) - vec2(0.0, 240.0)
}

#[test]
fn a_click_on_the_ruler_removes_the_mark_and_a_frame_replaces_it() {
    let mut program = with_demo();
    let mark = |program: &mut Headless| {
        program.drag(pos2(200.0, ruler_y(program)), pos2(400.0, ruler_y(program)));
        assert!(state(program).question.range.is_some());
    };
    mark(&mut program);
    program.click(pos2(300.0, ruler_y(&program)), 1);
    assert_eq!(state(&program).question.range, None);
    // Anywhere with the right button.
    let view = state(&program).view;
    let present = middle(&program, render_zone(&program, "Present"));
    program.drag_with(
        PointerButton::Secondary,
        present,
        present + vec2(50.0, 30.0),
    );
    let range = state(&program).question.range.unwrap();
    assert!((range.duration() as f64 / view.ns_per_px - 50.0).abs() < 2.0);
    assert_eq!((state(&program).view, state(&program).pinned), (view, None));
    let frame = Some(crate::analysis::FrameRef {
        series: 0,
        index: 3,
    });
    program.app.act(Action::SelectFrame(frame));
    let question = state(&program).question;
    assert_eq!((question.range, question.frame), (None, frame));
}

fn ruler_y(program: &Headless) -> f32 {
    on_ruler(program, Timestamp(0)).y
}

fn press(which: PointerButton, pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: which,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

#[test]
fn a_mark_begins_where_the_button_was_pressed_even_if_the_view_moves() {
    let mut program = with_demo();
    let y = ruler_y(&program);
    let (from, to) = (pos2(300.0, y), pos2(500.0, y));
    let time = |program: &Headless, pos: Pos2| state(program).view.time_at(pos.x.into());
    let start = time(&program, from);
    let primary = PointerButton::Primary;
    program.input([egui::Event::PointerMoved(from), press(primary, from, true)]);
    // As a live view does.
    program.app.act(Action::Move { dx: -80.0, dy: 0.0 });
    let end = time(&program, to);
    program.input([egui::Event::PointerMoved(to), press(primary, to, false)]);
    let range = state(&program).question.range.unwrap();
    let pixel = state(&program).view.ns_per_px;
    assert!((range.start.0 as f64 - start).abs() <= pixel);
    assert!((range.end.0 as f64 - end).abs() <= pixel);
}

#[test]
fn the_position_of_the_release_counts() {
    let mut program = with_demo();
    let y = ruler_y(&program);
    let primary = PointerButton::Primary;
    let from = pos2(200.0, y);
    program.input([
        egui::Event::PointerMoved(from),
        press(primary, from, true),
        egui::Event::PointerMoved(pos2(300.0, y)),
    ]);
    // Both in the same frame, as in a slow program.
    let to = pos2(600.0, y);
    let last = vec![egui::Event::PointerMoved(to), press(primary, to, false)];
    program.frame(last, None);
    let view = state(&program).view;
    let length = state(&program).question.range.unwrap().duration() as f64;
    assert!((length / view.ns_per_px - 400.0).abs() < 1.0);
}

#[test]
fn escape_while_marking_changes_nothing() {
    let mut program = with_demo();
    let zone = render_zone(&program, "Shadows");
    program.click(middle(&program, zone), 1);
    let y = ruler_y(&program);
    program.drag(pos2(100.0, y), pos2(150.0, y));
    let before = state(&program).question;
    let (from, to) = (pos2(300.0, y), pos2(500.0, y));
    let primary = PointerButton::Primary;
    program.input([
        egui::Event::PointerMoved(from),
        press(primary, from, true),
        egui::Event::PointerMoved(to),
    ]);
    assert!(state(&program).marking.is_some());
    program.key(Modifiers::NONE, Key::Escape);
    program.input([press(primary, to, false)]);
    assert_eq!(state(&program).marking, None);
    assert_eq!(state(&program).question, before);
    assert_eq!(state(&program).pinned, Some(zone));
}

#[test]
fn a_mark_without_a_length_keeps_the_frame_and_a_mark_keeps_the_chart() {
    let mut program = with_demo();
    // The second series of the demo.
    let frame = Some(crate::analysis::FrameRef {
        series: 1,
        index: 3,
    });
    program.app.act(Action::SelectFrame(frame));
    program.input([]);
    let present = pos2(300.0, 300.0);
    program.drag_with(PointerButton::Secondary, present, present + vec2(0.0, 30.0));
    assert_eq!(state(&program).question.frame, frame);
    let y = ruler_y(&program);
    program.drag(pos2(300.0, y), pos2(500.0, y));
    assert_eq!(state(&program).question.frame, None);
    // The button leads to the other series.
    assert!(program.button("Frame").is_some());
    assert!(program.button("Audio Block").is_none());
}

#[test]
fn the_marked_time_is_highlighted_and_the_wheel_works_on_the_ruler() {
    let mut program = with_demo();
    let y = ruler_y(&program);
    let pixel = |program: &Headless, x: usize, y: usize| {
        let image = program.screenshot();
        image.pixels()[y * image.width() + x]
    };
    // The empty space at the bottom of the timeline, and the ruler away from the text.
    let bottom = HEIGHT as usize - super::details::HEIGHT as usize - 10;
    let before = [
        pixel(&program, 310, bottom),
        pixel(&program, 310, y as usize),
    ];
    program.drag(pos2(300.0, y), pos2(500.0, y));
    program.move_to(pos2(5.0, HEIGHT - 5.0));
    let after = [
        pixel(&program, 310, bottom),
        pixel(&program, 310, y as usize),
    ];
    assert_ne!(before[0], after[0]);
    assert_eq!(after[1], super::look::DARK.selected);

    let zoom = state(&program).view.ns_per_px;
    program.scroll(pos2(400.0, y), vec2(0.0, 1.0));
    assert!(state(&program).view.ns_per_px < zoom);
}

#[test]
fn a_crash_recording_is_found_opened_and_deleted() {
    let folder = Folder::new("ui-recordings");
    drop(leave(&folder.0, "Game", false));
    let mut program = with_demo();
    program.app.loader.recordings = Some(folder.0.clone());
    click_button(&mut program, "Recordings");
    program.wait();
    // The list covers the timeline and everything about it.
    assert!(
        shows(&program, "Crashed or was killed"),
        "{:?}",
        program.texts()
    );
    assert_eq!(program.button("Show all"), None);
    program.key(Modifiers::NONE, Key::Escape);
    assert!(program.button("Show all").is_some());

    click_button(&mut program, "Recordings");
    program.wait();
    let entry = &state(&program)
        .recordings
        .as_ref()
        .unwrap()
        .list
        .as_ref()
        .unwrap()[0];
    let size = crate::format::size(entry.bytes());
    let row = format!("Game 7: Crashed or was killed, just now, {size}");
    click_button(&mut program, &row);
    program.wait();
    assert_eq!(document(&program).title, "Game 7");
    assert!(shows(&program, "⚠ Cut off"));
    // The moment of the crash is in view.
    let end = document(&program).trace.end;
    let x = state(&program).view.x_of(end);
    assert!((0.0..=f64::from(WIDTH)).contains(&x), "{x}");
    assert!(program.button("Save…").is_some());

    click_button(&mut program, "Recordings");
    program.wait();
    click_button(&mut program, "Delete");
    click_button(&mut program, "Keep it");
    assert!(folder.files() > 0);
    click_button(&mut program, "Delete");
    click_button(&mut program, "Delete it");
    program.wait();
    assert_eq!(folder.files(), 0);
    assert!(shows(&program, "There are none"));
    // What was open is still there.
    click_button(&mut program, "Close");
    assert_eq!(document(&program).title, "Game 7");
}

#[test]
fn a_stutter_is_found_and_its_place_is_marked() {
    let folder = Folder::new("ui-stutter");
    let now = std::time::SystemTime::now();
    assert!(crate::stutters::tests::leave(&folder.0, "7", 85, now));
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    program.app.loader.recordings = Some(folder.0.clone());
    click_button(&mut program, "Recordings");
    program.wait();
    let entry = &state(&program).recordings.as_ref().unwrap();
    let size = crate::format::size(entry.list.as_ref().unwrap()[0].bytes());
    let row = format!("My: Game 7: Stuttered, 85 ms, just now, {size}");
    click_button(&mut program, &row);
    program.wait();
    assert_eq!(document(&program).title, "My: Game 7");
    // The stutter is already selected, so it is explained.
    let frame = state(&program).question.frame.unwrap();
    assert_eq!(
        document(&program).frame(frame).map(|frame| frame.range),
        document(&program).focus
    );
    // Whoever wants to keep it for longer.
    assert!(program.button("Save…").is_some());
    // It fills the middle half of the timeline.
    let marker = state(&program).markers.list()[0].range;
    let view = state(&program).view;
    let width = f64::from(WIDTH);
    let (left, right) = (view.x_of(marker.start), view.x_of(marker.end));
    assert!((0.2..0.3).contains(&(left / width)), "{left}");
    assert!((0.7..0.8).contains(&(right / width)), "{right}");
}

#[test]
fn the_measuring_in_the_background_has_a_switch() {
    let folder = Folder::new("ui-measuring");
    let signals = crate::signals::Signals::new(folder.0.clone());
    let text = "Measure all programs, also while this window is closed";
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    click_button(&mut program, "Settings");
    // This window has nothing to do with it.
    assert!(!shows(&program, text));

    program.app.start_measuring(signals.clone(), || Ok(()));
    program.wait();
    assert_eq!(state(&program).measuring, Some(true));
    assert!(shows(&program, text));
    std::fs::write(folder.0.join("collect.off"), "").unwrap();
    // Creative Hub has switched it off meanwhile.
    program.app.act(Action::OpenSettings(true));
    program.wait();
    assert_eq!(state(&program).measuring, Some(false));
    let place = program.place(text).unwrap();
    program.click(place.center(), 1);
    program.wait();
    assert_eq!(state(&program).measuring, Some(true));
    assert!(!signals.is_off());

    program
        .app
        .start_measuring(signals, || Err(std::io::ErrorKind::NotFound.into()));
    program.wait();
    assert_eq!(state(&program).measuring, Some(false));
    assert!(shows(&program, "install it again"));
}

#[test]
fn reports_can_be_connected_and_stopped() {
    let folder = Folder::new("ui-reports");
    let mut program = Headless::new(vec2(WIDTH, 900.0), 1.0);
    program.app.loader.settings = Some(folder.0.join("settings.json"));
    let answers = [(200, r#"{"private": true}"#), (404, "{}"), (201, "{}")];
    let (address, asked) = crate::reports::tests::github(&answers);
    program.app.loader.github = address;
    let signals = crate::signals::Signals::new(folder.0.clone());
    program.app.start_measuring(signals, || Ok(()));
    click_button(&mut program, "Settings");
    program.wait();
    for (label, text) in [("Repository", "me/Notes"), ("Key", "secret-key")] {
        let place = program.place(label).unwrap();
        program.click(place.right_center() + vec2(30.0, 0.0), 1);
        program.frame(vec![egui::Event::Text(text.to_owned())], None);
        program.frame(Vec::new(), None);
    }
    assert!(!shows(&program, "secret-key"));
    click_button(&mut program, "Connect");
    program.wait();
    assert_eq!(asked.lock().unwrap().len(), 3);
    assert!(shows(&program, "me/Notes") && !shows(&program, "That did not work"));
    click_button(&mut program, "Stop sending");
    program.wait();
    assert_eq!(state(&program).reports.repository, None);
    assert!(!folder.0.join("reports.json").exists());
}

#[test]
fn timesaver_measures_itself_only_if_asked_and_never_beside_live() {
    use std::net::{Ipv4Addr, TcpListener};
    let folder = Folder::new("ui-own");
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let mut program = with_demo();
    let signals = crate::signals::Signals::new(folder.0.clone());
    program.app.start_measuring(signals, || Ok(()));
    program.app.own.address = Some(listener.local_addr().unwrap());
    program.wait();
    let is_on = |program: &Headless| program.app.own.is_on();
    assert!(!is_on(&program));

    click_button(&mut program, "Settings");
    let place = program.place("Measure Timesaver itself too").unwrap();
    program.click(place.center(), 1);
    program.frame(Vec::new(), None);
    let receiving = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        trace_core::load(stream).unwrap()
    });
    while !program.app.own.is_received() {
        std::thread::yield_now();
    }
    for _ in 0..3 {
        // Slow work on threads of its own, one after the other.
        program.app.act(Action::LoadDemo);
        program.frame(Vec::new(), None);
        program.wait();
    }
    program.app.loader.set_port(0);
    program.app.act(Action::StartLive);
    program.frame(Vec::new(), None);
    assert!(!is_on(&program));
    // Nor without the measuring in the background.
    program.app.act(Action::StopLive);
    program.app.state.live = None;
    program.app.act(Action::Measuring(false, None));
    program.frame(Vec::new(), None);
    assert!(!is_on(&program));

    let trace = receiving.join().unwrap();
    assert_eq!(trace.program.as_ref().unwrap().name, "Timesaver");
    assert!(trace.frame_series[0].marks.len() >= 3);
    let zones = trace.threads[0].zones.iter();
    let names: Vec<_> = zones.map(|zone| &*trace.name(zone.name).text).collect();
    for name in ["Picture", "Toolbar", "Timeline", "Frame chart"] {
        assert!(names.contains(&name), "{names:?}");
    }
    let work = trace.threads.iter().filter(|one| one.name == "Slow work");
    let zones = work.flat_map(|thread| &thread.zones);
    let names = zones.map(|zone| &*trace.name(zone.name).text);
    assert_eq!(names.filter(|name| *name == "Open a recording").count(), 3);
}

#[test]
fn a_recording_that_cannot_be_deleted_or_listed_is_explained() {
    let folder = Folder::new("ui-recordings-busy");
    let mut own = Some(leave(&folder.0, "Game", false));
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    program.app.loader.recordings = Some(folder.0.clone());
    click_button(&mut program, "Recordings");
    program.wait();
    assert!(shows(&program, "Still running"));
    // The button is off, but the program may also have started writing since.
    program.app.act(Action::AskDelete(Some(0)));
    program.app.act(Action::DeleteRecording);
    program.wait();
    assert!(shows(&program, "Game 7 is still running"));
    assert!(shows(&program, "Still running"));
    drop(own.take());

    program.app.loader.recordings = None;
    click_button(&mut program, "Recordings");
    program.wait();
    assert!(shows(&program, "names no folder"));
    assert!(state(&program).recordings.is_none());
}

/// The names, starts and lengths of all markers.
fn markers(program: &Headless) -> Vec<(String, u64, u64)> {
    let list = state(program).markers.list().iter();
    list.map(|one| (one.name.clone(), one.range.start.0, one.range.duration()))
        .collect()
}

#[test]
fn markers_are_named_kept_with_the_file_and_found_again() {
    let folder = Folder::new("ui-markers");
    let file = folder.0.join("game.trace");
    let demo = trace_core::demo::write_demo(Vec::new(), Default::default()).unwrap();
    std::fs::write(&file, demo).unwrap();
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    let open = |program: &mut Headless| {
        program.drop_file(file.clone());
        program.wait();
        assert_eq!(state(program).error, None);
    };
    open(&mut program);
    assert_eq!(folder.files(), 1);

    // Under the mouse. The name can be typed at once, and typing does not make another marker.
    let place = pos2(600.0, ruler_y(&program) + 60.0);
    let time = state(&program).view.time_at(600.0) as u64;
    program.move_to(place);
    program.key(Modifiers::NONE, Key::M);
    program.write("Mammoth");
    program.key(Modifiers::NONE, Key::Enter);
    assert_eq!(markers(&program), [("Mammoth".to_owned(), time, 0)]);

    // A stretch that was measured, and a zone that was clicked.
    let [from, to] = [200.0, 400.0].map(|x| pos2(x, ruler_y(&program)));
    program.drag(from, to);
    let range = state(&program).question.range.unwrap();
    program.key(Modifiers::NONE, Key::M);
    let measured = ("Marker 1".to_owned(), range.start.0, range.duration());
    assert_eq!(markers(&program)[0], measured);
    assert_eq!(state(&program).question.range, None);
    program.key(Modifiers::NONE, Key::Enter);
    let zone = render_zone(&program, "Shadows");
    program.app.act(Action::Pin(zone));
    click_button(&mut program, "Add marker");
    let (_, shadows) = document(&program).zone(zone).unwrap();
    let marked = ("Marker 2".to_owned(), shadows.start.0, shadows.duration());
    assert!(markers(&program).contains(&marked));
    // The zone is still pinned, but it has its marker. So this is about the place under the mouse.
    program.key(Modifiers::NONE, Key::Enter);
    program.move_to(place);
    program.key(Modifiers::NONE, Key::M);
    assert!(markers(&program).contains(&("Marker 3".to_owned(), time, 0)));

    program.wait();
    let before = markers(&program);
    let mut again = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    open(&mut again);
    assert_eq!(markers(&again), before);
    click_button(&mut again, "Markers");
    assert!(shows(&again, "Kept in game.markers.csv"));
    // The first one is in the middle afterwards, also from far away.
    again.key(Modifiers::NONE, Key::Home);
    click_button(&mut again, &format!("Show {}", before[0].0));
    let start = state(&again).view.x_of(Timestamp(before[0].1));
    assert!((0.0..500.0).contains(&start), "{start}");

    for (name, ..) in &before {
        click_button(&mut again, &format!("Delete {name}"));
    }
    again.wait();
    assert_eq!(folder.files(), 1);
}

#[test]
fn a_marker_is_visible_in_its_color() {
    let mut program = with_demo();
    let place = pos2(600.0, ruler_y(&program) + 60.0);
    program.move_to(place);
    program.key(Modifiers::NONE, Key::M);
    let color = |program: &Headless| {
        let expected = state(program).markers.list()[0].color;
        let image = program.screenshot();
        let y = ruler_y(program) as usize + 6;
        // Behind the text, near the edge of the name on the ruler.
        (image.pixels()[y * image.width() + 602], expected)
    };
    let (shown, first) = color(&program);
    assert_eq!(shown, first);
    click_button(&mut program, "Change colour");
    let (shown, second) = color(&program);
    assert_eq!(shown, second);
    assert_ne!(first, second);
    assert!(shows(&program, "Not kept"));
}

#[test]
fn a_damaged_list_of_markers_is_explained_and_not_replaced() {
    let folder = Folder::new("ui-markers-damaged");
    let (trace, list) = (folder.0.join("a.trace"), folder.0.join("a.markers.csv"));
    let demo = trace_core::demo::write_demo(Vec::new(), Default::default()).unwrap();
    std::fs::write(&trace, demo).unwrap();
    std::fs::write(&list, "something else").unwrap();
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    program.drop_file(trace);
    program.wait();
    assert!(shows(&program, "30006 zones"));
    assert!(shows(&program, "will not be changed"));
    click_button(&mut program, "Markers");
    click_button(&mut program, "Add marker");
    program.wait();
    assert_eq!(markers(&program).len(), 1);
    assert_eq!(std::fs::read_to_string(&list).unwrap(), "something else");
}

#[test]
fn a_recording_is_saved_with_its_markers() {
    let folder = Folder::new("ui-markers-recording");
    let kept = Folder::new("ui-markers-crash");
    drop(leave(&kept.0, "Game", false));
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    program.app.loader.recordings = Some(kept.0.clone());
    click_button(&mut program, "Recordings");
    program.wait();
    program.app.act(Action::OpenRecording(0));
    program.wait();
    click_button(&mut program, "Markers");
    click_button(&mut program, "Add marker");
    assert!(shows(&program, "to keep the recording with its markers"));

    std::fs::write(folder.0.join("crash.markers.csv"), "of somebody else").unwrap();
    program.app.save(folder.0.join("crash.trace"));
    // While it is being saved.
    click_button(&mut program, "Add marker");
    program.wait();
    assert!(shows(&program, "Kept in crash.markers.csv"));
    let before = markers(&program);
    assert_eq!(before.len(), 2);
    let old = std::fs::read_to_string(folder.0.join("crash.markers.old1.csv"));
    assert_eq!(old.unwrap(), "of somebody else");
    program.drop_file(folder.0.join("crash.trace"));
    program.wait();
    assert_eq!(markers(&program), before);

    // Each trace lets the user type a name, also for its first marker.
    program.key(Modifiers::NONE, Key::M);
    program.write("mmm");
    assert_eq!(markers(&program).len(), 3);
    click_button(&mut program, "Load demo");
    program.wait();
    program.key(Modifiers::NONE, Key::M);
    program.write("mmm");
    let list = markers(&program);
    assert_eq!((list.len(), &*list[0].0), (1, "mmm"));
}

#[test]
fn closing_the_window_while_saving_loses_no_marker() {
    let folder = Folder::new("ui-markers-closed");
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    let recording = crate::recording::tests::recorded(100_000);
    let loaded = Action::Loaded(0, Ok(std::sync::Arc::new(recording)));
    program.app.act(loaded);
    program.app.act(Action::Save(folder.0.join("a.trace")));
    program.app.act(Action::AddMarker(None));
    drop(program);
    let list = std::fs::read_to_string(folder.0.join("a.markers.csv"));
    assert!(list.unwrap().contains("Marker 1"));
}

#[test]
fn a_stutter_is_explained_when_it_is_selected() {
    let mut program = with_demo();
    let frame = |index| Action::SelectFrame(Some(FrameRef { series: 0, index }));
    program.app.act(frame(60));
    program.wait();
    assert!(shows(&program, "Frame 60: "));
    assert!(shows(&program, "Load Texture took "));
    assert!(shows(&program, " and is usually not there"));
    click_button(&mut program, "Show the cause");
    let zone = state(&program).pinned.unwrap();
    let (_, zone) = document(&program).zone(zone).unwrap();
    assert_eq!(document(&program).label(zone.name).text, "Load Texture");
    assert!(shows(&program, "Zoom to zone"));

    // Another frame takes the place of the bar.
    program.app.act(frame(110));
    program.wait();
    assert!(shows(&program, "Wait for Physics took "));
    assert!(shows(
        &program,
        "Meanwhile on Physics Thread: Narrow Phase took "
    ));
    program.app.act(frame(3));
    program.wait();
    assert!(shows(&program, "Not longer than usual here"));
    assert!(program.button("Show the cause").is_none());
    // The same frame of another recording is asked about again.
    program.app.act(Action::LoadDemo);
    program.wait();
    assert!(shows(&program, "Click a bar to see its details"));
    program.app.act(frame(3));
    program.wait();
    assert!(shows(&program, "Not longer than usual here"));
}

#[test]
fn a_tiny_window_draws_everything() {
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    click_button(&mut program, "Load demo");
    click_button(&mut program, "Settings");
    // Some window managers ignore the smallest size that a program wants.
    for size in [vec2(300.0, 200.0), vec2(30.0, 20.0), vec2(1.0, 1.0)] {
        program.resize(size, 1.0);
        program.wait();
    }
    program.resize(vec2(WIDTH, HEIGHT), 1.0);
    assert!(program.button("Back to normal").is_some());
}

#[test]
fn nothing_in_the_settings_is_cut_off_in_a_narrow_window() {
    for (width, below) in [(700.0, true), (1000.0, false)] {
        let mut program = Headless::new(vec2(width, 1100.0), 1.0);
        click_button(&mut program, "Settings");
        click_button(&mut program, "Deutsch");
        // The German choices are the widest. They stand below the names if there is no room beside.
        let [first, last] = ["Kleiner", "Groß"].map(|name| program.button(name).unwrap());
        assert!(last.x + 40.0 < width, "{last:?}");
        assert_eq!(first.x < 200.0, below, "{first:?}");
    }
}

#[test]
fn the_settings_stay_in_place_when_the_language_changes() {
    let mut program = Headless::new(vec2(1600.0, 1000.0), 1.0);
    click_button(&mut program, "Settings");
    let title = |program: &Headless| program.button("English").unwrap();
    let before = title(&program);
    program.drag(before - vec2(250.0, 115.0), before - vec2(450.0, 75.0));
    let moved = title(&program);
    assert!(moved.x < before.x - 100.0, "{before} {moved}");
    click_button(&mut program, "Deutsch");
    assert!((title(&program).y - moved.y).abs() < 1.0);
    assert!((title(&program).x - moved.x).abs() < 60.0);
}

#[test]
fn the_window_speaks_like_the_computer_until_a_language_is_chosen() {
    let folder = Folder::new("ui-system-language");
    let file = folder.0.join("settings.json");
    let start = |file: &std::path::Path| {
        let mut program = Headless::new(vec2(WIDTH, 1100.0), 1.0);
        program.app.speak(Language::German, None);
        program.app.remember(file.to_owned(), &program.ctx);
        program.wait();
        program
    };
    // What build-31 wrote without being asked is no choice.
    std::fs::write(&file, "{\"language\": \"en\"}").unwrap();
    let mut program = start(&file);
    click_button(&mut program, "Einstellungen");
    // Another setting does not choose a language.
    click_button(&mut program, "Hell");
    drop(program);
    let mut program = start(&file);
    assert_eq!(state(&program).settings.language, None);
    click_button(&mut program, "Einstellungen");
    click_button(&mut program, "English");
    assert!(program.button("Load demo").is_some());
    drop(program);
    assert!(start(&file).button("Load demo").is_some());

    // Messages from before the settings are read.
    std::fs::write(&file, "damaged").unwrap();
    assert!(shows(&start(&file), "ließen sich nicht lesen"));
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    program.app.speak(Language::German, Some(Language::English));
    program.app.open(folder.0.join("missing.trace"));
    program.wait();
    assert!(
        shows(&program, "the trace could not be read"),
        "{:?}",
        program.texts()
    );

    std::fs::write(&file, "{\"language\": \"de\"}").unwrap();
    assert_eq!(
        start(&file).app.state.settings.language,
        Some(Language::German)
    );
}

/// Everything that can be read on all pages that need no other program.
fn all_texts(language: Language) -> Vec<BTreeSet<String>> {
    let mut all = Vec::new();
    let mut look = |program: &Headless| {
        let texts = program.texts().into_iter().map(str::to_owned);
        all.push(texts.collect());
    };
    let mut program = Headless::new(vec2(1600.0, 1000.0), 1.0);
    program.app.act(Action::Set(Settings {
        language: Some(language),
        ..Settings::default()
    }));
    program.wait();
    look(&program);
    for chapter in 0..11 {
        program.app.act(Action::Read(Some(chapter)));
        program.wait();
        look(&program);
    }
    let folder = Folder::new("ui-language");
    program.app.loader.recordings = Some(folder.0.clone());
    program.app.act(Action::OpenRecordings);
    program.wait();
    look(&program);
    program.app.act(Action::LoadDemo);
    program.wait();
    for index in [3, 60, 110] {
        let frame = FrameRef { series: 0, index };
        program.app.act(Action::SelectFrame(Some(frame)));
        program.wait();
        look(&program);
    }
    let marked = program.app.state.view.start_ns as u64;
    program.app.act(Action::AddMarker(Some(Timestamp(marked))));
    program.app.act(Action::SetLimit(0, Some(20_000_000)));
    for tab in [
        Tab::Flame,
        Tab::Top,
        Tab::Compare,
        Tab::Changes,
        Tab::Limit,
        Tab::Markers,
        Tab::Programs,
    ] {
        program.app.act(Action::OpenTab(Some(tab)));
        program.wait();
        look(&program);
    }
    program.app.act(Action::KeepAsBefore);
    program.app.act(Action::OpenTab(Some(Tab::Changes)));
    program.app.act(Action::OpenSettings(true));
    program.app.state.measuring = Some(true);
    program.wait();
    look(&program);
    let zone = render_zone(&program, "Shadows");
    program.app.act(Action::OpenSettings(false));
    program.app.act(Action::Reveal(zone));
    program.app.act(Action::Search("Shadows".to_owned()));
    program.wait();
    look(&program);
    all
}

#[test]
fn every_text_is_also_there_in_german() {
    // Names, units, code and words that are the same in both languages.
    const SAME: [&str; 42] = [
        "",
        "\n",
        "•",
        "1 s",
        "5 s",
        "100 %",
        "s",
        "ms",
        "µs",
        "ns",
        "1.",
        "2.",
        "3.",
        "4.",
        "5.",
        "Audio Block",
        "Demo",
        "Demo: Frame",
        "Frame",
        "Frame 110",
        "Shadows",
        "Deutsch",
        "English",
        "Live",
        "Name",
        "Normal",
        "Repository",
        "Thread",
        "Top 10",
        "Trace",
        "Zone",
        "C++",
        "Rust",
        "Esc",
        "F1",
        "M",
        "github.com/spoerkfabian-oss/Timesaver.",
        "0 ms",
        "5 ms",
        "10 ms",
        "Render",
        // The window library says this to screen readers only.
        "Close window",
    ];
    let is_code = |text: &str| text.contains("::") || text.contains("()");
    let (english, german) = (all_texts(Language::English), all_texts(Language::German));
    assert_eq!(english.len(), german.len());
    let mut left = BTreeSet::new();
    for (english, german) in english.iter().zip(&german) {
        left.extend(
            english
                .intersection(german)
                .filter(|text| !SAME.contains(&text.as_str()) && !is_code(text)),
        );
    }
    assert!(left.is_empty(), "{left:#?}");
}

#[test]
fn settings_count_at_once_and_after_the_next_start() {
    let folder = std::env::temp_dir().join(format!("timesaver-choices-{}", std::process::id()));
    // Left over from a crashed test.
    let _ = std::fs::remove_dir_all(&folder);
    let file = folder.join("settings.json");
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    program.app.remember(file.clone(), &program.ctx);
    click_button(&mut program, "Load demo");
    program.wait();
    click_button(&mut program, "Limit");
    program.wait();
    click_button(&mut program, "Set limit");
    click_button(&mut program, "Settings");
    click_button(&mut program, "Larger");
    click_button(&mut program, "High");
    click_button(&mut program, "Light");
    click_button(&mut program, "Larger");
    assert_eq!(program.ctx.zoom_factor(), 1.2);
    // The key of the window itself counts as well.
    program.key(Modifiers::COMMAND, Key::Minus);
    let settings = state(&program).settings.clone();
    assert!((settings.size - 1.1).abs() < 0.001, "{settings:?}");
    assert_eq!(settings.page_height, 400.0);
    program.key(Modifiers::NONE, Key::Escape);
    assert!(program.button("Show all").is_some());
    // Closing the window waits for the file.
    drop(program);

    let mut again = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    again.app.remember(file, &again.ctx);
    // Already before the first picture.
    let look = again.ctx.options(|options| options.theme_preference);
    assert_eq!(look, egui::ThemePreference::Light);
    again.frame(Vec::new(), None);
    again.frame(Vec::new(), None);
    assert_eq!(state(&again).settings, settings);
    assert_eq!(again.ctx.zoom_factor(), settings.size);
    let limits = state(&again).limits.all().clone();
    assert_eq!(limits.len(), 1);
    // Trying it with the demo changes nothing for real programs.
    assert!(
        limits
            .keys()
            .all(|frames| frames.program.as_deref() == Some("Demo"))
    );
    // Everything fits without scrolling.
    again.resize(vec2(WIDTH, 1100.0), 1.0);
    click_button(&mut again, "Settings");
    let name = limits.keys().next().unwrap().title();
    click_button(&mut again, &format!("Forget {name}"));
    click_button(&mut again, "Back to normal");
    assert!(state(&again).limits.all().is_empty());
    assert_eq!(state(&again).settings, Default::default());
    drop(again);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn escape_ends_typing_before_it_closes_the_settings() {
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    click_button(&mut program, "Settings");
    let field = program.place("Low").unwrap().left_center() - vec2(40.0, 0.0);
    program.click(field, 1);
    assert!(program.ctx.egui_wants_keyboard_input());
    program.key(Modifiers::NONE, Key::Escape);
    assert!(state(&program).settings_open);
    assert!(!program.ctx.egui_wants_keyboard_input());
    program.key(Modifiers::NONE, Key::Escape);
    assert!(!state(&program).settings_open);
}

#[test]
fn the_search_for_updates_can_be_switched_off() {
    use crate::settings::Settings;
    use crate::update::Step;
    for updates in [true, false] {
        let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
        // Not a build that can be updated, so there is no real request.
        program.app.act(Action::Set(Settings {
            updates,
            ..Settings::default()
        }));
        program.app.start_updates();
        let checking = matches!(state(&program).updates.step, Step::Checking { .. });
        assert_eq!(checking, updates);
    }
}

#[test]
fn bars_have_the_chosen_height() {
    let mut program = with_demo();
    let zone = render_zone(&program, "Shadows");
    for height in [12.0, 45.0] {
        program.app.act(Action::Set(crate::settings::Settings {
            bar_height: height,
            ..Default::default()
        }));
        program.input([]);
        // The click finds the bar at its new place.
        program.click(middle(&program, zone), 1);
        assert_eq!(state(&program).pinned, Some(zone));
        program.key(Modifiers::NONE, Key::Escape);
    }
}

#[test]
fn the_settings_are_a_window_beside_the_timeline() {
    let mut program = with_demo();
    click_button(&mut program, "Settings");
    let on_window = program.place("Height of the bars").unwrap().center();
    // Everything fits into the window: the timeline is still seen on the left and on the right.
    let title = program.place("Height of the bars").unwrap();
    let last = program.button("Tall").unwrap();
    assert!(title.left() > 100.0 && last.x < title.left() + 680.0);
    program.click(last, 1);
    assert_eq!(state(&program).settings.bar_height, 30.0);
    // The mouse on the window does nothing to the timeline behind it.
    let view = state(&program).view;
    program.scroll(on_window, vec2(0.0, 3.0));
    program.click(on_window, 1);
    assert_eq!(state(&program).view, view);
    assert_eq!(state(&program).pinned, None);

    // The rest can still be used.
    click_button(&mut program, "Tall");
    let zone = render_zone(&program, "Shadows");
    program.click(middle(&program, zone), 1);
    assert_eq!(state(&program).pinned, Some(zone));
    // Esc closes the window first, and then lets go of the bar.
    // Esc in the name of a marker only ends the typing.
    program.key(Modifiers::NONE, Key::M);
    assert!(program.ctx.egui_wants_keyboard_input());
    program.key(Modifiers::NONE, Key::Escape);
    assert!(state(&program).settings_open);
    program.key(Modifiers::NONE, Key::Escape);
    assert!(!state(&program).settings_open);
    assert_eq!(state(&program).pinned, Some(zone));
    program.key(Modifiers::NONE, Key::Escape);
    assert_eq!(state(&program).pinned, None);
}

#[test]
fn the_size_can_be_changed_back_from_the_largest() {
    let mut program = Headless::new(vec2(1280.0, 720.0), 1.0);
    click_button(&mut program, "Settings");
    let visible = |program: &Headless, label: &str| {
        let place = program.button(label).unwrap();
        let size = vec2(1280.0, 720.0) / program.ctx.zoom_factor();
        assert!(place.x > 0.0 && place.x < size.x - 20.0, "{label} {place}");
        assert!(place.y > 0.0 && place.y < size.y - 20.0, "{label} {place}");
    };
    for _ in 0..20 {
        visible(&program, "Larger");
        click_button(&mut program, "Larger");
    }
    assert_eq!(program.ctx.zoom_factor(), 3.0);
    for _ in 0..20 {
        visible(&program, "Smaller");
        click_button(&mut program, "Smaller");
    }
    assert_eq!(program.ctx.zoom_factor(), 1.0);
}

#[test]
fn escape_in_the_limit_leaves_the_settings_open() {
    let mut program = with_demo();
    click_button(&mut program, "Limit");
    program.wait();
    click_button(&mut program, "Set limit");
    click_button(&mut program, "Settings");
    let button = program.button("Remove limit").unwrap();
    program.click(button - vec2(85.0, 0.0), 1);
    assert!(program.ctx.egui_wants_keyboard_input());
    program.key(Modifiers::NONE, Key::Escape);
    assert!(state(&program).settings_open);
    program.key(Modifiers::NONE, Key::Escape);
    assert!(!state(&program).settings_open);
}

#[test]
fn the_window_can_be_light() {
    let mut program = with_demo();
    click_button(&mut program, "Settings");
    click_button(&mut program, "Light");
    program.key(Modifiers::NONE, Key::Escape);
    let image = program.screenshot();
    // Free space at the bottom of the details, and a bar, which keeps its colour.
    let ground = image.pixels()[image.width() * (image.height() - 3) + 3];
    assert_eq!(ground, super::look::LIGHT.area);
    let zone = render_zone(&program, "Shadows");
    let name = document(&program).zone(zone).unwrap().1.name;
    let color = document(&program).label(name).color;
    let place = middle(&program, zone);
    let row = image.width() * place.y as usize;
    let mut bar = image.pixels()[row..row + image.width()].iter();
    assert!(bar.any(|pixel| *pixel == color));

    click_button(&mut program, "Settings");
    click_button(&mut program, "Dark");
    let image = program.screenshot();
    let ground = image.pixels()[image.width() * (image.height() - 3) + 3];
    assert_eq!(ground, super::look::DARK.area);
}

#[test]
fn the_window_has_its_own_title_bar() {
    use egui::ViewportCommand as Command;
    let mut program = with_demo();
    program.commands.clear();
    let title = program.place("Load demo").unwrap().top() - 15.0;
    for (name, command) in [
        ("Minimize", Command::Minimized(true)),
        ("Maximize", Command::Maximized(true)),
        ("Close", Command::Close),
    ] {
        click_button(&mut program, name);
        assert_eq!(std::mem::take(&mut program.commands), [command]);
    }
    // The corner still closes, and a drag there changes the size.
    let corner = pos2(WIDTH - 1.0, 1.0);
    program.click(corner, 1);
    let commands = std::mem::take(&mut program.commands);
    assert_eq!(commands, [Command::Close]);
    program.drag(corner, corner + vec2(-50.0, 50.0));
    let commands = std::mem::take(&mut program.commands);
    let north_east = egui::ResizeDirection::NorthEast;
    assert_eq!(commands, [Command::BeginResize(north_east)]);
    program.click(pos2(200.0, title), 2);
    let commands = std::mem::take(&mut program.commands);
    assert_eq!(commands, [Command::Maximized(true)]);
    program.drag(pos2(200.0, title), pos2(300.0, title + 50.0));
    let commands = std::mem::take(&mut program.commands);
    assert_eq!(commands, [Command::StartDrag]);
    // The edges lie on top of everything else, and the timeline does not move.
    let view = state(&program).view;
    program.drag(pos2(WIDTH - 2.0, 300.0), pos2(WIDTH - 60.0, 300.0));
    let commands = std::mem::take(&mut program.commands);
    let east = egui::ResizeDirection::East;
    assert_eq!(commands, [Command::BeginResize(east)]);
    assert_eq!(state(&program).view, view);

    click_button(&mut program, "Settings");
    let place = program.place("Use the one of the system").unwrap();
    program.click(place.center(), 1);
    let commands = std::mem::take(&mut program.commands);
    assert_eq!(commands, [Command::Decorations(true)]);
    assert!(program.button("Minimize").is_none());
}
