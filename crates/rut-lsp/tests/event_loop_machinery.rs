//! The machinery's own gate — the NEUTRAL-QUEUE and CANCEL laws with
//! dummy cmds, driven directly on the loop (native, deterministic; D8:
//! the fake clock STORES the wake source and RECORDS arms, the test
//! fires the stored Rc by hand — zero timers). The house law: no test
//! code under `src/`; the machinery rides the `testing` facade.

use futures::channel::mpsc::{unbounded, UnboundedReceiver};
use futures::FutureExt;
use futures::StreamExt;
use rut_lsp::env::{Io, WakeFn};
use rut_lsp::testing::{
    handle, loop_boot, loop_world_open, Cmd, DeferTask, Loop, Msg, Reply, DEBOUNCE_MS,
};
use std::cell::RefCell;
use std::rc::Rc;

/// the machinery fake: reads always miss (no dummy cmd walks), the
/// clock records arms and stores the wake source. `clock: false`
/// spells the capability-less env (D3's degrade world).
#[derive(Default)]
struct ClockIo {
    clock: bool,
    arms: RefCell<Vec<u32>>,
    wake: RefCell<Option<WakeFn>>,
}

impl ClockIo {
    /// with the clock capability
    fn ticking() -> ClockIo {
        ClockIo {
            clock: true,
            ..Default::default()
        }
    }
}

impl Io for ClockIo {
    fn read(&self, _path: &str) -> Option<Vec<u8>> {
        None
    }
    fn read_dir(&self, _path: &str) -> Option<Vec<String>> {
        None
    }
    fn is_dir(&self, _path: &str) -> bool {
        false
    }
    fn notify(&self, _message: &str, _is_error: bool) {}
    fn set_wake(&self, wake: WakeFn) {
        *self.wake.borrow_mut() = Some(wake);
    }
    fn arm_wake(&self, ms: u32) -> bool {
        if !self.clock {
            return false; // the host object carried no wakeAfter
        }
        self.arms.borrow_mut().push(ms);
        true
    }
}

/// a bare loop (no env) — the caller owns the inbox pair
fn bare_loop() -> (Loop, UnboundedReceiver<Msg>) {
    let (tx, rx) = unbounded::<Msg>();
    (loop_boot(tx), rx)
}

/// a loop with the ticking clock installed through the REAL SetEnv
/// lane — the wake-source install is the plumbing under test too
fn clocked_loop() -> (Loop, Rc<ClockIo>, UnboundedReceiver<Msg>) {
    let (mut l, rx) = bare_loop();
    let io = Rc::new(ClockIo::ticking());
    let (stx, srx) = futures::channel::oneshot::channel();
    handle(
        &mut l,
        Msg::SetEnv {
            env: io.clone(),
            tx: stx,
        },
    );
    assert!(
        matches!(srx.now_or_never(), Some(Ok(Reply::Done))),
        "SetEnv answers Done"
    );
    (l, io, rx)
}

#[test]
fn set_env_installs_the_wake_source_on_the_self_address() {
    // the full plumbing: SetEnv hands the env a closure that posts
    // the identity-free Wake on the loop's OWN inbox — not a host
    // callback lane, exactly the self-address
    let (_l, io, mut rx) = clocked_loop();
    let wake = io.wake.borrow().clone().expect("the wake source installed");
    wake();
    assert!(
        matches!((&mut rx.next()).now_or_never(), Some(Some(Msg::Wake))),
        "firing the stored wake posts Msg::Wake on the inbox"
    );
}

#[test]
fn the_neutral_queue_never_drops_or_reorders() {
    let (mut l, io, mut rx) = clocked_loop();
    // two DISTINCT dummy cmds: Analyze stores the doc, Forget
    // removes it — the FIFO law is observable in the end state (a
    // reversed drain would leave the doc in)
    let uri = "file:///sched/fifo.rut".to_string();
    let (a_tx, mut a_rx) = futures::channel::oneshot::channel();
    let (b_tx, mut b_rx) = futures::channel::oneshot::channel();
    l.defer(Cmd::Analyze {
        uri: uri.clone(),
        src: "fn main() -> nil {\n}\n".to_string(),
        tx: a_tx,
    });
    l.defer(Cmd::Forget { uri, tx: b_tx });
    // queued, not dispatched: no reply, no doc — and ONE armed
    // window covers the whole batch
    assert!((&mut a_rx).now_or_never().is_none() && (&mut b_rx).now_or_never().is_none());
    assert!(!loop_world_open(&l, "file:///sched/fifo.rut"));
    assert_eq!(l.sched.queue.len(), 2);
    assert_eq!(*io.arms.borrow(), vec![DEBOUNCE_MS], "one window arms once");
    // the stored wake fires the tick: BOTH dispatch, in order
    let wake = io.wake.borrow().clone().expect("the wake source");
    wake();
    assert!(matches!(
        (&mut rx.next()).now_or_never(),
        Some(Some(Msg::Wake))
    ));
    l.on_wake();
    assert!(matches!(
        (&mut a_rx).now_or_never(),
        Some(Ok(Reply::Text(_)))
    ));
    assert!(matches!((&mut b_rx).now_or_never(), Some(Ok(Reply::Done))));
    // Analyze ran BEFORE Forget (reversed, the doc would remain)
    assert!(!loop_world_open(&l, "file:///sched/fifo.rut"));
    assert!(l.sched.queue.is_empty() && !l.sched.armed);
}

#[test]
fn cancel_is_total_and_idempotent() {
    let (mut l, _io, _rx) = clocked_loop();
    // still queued — cancel hands the cmd BACK (the CALLER answers
    // it; the test holds it, so nothing answers yet)
    let (tx, mut rx) = futures::channel::oneshot::channel();
    let t = l.defer(Cmd::Legend { tx });
    let cancelled = l.cancel_defer(t);
    assert!(matches!(cancelled, Some(Cmd::Legend { .. })));
    // idempotent — a second cancel answers None, never a double answer
    assert!(l.cancel_defer(t).is_none());
    // the cancelled cmd NEVER dispatched, not even at the tick
    l.on_wake();
    assert!(
        (&mut rx).now_or_never().is_none(),
        "a cancelled cmd never runs while its caller holds it"
    );
    // the caller dropping it unanswered is the canceled-oneshot
    // shape (the bridge's error envelope) — never the loop's voice
    drop(cancelled);
    assert!(matches!((&mut rx).now_or_never(), Some(Err(_))));
    // after the tick drained: the same handle answers None (its cmd
    // already fired and answered its own caller)
    let (tx2, mut rx2) = futures::channel::oneshot::channel();
    let t2 = l.defer(Cmd::Legend { tx: tx2 });
    l.on_wake();
    assert!(matches!(
        (&mut rx2).now_or_never(),
        Some(Ok(Reply::Text(_)))
    ));
    assert!(l.cancel_defer(t2).is_none());
    // the eager-path sentinel names no task; neither does any
    // never-queued id
    assert!(l.cancel_defer(DeferTask::spent()).is_none());
    assert!(l.cancel_defer(DeferTask(9999)).is_none());
}

#[test]
fn a_spurious_wake_is_a_noop() {
    let (mut l, _io, _rx) = clocked_loop();
    l.on_wake(); // an empty queue: no crash, nothing dispatched
    assert!(l.sched.queue.is_empty() && !l.sched.armed);
}

#[test]
fn no_env_and_no_clock_dispatch_eagerly() {
    // no env at all: defer runs the cmd NOW and hands back the
    // spent sentinel (D3)
    let (mut l, _rx) = bare_loop();
    let (a_tx, mut a_rx) = futures::channel::oneshot::channel();
    let t = l.defer(Cmd::Legend { tx: a_tx });
    assert_eq!(t, DeferTask::spent());
    assert!(matches!(
        (&mut a_rx).now_or_never(),
        Some(Ok(Reply::Text(_)))
    ));
    assert!(l.sched.queue.is_empty());

    // an env WITHOUT the clock (arm_wake ⇒ false): same degrade —
    // the biz arms are identical either way, the queue never grows
    let (mut l2, _rx2) = bare_loop();
    let io = Rc::new(ClockIo::default()); // clock: false
    let (stx, _srx) = futures::channel::oneshot::channel();
    handle(&mut l2, Msg::SetEnv { env: io, tx: stx });
    let (b_tx, mut b_rx) = futures::channel::oneshot::channel();
    let t2 = l2.defer(Cmd::Legend { tx: b_tx });
    assert_eq!(t2, DeferTask::spent());
    assert!(matches!(
        (&mut b_rx).now_or_never(),
        Some(Ok(Reply::Text(_)))
    ));
    assert!(l2.sched.queue.is_empty());
}
