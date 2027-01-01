//! What programs have sent and nobody has looked at yet. Like a channel, but it cannot fill the
//! memory: if too many events wait, the oldest are left out and counted as lost.

use std::collections::VecDeque;
use std::mem;
use std::sync::mpsc::{RecvError, RecvTimeoutError, SendError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use trace_format::{Chunk, EventBlock, EventKind};

use crate::stream::{Message, News};

/// So many events may wait, about 120 MB. Many seconds of several busy programs.
pub(crate) const MAX_WAITING: usize = 5_000_000;

struct Queue {
    inner: Mutex<Inner>,
    /// Something has arrived, or nothing can arrive any more.
    news: Condvar,
    max_events: usize,
}

#[derive(Default)]
struct Inner {
    messages: VecDeque<Message>,
    /// How many events wait.
    events: usize,
    /// So many messages at the front have been thinned out already.
    thinned: usize,
    senders: usize,
    /// Nobody will look any more.
    closed: bool,
}

pub(crate) struct Sender(Arc<Queue>);

pub(crate) struct Receiver(Arc<Queue>);

/// A queue in which at most this many events wait.
pub(crate) fn queue(max_events: usize) -> (Sender, Receiver) {
    let queue = Arc::new(Queue {
        inner: Mutex::new(Inner {
            senders: 1,
            ..Inner::default()
        }),
        news: Condvar::new(),
        max_events,
    });
    (Sender(Arc::clone(&queue)), Receiver(queue))
}

impl Queue {
    /// A crashed thread leaves nothing half done here, so its lock can still be used.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Inner {
    fn take(&mut self) -> Option<Message> {
        let message = self.messages.pop_front()?;
        self.events -= events_of(&message);
        self.thinned = self.thinned.saturating_sub(1);
        Some(message)
    }

    /// Leaves out events until there are few enough, beginning with the oldest.
    fn make_room(&mut self, max_events: usize) {
        while self.events > max_events {
            // If everything is thinned out, the rest of the newest is left out as a whole.
            let (position, everything) = match self.thinned < self.messages.len() {
                true => (self.thinned, false),
                false => (self.messages.len().saturating_sub(1), true),
            };
            let Some(message) = self.messages.get_mut(position) else {
                return;
            };
            self.thinned = position + 1;
            if let Message::Program(_, News::Chunk(Chunk::Events(block))) = message {
                let before = block.events.len();
                if everything {
                    block.events.clear();
                } else {
                    thin_out(block);
                }
                let lost = before - block.events.len();
                block.events.shrink_to_fit();
                block.dropped = block.dropped.saturating_add(lost as u64);
                self.events -= lost;
            }
            if everything {
                return;
            }
        }
    }
}

fn events_of(message: &Message) -> usize {
    match message {
        Message::Program(_, News::Chunk(Chunk::Events(block))) => block.events.len(),
        _ => 0,
    }
}

/// Keeps the frames, and the zones that began before the block or end after it. So the zones in
/// other blocks stay where they belong, and no frame looks longer than it was.
fn thin_out(block: &mut EventBlock) {
    let mut open = Vec::new();
    let mut kept = vec![false; block.events.len()];
    for (index, event) in block.events.iter().enumerate() {
        match event.kind {
            EventKind::ZoneBegin { .. } => open.push(index),
            EventKind::ZoneEnd => kept[index] = open.pop().is_none(),
            EventKind::FrameMark { .. } => kept[index] = true,
            EventKind::Counter { .. } => {}
        }
    }
    for index in open {
        kept[index] = true;
    }
    let mut kept = kept.into_iter();
    block.events.retain(|_| kept.next().unwrap_or(false));
}

impl Sender {
    /// Never waits. Fails only if nobody will look any more.
    pub(crate) fn send(&self, message: Message) -> Result<(), SendError<Message>> {
        let mut inner = self.0.lock();
        if inner.closed {
            return Err(SendError(message));
        }
        inner.events += events_of(&message);
        inner.messages.push_back(message);
        inner.make_room(self.0.max_events);
        drop(inner);
        self.0.news.notify_one();
        Ok(())
    }
}

impl Clone for Sender {
    fn clone(&self) -> Self {
        self.0.lock().senders += 1;
        Self(Arc::clone(&self.0))
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        self.0.lock().senders -= 1;
        self.0.news.notify_one();
    }
}

impl Receiver {
    /// Waits for the next message. Fails if none can come any more.
    pub(crate) fn recv(&self) -> Result<Message, RecvError> {
        let mut inner = self.0.lock();
        loop {
            if let Some(message) = inner.take() {
                return Ok(message);
            }
            if inner.senders == 0 {
                return Err(RecvError);
            }
            inner = self
                .0
                .news
                .wait(inner)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Waits for the next message, but not longer than this.
    pub(crate) fn recv_timeout(&self, time: Duration) -> Result<Message, RecvTimeoutError> {
        let end = Instant::now() + time;
        let mut inner = self.0.lock();
        loop {
            if let Some(message) = inner.take() {
                return Ok(message);
            }
            if inner.senders == 0 {
                return Err(RecvTimeoutError::Disconnected);
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(RecvTimeoutError::Timeout);
            }
            let waited = self.0.news.wait_timeout(inner, left);
            (inner, _) = waited.unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        let mut inner = self.0.lock();
        inner.closed = true;
        let messages = mem::take(&mut inner.messages);
        inner.events = 0;
        drop(inner);
        // Freeing them takes a while, and nobody has to wait for that.
        drop(messages);
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use trace_format::{Event, StringId, ThreadId, Timestamp};

    use super::*;

    const NAME: StringId = StringId(1);
    const BEGIN: EventKind = EventKind::ZoneBegin { name: NAME };
    const END: EventKind = EventKind::ZoneEnd;
    const MARK: EventKind = EventKind::FrameMark { name: NAME };

    fn block(kinds: &[EventKind]) -> Message {
        let events = kinds.iter().zip(0..).map(|(kind, time)| Event {
            time: Timestamp(time),
            kind: *kind,
        });
        let block = EventBlock {
            thread: ThreadId(0),
            dropped: 0,
            events: events.collect(),
        };
        Message::Program(1, News::Chunk(Chunk::Events(block)))
    }

    /// What is left of the next message, and how many events it lost.
    fn next(messages: &Receiver) -> (Vec<EventKind>, u64) {
        let Ok(Message::Program(_, News::Chunk(Chunk::Events(block)))) = messages.recv() else {
            panic!("no events")
        };
        let kinds = block.events.iter().map(|event| event.kind).collect();
        (kinds, block.dropped)
    }

    #[test]
    fn the_oldest_events_are_left_out_and_zones_stay_whole() {
        let (sender, messages) = queue(9);
        let full = [END, BEGIN, END, MARK, BEGIN];
        sender.send(block(&full)).unwrap();
        sender.send(Message::Watch(1)).unwrap();
        // Ten are one too many.
        sender.send(block(&full)).unwrap();
        assert_eq!(next(&messages), (vec![END, MARK, BEGIN], 2));
        assert!(matches!(messages.recv(), Ok(Message::Watch(1))));
        assert_eq!(next(&messages), (full.to_vec(), 0));
        // There is room again.
        sender.send(block(&full)).unwrap();
        assert_eq!(next(&messages), (full.to_vec(), 0));
    }

    #[test]
    fn not_even_frames_can_fill_the_memory() {
        let (sender, messages) = queue(5);
        for _ in 0..100 {
            sender.send(block(&[MARK; 3])).unwrap();
            assert!(messages.0.lock().events <= 5);
        }
        let (mut left, mut lost) = (0, 0);
        for _ in 0..100 {
            let (kinds, dropped) = next(&messages);
            left += kinds.len() as u64;
            lost += dropped;
        }
        assert_eq!(left + lost, 300);
        assert!(left > 0);
        assert_eq!(messages.0.lock().events, 0);
    }

    #[test]
    fn both_ends_notice_when_the_other_is_gone() {
        let (sender, messages) = queue(5);
        assert_eq!(
            messages.recv_timeout(Duration::ZERO).unwrap_err(),
            RecvTimeoutError::Timeout
        );
        let second = sender.clone();
        drop(sender);
        let sending = thread::spawn(move || second.send(Message::Watch(7)).is_ok());
        assert!(matches!(messages.recv(), Ok(Message::Watch(7))));
        assert!(messages.recv().is_err());
        assert!(sending.join().unwrap());

        let (sender, messages) = queue(5);
        drop(messages);
        assert!(sender.send(Message::Watch(1)).is_err());
    }
}
