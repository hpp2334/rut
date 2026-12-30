//! The explicit fault channel, bounded trap packets, terminal traps and the
//! queued disposal drain.

use rut_abi::packet::{
    encode_trap_packet, TrapFrameRef, TrapKind, TrapSiteRef, MAX_ENCODED_TRAP_PACKET_BYTES,
    MAX_TRAP_FRAMES, MAX_TRAP_MESSAGE_BYTES,
};

use super::cells::{self, CellKind};
use super::heap::HeapAlloc;
use super::state::state;
use super::support::{RString, RVec};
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

/// Install the current trap site register for later runtime-helper faults.
pub fn site_set(span_start: i32, span_end: i32, trace_meta: i32) {
    let view = state().view;
    let (module, line, col): (&'static [u8], u32, u32) = if trace_meta > 0 {
        match view.trace_site_meta((trace_meta - 1) as u32) {
            Some((fn_id, call_site)) => {
                let (line, col) = view.trace_pos(fn_id, call_site);
                (view.trace_module(fn_id), line, col)
            }
            None => (b"", 0, 0),
        }
    } else {
        (b"", 0, 0)
    };
    let st = state();
    st.trap_site.present = true;
    st.trap_site.module = module;
    st.trap_site.span_start = span_start.max(0) as u32;
    st.trap_site.span_end = span_end.max(0) as u32;
    st.trap_site.line = line;
    st.trap_site.col = col;
}

fn encode_fault_packet(
    kind_raw: u32,
    site: Option<TrapSiteRef<'_>>,
    message: &[u8],
    alloc: HeapAlloc,
) -> RVec<u8> {
    let view = state().view;
    let shadow = sys::shadow_frames(alloc);
    let mut frames: RVec<TrapFrameRef<'static>> =
        RVec::with_capacity_in(shadow.len().min(MAX_TRAP_FRAMES), alloc);
    for (fn_id, call_site) in shadow {
        sys::fuel_check(1);
        let (line, col) = view.trace_pos(fn_id, call_site);
        frames.push(TrapFrameRef {
            module: view.trace_module(fn_id),
            line,
            col,
        });
    }
    let mut buf = RVec::with_capacity_in(MAX_ENCODED_TRAP_PACKET_BYTES, alloc);
    buf.resize(MAX_ENCODED_TRAP_PACKET_BYTES, 0u8);
    let (n, _) = encode_trap_packet(
        kind_raw,
        site,
        message,
        frames.as_slice(),
        false,
        buf.as_mut_slice(),
    )
    .unwrap_or((0, false));
    buf.truncate(n);
    buf
}

/// Raise a runtime-helper fault from the current site register and the
/// active shadow frames through the one packet encoder.
pub fn raise_fault(kind: TrapKind, msg: &str) -> i32 {
    let alloc = state().alloc;
    let site_state = state().trap_site;
    let site = if site_state.present {
        Some(TrapSiteRef {
            module: site_state.module,
            span_start: site_state.span_start,
            span_end: site_state.span_end,
            line: site_state.line,
            col: site_state.col,
        })
    } else {
        None
    };
    let packet = encode_fault_packet(kind.as_u32(), site, msg.as_bytes(), alloc);
    let h = cells::new_trap(kind.as_u32(), packet);
    state().fault = h;
    h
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
    let view = state().view;
    let alloc = state().alloc;
    let mut msg = RString::new_in(alloc);
    if msg_len <= 0 {
    } else if let Some(bytes) = sys::guest_slice(msg_ptr, msg_len as u32) {
        let cap = MAX_TRAP_MESSAGE_BYTES.saturating_add(4);
        let bounded = if bytes.len() > cap {
            &bytes[..cap]
        } else {
            bytes
        };
        cells::charge_bytes_scan(bounded.len());
        msg = RString::from_utf8_lossy_in(bounded, alloc);
    } else {
        raw_kind = TrapKind::Invalid.as_u32();
    }
    let mut line = 0u32;
    let mut col = 0u32;
    let mut module: &'static [u8] = b"";
    if trace_meta != 0 {
        // trace_meta is 1-based (0 = none); entry 0 is reachable as meta 1.
        match view.trace_site_meta((trace_meta - 1) as u32) {
            Some((fn_id, call_site)) => {
                let (l, c) = view.trace_pos(fn_id, call_site);
                line = l;
                col = c;
                module = view.trace_module(fn_id);
            }
            None => {
                raw_kind = TrapKind::Invalid.as_u32();
            }
        }
    }
    let site_present = span_start != 0 || span_end != 0 || trace_meta != 0;
    let site = if site_present {
        Some(TrapSiteRef {
            module,
            span_start: span_start.max(0) as u32,
            span_end: span_end.max(0) as u32,
            line,
            col,
        })
    } else {
        None
    };
    let packet = encode_fault_packet(raw_kind, site, msg.as_bytes(), alloc);
    cells::new_trap(raw_kind, packet)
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
