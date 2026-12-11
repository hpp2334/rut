//! The `Wait::Block` policy: the parked wake, the settle-before-deadline
//! arm, spurious-wake tolerance, and the trap paths (a failed settle and a
//! detached future's failure leaving other frames pending).
use super::fixture::HostMachine;
use crate::interp::{Idle, Wait};
use rut_core::async_frame as af;
use std::time::{Duration, Instant};

/// `Wait::Block` on a machine whose only work is a settling
/// host future (the row registered through `register_async!`,
/// completed from a thread): the protocol parks, the worker's
/// `complete` wakes it, the take marshal lands the answer, the
/// frame retires — Drained.
#[test]
fn run_until_idle_block_drains_a_settling_host_future() {
    let mut m = HostMachine::launched();
    let worker = {
        let c = m.cell.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            c.complete(42);
        })
    };
    let t0 = Instant::now();
    let idle = m.vm.run_until_idle(Wait::Block).expect("clean run");
    worker.join().expect("the worker thread");
    assert_eq!(idle, Idle::Drained);
    // the park is real: the run lasted until the settle (a
    // spin-out would have returned Drained before the worker
    // ever completed — the pre-lane bug's exact shape)
    assert!(
        t0.elapsed() >= Duration::from_millis(25),
        "Block parked until the settle; it did not return early"
    );
    assert!(
        m.vm.first_host_pending().is_none(),
        "the settled frame left the poll set"
    );
    assert_eq!(m.vm.pending_tasks(), 0, "nothing left pending");
    let answer =
        m.vm.record_field(m.frame, af::HOST_ANSWER_FIELD as usize)
            .expect("the answer lane");
    assert_eq!(unsafe { answer.i }, 42, "the take marshal landed");
}

/// The fail path: a worker's `fail` settles AND bumps, the
/// parked protocol wakes, the `__take` marshal traps, and the
/// first trap propagates out of `run_until_idle`.
#[test]
fn run_until_idle_propagates_a_failed_settle() {
    let mut m = HostMachine::launched();
    let worker = {
        let c = m.cell.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            c.fail("kaboom".to_string());
        })
    };
    let err =
        m.vm.run_until_idle(Wait::Block)
            .expect_err("the failed settle traps at the take marshal");
    worker.join().expect("the worker thread");
    assert!(err.msg.contains("kaboom"), "{}", err.msg);
}

/// Spurious-wakeup tolerance: a bump with NO settle behind it
/// (the condvar fires, the re-poll finds the frame still
/// parked) must not end the run — the protocol re-polls, finds
/// nothing, re-parks, and the REAL settle finishes the drain.
/// The floor proves the run lasted until the real settle (a
/// protocol that answered the spurious wake would return
/// before the answer existed); the answer proves the re-poll
/// saw it.
#[test]
fn run_until_idle_tolerates_a_spurious_wake_and_re_parks() {
    let mut m = HostMachine::launched();
    let wakes = m.vm.host_wakes();
    let worker = {
        let c = m.cell.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(15));
            wakes.bump(); // spurious: the generation moves, nothing settled
            std::thread::sleep(Duration::from_millis(40));
            c.complete(42);
        })
    };
    let t0 = Instant::now();
    let idle = m.vm.run_until_idle(Wait::Block).expect("clean run");
    worker.join().expect("the worker thread");
    assert_eq!(idle, Idle::Drained);
    assert!(
        t0.elapsed() >= Duration::from_millis(45),
        "the spurious wake did not end the run — the re-park waited out the settle"
    );
    assert!(
        m.vm.first_host_pending().is_none(),
        "the settle emptied the poll set"
    );
    let answer =
        m.vm.record_field(m.frame, af::HOST_ANSWER_FIELD as usize)
            .expect("the answer lane");
    assert_eq!(
        unsafe { answer.i },
        42,
        "the re-poll delivered the real settle"
    );
}

/// The trap-in-a-detached-future edge: the launched (never
/// awaited) probe frame's failed settle traps out of
/// `run_until_idle` even though an unrelated timer is still
/// armed — the first trap propagates and the embedder exits;
/// the other frames stay pending, every reference where it
/// belongs (the poll walk's trap law).
#[test]
fn run_until_idle_propagates_a_detached_trap_leaving_other_frames_pending() {
    let mut m = HostMachine::launched();
    let sleep_frame = m.launch_mini_sleep(80);
    let worker = {
        let c = m.cell.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            c.fail("kaboom".to_string());
        })
    };
    let err =
        m.vm.run_until_idle(Wait::Block)
            .expect_err("the detached frame's failed settle traps");
    worker.join().expect("the worker thread");
    assert!(err.msg.contains("kaboom"), "{}", err.msg);
    assert!(
        m.vm.pending_tasks() > 0,
        "the trap exits with other frames pending — the embedder exits, the lots keep them"
    );
    let st =
        m.vm.record_field(sleep_frame, af::STATE_FIELD as usize)
            .expect("the sleep frame's state lane");
    assert!(
        !unsafe { st.r.is_null() },
        "the unrelated timer stays armed behind the propagated trap"
    );
}
