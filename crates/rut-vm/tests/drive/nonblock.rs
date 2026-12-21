//! The `Wait::NonBlock` policy: parked host work answers `WouldBlock`, a
//! settle that lands inside the call drains, and the deadline arm never
//! parks (the wasm lane's contract).
use super::fixture::HostMachine;
use rut_ir::async_frame as af;
use rut_ir::program::Program;
use rut_ir::types::TypeTable;
use rut_vm::interp::{HostRegistry, Idle, Vm, Wait};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// `Wait::NonBlock` never parks: host-parked work answers
/// WouldBlock; work that settles inside the call (the JS-host
/// contract) and an empty machine answer Drained.
#[test]
fn run_until_idle_nonblock_answers_wouldblock_and_drains() {
    let mut m = HostMachine::launched();
    assert_eq!(
        m.vm.run_until_idle(Wait::NonBlock).expect("clean run"),
        Idle::WouldBlock,
        "parked host work and a no-park policy: WouldBlock"
    );
    assert_eq!(
        m.vm.pending_tasks(),
        1,
        "the driven frame sits in the poll set, unanswered"
    );

    // the JS-host shape: the future settles inside the call —
    // Drained without a single park
    let mut m2 = HostMachine::new();
    m2.cell.complete(7);
    m2.vm.launch(m2.frame);
    assert_eq!(
        m2.vm.run_until_idle(Wait::NonBlock).expect("clean run"),
        Idle::Drained,
        "a settle inside the call drains without parking"
    );

    let mut prog = Program {
        types: TypeTable::boot(),
        ..Program::default()
    };
    prog.finish();
    let mut vm = Vm::builder()
        .program(Rc::new(prog))
        .hosts(HostRegistry::new())
        .build()
        .expect("test fixture boots");
    assert_eq!(
        vm.run_until_idle(Wait::NonBlock).expect("clean run"),
        Idle::Drained,
        "no work at all drains at once"
    );
}

/// The deadline arm under NonBlock never parks either: host
/// work plus a timer fast-forwards the virtual clock and
/// answers WouldBlock — no stall (a bounded park here would
/// show up as wall time). The WouldBlock answer comes only
/// after the probe round retires the expired timer's frame:
/// the verdict names genuinely un-drivable work.
#[test]
fn run_until_idle_nonblock_never_parks_the_deadline_arm() {
    let mut m = HostMachine::launched();
    let sleep_frame = m.launch_mini_sleep(50);
    let t0 = Instant::now();
    let idle = m.vm.run_until_idle(Wait::NonBlock).expect("clean run");
    assert_eq!(idle, Idle::WouldBlock);
    assert!(
        t0.elapsed() < Duration::from_millis(40),
        "the deadline arm must not park under NonBlock"
    );
    assert_eq!(m.vm.now_ms(), 50, "the clock lane still ran");
    let st = m.vm.record_field(sleep_frame, af::STATE_FIELD as usize);
    assert!(
        unsafe { st.r.is_null() },
        "the timer frame retired before the WouldBlock verdict"
    );
    assert_eq!(m.vm.pending_tasks(), 1, "only the host park remains");
}
