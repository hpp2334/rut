//! Builtin intrinsic exports: stacktrace, weak, codec (reflect lives in
//! `reflect.rs`, float math rows in `float.rs`).

use alloc::string::String;
use alloc::vec::Vec;

use rut_abi::packet::TrapKind;

use super::cells::{self, CellBody, CellKind, TraceFrame};
use super::state::{self, state};
use super::sys;

// ---- stacktrace ----

pub fn stack_trace_capture() -> i32 {
    let frames = sys::shadow_frames()
        .into_iter()
        .map(|(fn_id, call_site)| TraceFrame { fn_id, call_site })
        .collect::<Vec<_>>();
    cells::trace_cell(frames)
}

fn trace_frames(handle: i32) -> Option<&'static [TraceFrame]> {
    if cells::kind_of(handle) != Some(CellKind::Trace) {
        return None;
    }
    let ptr = cells::cell_ptr(handle)?;
    match unsafe { &(*ptr).body } {
        CellBody::Trace(f) => Some(f.as_slice()),
        _ => None,
    }
}

pub fn stack_trace_len(handle: i32) -> i32 {
    trace_frames(handle).map(|f| f.len() as i32).unwrap_or(0)
}

fn trace_frame(handle: i32, i: i32) -> Option<TraceFrame> {
    let frames = trace_frames(handle)?;
    if i < 0 || i as usize >= frames.len() {
        cells::raise_fault(TrapKind::IndexOutOfBounds, "StackTrace index out of range");
        return None;
    }
    Some(frames[i as usize])
}

pub fn stack_trace_name(handle: i32, i: i32) -> i32 {
    let Some(f) = trace_frame(handle, i) else {
        return 0;
    };
    let st = state();
    let b = st.view.trace_fn_name(f.fn_id);
    let text = String::from_utf8_lossy(b).into_owned();
    cells::str_from_text(&text)
}

pub fn stack_trace_line(handle: i32, i: i32) -> i32 {
    let Some(f) = trace_frame(handle, i) else {
        return 0;
    };
    let (line, _) = state().view.trace_pos(f.fn_id, f.call_site);
    line as i32
}

pub fn stack_trace_col(handle: i32, i: i32) -> i32 {
    let Some(f) = trace_frame(handle, i) else {
        return 0;
    };
    let (_, col) = state().view.trace_pos(f.fn_id, f.call_site);
    col as i32
}

pub fn stack_trace_render(handle: i32) -> i32 {
    let Some(frames) = trace_frames(handle) else {
        return cells::str_from_text("");
    };
    let view = state().view;
    let prog = String::from_utf8_lossy(view.program_name()).into_owned();
    let mut out = String::new();
    for (i, f) in frames.iter().enumerate() {
        sys::fuel_check(1);
        if i > 0 {
            out.push('\n');
        }
        let name = String::from_utf8_lossy(view.trace_fn_name(f.fn_id)).into_owned();
        let (line, col) = view.trace_pos(f.fn_id, f.call_site);
        out.push_str("at ");
        out.push_str(&name);
        if line == 0 && col == 0 {
            out.push_str(" (");
            out.push_str(&prog);
            out.push_str(" #");
            cells::push_u64(&mut out, f.fn_id as u64);
            out.push_str(" @ site ");
            cells::push_u64(&mut out, f.call_site as u64);
            out.push(')');
        } else {
            out.push_str(" (");
            out.push_str(&prog);
            out.push(':');
            cells::push_u64(&mut out, line as u64);
            out.push(':');
            cells::push_u64(&mut out, col as u64);
            out.push(')');
        }
    }
    cells::str_from_text(&out)
}

// ---- weak ----

pub fn weak_new(value: i32, desc: u32) -> i32 {
    if value <= 0 {
        cells::raise_fault(TrapKind::Invalid, "Weak::new: nil value");
        return 0;
    }
    if desc != 0 && !cells::type_is_ref(desc) {
        cells::raise_fault(TrapKind::Invalid, "Weak::new: non-reference value");
        return 0;
    }
    if cells::header(value).is_none() {
        cells::raise_fault(TrapKind::Invalid, "Weak::new: invalid value handle");
        return 0;
    }
    let weak = cells::weak_cell(value);
    if !cells::is_static(value) {
        state().weak_lists.entry(value).or_default().push(weak);
    }
    weak
}

pub fn weak_upgrade(weak: i32) -> i32 {
    let Some(referent) = cells::weak_referent(weak) else {
        return 0;
    };
    if referent <= 0 || cells::is_static(referent) {
        return 0;
    }
    if cells::header(referent).is_none() {
        return 0;
    }
    cells::retain(referent)
}

pub fn weak_downgrade(value: i32, desc: u32) -> i32 {
    weak_new(value, desc)
}

pub fn weak_clear(weak: i32) {
    if cells::kind_of(weak) == Some(CellKind::Weak) {
        cells::weak_clear_referent(weak);
        state::remove_weak_ref(state(), weak);
    }
}

// ---- codec ----

pub fn codec_encode_utf8(s: i32) -> i32 {
    match cells::str_bytes(s) {
        Some(b) => cells::bytes_cell(cells::copy_bytes_charged(b)),
        None => {
            cells::raise_fault(TrapKind::Invalid, "encode_utf8: not a str");
            0
        }
    }
}

pub fn codec_decode_utf8(b: i32) -> i64 {
    let Some(bytes) = cells::bytes_data(b) else {
        cells::raise_fault(TrapKind::Invalid, "decode_utf8: not bytes");
        return 0;
    };
    cells::charge_bytes_scan(bytes.len());
    match core::str::from_utf8(bytes) {
        Ok(s) => {
            let ok = cells::str_from_text(s);
            ok as u32 as i64 as u64 as i64
        }
        Err(e) => {
            let mut msg = String::from("invalid utf-8 at byte ");
            cells::push_u64(&mut msg, e.valid_up_to() as u64);
            let err = cells::str_from_text(&msg);
            ((err as u32 as u64) << 32) as i64
        }
    }
}

pub fn codec_decode_utf8_lossy(b: i32) -> i32 {
    cells::value_bytes_decode_utf8_lossy(b)
}

pub fn codec_hex_encode(b: i32) -> i32 {
    let Some(bytes) = cells::bytes_data(b) else {
        cells::raise_fault(TrapKind::Invalid, "hex_encode: not bytes");
        return 0;
    };
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = Vec::with_capacity(bytes.len() * 2);
    for &x in bytes {
        sys::fuel_check(1);
        out.push(HEX[(x >> 4) as usize]);
        out.push(HEX[(x & 0xf) as usize]);
    }
    cells::bytes_cell(out)
}

pub fn codec_hex_decode(b: i32) -> i32 {
    let Some(bytes) = cells::bytes_data(b) else {
        cells::raise_fault(TrapKind::Invalid, "hex_decode: not bytes");
        return 0;
    };
    if bytes.len() % 2 != 0 {
        cells::raise_fault(TrapKind::Invalid, "hex_decode: odd length");
        return 0;
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        sys::fuel_check(1);
        let hi = match hex_val(bytes[i]) {
            Some(v) => v,
            None => {
                cells::raise_fault(TrapKind::Invalid, "hex_decode: bad nibble");
                return 0;
            }
        };
        let lo = match hex_val(bytes[i + 1]) {
            Some(v) => v,
            None => {
                cells::raise_fault(TrapKind::Invalid, "hex_decode: bad nibble");
                return 0;
            }
        };
        out.push((hi << 4) | lo);
        i += 2;
    }
    cells::bytes_cell(out)
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn codec_base64_encode(b: i32) -> i32 {
    let Some(bytes) = cells::bytes_data(b) else {
        cells::raise_fault(TrapKind::Invalid, "base64_encode: not bytes");
        return 0;
    };
    let mut out = Vec::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < bytes.len() {
        sys::fuel_check(1);
        let b0 = bytes[i] as u32;
        let b1 = bytes.get(i + 1).copied().unwrap_or(0) as u32;
        let b2 = bytes.get(i + 2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64[((n >> 18) & 63) as usize]);
        out.push(B64[((n >> 12) & 63) as usize]);
        if i + 1 < bytes.len() {
            out.push(B64[((n >> 6) & 63) as usize]);
        } else {
            out.push(b'=');
        }
        if i + 2 < bytes.len() {
            out.push(B64[(n & 63) as usize]);
        } else {
            out.push(b'=');
        }
        i += 3;
    }
    cells::bytes_cell(out)
}

pub fn codec_base64_decode(b: i32) -> i32 {
    let Some(bytes) = cells::bytes_data(b) else {
        cells::raise_fault(TrapKind::Invalid, "base64_decode: not bytes");
        return 0;
    };
    let mut vals = Vec::with_capacity(bytes.len());
    for &c in bytes {
        sys::fuel_check(1);
        if c == b'=' || c == b'\n' || c == b'\r' {
            continue;
        }
        let Some(v) = b64_val(c) else {
            cells::raise_fault(TrapKind::Invalid, "base64_decode: bad character");
            return 0;
        };
        vals.push(v);
    }
    if vals.len() % 4 == 1 {
        cells::raise_fault(TrapKind::Invalid, "base64_decode: bad length");
        return 0;
    }
    let mut out = Vec::with_capacity(vals.len() / 4 * 3);
    let mut i = 0;
    while i + 1 < vals.len() {
        sys::fuel_check(1);
        let a = vals[i];
        let b = vals[i + 1];
        let c = vals.get(i + 2).copied().unwrap_or(0);
        let d = vals.get(i + 3).copied().unwrap_or(0);
        let n = ((a as u32) << 18) | ((b as u32) << 12) | ((c as u32) << 6) | d as u32;
        out.push(((n >> 16) & 0xff) as u8);
        if i + 2 < vals.len() {
            out.push(((n >> 8) & 0xff) as u8);
        }
        if i + 3 < vals.len() {
            out.push((n & 0xff) as u8);
        }
        i += 4;
    }
    cells::bytes_cell(out)
}

fn b64_val(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}
