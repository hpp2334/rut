//! The stack snapshot's engine half — the bodies behind the `core_host`
//! trace rows (`capture_stacktrace`, `trace_len`, `trace_name`,
//! `trace_line`, `trace_col`, `trace_render`).
//!
//! Capture is a RAW frame walk (no names, no source, no symbolication);
//! the readers symbolicate LAZILY, per index, against the loaded program
//! (the interner for names, the position table for line/col), degrading
//! to `0`/pc-only text when stripped. The payload is a [`TraceBox`] — a
//! host box behind core's `StackTrace.h` opaque field; the engine's
//! `core_host` bindings are its only readers.
use super::*;
use crate::heap::TraceFrame;

/// The `TraceBox` payload: the captured frames, innermost first, and
/// nothing else (symbolication is per-read against the loaded program).
pub(crate) struct TraceBox {
    pub(crate) frames: Vec<TraceFrame>,
}

/// `capture_stacktrace()` — the frame walk. The ACTIVE frame is
/// innermost; each saved frame follows outward. O(depth) pushes, one
/// payload allocation: pay-per-capture, opt-in at the raise site.
///
/// The snapshot is the USER's call chain: capture is reached only
/// through core's `capture_stacktrace` source wrapper, so the active
/// frame (the function that called the `core_host` row) is always
/// engine plumbing — dropped before snapshotting, along with any
/// further core wrapper frames (`capture_raw`, when the inliner keeps
/// it). Indices and depth therefore keep the pre-package shape.
pub(crate) fn capture(vm: &Vm) -> Vec<TraceFrame> {
    let mut frames = Vec::with_capacity(vm.frames.len() + 1);
    // frame 0: the function executing the capture — its call site is
    // this very crossing (both engines keep cur_pc pinned to it). It is
    // the engine's capture entry, never user code.
    frames.push(TraceFrame {
        func: vm.cur_func,
        pc: vm.cur_pc,
    });
    // every saved frame's pc is the RESUME point (call op + 1), so the
    // call site is one before it
    for f in vm.frames.iter().rev() {
        frames.push(TraceFrame {
            func: f.func,
            pc: f.pc.saturating_sub(1),
        });
    }
    // the active frame is the engine's capture entry (unconditionally:
    // core's wrapper is the only caller of the row, and a stripped
    // program has no names to check)
    frames.remove(0);
    // a non-inlined core wrapper pair (`capture_stacktrace` ->
    // `capture_raw`) is still plumbing: drop the leading engine frames
    // by their surface spelling
    let plumbing = frames
        .iter()
        .take_while(|f| {
            let id = vm.prog.funcs[f.func as usize].name;
            is_capture_frame(vm.prog.interner.name(id))
        })
        .count();
    frames.drain(..plumbing);
    frames
}

/// The engine's capture entry frames, by their surface spelling (the
/// linked program keeps the bare names; a qualified spelling is
/// tolerated for a separately-compiled core).
fn is_capture_frame(name: &str) -> bool {
    matches!(
        name,
        "capture_stacktrace" | "capture_raw" | "core::capture_stacktrace" | "core::capture_raw"
    )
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

/// The frame's function name.
pub(crate) fn name(vm: &Vm, t: &TraceBox, i: i32) -> Result<String, Trap> {
    let f = frame(t, i)?;
    let id = vm.prog.funcs[f.func as usize].name;
    Ok(vm.prog.interner.name(id).to_string())
}

/// The frame's call-site position: the position table is parallel to the
/// span table (pc == entry index), so this is one direct read. `(0, 0)`
/// when stripped (the driver never filled it).
fn frame_pos(vm: &Vm, f: TraceFrame) -> (u32, u32) {
    let fc = &vm.prog.funcs[f.func as usize];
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
pub(crate) fn render(vm: &Vm, t: &TraceBox) -> String {
    let prog_name = &vm.prog.name;
    let mut out = String::new();
    for (i, f) in t.frames.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let name = vm.prog.interner.name(vm.prog.funcs[f.func as usize].name);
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
    out
}
