//! The bytes pair's gate: `b.slice(from, to)` — the O(1) octet window
//! — and `bytes::concat(a, b)` — the fresh owned join. The law: the
//! slice result is an ordinary `bytes` cell (a view — no separate
//! surface type), every read goes through the window (`b[i]`, `len`,
//! `decode_utf8`, iteration, equality), bounds violations trap, and
//! concat materializes (both operands' window bytes copy out; views
//! flatten to owned). `b[i] -> u8` and `for (x of b)` are already-true
//! surface — pinned here over owned and view cells alike. The
//! str↔bytes conversions are the gated codec fns (the
//! ambient-vocabulary flip retired the `.encode()`/`.decode()`
//! members): every source here imports them.

use rut_ast::parser::Mode;

fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::RutRun::new()
            .mount(rut_driver::Mounted::source(spec, src))
            .entrypoint(spec)
            .compile(),
    )
}

#[allow(dead_code)]
fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_driver::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

/// Compile-only harness: keeps the IR dump for the lowering assertions.
fn compile_program(src: &str) -> rut_driver::ProgramOutput {
    let collection = rut_core::binary::Surface::default();
    rut_driver::compile_program(
        src,
        Mode::Impl,
        "test",
        1,
        &[
            (2, rut_core::binary::Surface::core(), "core".to_string()),
            (3, collection, "collection".to_string()),
        ],
    )
}

/// Compile, flatten, verify, and build the VM — entries answer strings.
fn make_vm(src: &str) -> rut_vm::interp::Vm {
    let out = compiled("app_main", src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let flat = rut_core::link::flatten(prog);
    rut_vm::verify::verify(&flat).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

fn run_main(src: &str) -> String {
    make_vm(src).call::<_, String>("main", ()).expect("run")
}

fn run_main_i32(src: &str) -> i32 {
    make_vm(src).call::<_, i32>("main", ()).expect("run")
}

/// Run `main` expecting a trap; the trap is the result.
fn run_main_trap(src: &str) -> rut_vm::Trap {
    match make_vm(src).call::<_, i32>("main", ()) {
        Ok(_) => panic!("expected a trap:\n{src}"),
        Err(t) => t,
    }
}

// ---- the lowering pins ----

#[test]
fn slice_lowers_to_the_window_native_and_concat_to_the_join() {
    let out = compile_program(
        "use core::{ encode_utf8 };\n\
         entry fn main() -> i32 {\n\
             let b = encode_utf8(\"abcd\");\n\
             let w = b.slice(1, 3);\n\
             let j = bytes::concat(w, b);\n\
             return w.len() * 10 + j.len();\n\
         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert!(
        out.ir_dump.contains("callnat ArrSlice"),
        "the slice must lower to the ArrSlice window native (the view IS the value — not a copy): {}",
        out.ir_dump
    );
    assert!(
        out.ir_dump.contains("callnat BytesConcat"),
        "concat must lower to the BytesConcat join native (materializes): {}",
        out.ir_dump
    );
}

#[test]
fn unknown_members_still_diagnose_and_list_slice() {
    let ds: Vec<String> = compile_program(
        "use core::{ encode_utf8 };\n\
         entry fn main() -> i32 {\n\
             let b = encode_utf8(\"ab\");\n\
             return b.nope();\n\
         }\n",
    )
    .diags
    .iter()
    .map(|d| d.msg.clone())
    .collect();
    assert!(
        ds.iter()
            .any(|d| d.contains("`bytes` has no method") && d.contains("`slice`")),
        "the no-method diagnostic must list the slice member: {ds:?}"
    );
}

// ---- the read-through law ----

/// `b[i] -> u8` and `for (x of b)` over owned and view cells: the
/// already-true surface, and the window reads through every door.
#[test]
fn index_and_iteration_disclosed() {
    let v = run_main(
        "use core::{ encode_utf8 };\n\
         entry fn main() -> str {\n\
             let b = encode_utf8(\"ab\");\n\
             let sum = 0;\n\
             for (let c of b) { sum += c as i32; }\n\
             let w = b.slice(0, 2);\n\
             let wsum = 0;\n\
             for (let c of w) { wsum += c as i32; }\n\
             return f\"{b[0] as i32},{b[1] as i32},{sum}|{w[0] as i32},{wsum}\";\n\
         }\n",
    );
    assert_eq!(
        v, "97,98,195|97,195",
        "octets over the owned and the window"
    );
}

/// A window is an ordinary `bytes` cell: its `len` is its own, `b[0]`
/// is the parent's octet `from`, `decode()` reads the window,
/// slice-of-slice flattens, and a window outlives the helper's
/// parameter (the view retains the parent).
#[test]
fn slice_windows_read_through() {
    let v = run_main(
        "use core::{ decode_utf8, encode_utf8 };\n\
         fn win(b: bytes) -> bytes {\n\
             return b.slice(1, 5);\n\
         }\n\
         entry fn main() -> str {\n\
             let b = encode_utf8(\"abcdefgh\");\n\
             let w = win(b);\n\
             let deep = b.slice(0, 5).slice(1, 3);\n\
             let eq_owned = w == encode_utf8(\"bcde\");\n\
             let eq_view = w == b.slice(1, 5);\n\
             let eq_parent = w == b;\n\
             let (wt, wte) = decode_utf8(w);\n\
             let (dt, dte) = decode_utf8(deep);\n\
             return f\"{w.len()}:{w[0] as i32}:{wt!}:{deep.len()}:{dt!}:{eq_owned}:{eq_view}:{eq_parent}\";\n\
         }\n",
    );
    assert_eq!(
        v, "4:98:bcde:2:bc:true:true:false",
        "the window reads, flattens, and compares by content"
    );
}

// ---- the bounds law ----

/// Out-of-bounds and reversed windows trap (IndexOutOfBounds), the
/// same law as `str`'s slice.
#[test]
fn slice_bounds_trap() {
    let t = run_main_trap(
        "use core::{ encode_utf8 };\n\
         entry fn main() -> i32 {\n\
             let b = encode_utf8(\"abcd\");\n\
             let w = b.slice(0, 99);\n\
             return w.len();\n\
         }\n",
    );
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds, "{}", t.msg);

    let t = run_main_trap(
        "use core::{ encode_utf8 };\n\
         entry fn main() -> i32 {\n\
             let b = encode_utf8(\"abcd\");\n\
             let w = b.slice(2, 1);\n\
             return w.len();\n\
         }\n",
    );
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds, "{}", t.msg);
}

// ---- the concat law ----

/// Concatenation materializes: the join is a fresh owned cell with the
/// operands' window octets in order (flattened), the operands are
/// unchanged, and concat of empties is empty.
#[test]
fn concat_materializes_and_flattens_views() {
    let v = run_main(
        "use core::{ decode_utf8, encode_utf8 };\n\
         entry fn main() -> str {\n\
             let b = encode_utf8(\"abcdef\");\n\
             let j = bytes::concat(b.slice(0, 2), b.slice(2, 4));\n\
             let flat = bytes::concat(b.slice(0, 3).slice(1, 2), b.slice(4, 6));\n\
             let empty = bytes::concat(encode_utf8(\"\"), encode_utf8(\"\"));\n\
             let (jt, jte) = decode_utf8(j);\n\
             let (ft, fte) = decode_utf8(flat);\n\
             let (bt, bte) = decode_utf8(b);\n\
             return f\"{j.len()}:{jt!}:{ft!}:{empty.len()}:{bt!}:{b.len()}\";\n\
         }\n",
    );
    assert_eq!(
        v, "4:abcd:bef:0:abcdef:6",
        "the join copies the windows out; the operands stay whole"
    );
}

/// Concat is a fresh cell: writing nothing anywhere, but the join
/// runs and both operands still answer (a no-alias sanity pass over
/// an i32 checksum).
#[test]
fn concat_yields_a_fresh_cell() {
    let v = run_main_i32(
        "use core::{ decode_utf8, encode_utf8 };\n\
         entry fn main() -> i32 {\n\
             let b = encode_utf8(\"ab\");\n\
             let j = bytes::concat(b, b);\n\
             if (j != encode_utf8(\"abab\")) { return 1; }\n\
             let (bt, e) = decode_utf8(b);\n\
             if (e != nil || bt! != \"ab\") { return 2; }\n\
             return b.len() * 100 + j.len();\n\
         }\n",
    );
    assert_eq!(v, 204, "2 octets joined twice = 4; the operand stayed 2");
}
