//! Length-domain checks: array repeat counts and `bytes::zeroed` lengths are
//! non-negative, and a negative value faults `Invalid` through one runtime
//! helper with only op `1` (array repeat) and op `3` (`bytes.zeroed`).

use rut_abi::packet::TrapKind;

use super::cells;
use super::state::state;
use super::support::RString;

pub fn check_length(op: i32, n: i32) -> i32 {
    if n >= 0 {
        return n;
    }
    let alloc = state().alloc;
    let mut msg = RString::new_in(alloc);
    match op {
        1 => {
            msg.push_str("array repeat: negative count (");
            cells::push_i64(&mut msg, n as i64);
            msg.push(')');
        }
        3 => {
            msg.push_str("bytes.zeroed: negative length (");
            cells::push_i64(&mut msg, n as i64);
            msg.push(')');
        }
        _ => {
            msg.push_str("check_length: unknown op (");
            cells::push_i64(&mut msg, n as i64);
            msg.push(')');
        }
    }
    cells::raise_fault(TrapKind::Invalid, msg.as_str());
    0
}
