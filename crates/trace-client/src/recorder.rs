//! The hot path: recording events on the measured threads.
//!
//! The real-time rules in `CLAUDE.md` apply to everything here except [`bind`] and [`Recorder::new`].

use std::cell::{Cell, RefCell};
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

use trace_format::Timestamp;

use crate::ring::Producer;
use crate::{Name, adopted};

/// One event as it travels through the ring buffer.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Record {
    pub(crate) time: Timestamp,
    pub(crate) kind: RecordKind,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum RecordKind {
    ZoneBegin(&'static Name),
    ZoneEnd,
    FrameMark(&'static Name),
    Counter(&'static Name, f64),
}

/// Whether a session records: shared by its threads and its background thread.
///
/// The low two bits are the [`phase`]: the background thread switches between [`WAITING`] and
/// [`RECORDING`] while a live connection comes and goes; [`FINISHED`] is final. The other bits
/// count the connections, so that a zone begun for one connection never ends in the next.
pub(crate) type State = Arc<AtomicU32>;
/// Nothing is recorded: a live session has no connection.
pub(crate) const WAITING: u32 = 0;
/// Events are recorded.
pub(crate) const RECORDING: u32 = 1;
/// The session has finished; nothing is recorded any more.
pub(crate) const FINISHED: u32 = 2;
const PHASE_BITS: u32 = 3;

/// [`WAITING`], [`RECORDING`] or [`FINISHED`].
pub(crate) fn phase(state: u32) -> u32 {
    state & PHASE_BITS
}

/// The state of the next connection: recording, one connection further.
pub(crate) fn next_connection(state: u32) -> u32 {
    (state & !PHASE_BITS).wrapping_add(PHASE_BITS + 1) | RECORDING
}

/// The same connection count, now waiting.
pub(crate) fn waiting(state: u32) -> u32 {
    (state & !PHASE_BITS) | WAITING
}

/// The time source of a session.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock {
    start: Instant,
}

impl Clock {
    pub(crate) fn start_now() -> Self {
        Self {
            start: Instant::now(),
        }
    }

    pub(crate) fn now(self) -> Timestamp {
        // 64 bits of nanoseconds are enough for 584 years.
        Timestamp(u64::try_from(self.start.elapsed().as_nanos()).unwrap_or(u64::MAX))
    }
}

/// The recording state of one registered thread or one [`ThreadToken`](crate::ThreadToken).
pub(crate) struct Recorder {
    producer: Producer<Record>,
    clock: Clock,
    /// Only [`RECORDING`] stores events.
    state: State,
    /// Tells zone guards of an earlier registration apart from those of this one.
    registration: u64,
    /// The state the latest event was stored under, which names its connection.
    connection: Cell<u32>,
    /// Zones begun in `connection` and not ended yet. Each has one free slot reserved for its
    /// end. Zones of earlier connections need none: their ends are never stored.
    open_zones: Cell<usize>,
}

thread_local! {
    /// Checked first: it needs no destructor, so touching it never allocates.
    static REGISTERED: Cell<bool> = const { Cell::new(false) };
    static RECORDER: RefCell<Option<Recorder>> = const { RefCell::new(None) };
}

/// Makes the current thread record into `producer`. Setup only: may allocate.
///
/// Takes the place of an earlier registration and of all scopes the thread is in.
pub(crate) fn bind(recorder: Recorder) {
    // Fails only while the thread is shutting down; then there is nothing left to record.
    if RECORDER
        .try_with(|slot| slot.replace(Some(recorder)))
        .is_ok()
    {
        REGISTERED.set(true);
        adopted::suspend_all();
    }
}

fn next_registration() -> u64 {
    static NEXT_REGISTRATION: AtomicU64 = AtomicU64::new(0);
    NEXT_REGISTRATION.fetch_add(1, Ordering::Relaxed)
}

fn with_recorder<R>(record: impl FnOnce(&Recorder) -> Option<R>) -> Option<R> {
    if adopted::is_active() {
        return adopted::with_recorder(record);
    }
    if !REGISTERED.get() {
        return None;
    }
    RECORDER
        .try_with(|slot| record(slot.try_borrow().ok()?.as_ref()?))
        .ok()
        .flatten()
}

impl Recorder {
    pub(crate) fn new(producer: Producer<Record>, clock: Clock, state: State) -> Self {
        Self {
            producer,
            clock,
            state,
            registration: next_registration(),
            connection: Cell::new(WAITING),
            open_zones: Cell::new(0),
        }
    }

    pub(crate) fn registration(&self) -> u64 {
        self.registration
    }

    /// Zone guards from before this call record nothing any more.
    pub(crate) fn renew_registration(&mut self) {
        self.registration = next_registration();
    }

    /// Ends all open zones now. Their slots are reserved, so this always fits.
    pub(crate) fn end_open_zones(&self) {
        while let Some(open) = self.open_zones.get().checked_sub(1) {
            self.open_zones.set(open);
            self.store_end(self.connection.get());
        }
    }

    /// Stores an event if `needed` slots are free besides those reserved for zone ends.
    /// Returns the state it was stored under.
    fn store(&self, needed: usize, kind: RecordKind) -> Option<u32> {
        let state = self.state.load(Ordering::Relaxed);
        // While nothing records, events are neither stored nor counted as dropped.
        if phase(state) != RECORDING {
            return None;
        }
        if self.connection.get() != state {
            self.connection.set(state);
            self.open_zones.set(0);
        }
        self.store_in(state, needed, kind)
    }

    /// Stores the end of a zone that began under `state`, if that connection still records.
    fn store_end(&self, state: u32) {
        if self.state.load(Ordering::Relaxed) == state {
            self.store_in(state, 1, RecordKind::ZoneEnd);
        }
    }

    fn store_in(&self, state: u32, needed: usize, kind: RecordKind) -> Option<u32> {
        let reserved = self.open_zones.get();
        let stored = self.producer.has_space(reserved.saturating_add(needed))
            && self.producer.push(Record {
                time: self.clock.now(),
                kind,
            });
        if !stored {
            self.producer.count_drop();
        }
        stored.then_some(state)
    }
}

/// Ends its zone when it goes out of scope. Created by [`begin_zone`] and [`zone!`](crate::zone).
#[derive(Debug)]
#[must_use = "the zone ends as soon as the guard is dropped"]
pub struct ZoneGuard {
    /// Registration of the thread and the state the begin was stored under, or `None` if it was
    /// not stored.
    registration: Option<(u64, u32)>,
    /// Zones belong to one thread, so the guard must not move to another.
    not_send: PhantomData<*const ()>,
}

/// Starts a zone that lasts until the returned guard is dropped.
///
/// Drop guards in reverse order, as scopes do by themselves. A guard passed to
/// [`std::mem::forget`] blocks one slot of the buffer for good. Prefer [`zone!`](crate::zone).
#[inline]
pub fn begin_zone(name: &'static Name) -> ZoneGuard {
    let registration = with_recorder(|recorder| {
        // One slot for the begin and one kept free for the end.
        let state = recorder.store(2, RecordKind::ZoneBegin(name))?;
        let open = recorder.open_zones.get();
        recorder.open_zones.set(open.saturating_add(1));
        Some((recorder.registration, state))
    });
    ZoneGuard {
        registration,
        not_send: PhantomData,
    }
}

impl Drop for ZoneGuard {
    #[inline]
    fn drop(&mut self) {
        let Some((registration, state)) = self.registration else {
            return;
        };
        with_recorder(|recorder| {
            if recorder.registration == registration && recorder.connection.get() == state {
                let open = recorder.open_zones.get();
                recorder.open_zones.set(open.saturating_sub(1));
                recorder.store_end(state);
            }
            Some(())
        });
    }
}

/// Marks the end of a frame of the series `name`. Prefer [`frame_mark!`](crate::frame_mark).
#[inline]
pub fn mark_frame(name: &'static Name) {
    with_recorder(|recorder| Some(recorder.store(1, RecordKind::FrameMark(name)).is_some()));
}

/// Records a new value of the counter `name`. Prefer [`counter!`](crate::counter).
#[inline]
pub fn record_counter(name: &'static Name, value: f64) {
    with_recorder(|recorder| {
        Some(
            recorder
                .store(1, RecordKind::Counter(name, value))
                .is_some(),
        )
    });
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ring::{Consumer, ring};
    use crate::{counter, frame_mark, zone};
    use std::thread;

    /// A recorder with a buffer of 16 slots.
    pub(crate) fn recorder() -> (Recorder, Consumer<Record>, State) {
        let state = Arc::new(AtomicU32::new(RECORDING));
        let filler = Record {
            time: Timestamp(0),
            kind: RecordKind::ZoneEnd,
        };
        let (producer, consumer) = ring(16, filler);
        let recorder = Recorder::new(producer, Clock::start_now(), Arc::clone(&state));
        (recorder, consumer, state)
    }

    /// Registers the current thread with a buffer of 16 slots.
    pub(crate) fn register() -> (Consumer<Record>, State) {
        let (recorder, consumer, state) = recorder();
        bind(recorder);
        (consumer, state)
    }

    pub(crate) fn drained(consumer: &mut Consumer<Record>) -> Vec<String> {
        let mut texts = Vec::new();
        let mut last = Timestamp(0);
        consumer.drain(|record| {
            assert!(record.time >= last);
            last = record.time;
            texts.push(match record.kind {
                RecordKind::ZoneBegin(name) => format!("+{}", name.text()),
                RecordKind::ZoneEnd => "-".to_owned(),
                RecordKind::FrameMark(name) => format!("|{}", name.text()),
                RecordKind::Counter(name, value) => format!("{}={value}", name.text()),
            });
        });
        texts
    }

    #[test]
    fn macros_record_in_order_and_zones_last_until_the_block_ends() {
        let (mut consumer, _active) = register();
        {
            zone!("outer");
            {
                zone!("inner", color: (1, 2, 3));
                counter!("load", 0.5);
            }
            frame_mark!();
        }
        frame_mark!("Audio block");
        assert_eq!(
            drained(&mut consumer),
            [
                "+outer",
                "+inner",
                "load=0.5",
                "-",
                "|Frame",
                "-",
                "|Audio block"
            ]
        );
    }

    #[test]
    fn macros_do_not_clash_with_names_of_the_program() {
        const NAME: &str = "Physics";
        let (mut consumer, _active) = register();
        {
            zone!(NAME,);
            frame_mark!(NAME);
            {
                const NAME: f64 = 2.0;
                counter!("load", NAME,);
            }
        }
        let expected = ["+Physics", "|Physics", "load=2", "-"];
        assert_eq!(drained(&mut consumer), expected);
    }

    #[test]
    fn a_full_buffer_drops_whole_zones_and_counts_them() {
        fn nest(depth: u32) {
            if depth > 0 {
                zone!("nested");
                nest(depth - 1);
            }
        }
        let (mut consumer, _active) = register();
        nest(20);
        // 16 slots hold 8 zones with their ends; the other 12 zones are lost.
        let expected = [["+nested"; 8], ["-"; 8]].concat();
        assert_eq!(drained(&mut consumer), expected);
        assert_eq!(consumer.dropped(), 12);

        // Marks and counters never take the slot reserved for a zone end.
        {
            zone!("outer");
            for _ in 0..20 {
                counter!("load", 1.0);
            }
            frame_mark!();
        }
        let events = drained(&mut consumer);
        assert_eq!(events.len(), 16);
        assert_eq!(events.last().unwrap(), "-");
        assert_eq!(consumer.dropped(), 12 + 6 + 1);
    }

    #[test]
    fn a_guard_from_an_earlier_registration_records_nothing() {
        let _first = register();
        static NAME: Name = Name::new("old");
        let guard = begin_zone(&NAME);
        let (mut second, _active) = register();
        drop(guard);
        assert!(drained(&mut second).is_empty());
    }

    #[test]
    fn nothing_is_recorded_or_counted_after_the_session_ends() {
        let (mut consumer, state) = register();
        {
            zone!("open at the end");
            state.store(FINISHED, Ordering::Relaxed);
            frame_mark!();
        }
        assert_eq!(drained(&mut consumer), ["+open at the end"]);
        assert_eq!(consumer.dropped(), 0);
    }

    #[test]
    fn a_zone_of_an_earlier_connection_does_not_end_in_the_next() {
        let (mut consumer, state) = register();
        {
            zone!("long load");
            state.store(waiting(RECORDING), Ordering::Relaxed);
            state.store(next_connection(waiting(RECORDING)), Ordering::Relaxed);
            frame_mark!();
        }
        frame_mark!();
        assert_eq!(drained(&mut consumer), ["+long load", "|Frame", "|Frame"]);
        assert_eq!(consumer.dropped(), 0);
        // The reserved slot is free again.
        nest_to_the_limit();
        assert_eq!(consumer.dropped(), 0);
    }

    #[test]
    fn a_zone_of_an_earlier_connection_does_not_free_a_slot_of_the_next() {
        static OLD: Name = Name::new("old");
        static NEW: Name = Name::new("new");
        let (mut consumer, state) = register();
        let old = begin_zone(&OLD);
        state.store(next_connection(waiting(RECORDING)), Ordering::Relaxed);
        let new = begin_zone(&NEW);
        drop(old);
        // Fills everything but the slot reserved for the end of the new zone.
        for _ in 0..20 {
            frame_mark!();
        }
        drop(new);
        let events = drained(&mut consumer);
        assert_eq!(events.len(), 16);
        assert_eq!(events.last().unwrap(), "-");
    }

    fn nest_to_the_limit() {
        fn nest(depth: u32) {
            if depth > 0 {
                zone!("nested");
                nest(depth - 1);
            }
        }
        nest(8);
    }

    #[test]
    fn nothing_is_recorded_or_counted_while_waiting_for_a_connection() {
        let (mut consumer, state) = register();
        state.store(WAITING, Ordering::Relaxed);
        {
            zone!("unseen");
            frame_mark!();
            counter!("load", 1.0);
        }
        state.store(RECORDING, Ordering::Relaxed);
        frame_mark!();
        assert_eq!(drained(&mut consumer), ["|Frame"]);
        assert_eq!(consumer.dropped(), 0);
    }

    #[test]
    fn an_unregistered_thread_records_nothing() {
        thread::spawn(|| {
            static NAME: Name = Name::new("nobody listens");
            assert!(begin_zone(&NAME).registration.is_none());
            frame_mark!();
            counter!("x", 1.0);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn thread_exit_closes_the_buffer() {
        let mut consumer = thread::spawn(|| {
            let (consumer, _active) = register();
            zone!("last work");
            consumer
        })
        .join()
        .unwrap();
        assert!(consumer.is_closed());
        assert_eq!(drained(&mut consumer), ["+last work", "-"]);
    }
}
