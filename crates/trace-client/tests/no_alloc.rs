//! Proves real-time rule 1: recording neither allocates nor frees memory.

use std::hint::black_box;
use std::io;
use std::thread;

use allocation_counter::{AllocationInfo, measure};
use trace_client::{Config, Session, ThreadToken, counter, frame_mark, zone};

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

/// Enters `token` twice on a new thread that is not registered, and gives the token back.
fn callbacks_on_a_new_thread(situation: &'static str, mut token: ThreadToken) -> ThreadToken {
    thread::spawn(move || {
        // Includes the very first scope of the thread. A zone is still open at its end.
        let first = measure(|| {
            let scope = token.enter();
            zone!("ends with the scope");
            record_a_lot();
            drop(scope);
        });
        assert_no_allocation(situation, first);
        let second = measure(|| {
            let _scope = token.enter();
            record_a_lot();
        });
        assert_no_allocation(situation, second);
        token
    })
    .join()
    .unwrap()
}

#[test]
fn a_thread_token_does_not_allocate() {
    let session = start(65_536);
    let token = session.handle().prepare_thread("Audio");
    let token = callbacks_on_a_new_thread("first thread", token);
    let token = callbacks_on_a_new_thread("second thread", token);
    session.finish().unwrap();
    let _ = callbacks_on_a_new_thread("after the session", token);
}

#[test]
fn a_thread_token_with_a_full_buffer_does_not_allocate() {
    let session = start(16);
    let token = session.handle().prepare_thread("Audio");
    let _ = callbacks_on_a_new_thread("full buffer", token);
}

#[test]
fn an_empty_thread_token_does_not_allocate() {
    let session = start(16);
    let handle = session.handle().clone();
    session.finish().unwrap();
    let _ = callbacks_on_a_new_thread("empty token", handle.prepare_thread("Too late"));
}

#[test]
fn nested_scopes_on_a_registered_thread_do_not_allocate() {
    let session = start(65_536);
    session.handle().register_thread("Test");
    let mut outer = session.handle().prepare_thread("Outer");
    let mut inner = session.handle().prepare_thread("Inner");
    let info = measure(|| {
        let outer = outer.enter();
        let inner = inner.enter();
        record_a_lot();
        drop(outer);
        drop(inner);
        record_a_lot();
    });
    assert_no_allocation("nested", info);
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
    let token = session.handle().prepare_thread("Audio");
    let _ = callbacks_on_a_new_thread("token without a viewer", token);
    session.finish().unwrap();
}
