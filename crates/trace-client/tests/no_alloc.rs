//! Proves real-time rule 1: recording neither allocates nor frees memory.

use std::hint::black_box;
use std::io;
use std::thread;

use allocation_counter::{AllocationInfo, measure};
use trace_client::{Config, Session, counter, frame_mark, zone};

fn record_a_lot() {
    for i in 0..1_000 {
        zone!("Frame work");
        {
            zone!("Physics", color: (80, 160, 255));
            counter!("Load", f64::from(i));
        }
        frame_mark!();
    }
}

fn assert_no_allocation(situation: &str, info: AllocationInfo) {
    assert_eq!(info.count_total, 0, "{situation}: memory was allocated");
    assert_eq!(info.count_current, 0, "{situation}: memory was freed");
}

fn start(events_per_thread: usize) -> Session {
    Session::start_with(io::sink(), Config { events_per_thread }).unwrap()
}

#[test]
fn the_counter_notices_allocations() {
    assert_eq!(measure(|| drop(black_box(Box::new(1)))).count_total, 1);
}

#[test]
fn recording_does_not_allocate() {
    let session = start(65_536);
    session.handle().register_thread("Test");
    // Includes the very first event of the thread.
    assert_no_allocation("normal", measure(record_a_lot));
    session.finish().unwrap();
    assert_no_allocation("after the session", measure(record_a_lot));
}

#[test]
fn a_full_buffer_does_not_allocate() {
    let session = start(16);
    session.handle().register_thread("Test");
    assert_no_allocation("full buffer", measure(record_a_lot));
}

#[test]
fn an_unregistered_thread_does_not_allocate() {
    let info = thread::spawn(|| measure(record_a_lot)).join().unwrap();
    assert_no_allocation("not registered", info);
}

#[test]
fn waiting_for_a_viewer_does_not_allocate() {
    let address = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let session = Session::connect(address, Config::default()).unwrap();
    session.handle().register_thread("Test");
    assert_no_allocation("no viewer", measure(record_a_lot));
    session.finish().unwrap();
}
