//! The wake substrate's own tests (the thread law's disclosed exception:
//! these play the embedder's worker).

use std::time::Duration;

use crate::interp::wake::HostWakes;
use crate::interp::{Completer, FAILED, READY};

/// bump() increments the generation, and a waiter parked on the
/// current epoch wakes exactly when the NEXT bump lands (its
/// answer names the epoch it woke on — an immediate-return bug
/// would answer the stale one).
#[test]
fn bump_moves_the_generation_and_wakes_a_parked_waiter() {
    let wakes = HostWakes::shared();
    assert_eq!(wakes.generation(), 0, "a fresh cell starts at 0");
    wakes.bump();
    assert_eq!(wakes.generation(), 1, "one bump, one generation");

    // park a waiter on the CURRENT generation; it may only answer
    // once the next bump moves past it
    let waiter = {
        let wakes = wakes.clone();
        std::thread::spawn(move || wakes.wait_since(1))
    };
    std::thread::sleep(Duration::from_millis(50)); // let it park
    wakes.bump();
    assert_eq!(
        waiter.join().expect("the waiter thread"),
        2,
        "the parked waiter woke on the bump and saw its generation"
    );
    assert_eq!(wakes.generation(), 2);
}

/// The settle-then-signal order: a worker completes; a waiter that
/// parks AFTER the completion never blocks — the generation
/// already moved, so `wait_since` on any pre-settle epoch returns
/// immediately (the immediate-return shape the driving loop's
/// race-free re-check rides).
#[test]
fn the_settle_precedes_the_signal_and_a_late_waiter_never_blocks() {
    let wakes = HostWakes::shared();
    let c: Completer<u64> = Completer::with_wake(wakes.clone());

    // the worker settles from another thread; the join proves the
    // settle AND its bump are done before the waiter arrives
    let worker = {
        let c = c.clone();
        std::thread::spawn(move || c.complete(7))
    };
    worker.join().expect("the worker thread");

    assert_eq!(c.poll(), READY, "the settle landed");
    assert_eq!(wakes.generation(), 1, "one settle, one bump");
    // the immediate-return shape: parking on a pre-settle epoch
    // answers at once — the signal did not precede the settle
    assert_eq!(wakes.wait_since(0), 1);
    // and the answer the signal woke for is actually there
    assert_eq!(c.take_result().expect("the answer"), 7);
}

/// A `fail` settles AND bumps — a failed host future wakes the
/// machine too (the await must trap, not hang).
#[test]
fn fail_settles_and_bumps() {
    let wakes = HostWakes::shared();
    let c: Completer<u64> = Completer::with_wake(wakes.clone());
    c.fail("wire dead".to_string());
    assert_eq!(c.poll(), FAILED);
    assert_eq!(wakes.generation(), 1, "a failure is a settle");
    match c.take_result() {
        Err(trap) => assert!(trap.msg.contains("wire dead")),
        Ok(_) => panic!("a failed completer traps"),
    }
}
