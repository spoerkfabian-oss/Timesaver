//! Measures loading and statistics. Run with
//! `cargo test --release -p trace-core --test speed -- --ignored --nocapture`.

use std::time::Instant;

use trace_core::demo::{DemoConfig, write_demo};
use trace_core::search::Hits;
use trace_core::{load, stats};

#[test]
#[ignore = "a measurement, not a check"]
fn large_trace() {
    let config = DemoConfig {
        seed: 1,
        frames: 36_000,
    };
    let bytes = write_demo(Vec::new(), config).unwrap();
    let start = Instant::now();
    let trace = load(&bytes[..]).unwrap();
    let loading = start.elapsed();
    let zones: usize = trace.threads.iter().map(|thread| thread.zones.len()).sum();
    let start = Instant::now();
    let top = stats::top_consumers(&trace, trace.range(), None);
    println!(
        "{zones} zones, {} MB: loading {loading:?}, {} top consumers {:?}",
        bytes.len() / 1_000_000,
        top.len(),
        start.elapsed()
    );
    for query in ["e", "shadows"] {
        let start = Instant::now();
        let hits = Hits::new(&trace, query);
        println!(
            "search \"{query}\": {} hits {:?}",
            hits.count(),
            start.elapsed()
        );
    }
}
