//! `StackTrace::capture()` + the `StackTrace` intrinsic struct
//! (`rut/builtin/src/stacktrace.rut`). The struct's hidden slot carries the
//! engine's opaque trace handle. The pins here:
//!
//! - the frame walk: RAW frames, innermost first, `[c, b, a]` order at
//!   known nesting (names exact);
//! - the call-site line/col of every frame (1-based, the callee ident's
//!   column — the compiler bakes pc → (line, col) while the module
//!   source is in hand);
//! - `render()` vs the symbolication shape
//!   (`at name (module:line:col)`, degrading to `at name (module #f @
//!   pc p)` when stripped);
//! - out-of-range index = the LOUD trap (the index is a bug, not data);
//! - the prim/ref value paths (`len`/`line`/`col` are prims, `name`/
//!   `render` are strs, the trace itself is a shared cell);
//! - the inline law: a capture reflects the PIPELINE's frames — a small
//!   (≤24-statement) callee is checker-inlined, so its capture reports
//!   the frame it landed in, with the ORIGINAL source position;
//! - VERSION 8: the declared-surface change (the 6→7 precedent).
//!
//! House style note: bodies in these tests exceed the checker inliner's
//! 24-statement budget where REAL frames are wanted (`pad`), so the pins
//! are against genuinely separate FuncCodes.

use rut_ast::parser::Mode;
use rut_ir::ops::Op;

fn compiled(spec: &str, src: &str) -> rut_compiler::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .build()
            .compile(),
    )
}

/// [`compiled`] with the host surface offered: core auto-rides, the
/// ordinary pkg).
#[allow(dead_code)]
fn compiled_std(spec: &str, src: &str) -> rut_compiler::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            // the root DECLARES its host-surface use (the structural form; the
            // offer stays the walked tree pkg)
            .bundle(
                rut_driver::BundleBuilder::module(spec, src, Mode::Impl)
                    .manifest(rut_driver::Manifest::lib(spec, &["strbuild_host"]))
                    .pkg(
                        rut_native::tree_pkg("strbuild_host")
                            .expect("the toolchain tree's rut/strbuild_host"),
                    )
                    .build(),
            )
            .build()
            .compile(),
    )
}

#[allow(dead_code)]
fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_compiler::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_compiler::GraphOutput {
            diags: vec![rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

/// Compile, flatten, verify, and run `main` — the i32 checksum.
fn run_main(src: &str) -> i32 {
    let out = compiled("app_main", src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let flat = rut_compiler::link::flatten(prog);
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

/// Compile for inspection: returns the flattened program + a ready Vm.
fn compile_vm(src: &str) -> (rut_ir::program::Program, rut_vm::interp::Vm) {
    let out = compiled("app_main", src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let flat = rut_compiler::link::flatten(out.program.expect("linked program"));
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat.clone()))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    (flat, vm)
}

/// `n` filler statements — the checker inliner declines bodies over 24
/// top-level statements, so a padded fn stays a REAL frame.
fn pad(n: usize) -> String {
    (0..n).map(|i| format!("    let p{i} = {i};\n")).collect()
}

/// The three-deep chain, each body padded past the inline budget.
/// Line numbers are load-bearing (pinned below).
fn chain_src() -> String {
    let mut s = String::from("use builtin::{ StackTrace };\n"); // line 1
    s.push_str("fn c_big() -> str {\n"); // line 2
    s.push_str(&pad(25)); // lines 3..27
    s.push_str("    let t = StackTrace::capture();\n"); // line 28, col 13
    s.push_str("    return t.render();\n");
    s.push_str("}\n"); // line 30
    s.push_str("fn b_big() -> str {\n"); // line 31
    s.push_str(&pad(25));
    s.push_str("    return c_big();\n"); // line 57, col 12
    s.push_str("}\n");
    s.push_str("fn a_big() -> str {\n");
    s.push_str(&pad(25));
    s.push_str("    return b_big();\n"); // line 85, col 12
    s.push_str("}\n");
    s.push_str("entry fn main() -> str {\n    return a_big();\n}\n"); // call at line 88, col 12
    s
}

#[test]
fn capture_lowers_to_the_engine_row() {
    let out = rut_driver::Session::builder()
        .bundle(
            rut_driver::BundleBuilder::module(
                "test",
                "use builtin::{ StackTrace };\nfn go() -> i32 {\n    let t = StackTrace::capture();\n    return t.len();\n}\nentry fn main() -> i32 {\n    return go();\n}\n",
                Mode::Impl,
            )
            .build(),
        )
        .build()
        .compile()
        .expect("the module composes");
    assert!(out.graph.diags.is_empty(), "{:?}", out.graph.diags);
    // the capture lowers from the intrinsic table: the call site mints
    // the struct over the engine's `builtin::capture_stacktrace` row; the
    // member is `StackTrace::len`, which reads the hidden slot and calls
    // the `builtin::trace_len` row
    let p = out.graph.program.expect("linked program");
    let go = p
        .funcs
        .iter()
        .find(|f| p.interner.name(f.name) == "go")
        .expect("go compiled");
    let mut hosts: Vec<String> = go
        .code
        .iter()
        .filter_map(|op| {
            let Op::Call { func, .. } = op else {
                return None;
            };
            p.funcs
                .get(*func as usize)
                .and_then(|f| f.host_id)
                .map(|id| p.interner.name(id).to_string())
        })
        .collect();
    hosts.sort();
    assert_eq!(
        hosts,
        vec![
            "builtin::capture_stacktrace".to_string(),
            "builtin::trace_len".to_string(),
        ],
        "the two engine rows: {:?}",
        go.code
    );
}

#[test]
fn frame_names_order_and_depth_are_exact() {
    // a_big -> b_big -> c_big captures: [c_big, b_big, a_big, main],
    // names EXACT, depth exact — innermost first
    let full = {
        let mut s2 = String::from("use builtin::{ StackTrace };\nfn c_big() -> i32 {\n");
        s2.push_str(&pad(25));
        s2.push_str("    let t = StackTrace::capture();\n");
        s2.push_str("    if (t.len() != 4) { return 10; }\n"); // c,b,a,main
        s2.push_str("    if (t.name(0) != \"c_big\") { return 11; }\n");
        s2.push_str("    if (t.name(1) != \"b_big\") { return 12; }\n");
        s2.push_str("    if (t.name(2) != \"a_big\") { return 13; }\n");
        s2.push_str("    if (t.name(3) != \"main\") { return 14; }\n");
        s2.push_str("    return 7;\n");
        s2.push_str("}\n");
        s2.push_str("fn b_big() -> i32 {\n");
        s2.push_str(&pad(25));
        s2.push_str("    return c_big();\n");
        s2.push_str("}\n");
        s2.push_str("fn a_big() -> i32 {\n");
        s2.push_str(&pad(25));
        s2.push_str("    return b_big();\n");
        s2.push_str("}\n");
        s2.push_str("entry fn main() -> i32 {\n");
        s2.push_str("    return a_big();\n");
        s2.push_str("}\n");
        s2
    };
    assert_eq!(run_main(&full), 7);
}

#[test]
fn call_site_lines_and_cols_are_exact() {
    // the render carries every frame's call site: line = the call line,
    // col = the 1-based column of the CALLEE IDENT. chain_src pins the
    // sites (the use line is line 1): c_big captures at 28:13, b_big
    // calls c_big at 57:12, a_big calls b_big at 85:12, main calls
    // a_big at 88:12.
    let src = chain_src();
    let (_flat, mut vm) = compile_vm(&src);
    let r: String = vm.call::<_, String>("main", ()).expect("run");
    let lines: Vec<&str> = r.lines().collect();
    assert_eq!(
        lines[0], "at c_big (app_main:28:13)",
        "capture site: the call op's own position"
    );
    assert_eq!(
        lines[1], "at b_big (app_main:57:12)",
        "the call that pushed the c_big frame"
    );
    assert_eq!(lines[2], "at a_big (app_main:85:12)");
    assert_eq!(lines[3], "at main (app_main:88:12)");
    assert_eq!(lines.len(), 4, "innermost first, one line per frame: {r}");
}

#[test]
fn members_report_positions_individually() {
    // line(i)/col(i) — the lazy per-index path — agree with render()'s
    // positions: frame 0 = the capture site, frame 1 = the call in main
    let main_call_line = 36; // counted: 1 use + 2 sig + 26 pad + 28 capture + 4 ifs + 33 ret + 34 brace + 35 sig + 36 call
    let mut sum = String::from("use builtin::{ StackTrace };\n"); // line 1
    sum.push_str("fn c_big() -> i32 {\n"); // line 2
    sum.push_str(&pad(25)); // lines 3..27
    sum.push_str("    let t = StackTrace::capture();\n"); // line 28, col 13
    sum.push_str("    if (t.line(0) != 28) { return 1; }\n");
    sum.push_str("    if (t.col(0) != 13) { return 2; }\n");
    sum.push_str(&format!(
        "    if (t.line(1) != {main_call_line}) {{ return 3; }}\n"
    ));
    sum.push_str("    if (t.col(1) != 12) { return 4; }\n");
    sum.push_str("    return 9;\n");
    sum.push_str("}\n"); // line 30
    sum.push_str("entry fn main() -> i32 {\n    return c_big();\n}\n"); // call at line 31, col 12
    assert_eq!(run_main(&sum), 9);
}

#[test]
fn out_of_range_index_traps_loud() {
    // `grab` is tiny, so it checker-inlines into main — the trace has one
    // frame (see the inline-law test); the LOUD part is what's pinned:
    let src = "use builtin::{ StackTrace };\nfn grab() -> i32 {\n    let t = StackTrace::capture();\n    return t.name(5).len();\n}\nentry fn main() -> i32 {\n    return grab();\n}\n";
    let (_flat, mut vm) = compile_vm(src);
    let err = vm.call::<_, i32>("main", ()).unwrap_err();
    assert_eq!(err.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert!(
        err.msg.contains("StackTrace index 5 out of range"),
        "the loud message names the index and the len: {}",
        err.msg
    );
    assert!(
        err.msg.contains("len is 1"),
        "the trace's real depth is disclosed: {}",
        err.msg
    );

    // a negative index is out of range too — the index is a bug, not data
    let src = "use builtin::{ StackTrace };\nfn grab() -> i32 {\n    let t = StackTrace::capture();\n    return t.line(-1);\n}\nentry fn main() -> i32 {\n    return grab();\n}\n";
    let (_flat, mut vm) = compile_vm(src);
    let err = vm.call::<_, i32>("main", ()).unwrap_err();
    assert_eq!(err.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert!(err.msg.contains("StackTrace index -1"), "{}", err.msg);
}

#[test]
fn prim_and_ref_member_paths_flow() {
    // len/line/col are prims (arithmetic works), name is a str (content
    // compares), the trace itself is a shared cell (passes through a
    // call argument by reference and stays readable on both sides)
    let src = r#"use builtin::{ StackTrace };
fn read(t: StackTrace, side: i32) -> i32 {
    let p0 = 0;
    let p1 = 1;
    let p2 = 2;
    let p3 = 3;
    let p4 = 4;
    let p5 = 5;
    let p6 = 6;
    let p7 = 7;
    let p8 = 8;
    let p9 = 9;
    let p10 = 10;
    let p11 = 11;
    let p12 = 12;
    let p13 = 13;
    let p14 = 14;
    let p15 = 15;
    let p16 = 16;
    let p17 = 17;
    let p18 = 18;
    let p19 = 19;
    let p20 = 20;
    let p21 = 21;
    let p22 = 22;
    let p23 = 23;
    let p24 = 24;
    if (side == 0) { return t.len(); }
    if (t.name(0) != "grab") { return 50; }
    return t.col(0) + 100;
}
fn grab() -> i32 {
    let p0 = 0;
    let p1 = 1;
    let p2 = 2;
    let p3 = 3;
    let p4 = 4;
    let p5 = 5;
    let p6 = 6;
    let p7 = 7;
    let p8 = 8;
    let p9 = 9;
    let p10 = 10;
    let p11 = 11;
    let p12 = 12;
    let p13 = 13;
    let p14 = 14;
    let p15 = 15;
    let p16 = 16;
    let p17 = 17;
    let p18 = 18;
    let p19 = 19;
    let p20 = 20;
    let p21 = 21;
    let p22 = 22;
    let p23 = 23;
    let p24 = 24;
    let t = StackTrace::capture();
    let a = read(t, 0);
    let b = read(t, 1);
    return a * 1000 + b;
}
entry fn main() -> i32 {
    return grab();
}
"#;
    // a = len (2 frames: grab + main) → 2; b = col(0)+100 = 113
    assert_eq!(run_main(src), 2113);
}

#[test]
fn capture_reflects_the_pipelines_frames_the_inline_law() {
    // a small callee is checker-inlined (the fusion-era inliner, ≤24
    // statements): the capture inside it reports the frame it LANDED in
    // — `main` — with the ORIGINAL capture-site position. The trace is
    // the pipeline's truth, not the source's shape.
    let src = "use builtin::{ StackTrace };\nfn tiny() -> i32 {\n    let t = StackTrace::capture();\n    if (t.len() != 1) { return 1; }\n    if (t.name(0) != \"main\") { return 2; }\n    if (t.line(0) != 3) { return 3; }\n    if (t.col(0) != 13) { return 4; }\n    return 5;\n}\nentry fn main() -> i32 {\n    return tiny();\n}\n";
    assert_eq!(run_main(src), 5);
}

#[test]
fn recursion_pads_every_frame() {
    // each recursive activation is a real frame; the padded body keeps
    // the checker inliner out so the count is the source's shape
    let mut src = String::from("use builtin::{ StackTrace };\nfn down(n: i32) -> i32 {\n");
    src.push_str(&pad(25));
    src.push_str("    if (n == 0) {\n        let t = StackTrace::capture();\n        return t.len() * 100 + t.name(0).len();\n    }\n");
    src.push_str("    return down(n - 1);\n");
    src.push_str("}\n");
    src.push_str("entry fn main() -> i32 {\n    return down(2);\n}\n");
    // frames: down, down, down, main → len 4; name(0) is "down" (4 chars)
    assert_eq!(run_main(&src), 404);
}

#[test]
fn render_degrades_when_stripped() {
    // a stripped build carries no position table: line/col read 0 and
    // render degrades to the pc-only shape
    let src = chain_src();
    let out = compiled("app_main", &src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let mut prog = out.program.expect("linked program");
    for f in prog.funcs.iter_mut() {
        f.pos.clear(); // --release: spans' positions stripped
    }
    let flat = rut_compiler::link::flatten(prog);
    let limits = rut_vm::interp::Limits::default();
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    let r: String = vm.call::<_, String>("main", ()).expect("run");
    let lines: Vec<&str> = r.lines().collect();
    // pcs: the capture sits at op 25 of c_big (25 pad statements push it
    // there); each padded caller's call op is at op 25 too; main's call
    // is op 0. The func indices are link order.
    assert_eq!(lines.len(), 4);
    assert!(
        lines[0].starts_with("at c_big (app_main #") && lines[0].ends_with("@ pc 25)"),
        "{r}"
    );
    assert!(
        lines[1].starts_with("at b_big (app_main #") && lines[1].ends_with("@ pc 25)"),
        "{r}"
    );
    assert!(
        lines[2].starts_with("at a_big (app_main #") && lines[2].ends_with("@ pc 25)"),
        "{r}"
    );
    assert!(
        lines[3].starts_with("at main (app_main #") && lines[3].ends_with("@ pc 0)"),
        "{r}"
    );
}

#[test]
fn discarded_capture_releases_cleanly() {
    // `StackTrace::capture();` as a statement: the minted cell releases
    // (no leak), the run stays green under a tight heap budget
    let mut src = String::from("use builtin::{ StackTrace };\nfn noiser() -> i32 {\n");
    src.push_str(&pad(25));
    src.push_str("    StackTrace::capture();\n");
    src.push_str("    return 3;\n");
    src.push_str("}\n");
    src.push_str("entry fn main() -> i32 {\n    let a = noiser();\n    StackTrace::capture();\n    return a;\n}\n");
    assert_eq!(run_main(&src), 3);
}

#[test]
fn stale_versions_reject_stale_artifacts() {
    // v28 is the ambient-vocabulary flip (the codec-gate batch: the
    // retired `Nat::BytesClone`/`Nat::StrScan` shift the positional nat
    // tags, `StrStartsWith` re-args 2→1, and the new
    // `Op::DecodeUtf8`/`DecodeUtf8Lossy` vocabulary crosses — the v19
    // shift law); v13 was the weak batch (`TyKind::Weak` + the two Weak
    // ops — new encoded vocabulary, the bump law); v12 was the char
    // exorcism (the nmap-hostvals batch phase 1: the
    // enumerated `char` finishes dying — the char prim tag (11) withdrawn,
    // const tag 3 (`ConstVal::Char`) withdrawn, opcode 48 (`StrCharAt`)
    // REPLACED by `StrCodeAt` (91), never re-meaninged); v11 was the
    // opaque-is law (the opaque-is batch phase 1, the v9
    // policy-bump precedent: `is` answers by the box); v10 was the
    // general scan/classify + builder surface (the json-perf
    // batch phase 2, the 7→8 declared-surface precedent); v9 was the
    // orphan rule (the 5→6 rejection-addition precedent);
    // v8 was the declared-surface change (the 6→7 precedent): a v7
    // header is rejected with the standard version error
    let mut bytes = Vec::new();
    bytes.extend_from_slice(rut_ir::binary::MAGIC);
    bytes.extend_from_slice(&7u32.to_le_bytes());
    let err = rut_ir::binary::decode(&bytes).unwrap_err();
    assert!(err.contains("unsupported module binary version 7"), "{err}");
    // and a fresh compile round-trips under v29 (exports on the wire
    // since v16; v17 added the owner-anchored instantiation ledger,
    // v18 the exported generic fns' placeholder signatures, v19 the
    // builder's engine-surface withdrawal, v20 the bracket markers +
    // the closed async structs, v21 the structural interfaces — the
    // trait tables left the wire, v22 the templates section — generic
    // bodies ride the binary, v23 the legacy-tables cut — the retired
    // symbol/boot rows and the exports section's filler byte are gone,
    // v24 the field dial — every `Data` row's fields gain one vis tag
    // byte, the member-vis field plan's Act 1, v25 the poison type's
    // boot row — `TyKind::Err` at boot id 20, the tykind-err lane, v26
    // one block per scope — `use_block` no longer appends a later
    // export record's re-shipped copy of an already-registered scope,
    // v27 a re-export is an export row — fn rows gain a declaring-unit scope
    // tag, type / generic-fn rows an owner tag, v28 the
    // ambient-vocabulary flip — the codec gate, v29 the one-sequence
    // bump (`[T]` grows in place), the map kind
    // (`TyKind::Map { key, val }` at kind tag 20), AND the
    // declared-conformance law — export impl rows, iface flags,
    // `type_impls`; v30 the one-record law — the type export row
    // drops its `is_class` byte; v31 the marker cut — the withdrawn
    // `[iterable]`/`[constructor]` codes (the marker byte's closed set
    // is {0, 1}) and the retired marker words leaving `WELL_KNOWN`;
    // v32 the type question's one spelling — the `type_id<T>()` call
    // and the `is` keyword die (their well-known rows leave the table,
    // and the probe opcodes 39/40 are withdrawn — the v12 precedent);
    // v33 the one-construction law — the type export row drops its
    // `newtype` byte (no call form survives); v34 the const field law
    // — each `Data` field row gains one byte after the vis byte;
    // v35 the float math law — the float primitives' own ambient
    // member surface (the 54 float `Nat` rows append at the tail —
    // compatible alone; the 27 member names append at `WELL_KNOWN`'s
    // tail, and the name table's instance-local-tail serialization
    // re-bases every local id, so the bump refuses the stale bytes);
    // v36 the one-signature law — `params[0]` is the receiver on
    // every signature table, the three redundant flag bytes leave the
    // wire, and the `CallM` opcode (tag 16) is withdrawn (`Call` is
    // the one direct call); v37 the vocabulary amendment v3 — the raw
    // type-id word is `__builtin_typeof` (the `typeid` spelling died),
    // the `typeof` lane is gone, and `builtin::ty::is_same_type` joins
    // (the `typeid`/`typeof` WELL_KNOWN rows leave the table, the
    // survivors renumber dense); v38 the manifest gate's origin
    // marker — the three re-export row kinds gain one `gated_origin`
    // bool; v39 the export-row linkage byte — each row gains one
    // linkage byte at its tail (after `gated_origin`); v40 the kind
    // law — `TyKind::AsyncFrame` at kind tag 21, `Data` renamed
    // `Struct`; v41 the id law — the type table and the exports
    // serialize as scope blocks, every id the packed `(scope, local)`
    // u32
    let out = compiled("app_main", "entry fn main() -> i32 { return 4; }");
    let prog = out.program.expect("program");
    let bytes = rut_ir::binary::encode(&prog);
    assert_eq!(&bytes[4..8], &41u32.to_le_bytes(), "the header carries v41");
    assert!(rut_ir::binary::decode(&bytes).is_ok());
}
