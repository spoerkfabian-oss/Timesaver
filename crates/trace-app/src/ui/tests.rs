//! Uses the program like a person: with real mouse and key events.

use egui::{Key, Pos2, pos2, vec2};
use trace_format::{ThreadId, ZoneId};

use crate::color;
use crate::document::{Document, FRAMES_HEIGHT, LANE_HEIGHT, TITLE_HEIGHT};
use crate::headless::{Headless, wheel};
use crate::state::State;

const WIDTH: f32 = 1000.0;
const HEIGHT: f32 = 700.0;

fn click_button(program: &mut Headless, label: &str) {
    let button = program.button(label);
    program.click(button.unwrap_or_else(|| panic!("no button {label}")), 1);
}

fn with_demo() -> Headless {
    let mut program = Headless::new(vec2(WIDTH, HEIGHT), 1.0);
    click_button(&mut program, "Load demo");
    program.wait();
    program
}

fn state(program: &Headless) -> &State {
    &program.app.state
}

fn document(program: &Headless) -> &Document {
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

/// The middle of a zone of the render thread, which is the first row. No zone may be pinned,
/// because the details take up space.
fn middle(program: &Headless, id: ZoneId) -> Pos2 {
    let state = state(program);
    let (_, zone) = document(program).zone(id).unwrap();
    let x = (state.view.x_of(zone.start) + state.view.x_of(zone.end)) / 2.0;
    let lane = TITLE_HEIGHT + FRAMES_HEIGHT + (f64::from(zone.depth) + 0.5) * LANE_HEIGHT;
    let top = f64::from(HEIGHT) - state.height;
    pos2(x as f32, (top + lane - state.scroll) as f32)
}

fn shows(program: &Headless, text: &str) -> bool {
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
        let expected = color::of_name(document.trace.name(document.zone(id).unwrap().1.name));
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
    program.key(Key::Escape);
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
    program.resize(vec2(WIDTH, 300.0), 1.0);
    program.drag(pos2(500.0, 250.0), pos2(500.0, 200.0));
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

    program.key(Key::Home);
    let view = state(&program).view;
    let end = document(&program).trace.end;
    assert!(view.start_ns < 0.0 && view.x_of(end) < f64::from(WIDTH));
}

#[test]
fn a_click_on_joined_zones_zooms_in() {
    let mut program = with_demo();
    click_button(&mut program, "Show all");
    let before = state(&program).view.ns_per_px;
    let meshes = middle(&program, render_zone(&program, "Draw Mesh"));
    program.move_to(meshes);
    assert!(shows(&program, "short zones"), "{:?}", program.texts());
    program.click(meshes, 1);
    assert!(state(&program).view.ns_per_px < before / 10.0);
    assert_eq!(state(&program).pinned, None);
}

#[test]
fn keys_zoom_and_move() {
    let mut program = with_demo();
    let start = state(&program).view;
    program.key(Key::Plus);
    let zoomed = state(&program).view;
    assert!(zoomed.ns_per_px < start.ns_per_px);
    program.key(Key::ArrowRight);
    assert!(state(&program).view.start_ns > zoomed.start_ns);
}

#[test]
fn a_very_deep_trace_can_be_drawn() {
    use trace_format::{Compression, Event, EventKind, StringId, Timestamp, TraceWriter};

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
        program.key(Key::Home);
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
        let zones: usize = document(&program)
            .trace
            .threads
            .iter()
            .map(|t| t.zones.len())
            .sum();
        println!(
            "{zones} zones: median {:?}, p99 {:?}, max {:?}",
            times[300], times[594], times[599]
        );
    }
}
