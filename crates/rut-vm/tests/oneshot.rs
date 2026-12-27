//! The `oneshot` primitive: send-before-await answers at once,
//! await-then-send wakes through the registered waker, a dropped sender
//! answers `Err(Canceled)`, and a dropped receiver makes `send` fail.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

use rut_vm::{oneshot, Canceled};

struct Flag(AtomicBool);

impl Wake for Flag {
    fn wake(self: Arc<Self>) {
        self.0.store(true, Ordering::SeqCst);
    }
}

fn flag_waker() -> (Arc<Flag>, Waker) {
    let flag = Arc::new(Flag(AtomicBool::new(false)));
    let waker = Waker::from(flag.clone());
    (flag, waker)
}

#[test]
fn send_before_await_answers_at_once() {
    let (tx, rx) = oneshot::<i64>();
    tx.send(7).expect("send");
    let mut rx = Box::pin(rx);
    let (_flag, waker) = flag_waker();
    let mut cx = Context::from_waker(&waker);
    assert!(matches!(
        Pin::as_mut(&mut rx).poll(&mut cx),
        Poll::Ready(Ok(7))
    ));
}

#[test]
fn await_then_send_wakes_through_the_waker() {
    let (tx, rx) = oneshot::<i64>();
    let mut rx = Box::pin(rx);
    let (flag, waker) = flag_waker();
    let mut cx = Context::from_waker(&waker);
    assert!(matches!(Pin::as_mut(&mut rx).poll(&mut cx), Poll::Pending));
    assert!(!flag.0.load(Ordering::SeqCst), "nothing woke yet");
    tx.send(9).expect("send");
    assert!(flag.0.load(Ordering::SeqCst), "the registered waker woke");
    assert!(matches!(
        Pin::as_mut(&mut rx).poll(&mut cx),
        Poll::Ready(Ok(9))
    ));
}

#[test]
fn a_dropped_sender_answers_canceled() {
    let (tx, rx) = oneshot::<i64>();
    let mut rx = Box::pin(rx);
    let (flag, waker) = flag_waker();
    let mut cx = Context::from_waker(&waker);
    assert!(matches!(Pin::as_mut(&mut rx).poll(&mut cx), Poll::Pending));
    drop(tx);
    assert!(flag.0.load(Ordering::SeqCst), "the drop woke the waker");
    match Pin::as_mut(&mut rx).poll(&mut cx) {
        Poll::Ready(Err(Canceled)) => {}
        _ => panic!("a dropped sender answers Err(Canceled)"),
    }
}

#[test]
fn a_dropped_receiver_makes_send_fail_with_the_value() {
    let (tx, rx) = oneshot::<i64>();
    drop(rx);
    assert_eq!(tx.send(11), Err(11), "the value comes back to the sender");
}

#[test]
fn send_from_another_thread_wakes_the_receiver() {
    let (tx, rx) = oneshot::<u64>();
    let mut rx = Box::pin(rx);
    let (flag, waker) = flag_waker();
    let mut cx = Context::from_waker(&waker);
    assert!(matches!(Pin::as_mut(&mut rx).poll(&mut cx), Poll::Pending));
    let worker = std::thread::spawn(move || tx.send(5).expect("send"));
    worker.join().expect("worker");
    assert!(flag.0.load(Ordering::SeqCst));
    assert!(matches!(
        Pin::as_mut(&mut rx).poll(&mut cx),
        Poll::Ready(Ok(5))
    ));
}
