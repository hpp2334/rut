//! The park door and the clock lane: `wait_hosts`'s immediate-return and
//! parked-wake shapes, and `run_until_idle`'s deadline jump (with host work
//! sharing the wait, and the settle-first ordering).
use super::fixture::HostMachine;
use rut_ir::async_frame as af;
use rut_vm::interp::{Idle, Wait};
use rut_vm::testing::{bare_vm, vm_wait_hosts};
use std::time::{Duration, Instant};

/// The immediate-return shape AND the parked wake: a settle
/// that landed before the park answers true at once; a settle
/// landing from another thread wakes the park and answers
/// true.
#[test]
fn wait_hosts_answers_the_parked_wake_and_the_pre_park_settle() {
    let mut vm = bare_vm();
    let wakes = vm.host_wakes();
    wakes.bump();
    assert!(
        vm_wait_hosts(&mut vm, None),
        "a settle that landed before the park answers true"
    );
    let bumper = {
        let wakes = wakes.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            wakes.bump();
        })
    };
    assert!(vm_wait_hosts(&mut vm, None), "the parked wake answers true");
    bumper.join().expect("the bumper thread");
}

/// No settle: the timeout answers false, honors the deadline,
/// and does not hang.
#[test]
fn wait_hosts_timeout_answers_false_without_hanging() {
    let mut vm = bare_vm();
    let t0 = Instant::now();
    assert!(
        !vm_wait_hosts(&mut vm, Some(Duration::from_millis(50))),
        "no settle: the timeout answers false"
    );
    assert!(
        t0.elapsed() >= Duration::from_millis(45),
        "the deadline was honored, not skipped"
    );
}

/// The clock lane: host work shares the wait with a timer —
/// the Some(d) arm parks bounded by the deadline, jumps the
/// virtual clock (`set_now`), the sleep frame retires on its
/// re-drive after the expiry — and the host future's late
/// settle (after the deadline) finishes the drain.
#[test]
fn run_until_idle_jumps_the_clock_while_host_work_parks() {
    let mut m = HostMachine::launched();
    let sleep_frame = m.launch_mini_sleep(50);
    // the settle lands AFTER the deadline: the bounded park
    // runs the clock out first, the Block park catches it late
    let worker = {
        let c = m.cell.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            c.complete(42);
        })
    };
    let idle = m.vm.run_until_idle(Wait::Block).expect("clean run");
    worker.join().expect("the worker thread");
    assert_eq!(idle, Idle::Drained);
    assert_eq!(
        m.vm.now_ms(),
        50,
        "the virtual clock sits at the deadline it jumped to"
    );
    assert_eq!(
        m.vm.pending_tasks(),
        0,
        "the host future and the timer both retired"
    );
    let st =
        m.vm.record_field(sleep_frame, af::STATE_FIELD as usize)
            .expect("the sleep frame's state lane");
    assert!(
        unsafe { st.r.is_null() },
        "the sleep frame retired on the re-drive after the expiry"
    );
}

/// Mixed ordering, the wake-first half of
/// [`run_until_idle_jumps_the_clock_while_host_work_parks`]:
/// the host settle lands BEFORE the deadline — the bounded
/// park returns on the settle (the either-first contract), the
/// probe frame retires, and the timer still fires after (the
/// clock jumps the rest of the way). The wall clock says which
/// lane ran first: the run ends well inside the deadline
/// window.
#[test]
fn run_until_idle_wakes_before_the_deadline_and_the_timer_still_fires() {
    let mut m = HostMachine::launched();
    let sleep_frame = m.launch_mini_sleep(80);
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
    assert!(
        t0.elapsed() < Duration::from_millis(70),
        "the settle woke the bounded park before the deadline"
    );
    assert_eq!(
        m.vm.now_ms(),
        80,
        "the timer lane still ran — the clock jumped the rest of the way"
    );
    assert_eq!(m.vm.pending_tasks(), 0, "both lots emptied");
    let st =
        m.vm.record_field(sleep_frame, af::STATE_FIELD as usize)
            .expect("the sleep frame's state lane");
    assert!(
        unsafe { st.r.is_null() },
        "the sleep frame fired after the early host wake"
    );
    let answer =
        m.vm.record_field(m.frame, af::ANSWER_FIELD as usize)
            .expect("the answer lane");
    assert_eq!(unsafe { answer.i }, 42, "the probe's answer landed");
}
