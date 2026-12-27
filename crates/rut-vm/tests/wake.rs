//! The wake substrate's own tests (the thread law's disclosed exception:
//! these play the embedder's worker).

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use rut_vm::interp::HostWakes;
use rut_vm::{oneshot, Canceled};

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

/// The settle-then-signal order: a worker sends through a `oneshot`
/// whose registered waker is the machine's wake cell; the waiter parks
/// on the pre-settle epoch and wakes on the send, seeing the answer
/// already there.
#[test]
fn the_settle_precedes_the_signal_and_a_late_waiter_never_blocks() {
    let wakes = HostWakes::shared();
    let (tx, rx) = oneshot::<u64>();
    let mut rx = Box::pin(rx);
    let waker = Waker::from(wakes.clone());
    let mut cx = Context::from_waker(&waker);
    assert!(matches!(Pin::as_mut(&mut rx).poll(&mut cx), Poll::Pending));

    let worker = std::thread::spawn(move || tx.send(7));
    worker.join().expect("worker").expect("send");

    assert_eq!(wakes.generation(), 1, "one settle, one bump");
    assert_eq!(wakes.wait_since(0), 1);
    assert!(matches!(
        Pin::as_mut(&mut rx).poll(&mut cx),
        Poll::Ready(Ok(7))
    ));
}

/// A dropped sender settles AND wakes — the receiver answers
/// `Err(Canceled)` and the machine's cell moves too.
#[test]
fn a_dropped_sender_wakes_and_answers_canceled() {
    let wakes = HostWakes::shared();
    let (tx, rx) = oneshot::<u64>();
    let mut rx = Box::pin(rx);
    let waker = Waker::from(wakes.clone());
    let mut cx = Context::from_waker(&waker);
    assert!(matches!(Pin::as_mut(&mut rx).poll(&mut cx), Poll::Pending));
    drop(tx);
    assert_eq!(wakes.generation(), 1, "the drop is a wake");
    match Pin::as_mut(&mut rx).poll(&mut cx) {
        Poll::Ready(Err(Canceled)) => {}
        _ => panic!("the dropped sender answers Err(Canceled)"),
    }
}
