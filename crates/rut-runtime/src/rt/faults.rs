//! The explicit fault channel, bounded trap packets, terminal traps and the
//! queued disposal drain.

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;

use rut_abi::packet::{
    encode_trap_packet, TrapKind, MAX_ENCODED_TRAP_PACKET_BYTES, MAX_TRAP_MESSAGE_BYTES,
};

use super::cells::{self, CellKind};
use super::state::state;
use super::sys;

pub fn fault_pending() -> i32 {
    if state().fault != 0 {
        1
    } else {
        0
    }
}

pub fn fault_take() -> i32 {
    let st = state();
    let h = st.fault;
    st.fault = 0;
    h
}

pub fn fault_raise(handle: i32) {
    let st = state();
    if st.fault != 0 && st.fault != handle {
        cells::release(st.fault);
    }
    st.fault = handle;
}

pub fn fault_new(
    kind: i32,
    msg_ptr: u32,
    msg_len: i32,
    span_start: i32,
    span_end: i32,
    trace_meta: i32,
) -> i32 {
    let mut raw_kind = kind as u32;
    if raw_kind > 17 {
        raw_kind = TrapKind::Invalid.as_u32();
    }
    let msg: Cow<'_, str> = if msg_len <= 0 {
        Cow::Borrowed("")
    } else if let Some(bytes) = sys::guest_slice(msg_ptr, msg_len as u32) {
        let cap = MAX_TRAP_MESSAGE_BYTES.saturating_add(4);
        let bounded = if bytes.len() > cap {
            &bytes[..cap]
        } else {
            bytes
        };
        cells::charge_bytes_scan(bounded.len());
        String::from_utf8_lossy(bounded)
    } else {
        raw_kind = TrapKind::Invalid.as_u32();
        Cow::Borrowed("")
    };
    let st = state();
    let mut frames: Vec<(u32, u32)> = Vec::new();
    if trace_meta != 0 {
        // trace_meta is 1-based (0 = none); entry 0 is reachable as meta 1.
        match st.view.trace_site_meta((trace_meta - 1) as u32) {
            Some((fn_id, call_site)) => {
                let (line, col) = st.view.trace_pos(fn_id, call_site);
                frames.push((line, col));
            }
            None => {
                raw_kind = TrapKind::Invalid.as_u32();
            }
        }
    }
    for (fn_id, call_site) in sys::shadow_frames() {
        sys::fuel_check(1);
        let (line, col) = st.view.trace_pos(fn_id, call_site);
        frames.push((line, col));
    }
    let mut buf = alloc::vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let (n, _) = encode_trap_packet(
        raw_kind,
        span_start.max(0) as u32,
        span_end.max(0) as u32,
        msg.as_bytes(),
        &frames,
        &mut buf,
    )
    .unwrap_or((0, false));
    buf.truncate(n);
    cells::new_trap(raw_kind, buf)
}

pub fn trap_len(handle: i32) -> i32 {
    match cells::trap_packet_bytes(handle) {
        Some(b) => b.len() as i32,
        None => -1,
    }
}

pub fn trap_read(handle: i32, dst: i32, len: i32) -> i32 {
    let Some(packet) = cells::trap_packet_bytes(handle) else {
        return -1;
    };
    if len < 0 || dst <= 0 {
        return -1;
    }
    let len = len as usize;
    if len < packet.len() {
        return -2;
    }
    let Some(dst_slice) = sys::guest_slice(dst as u32, packet.len() as u32) else {
        return -1;
    };
    let _ = dst_slice;
    sys::write_bytes(dst as u32, packet);
    0
}

pub fn trap_free(handle: i32) {
    if cells::kind_of(handle) == Some(CellKind::Trap) {
        cells::release(handle);
    }
}

pub fn terminal_trap(handle: i32) -> ! {
    let kind = cells::trap_kind(handle);
    if let Some(packet) = cells::trap_packet_bytes(handle) {
        sys::terminal_scratch_store(packet);
        let k = TrapKind::from_u32(kind.unwrap_or(TrapKind::Invalid.as_u32()));
        sys::fatal_trap_kind(k);
    } else {
        sys::terminal_scratch_store(&[]);
        sys::fatal_trap_kind(TrapKind::Invalid);
    }
}

pub fn terminal_fault(kind: i32) -> ! {
    sys::fatal_trap_kind(TrapKind::from_u32(kind as u32))
}

pub fn terminal_trap_take() -> i32 {
    sys::terminal_take() as i32
}

pub fn terminal_trap_len() -> i32 {
    sys::terminal_len() as i32
}

pub fn escalate_if_fault() {
    if state().fault != 0 {
        let h = fault_take();
        terminal_trap(h);
    }
}

pub fn drain() {
    let st = state();
    if st.draining {
        return;
    }
    st.draining = true;
    loop {
        sys::fuel_check(1);
        let Some(handle) = st.disposal_queue.pop() else {
            break;
        };
        let Some(h) = cells::header(handle) else {
            continue;
        };
        let idx = cells::desc_disposal_idx(h.ty);
        if idx != 0 {
            sys::call_thunk1(idx as i32, handle);
            if fault_pending() != 0 {
                let fault = fault_take();
                st.draining = false;
                terminal_trap(fault);
            }
        }
        cells::release_armed_after_disposal(handle);
    }
    state().draining = false;
}
