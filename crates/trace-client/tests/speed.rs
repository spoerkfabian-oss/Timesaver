//! Measures the cost of recording. Run with
//! `cargo test --release -p trace-client --test speed -- --ignored --nocapture`.

use std::hint::black_box;
use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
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

/// Counts the bytes and forgets them.
struct Count(Arc<AtomicU64>);

impl Write for Count {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.fetch_add(bytes.len() as u64, Ordering::Relaxed);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
#[ignore = "a measurement, not a check"]
fn size_and_background_work() {
    let bytes = Arc::new(AtomicU64::new(0));
    let config = Config {
        events_per_thread: 1 << 23,
    };
    let session = Session::start_with(Count(Arc::clone(&bytes)), config).unwrap();
    session.handle().register_thread("Main");
    let mut random = 1_u32;
    for _ in 0..500_000 {
        // Zones of irregular length, as in a real program.
        zone!("Work");
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        for i in 0..random >> 25 {
            black_box(i);
        }
    }
    let start = Instant::now();
    session.finish().unwrap();
    println!(
        "{:.1} bytes per event; at most {} ms to write what was left of 1,000,000 events",
        bytes.load(Ordering::Relaxed) as f64 / 1e6,
        start.elapsed().as_millis()
    );
}
