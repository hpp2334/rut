//! The stack snapshot's engine half — the bodies behind the engine's
//! `builtin` trace rows (the capture row, `trace_len`, `trace_name`,
//! `trace_line`, `trace_col`, `trace_render`).
//!
//! Capture is a RAW frame walk (no names, no source, no symbolication);
//! the readers symbolicate LAZILY, per index, against the loaded program
//! (the rows' own labels, the position table for line/col), degrading
//! to `0`/pc-only text when stripped. The payload is a [`TraceBox`] — a
//! host box behind `StackTrace`'s hidden slot; the engine's `core` rows
//! are its only readers.

use super::frame::Frame;
use crate::engine::Vm;
use crate::heap::{TraceFrame, Trap, TrapKind};

/// The `TraceBox` payload: the captured frames, innermost first, and
/// nothing else (symbolication is per-read against the loaded program).
pub(crate) struct TraceBox {
    pub(crate) frames: Vec<TraceFrame>,
}

/// `StackTrace::capture` — the frame walk over the ONE unified stack
/// (rut frames and host crossings interleaved, active frame at
/// `last()`). O(depth) pushes, one payload allocation: pay-per-capture,
/// opt-in at the raise site.
///
/// The intrinsic lowering calls this row directly from the user's
/// function (there is no source wrapper), so the trailing `Frame::Host`
/// is the `capture_stacktrace` crossing itself — stripped, never part of
/// the user's trace. The rut frame below it IS the user's
/// `StackTrace::capture()` caller — frame 0, at the call site.
pub(crate) fn capture(vm: &Vm) -> Vec<TraceFrame> {
    let frames = vm.frames();
    let walk_len = match frames.last() {
        Some(Frame::Host { .. }) => frames.len() - 1,
        _ => frames.len(),
    };
    let mut out = Vec::with_capacity(walk_len);
    // the walk runs outermost-first so the pushed order lands
    // innermost first
    for i in (0..walk_len).rev() {
        let f = match &frames[i] {
            // a host crossing names its row; it has no pc
            Frame::Host { func, .. } => TraceFrame { func: *func, pc: 0 },
            Frame::Rut(f) => {
                // a rut frame with a rut frame above it is suspended at
                // a call — its pc is the RESUME point (call op + 1), so
                // the call site is one before it. Otherwise (a host
                // crossing above, or nothing) the pc is pinned AT the
                // call site: the machine keeps the caller's pc at the
                // op for the duration of a host dispatch.
                let pc = if matches!(frames.get(i + 1), Some(Frame::Rut(_))) {
                    f.pc.saturating_sub(1)
                } else {
                    f.pc
                };
                TraceFrame { func: f.func, pc }
            }
        };
        out.push(f);
    }
    out
}

/// The frame count (innermost first).
pub(crate) fn len(t: &TraceBox) -> i32 {
    t.frames.len() as i32
}

/// Bounds-checked frame access — the index is a bug, not data: the
/// loud-boundary convention (out-of-range traps, never nil).
pub(crate) fn frame(t: &TraceBox, i: i32) -> Result<TraceFrame, Trap> {
    if i < 0 || i as usize >= t.frames.len() {
        return Err(Trap::new(
            TrapKind::IndexOutOfBounds,
            format!(
                "StackTrace index {i} out of range — len is {}",
                t.frames.len()
            ),
        ));
    }
    Ok(t.frames[i as usize])
}

/// The frame's function name — a host row renders its display label;
/// a rut frame its own name.
pub(crate) fn name(vm: &Vm, t: &TraceBox, i: i32) -> Result<String, Trap> {
    let f = frame(t, i)?;
    Ok(match &vm.program().funcs[f.func as usize] {
        rut_ir::program::Func::Rut(fc) => fc.name.to_string(),
        rut_ir::program::Func::Host(hc) => hc.label.to_string(),
    })
}

/// The frame's call-site position: the position table is parallel to the
/// span table (pc == entry index), so this is one direct read. `(0, 0)`
/// when stripped (the driver never filled it) or for a host row.
fn frame_pos(vm: &Vm, f: TraceFrame) -> (u32, u32) {
    let rut_ir::program::Func::Rut(fc) = &vm.program().funcs[f.func as usize] else {
        return (0, 0);
    };
    match fc.pos.get(f.pc as usize) {
        Some(&(line, col)) => (line, col),
        None => (0, 0),
    }
}

/// The frame's call-site line (`0` when stripped).
pub(crate) fn line(vm: &Vm, t: &TraceBox, i: i32) -> Result<i32, Trap> {
    let f = frame(t, i)?;
    Ok(frame_pos(vm, f).0 as i32)
}

/// The frame's call-site column (`0` when stripped).
pub(crate) fn col(vm: &Vm, t: &TraceBox, i: i32) -> Result<i32, Trap> {
    let f = frame(t, i)?;
    Ok(frame_pos(vm, f).1 as i32)
}

/// `render()` — the symbolication string, one whole-trace pass,
/// innermost first:
///   `at c (app_main:12:9)`          — names + positions restored
///   `at c (app_main #2 @ pc 41)`    — stripped: pc-only degradation
///   `at host_row (<host>)`          — a host crossing (no rut position)
pub(crate) fn render(vm: &Vm, t: &TraceBox) -> String {
    let prog_name = &vm.program().name;
    let mut out = String::new();
    for (i, f) in t.frames.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        match &vm.program().funcs[f.func as usize] {
            rut_ir::program::Func::Host(hc) => {
                // a host crossing: the display label, no rut position
                out.push_str(&format!("at {} (<host>)", hc.label));
                continue;
            }
            rut_ir::program::Func::Rut(fc) => {
                let name = &fc.name;
                let (line, col) = frame_pos(vm, *f);
                if line == 0 && col == 0 {
                    out.push_str(&format!(
                        "at {name} ({prog_name} #{} @ pc {})",
                        f.func, f.pc
                    ));
                } else {
                    out.push_str(&format!("at {name} ({prog_name}:{line}:{col})"));
                }
            }
        }
    }
    out
}
