//! Post-abort accounting: `cancel` flags and re-enqueues, the cancel probe
//! retires the frame, and `run_until_idle` reaches `Drained` on the
//! emptying lots alone.
use super::fixture::HostMachine;
use crate::interp::{Idle, Wait};
use rut_core::async_frame as af;

/// Post-abort accounting: `cancel` flags the frame and
/// re-enqueues; the re-drive runs the cancel probe (the cx
/// `cancelled()` data path), the abort row fires, the frame
/// retires — out of the ready queue AND the poll set — and
/// `run_until_idle` reaches Drained on the emptying lots
/// alone. The worker NEVER settles: the residual armed
/// completer is the disclosed wait-forever law; retirement is
/// the accounting's job (a broken accounting here parks the
/// Block run forever — the hang IS the loud failure). A
/// retired frame answers `false` to a second cancel.
#[test]
fn cancel_retires_the_frame_and_idle_arrives_when_the_lots_empty() {
    let mut m = HostMachine::launched();
    assert_eq!(
        m.vm.run_until_idle(Wait::NonBlock).expect("clean run"),
        Idle::WouldBlock,
        "the frame parks in the poll set first"
    );
    assert!(m.vm.first_host_pending().is_some(), "parked");
    assert!(m.vm.cancel(m.frame), "the cancel flags a live frame");
    let idle = m.vm.run_until_idle(Wait::Block).expect("clean run");
    assert_eq!(
        idle,
        Idle::Drained,
        "idle on the emptying lots — no settle needed"
    );
    assert_eq!(m.vm.pending_tasks(), 0, "every lot empty");
    assert!(m.vm.first_host_pending().is_none(), "the poll set emptied");
    let st =
        m.vm.record_field(m.frame, af::STATE_FIELD as usize)
            .expect("the state lane");
    assert!(unsafe { st.r.is_null() }, "the cancelled frame retired");
    assert!(!m.vm.cancel(m.frame), "a retired frame does not re-cancel");
}
