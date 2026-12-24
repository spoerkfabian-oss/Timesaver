//! A pretend game that streams its trace: start `trace-app live`, then
//! `cargo run --example live_demo` (optionally with a number of seconds, default 30, a name, and `--crash`).
//! Start it several times with different names to watch several programs at once.
//!
//! Every 3 seconds one frame is slow, and the audio thread has a slow block now and then,
//! so that the live view has something to point at.

use std::thread;
use std::time::{Duration, Instant};

use trace_client::{Session, counter, frame_mark, zone};

fn busy(duration: Duration) {
    let start = Instant::now();
    while start.elapsed() < duration {
        std::hint::spin_loop();
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seconds: u64 = std::env::args().nth(1).map_or(Ok(30), |s| s.parse())?;
    let name = std::env::args().nth(2);
    trace_client::set_program(name.as_deref().unwrap_or("Live demo"), "build-7");
    // `--crash` ends the game in the middle. The viewer then lists it under "Recordings".
    let crash = std::env::args().any(|arg| arg == "--crash");
    if crash {
        trace_client::enable_crash_memory();
    }
    let session = Session::live()?;
    println!(
        "Streaming for {seconds} s to 127.0.0.1:{}.",
        trace_client::DEFAULT_PORT
    );
    let end = Instant::now() + Duration::from_secs(seconds);

    let handle = session.handle().clone();
    let audio = thread::spawn(move || {
        handle.register_thread("Audio");
        let mut block = 0u64;
        while Instant::now() < end {
            {
                zone!("Audio callback", color: (255, 170, 60));
                busy(Duration::from_micros(if block % 500 == 499 {
                    9_000
                } else {
                    1_500
                }));
            }
            counter!("Audio load %", 15.0);
            frame_mark!("Audio block");
            block += 1;
            thread::sleep(Duration::from_millis(10));
        }
    });

    session.handle().register_thread("Main");
    let mut frame = 0u64;
    while Instant::now() < end {
        let start = Instant::now();
        {
            zone!("Update");
            busy(Duration::from_millis(2));
        }
        {
            zone!("Render", color: (80, 160, 255));
            busy(Duration::from_millis(if frame % 180 == 179 {
                40
            } else {
                6
            }));
        }
        counter!("Draw calls", 1200.0 + (frame % 100) as f64);
        frame_mark!();
        frame += 1;
        thread::sleep(Duration::from_millis(16).saturating_sub(start.elapsed()));
    }
    if crash {
        std::process::abort();
    }
    audio.join().map_err(|_| "the audio thread crashed")?;
    session.finish()?;
    Ok(())
}
