//! Recording on threads the program does not start itself.
//!
//! The real-time rules in `CLAUDE.md` apply to everything here except creating and dropping a
//! [`ThreadToken`]. A foreign thread may come here first in the middle of a callback, so nothing
//! may touch a thread-local with a destructor: registering the destructor can allocate or lock.
//!
//! The buffers a thread has entered form a linked list, the innermost first. Entering and leaving
//! only move boxes. Each scope takes out its own entry, so scopes may end in any order.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::marker::PhantomData;
use std::mem::{ManuallyDrop, needs_drop};

use crate::recorder::Recorder;

/// The buffer of a token, as an entry in the list of the thread that has entered it.
struct Adopted {
    recorder: Recorder,
    /// The token it belongs to. Unlike the registration this never changes.
    token: u64,
    /// `register_thread` was called inside this scope and is in effect instead.
    suspended: bool,
    /// The scope around this one.
    below: Option<Box<Adopted>>,
}

/// Never dropped with the thread. Only a scope passed to `mem::forget` leaves something here.
type Entered = ManuallyDrop<Option<Box<Adopted>>>;

const _: () = assert!(!needs_drop::<RefCell<Entered>>());

thread_local! {
    /// Whether the innermost scope is the place to record into.
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static ENTERED: RefCell<Entered> = const { RefCell::new(ManuallyDrop::new(None)) };
}

#[inline]
pub(crate) fn is_active() -> bool {
    ACTIVE.get()
}

/// Calls `record` with the recorder of the innermost scope.
#[inline]
pub(crate) fn with_recorder<R>(record: impl FnOnce(&Recorder) -> Option<R>) -> Option<R> {
    ENTERED
        .try_with(|entered| record(&entered.try_borrow().ok()?.as_ref()?.recorder))
        .ok()
        .flatten()
}

/// The thread's own registration takes over from all scopes it is in now.
pub(crate) fn suspend_all() {
    with_entered(|entered| {
        let mut next = entered.as_mut();
        while let Some(adopted) = next {
            adopted.suspended = true;
            next = adopted.below.as_mut();
        }
    });
}

/// Changes the list of the current thread and works out again who records.
///
/// The list is never borrowed twice, as no code of the program runs meanwhile. If it were,
/// nothing would happen.
fn with_entered(change: impl FnOnce(&mut Option<Box<Adopted>>)) {
    let _ = ENTERED.try_with(|entered| {
        if let Ok(mut entered) = entered.try_borrow_mut() {
            change(&mut entered);
            ACTIVE.set(entered.as_ref().is_some_and(|top| !top.suspended));
        }
    });
}

/// Takes the entry of `token` out of the list, wherever it is.
fn take_out(entered: &mut Option<Box<Adopted>>, token: u64) -> Option<Box<Adopted>> {
    let mut link = entered;
    while link.as_ref().is_some_and(|adopted| adopted.token != token) {
        link = &mut link.as_mut()?.below;
    }
    let mut found = link.take()?;
    *link = found.below.take();
    Some(found)
}

/// The recording of one thread that the program does not start itself, such as an audio callback.
///
/// Created by [`Handle::prepare_thread`](crate::Handle::prepare_thread) during setup. It appears
/// as one thread in the trace, whichever threads enter it. It can move to another thread, but
/// only one thread at a time can be in it:
///
/// ```compile_fail,E0499
/// # let session = trace_client::Session::start_with(std::io::sink(), Default::default()).unwrap();
/// let mut token = session.handle().prepare_thread("Audio");
/// let first = token.enter();
/// let second = token.enter(); // error: `token` is already borrowed
/// drop(first);
/// ```
///
/// **Dropping it can free memory**, so do not do that on a real-time thread. The token belongs to
/// its session: after that has finished it records nothing, and a new session needs a new token.
#[must_use = "dropping the token ends its thread in the trace"]
pub struct ThreadToken {
    /// `None` for an empty token.
    id: Option<u64>,
    /// `None` while a scope is open, and in an empty token.
    adopted: Option<Box<Adopted>>,
}

const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<ThreadToken>();
};

impl ThreadToken {
    /// Setup only: allocates.
    pub(crate) fn new(recorder: Option<Recorder>) -> Self {
        let id = recorder.as_ref().map(Recorder::registration);
        let adopted = recorder.zip(id).map(|(recorder, token)| {
            Box::new(Adopted {
                recorder,
                token,
                suspended: false,
                below: None,
            })
        });
        Self { id, adopted }
    }

    /// Makes the current thread record into this token until the returned scope is dropped, and
    /// then again as before.
    ///
    /// Real-time safe, also the first time on a thread. An empty token changes nothing. If
    /// [`register_thread`](crate::Handle::register_thread) is called inside the scope, that
    /// registration stays in effect.
    ///
    /// A scope passed to [`std::mem::forget`] never ends: its thread goes on recording into the
    /// token, and entering the token does nothing on any other thread.
    #[inline]
    pub fn enter(&mut self) -> ThreadScope<'_> {
        if self.adopted.is_none() {
            // The last scope may have been forgotten on this thread. Then it ends here.
            self.leave();
        }
        if self.adopted.is_some() {
            with_entered(|entered| {
                if let Some(mut adopted) = self.adopted.take() {
                    adopted.recorder.renew_registration();
                    adopted.suspended = false;
                    adopted.below = entered.take();
                    *entered = Some(adopted);
                }
            });
        }
        ThreadScope {
            token: self,
            not_send: PhantomData,
        }
    }

    /// Takes the buffer back from the current thread, if it is there.
    fn leave(&mut self) {
        let Some(id) = self.id else {
            return;
        };
        with_entered(|entered| {
            if let Some(adopted) = take_out(entered, id) {
                // The guards of these zones cannot reach the buffer any more.
                adopted.recorder.end_open_zones();
                self.adopted = Some(adopted);
            }
        });
    }
}

impl fmt::Debug for ThreadToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ThreadToken")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// While it lives, the current thread records into a [`ThreadToken`]. Created by
/// [`ThreadToken::enter`].
///
/// Zones still open when it is dropped end with it. It belongs to the thread that created it:
///
/// ```compile_fail,E0277
/// # let session = trace_client::Session::start_with(std::io::sink(), Default::default()).unwrap();
/// let mut token = session.handle().prepare_thread("Audio");
/// std::thread::scope(|threads| {
///     let scope = token.enter();
///     threads.spawn(move || drop(scope)); // error: `scope` cannot be sent to another thread
/// });
/// ```
#[derive(Debug)]
#[must_use = "the thread records into the token only until the scope is dropped"]
pub struct ThreadScope<'a> {
    token: &'a mut ThreadToken,
    /// The buffer is in the list of this thread, so the scope must not move to another.
    not_send: PhantomData<*const ()>,
}

impl Drop for ThreadScope<'_> {
    #[inline]
    fn drop(&mut self) {
        self.token.leave();
    }
}

#[cfg(test)]
mod tests {
    use std::mem;
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::{Sender, channel};
    use std::thread;

    use super::*;
    use crate::recorder::tests::{drained, recorder, register};
    use crate::recorder::{
        FINISHED, RECORDING, Record, State, begin_zone, next_connection, waiting,
    };
    use crate::ring::Consumer;
    use crate::{Name, frame_mark, zone};

    static LATE: Name = Name::new("late");

    fn token() -> (ThreadToken, Consumer<Record>, State) {
        let (recorder, consumer, state) = recorder();
        (ThreadToken::new(Some(recorder)), consumer, state)
    }

    #[test]
    fn the_own_registration_is_back_after_the_scope() {
        let (mut own, _) = register();
        let (mut token, mut audio, _) = token();
        {
            zone!("own");
            {
                let _scope = token.enter();
                zone!("callback");
            }
            frame_mark!();
        }
        assert_eq!(drained(&mut own), ["+own", "|Frame", "-"]);
        assert_eq!(drained(&mut audio), ["+callback", "-"]);
    }

    #[test]
    fn an_unregistered_thread_is_unregistered_again() {
        let (mut token, mut audio, _) = token();
        for _ in 0..2 {
            frame_mark!("outside");
            let _scope = token.enter();
            frame_mark!("inside");
        }
        frame_mark!("outside");
        assert_eq!(drained(&mut audio), ["|inside", "|inside"]);
        assert_eq!(audio.dropped(), 0);
    }

    #[test]
    fn scopes_nest() {
        let (mut own, _) = register();
        let (mut token_a, mut a, _) = token();
        let (mut token_b, mut b, _) = token();
        {
            let _a = token_a.enter();
            zone!("a");
            {
                let _b = token_b.enter();
                zone!("b");
            }
            frame_mark!("a");
        }
        frame_mark!("own");
        assert_eq!(drained(&mut a), ["+a", "|a", "-"]);
        assert_eq!(drained(&mut b), ["+b", "-"]);
        assert_eq!(drained(&mut own), ["|own"]);
    }

    #[test]
    fn scopes_can_end_in_any_order() {
        let (mut own, _) = register();
        let (mut token_a, mut a, _) = token();
        let (mut token_b, mut b, _) = token();
        let (mut token_c, mut c, _) = token();
        for _ in 0..3 {
            let scope_a = token_a.enter();
            let scope_b = token_b.enter();
            let scope_c = token_c.enter();
            drop(scope_a);
            frame_mark!("c");
            drop(scope_c);
            frame_mark!("b");
            drop(scope_b);
            frame_mark!("own");
            // Every token has got its own buffer back.
            let _scope = token_a.enter();
            frame_mark!("a");
        }
        assert_eq!(drained(&mut a), ["|a"; 3]);
        assert_eq!(drained(&mut b), ["|b"; 3]);
        assert_eq!(drained(&mut c), ["|c"; 3]);
        assert_eq!(drained(&mut own), ["|own"; 3]);
        drop(token_b);
        assert!(b.is_closed() && !a.is_closed() && !c.is_closed());
    }

    #[test]
    fn registering_inside_scopes_stays_in_effect() {
        let (mut token_a, mut a, _) = token();
        let (mut token_b, mut b, _) = token();
        let scope_a = token_a.enter();
        zone!("a");
        let scope_b = token_b.enter();
        let (mut own, _) = register();
        frame_mark!("in b");
        drop(scope_b);
        frame_mark!("in a");
        {
            // A later scope goes before the registration again.
            let _scope = token_b.enter();
            frame_mark!("b");
        }
        frame_mark!("in a");
        drop(scope_a);
        frame_mark!("outside");
        assert_eq!(drained(&mut own), ["|in b", "|in a", "|in a", "|outside"]);
        assert_eq!(drained(&mut a), ["+a", "-"]);
        assert_eq!(drained(&mut b), ["|b"]);
    }

    #[test]
    fn an_empty_token_changes_nothing() {
        let (mut own, _) = register();
        let (mut token, mut audio, _) = token();
        let mut empty = ThreadToken::new(None);
        {
            let _scope = empty.enter();
            frame_mark!("own");
        }
        {
            let _scope = token.enter();
            let _empty = empty.enter();
            frame_mark!("audio");
        }
        frame_mark!("own");
        assert_eq!(drained(&mut own), ["|own", "|own"]);
        assert_eq!(drained(&mut audio), ["|audio"]);
    }

    #[test]
    fn a_zone_that_outlives_its_scope_ends_with_it() {
        let (mut own, _) = register();
        let (mut token, mut audio, _) = token();
        // Many more rounds than the buffer has slots: none may stay reserved.
        for _ in 0..100 {
            let scope = token.enter();
            let outside = begin_zone(&LATE);
            let next_scope = begin_zone(&LATE);
            drop(scope);
            assert_eq!(drained(&mut audio), ["+late", "+late", "-", "-"]);
            drop(outside);
            let scope = token.enter();
            zone!("next");
            drop(next_scope);
            assert_eq!(drained(&mut audio), ["+next"]);
            frame_mark!();
            drop(scope);
            assert_eq!(drained(&mut audio), ["|Frame", "-"]);
        }
        assert_eq!(audio.dropped(), 0);
        assert!(drained(&mut own).is_empty());
    }

    #[test]
    fn a_full_buffer_still_has_room_for_the_ends_at_the_end_of_a_scope() {
        let (mut token, mut audio, _) = token();
        let scope = token.enter();
        let guards: Vec<_> = (0..10).map(|_| begin_zone(&LATE)).collect();
        drop(scope);
        drop(guards);
        assert_eq!(drained(&mut audio), [["+late"; 8], ["-"; 8]].concat());
        assert_eq!(audio.dropped(), 2);
    }

    #[test]
    fn the_end_of_a_scope_ends_only_zones_of_the_current_connection() {
        let (mut token, mut audio, state) = token();
        let scope = token.enter();
        let first = begin_zone(&LATE);
        state.store(waiting(RECORDING), Ordering::Relaxed);
        state.store(next_connection(waiting(RECORDING)), Ordering::Relaxed);
        let second = begin_zone(&LATE);
        drop(scope);
        drop((second, first));
        assert_eq!(drained(&mut audio), ["+late", "+late", "-"]);

        // Also if nothing was recorded in the new connection, or nothing records at all.
        for next in [next_connection(state.load(Ordering::Relaxed)), FINISHED] {
            let scope = token.enter();
            let guard = begin_zone(&LATE);
            state.store(next, Ordering::Relaxed);
            drop(scope);
            drop(guard);
            assert_eq!(drained(&mut audio), ["+late"]);
        }
        assert_eq!(audio.dropped(), 0);
    }

    #[test]
    fn a_forgotten_scope_goes_on_until_the_token_is_entered_again() {
        let (mut own, _) = register();
        let (mut token_a, mut a, _) = token();
        let (mut token_b, mut b, _) = token();
        {
            let _a = token_a.enter();
            mem::forget(token_b.enter());
        }
        zone!("b");
        assert!(!b.is_closed());
        {
            // It cannot be in two threads at once.
            let elsewhere = thread::spawn(move || {
                {
                    let _scope = token_b.enter();
                    frame_mark!("elsewhere");
                }
                token_b
            });
            token_b = elsewhere.join().unwrap();
        }
        {
            let _b = token_b.enter();
            frame_mark!("b");
        }
        frame_mark!("own");
        {
            let _a = token_a.enter();
            frame_mark!("a");
        }
        assert_eq!(drained(&mut b), ["+b", "-", "|b"]);
        assert_eq!(drained(&mut a), ["|a"]);
        assert_eq!(drained(&mut own), ["|own"]);
        drop(token_b);
        assert!(b.is_closed());
    }

    #[test]
    fn a_thread_that_ends_in_a_forgotten_scope_leaves_the_token_usable() {
        let (mut token, mut audio, _) = token();
        let mut token = thread::spawn(move || {
            mem::forget(token.enter());
            frame_mark!();
            token
        })
        .join()
        .unwrap();
        drop(token.enter());
        drop(token);
        assert_eq!(drained(&mut audio), ["|Frame"]);
    }

    #[test]
    fn dropping_the_token_closes_the_buffer() {
        let (mut token, mut audio, _) = token();
        {
            let _scope = token.enter();
            frame_mark!();
        }
        assert!(!audio.is_closed());
        drop(token);
        assert!(audio.is_closed());
        assert_eq!(drained(&mut audio), ["|Frame"]);
    }

    /// Enters its token while the thread is shutting down.
    struct EntersLate(ThreadToken, Sender<()>);

    impl Drop for EntersLate {
        fn drop(&mut self) {
            {
                let _scope = self.0.enter();
                zone!("late");
            }
            frame_mark!("outside");
            let _ = self.1.send(());
        }
    }

    #[test]
    fn a_scope_works_while_the_thread_shuts_down() {
        thread_local! {
            static BEFORE: RefCell<Option<EntersLate>> = const { RefCell::new(None) };
            static AFTER: RefCell<Option<EntersLate>> = const { RefCell::new(None) };
        }
        let (token_a, mut a, _) = token();
        let (token_b, mut b, _) = token();
        let (sender, ran) = channel();
        // One is destroyed before the thread's own registration and one after it.
        let mut own = thread::spawn(move || {
            BEFORE.set(Some(EntersLate(token_a, sender.clone())));
            let (own, _) = register();
            AFTER.set(Some(EntersLate(token_b, sender)));
            own
        })
        .join()
        .unwrap();
        assert_eq!(ran.iter().count(), 2);
        assert_eq!(drained(&mut a), ["+late", "-"]);
        assert_eq!(drained(&mut b), ["+late", "-"]);
        assert_eq!(drained(&mut own), ["|outside"]);
        assert!(own.is_closed());
    }
}
