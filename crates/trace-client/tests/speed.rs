//! Measures the cost of recording. Run with
//! `cargo test --release -p trace-client --test speed -- --ignored --nocapture`.

use std::hint::black_box;
use std::io;
use std::time::Instant;

use trace_client::{Config, Session, zone};

const ZONES: u32 = 100_000;

fn measure(label: &str) {
    // The best of several rounds is the least disturbed by other programs.
    let best = (0..20).map(|_| {
        let start = Instant::now();
        for i in 0..ZONES {
            zone!("Work");
            black_box(i);
        }
        start.elapsed()
    });
    let best = best.min().unwrap_or_default();
    println!(
        "{label}: {} ns per zone",
        best.as_nanos() / u128::from(ZONES)
    );
}

#[test]
#[ignore = "a measurement, not a check"]
fn cost_of_a_zone() {
    measure("not registered");
    let config = Config {
        events_per_thread: 1 << 23,
    };
    let session = Session::start_with(io::sink(), config).unwrap();
    session.handle().register_thread("Main");
    measure("recording");
    session.finish().unwrap();

    let session = Session::start_with(io::sink(), config).unwrap();
    let mut token = session.handle().prepare_thread("Audio");
    {
        let _scope = token.enter();
        measure("recording in a scope");
    }
    session.finish().unwrap();

    let start = Instant::now();
    for _ in 0..ZONES {
        black_box(&token.enter());
    }
    println!(
        "entering and leaving a scope: {} ns",
        start.elapsed().as_nanos() / u128::from(ZONES)
    );
}
