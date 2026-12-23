//! Lock-free ring buffer from one producer thread to one consumer thread.
//!
//! This is the only module with `unsafe` code.
//!
//! `tail` counts everything ever pushed and `head` everything ever popped; both wrap around.
//! The slots in `head..tail` belong to the consumer, all others to the producer.

use std::cell::{Cell, UnsafeCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

const MIN_CAPACITY: usize = 16;
const MAX_CAPACITY: usize = 1 << 24;

/// Keeps values that different threads write apart in memory, so they do not slow each other down.
#[repr(align(128))]
struct Apart<T>(T);

struct Shared<T> {
    slots: Box<[UnsafeCell<T>]>,
    /// Written by the consumer only.
    head: Apart<AtomicUsize>,
    /// Written by the producer only.
    tail: Apart<AtomicUsize>,
    /// Written by the producer only.
    dropped: AtomicU64,
    closed: AtomicBool,
}

// SAFETY: a slot is accessed by the producer only before it publishes the slot through `tail`
// and by the consumer only after that and before it hands the slot back through `head`. Both use
// Release for storing and Acquire for loading, so accesses to a slot never overlap. `T: Send`
// because values move from one thread to the other.
unsafe impl<T: Send> Sync for Shared<T> {}

/// The writing end. Belongs to one thread at a time.
pub(crate) struct Producer<T> {
    shared: Arc<Shared<T>>,
    /// Last known `head`. May be too old, which only makes the buffer look fuller.
    known_head: Cell<usize>,
}

/// The reading end. Belongs to one thread at a time.
pub(crate) struct Consumer<T> {
    shared: Arc<Shared<T>>,
}

/// Creates a buffer for `capacity` values, rounded up to a power of two within sane limits.
///
/// All memory is touched here, so that no page faults hit the producer later.
pub(crate) fn ring<T: Copy>(capacity: usize, filler: T) -> (Producer<T>, Consumer<T>) {
    let capacity = capacity
        .clamp(MIN_CAPACITY, MAX_CAPACITY)
        .next_power_of_two();
    let shared = Arc::new(Shared {
        slots: (0..capacity).map(|_| UnsafeCell::new(filler)).collect(),
        head: Apart(AtomicUsize::new(0)),
        tail: Apart(AtomicUsize::new(0)),
        dropped: AtomicU64::new(0),
        closed: AtomicBool::new(false),
    });
    let producer = Producer {
        shared: Arc::clone(&shared),
        known_head: Cell::new(0),
    };
    (producer, Consumer { shared })
}

impl<T> Shared<T> {
    fn slot(&self, position: usize) -> Option<&UnsafeCell<T>> {
        // The length is a power of two, so this is a cheap remainder that also wraps correctly.
        self.slots.get(position & self.slots.len().wrapping_sub(1))
    }
}

impl<T: Copy> Producer<T> {
    /// Whether at least `count` values fit right now.
    pub(crate) fn has_space(&self, count: usize) -> bool {
        let tail = self.shared.tail.0.load(Ordering::Relaxed);
        let free = |head| {
            let used = tail.wrapping_sub(head);
            self.shared.slots.len().saturating_sub(used)
        };
        if free(self.known_head.get()) >= count {
            return true;
        }
        self.known_head
            .set(self.shared.head.0.load(Ordering::Acquire));
        free(self.known_head.get()) >= count
    }

    /// Adds a value. Returns `false` and changes nothing if the buffer is full.
    pub(crate) fn push(&self, value: T) -> bool {
        if !self.has_space(1) {
            return false;
        }
        let tail = self.shared.tail.0.load(Ordering::Relaxed);
        let Some(slot) = self.shared.slot(tail) else {
            return false;
        };
        // SAFETY: `has_space` saw that the slot at `tail` is not in `head..tail`, so it belongs
        // to the producer. `Producer` is not `Sync` (it has a `Cell`) and cannot be cloned, so no
        // other thread writes here.
        unsafe { *slot.get() = value };
        self.shared
            .tail
            .0
            .store(tail.wrapping_add(1), Ordering::Release);
        true
    }

    /// Counts one lost value.
    pub(crate) fn count_drop(&self) {
        // Only this thread writes, so load and store are enough.
        let dropped = self.shared.dropped.load(Ordering::Relaxed);
        self.shared
            .dropped
            .store(dropped.wrapping_add(1), Ordering::Relaxed);
    }
}

impl<T> Drop for Producer<T> {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Release);
    }
}

impl<T: Copy> Consumer<T> {
    /// Hands every value that is in the buffer now to `take`, oldest first.
    ///
    /// Values pushed meanwhile wait for the next call, so a fast producer cannot keep it busy.
    pub(crate) fn drain(&mut self, mut take: impl FnMut(T)) {
        let mut head = self.shared.head.0.load(Ordering::Relaxed);
        let tail = self.shared.tail.0.load(Ordering::Acquire);
        while head != tail {
            let Some(slot) = self.shared.slot(head) else {
                return;
            };
            // SAFETY: `head..tail` was published by the producer and belongs to the consumer
            // until `head` moves on. `&mut self` rules out a second reader.
            let value = unsafe { *slot.get() };
            head = head.wrapping_add(1);
            self.shared.head.0.store(head, Ordering::Release);
            take(value);
        }
    }

    /// How many values were lost since the buffer was created.
    pub(crate) fn dropped(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }

    /// Whether the producer is gone. Everything it pushed is visible once this returns `true`.
    pub(crate) fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    fn drained(consumer: &mut Consumer<u64>) -> Vec<u64> {
        let mut values = Vec::new();
        consumer.drain(|value| values.push(value));
        values
    }

    #[test]
    fn keeps_the_order_across_many_wrap_arounds() {
        let (producer, mut consumer) = ring(16, 0);
        for round in 0..100 {
            let values: Vec<u64> = (0..11).map(|i| round * 11 + i).collect();
            assert!(values.iter().all(|value| producer.push(*value)));
            assert_eq!(drained(&mut consumer), values);
        }
    }

    #[test]
    fn a_full_buffer_refuses_values_and_keeps_the_old_ones() {
        let (producer, mut consumer) = ring(16, 0);
        assert!((0..16).all(|value| producer.push(value)));
        assert!(!producer.has_space(1));
        assert!(!producer.push(99));
        producer.count_drop();
        assert_eq!(consumer.dropped(), 1);
        assert_eq!(drained(&mut consumer), (0..16).collect::<Vec<_>>());
        assert!(producer.has_space(16));
        assert!(!producer.has_space(17));
        assert!(producer.push(16));
        assert_eq!(drained(&mut consumer), [16]);
    }

    #[test]
    fn capacity_is_rounded_up() {
        for (wanted, real) in [(0, 16), (16, 16), (17, 32)] {
            let (producer, _consumer) = ring(wanted, 0u64);
            assert!(producer.has_space(real) && !producer.has_space(real + 1));
        }
    }

    #[test]
    fn closing_is_visible() {
        let (producer, consumer) = ring(16, 0u64);
        assert!(!consumer.is_closed());
        drop(producer);
        assert!(consumer.is_closed());
    }

    #[test]
    fn two_threads_never_lose_or_mix_up_values() {
        const COUNT: u64 = if cfg!(miri) { 500 } else { 1_000_000 };
        // Two halves that must match reveal values read while they are being written.
        let (producer, mut consumer) = ring(64, (0u64, 0u64));
        let writer = thread::spawn(move || {
            for i in 0..COUNT {
                while !producer.push((i, !i)) {
                    thread::yield_now();
                }
            }
        });
        let mut expected = 0;
        while expected < COUNT {
            consumer.drain(|(value, check)| {
                assert_eq!((value, check), (expected, !expected));
                expected += 1;
            });
            thread::yield_now();
        }
        writer.join().unwrap();
        assert!(consumer.is_closed());
    }
}
