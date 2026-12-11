//! The machine's wake cell: a generation counter that answers "a host future
//! settled since you last looked". Every [`Completer`](crate::interp::Completer)
//! is wired to the ONE cell of its machine (the registry's, carried onto the
//! `Vm`) — a `complete`/`fail` bumps the generation and notifies AFTER the
//! settle, so a driving loop that parks on [`HostWakes::wait_since`] wakes
//! only to work worth doing (the run-waits-host-futures lane's substrate).
//!
//! One cell per machine, shared by every host future in it — a future
//! settling without a bump is structurally impossible (the old detached
//! `Completer::new` is gone; `with_wake` is the only mint).

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// The machine's wake cell: a generation counter that answers "a host
/// future settled since you last looked". Every [`Completer`](crate::interp::Completer) is wired
/// to the ONE cell of its machine (the registry's, carried onto the
/// [`Vm`](crate::interp::Vm) — a `complete`/`fail` bumps the generation and notifies
/// AFTER the settle, so a driving loop that parks on
/// [`HostWakes::wait_since`] wakes only to work worth doing (the
/// run-waits-host-futures lane's substrate; the driving protocol is
/// [`Vm::run_until_idle`](crate::interp::Vm::run_until_idle)).
///
/// One cell per machine, shared by every host future in it — a future
/// settling without a bump is structurally impossible (the old
/// detached `Completer::new` is gone; `with_wake` is the only mint).
#[derive(Default)]
pub struct HostWakes {
    mx: Mutex<u64>,
    cv: Condvar,
}

/// The shared handle — an `Arc` clone is the wiring every completer
/// carries.
pub type HostWakesHandle = Arc<HostWakes>;

impl HostWakes {
    /// The canonical mint: a fresh cell, already shared. The registry
    /// owns the machine's; tests mint their own.
    pub fn shared() -> HostWakesHandle {
        Arc::new(HostWakes::default())
    }

    /// One settle happened. Locks, increments, unlocks, notifies — the
    /// notify is OUTSIDE the lock (a woken waiter must be able to
    /// re-acquire the mutex without racing the bumper).
    pub fn bump(&self) {
        let mut g = self.mx.lock().expect("host wakes");
        *g += 1;
        drop(g);
        self.cv.notify_all();
    }

    /// The current generation — the counter is observable (the saved
    /// epoch a waiter parks against).
    pub fn generation(&self) -> u64 {
        *self.mx.lock().expect("host wakes")
    }

    /// Park until the generation moves past `seen`; answers the
    /// generation after the waking bump. Spurious wakeups re-park (the
    /// `while` is the condvar contract).
    pub fn wait_since(&self, seen: u64) -> u64 {
        let mut g = self.mx.lock().expect("host wakes");
        while *g <= seen {
            g = self.cv.wait(g).expect("host wakes");
        }
        *g
    }

    /// [`Self::wait_since`] with a deadline: park until the generation moves
    /// past `seen` or `timeout` elapses — answers whether a settle
    /// fired. `None` waits forever (the condvar's plain `wait`; the
    /// driving protocol's `Wait::Block` arm). The caller supplies the
    /// epoch it last observed (the driving turn's pre-poll snapshot),
    /// so a settle that landed between the last poll and this park
    /// answers at once — the signal never precedes the settle, and a
    /// pre-park settle is never lost. Spurious wakeups re-park (the
    /// `while` is the condvar contract); on the timeout path the
    /// deadline is honored against the clock (a spurious wake re-waits
    /// only the remainder, never the whole budget), and a deadline
    /// that runs out with no settle answers `false` — the caller
    /// re-polls regardless.
    pub fn wait_since_for(&self, seen: u64, timeout: Option<Duration>) -> bool {
        let mut g = self.mx.lock().expect("host wakes");
        let deadline = timeout.map(|t| Instant::now() + t);
        while *g <= seen {
            match deadline {
                Some(d) => {
                    let now = Instant::now();
                    if now >= d {
                        break; // the clock ran out with no settle
                    }
                    let (guard, _) = self.cv.wait_timeout(g, d - now).expect("host wakes");
                    g = guard;
                }
                None => g = self.cv.wait(g).expect("host wakes"),
            }
        }
        *g > seen
    }
}
