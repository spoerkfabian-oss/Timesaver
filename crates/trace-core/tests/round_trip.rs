//! From the recording library to the data model.

use std::fs;

use trace_client::{Session, counter, frame_mark, zone};
use trace_core::load_file;
use trace_format::{Color, Ending};

#[test]
fn a_recorded_program_can_be_loaded() {
    let path = std::env::temp_dir().join(format!("trace-core-{}.trace", std::process::id()));
    let session = Session::start(&path).unwrap();
    session.handle().register_thread("Main");
    frame_mark!();
    for i in 0..100 {
        {
            zone!("Update");
            zone!("Physics", color: (1, 2, 3));
            counter!("Bodies", f64::from(i));
        }
        frame_mark!();
    }
    session.finish().unwrap();
    let trace = load_file(&path).unwrap();
    fs::remove_file(&path).unwrap();

    assert_eq!(trace.ending, Ending::Clean);
    assert_eq!(trace.dropped(), 0);
    let [main] = &trace.threads[..] else {
        panic!("expected one thread")
    };
    assert_eq!(main.name, "Main");
    assert_eq!(main.zones.len(), 200);
    let inner = &main.zones[1];
    let name = trace.name(inner.name);
    assert_eq!(name.text, "Physics");
    assert_eq!(name.color, Some(Color { r: 1, g: 2, b: 3 }));
    let outer = trace.zone(inner.parent.unwrap()).unwrap();
    assert_eq!(trace.name(outer.name).text, "Update");
    assert!(outer.start <= inner.start && inner.end <= outer.end);
    assert_eq!(trace.frame_series[0].frames().len(), 100);
    assert_eq!(trace.counters[0].samples[99].value, 99.0);
}

#[test]
fn a_missing_file_is_a_clear_error() {
    let error = load_file("does/not/exist.trace").unwrap_err().to_string();
    assert!(error.contains("could not be read"), "{error}");
}
