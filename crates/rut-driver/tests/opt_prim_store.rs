//! The primitive-optional element store (the nmapset-round2
//! phase-2 repr): a `[?prim]` array backing holds each element as a raw
//! payload plus a one-byte nil tag instead of a boxed one-slot cell. The
//! element ops lower to the `OptPrim` repr family (the store elision
//! removes the per-store `makeopt`; the deref fold removes the per-read
//! mint), reads answer value semantics (a fresh opt value), and the
//! release walk contributes no children for the raw store.
//!
//! Reference payloads (`?str`, `?record`) keep the cell backing.

use std::rc::Rc;

use rut_driver::Mode;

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

fn world_with(app_src: &str) -> rut_driver::Bundle {
    rut_driver::BundleBuilder::module("app_main", app_src, Mode::Impl).build()
}

/// The chain's graph over a composed world — the entrypoint is
/// `app_main` in every world this file builds.
fn compile_world(program: rut_driver::Bundle) -> rut_compiler::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(program)
            .build()
            .compile(),
    )
}

/// Compile, verify, and run `main` — the i64 return.
fn run_main(app_src: &str) -> i64 {
    let out = compile_world(world_with(app_src));
    assert!(
        out.diags.is_empty(),
        "{}",
        out.diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let prog = out.program.expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(50_000_000),
        heap_limit_bytes: Some(64 * 1024 * 1024),
        interrupt_every: 1024,
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
        .call::<_, i64>("main", ())
        .expect("run")
}

/// The compiled run's IR dump (lowering evidence) — the record's own
/// door over the linked program.
fn ir_dump(app_src: &str) -> String {
    let compiled = rut_driver::Session::builder()
        .bundle(world_with(app_src))
        .build()
        .compile()
        .expect("compose");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    compiled.ir_dump()
}

// ---- the lowering: element ops ride the opt-prim repr family -----------

/// A `[?i64]` churn compiles to element ops on the raw store: the store
/// carries the elided-raw repr (`OptPrimRaw`), the direct-use read carries
/// the deref-folded load repr (`OptPrimLoad`), and NO `makeopt` remains —
/// the box the `T → ?T` coercion used to mint per store/load is gone from
/// the op stream. A read whose `?i64` result binds a NAME (multi-use)
/// keeps the mint form (`OptPrim`) — the fresh opt value is built inside
/// the engine, so no box op survives in any case.
#[test]
fn opt_prim_element_ops_lower_to_the_prim_store() {
    let src = r#"
        entry fn main() -> i64 {
            let a: [?i64] = [nil; 8];
            a[0] = 5;
            a[1] = 6;
            let s: i64 = 0;
            s = s.wrapping_add(a[0]!);
            for (let i = 0; i < 8; i += 1) {
                let x = a[i];
                if (x != nil) {
                    s = s.wrapping_add(x!);
                }
            }
            return s;
        }
    "#;
    let dump = ir_dump(src);
    // the churn lives in main's own body — the linked core rides the
    // dump too (its reflect doors legitimately mint their `?Type`
    // answers), so the no-makeopt law scopes to THIS fn
    let main_body = match dump.split("fn #").find(|f| f.contains("main")) {
        Some(f) => f,
        None => panic!("main is in the dump:\n{dump}"),
    };
    // repr codes: PrimTy::I64 wire code 7 — OptPrimRaw(I64) = 26 + 7 = 33,
    // OptPrim(I64) = 14 + 7 = 21, OptPrimLoad(I64) = 38 + 7 = 45.
    assert!(
        main_body.contains(":33"),
        "stores into a `[?i64]` must bake OptPrimRaw (the elided raw form):\n{dump}"
    );
    assert!(
        main_body.contains(":45"),
        "a read whose only use is the payload must bake OptPrimLoad (the deref fold):\n{dump}"
    );
    assert!(
        main_body.contains(":21"),
        "a read bound to a name keeps the mint form (value semantics):\n{dump}"
    );
    assert!(
        !main_body.contains("makeopt"),
        "no `T → ?T` box may survive the churn — the raw store needs no cell:\n{dump}"
    );
    let lines: Vec<&str> = dump.lines().collect();
    let mut start = 0;
    for (i, l) in lines.iter().enumerate() {
        if l.starts_with("fn #50") {
            start = i;
        }
        if start > 0 && i > start && l.starts_with("fn #") {
            break;
        }
        if start > 0 {
            eprintln!("L: {l}");
        }
    }
}

/// The elision and the fold are LOCAL rewrites of `[?prim]` traffic: the
/// same churn over `[?str]` keeps the cell backing (`Ref` repr code 12, a
/// `makeopt` for the box) — the reference-element path is unchanged.
#[test]
fn reference_elements_keep_the_cell_backing() {
    let src = r#"
        entry fn main() -> i64 {
            let a: [?str] = [nil; 4];
            a[0] = "x";
            let n: i64 = 0;
            n = n.wrapping_add(1);
            for (let i = 0; i < 4; i += 1) {
                if (a[i] != nil) {
                    n = n.wrapping_add(1);
                }
            }
            return n;
        }
    "#;
    let dump = ir_dump(src);
    assert!(
        dump.contains("makeopt"),
        "a `?str` element boxes (the Ref law — cell backing):\n{dump}"
    );
    // the op-level repr annotations ride as ` :NN` (space-anchored): the
    // bare `:NN` form also matches the regs header's `rN:NN` type ids,
    // and the boot-row append (the tykind-err cut) shifted every
    // non-boot id up one
    assert!(
        !dump.contains(" :33") && !dump.contains(" :45") && !dump.contains(" :21"),
        "a `?str` store must not bake the opt-prim forms:\n{dump}"
    );
}

// ---- the runtime: nil round-trips + value fidelity per prim kind -------

/// nil round-trips and full-width payload fidelity on a `[?i64]`: 64-bit
/// extremes, a nil write OVER a live element, and a replace.
#[test]
fn i64_nil_round_trip_and_extremes() {
    let checksum = run_main(
        r#"
        entry fn main() -> i64 {
            let a: [?i64] = [nil; 16];
            for (let i = 0; i < 16; i += 1) {
                if (i % 2 == 0) {
                    a[i] = (i as i64).wrapping_mul(4294967296i64).wrapping_sub(9223372036854775807i64);
                }
            }
            a[4] = nil;
            a[8] = -9223372036854775807i64;
            let s: i64 = 0;
            let live = 0;
            for (let i = 0; i < 16; i += 1) {
                let x = a[i];
                if (x != nil) {
                    live = live + 1;
                    s = s.wrapping_add(x!);
                }
            }
            // expect = the same fold over the surviving slots, nil excluded:
            // slots 0,2,6,10,12,14 hold i*2^32 - (2^63-1); slot 8 holds
            // -(2^63-1). (live=7 folded in to bind both counters to the
            // checksum.)
            let expect: i64 = 0i64;
            expect = expect.wrapping_add((0i64).wrapping_mul(4294967296i64).wrapping_sub(9223372036854775807i64));
            expect = expect.wrapping_add((2i64).wrapping_mul(4294967296i64).wrapping_sub(9223372036854775807i64));
            expect = expect.wrapping_add((6i64).wrapping_mul(4294967296i64).wrapping_sub(9223372036854775807i64));
            expect = expect.wrapping_add((10i64).wrapping_mul(4294967296i64).wrapping_sub(9223372036854775807i64));
            expect = expect.wrapping_add((12i64).wrapping_mul(4294967296i64).wrapping_sub(9223372036854775807i64));
            expect = expect.wrapping_add((14i64).wrapping_mul(4294967296i64).wrapping_sub(9223372036854775807i64));
            expect = expect.wrapping_add(-9223372036854775807i64);
            if (s == expect && live == 7) {
                return 111;
            }
            return s.wrapping_sub(expect).wrapping_add(live as i64);
        }
    "#,
    );
    assert_eq!(checksum, 111, "nil round-trip + i64 extreme fidelity");
}

/// u64 payloads across the 2^63 boundary round-trip bit-exactly through the
/// raw store (the tag must not eat a payload bit, and the widening read
/// must not sign-extend).
#[test]
fn u64_high_bit_payloads_round_trip() {
    let checksum = run_main(
        r#"
        entry fn main() -> i64 {
            let u: [?u64] = [nil; 4];
            u[0] = 9223372036854775808u64;
            u[1] = 18446744073709551615u64;
            u[2] = 9223372036854775807u64;
            let a: u64 = 0;
            for (let i = 0; i < 4; i += 1) {
                let x = u[i];
                if (x != nil) {
                    a = a.wrapping_add(x!);
                }
            }
            let want: u64 = 18446744073709551614u64;
            if (a == want) {
                return 111;
            }
            return -111;
        }
    "#,
    );
    assert_eq!(
        checksum, 111,
        "u64 2^63..2^64-1 payloads must round-trip exactly"
    );
}

/// f64 and the narrow ints (i32/i16) round-trip through their payload
/// widths; a narrow store's high bits do not bleed into the tag.
#[test]
fn float_and_narrow_int_payloads_round_trip() {
    let checksum = run_main(
        r#"
        entry fn main() -> i64 {
            let f: [?f64] = [3.5, -0.25, nil];
            let fs: f64 = 0.0;
            for (let i = 0; i < 3; i += 1) {
                let x = f[i];
                if (x != nil) {
                    fs = fs + x!;
                }
            }
            let n: [?i32] = [nil; 3];
            n[0] = -2147483647;
            n[1] = 2147483647;
            let ns: i64 = 0;
            for (let i = 0; i < 3; i += 1) {
                if (n[i] != nil) {
                    ns = ns.wrapping_add(n[i]! as i64);
                }
            }
            let b: [?i16] = [nil; 2];
            b[0] = -32767;
            b[1] = 32767;
            let bs: i64 = 0;
            for (let i = 0; i < 2; i += 1) {
                if (b[i] != nil) {
                    bs = bs.wrapping_add(b[i]! as i64);
                }
            }
            let fok = fs == 3.25;
            let nok = ns == 0;
            let bok = bs == 0;
            if (fok && nok && bok) {
                return 222;
            }
            return -222;
        }
    "#,
    );
    assert_eq!(checksum, 222, "f64 + narrow-int payload fidelity");
}

/// Iteration order is the index order — the checksum law: mixed nil/some
/// elements visit nil where a nil is stored (no compaction, no reorder).
#[test]
fn iteration_order_unchanged() {
    let checksum = run_main(
        r#"
        entry fn main() -> i64 {
            let a: [?i32] = [nil; 12];
            for (let i = 0; i < 12; i += 1) {
                if (i % 3 != 0) {
                    a[i] = i;
                }
            }
            let acc: i64 = 0;
            for (let i = 0; i < 12; i += 1) {
                let x = a[i];
                if (x == nil) {
                    acc = acc.wrapping_mul(31).wrapping_add(7);
                } else {
                    acc = acc.wrapping_mul(31).wrapping_add(x! as i64);
                }
            }
            return acc;
        }
    "#,
    );
    // reference fold: for i in 0..12: v = if i%3==0 {7} else {i}
    let mut expect: i64 = 0;
    for i in 0..12i64 {
        let v = if i % 3 == 0 { 7 } else { i };
        expect = expect.wrapping_mul(31).wrapping_add(v);
    }
    assert_eq!(
        checksum, expect,
        "iteration must visit elements in index order, nils included"
    );
}

/// The growable path: a `[?i64]` array rides the same raw store — push
/// through several grows, replace, iterate, and pop the tail back.
#[test]
fn opt_array_rides_the_prim_store() {
    let checksum = run_main(
        r#"
        entry fn main() -> i64 {
            let v: [?i64] = [];
            for (let i = 0; i < 5000; i += 1) {
                v.push((i as i64).wrapping_mul(3));
            }
            for (let i = 0; i < 5000; i += 10) {
                v[i] = -1;
            }
            let s: i64 = 0;
            for (let x of v) {
                s = s.wrapping_add(x!);
            }
            let want: i64 = 0;
            for (let i = 0; i < 5000; i += 1) {
                if (i % 10 == 0) {
                    want = want.wrapping_add(-1);
                } else {
                    want = want.wrapping_add((i as i64).wrapping_mul(3));
                }
            }
            let p1 = v.pop();
            let p2 = v.pop();
            let p3 = v.pop();
            let popped = p1! == 14997 && p2! == 14994 && p3! == 14991;
            if (s == want && v.len() == 4997 && popped) {
                return 333;
            }
            return -333;
        }
    "#,
    );
    assert_eq!(
        checksum, 333,
        "a [?i64] array over the raw backing must push/grow/replace/iterate/pop exactly"
    );
}

/// A fresh read answers VALUE semantics: reading a slot, storing a new
/// value, and reading again — the first read's value must be unchanged
/// (it is a copy, not the store's cell).
#[test]
fn reads_are_values_not_handles() {
    let checksum = run_main(
        r#"
        entry fn main() -> i64 {
            let a: [?i64] = [nil; 2];
            a[0] = 10;
            let x = a[0];
            a[0] = 20;
            let y = a[0];
            a[1] = nil;
            let nil1 = a[1] == nil;
            let ok1 = x! == 10;
            let ok2 = y! == 20;
            // an array LITERAL of `?prim` elements rides the same store —
            // and its boxed elements must die with it (release parity)
            let lit: [?i64] = [70, nil, 7];
            let s: i64 = 0;
            for (let i = 0; i < 3; i += 1) {
                let e = lit[i];
                if (e != nil) {
                    s = s.wrapping_add(e!);
                }
            }
            if (ok1 && ok2 && nil1 && s == 77) {
                return 444;
            }
            return -444;
        }
    "#,
    );
    assert_eq!(
        checksum, 444,
        "a `[?prim]` read mints a fresh value — a later store must not rewrite it"
    );
}

// ---- the heap-accounting law ----------------------------------------

/// The release walk contributes NO children for a raw-store array (the
/// plan's "drop/release skips slot release"): a long `[?i64]` run's VM
/// heap peak stays at the block + transient level — the boxed era's
/// per-element cells (32-40 B each, plus the release-walk collect) would
/// blow far past this bound.
#[test]
fn prim_store_release_walk_skips_element_slots() {
    let src = r#"
        entry fn main() -> i64 {
            let v: [?i64] = [];
            for (let i = 0; i < 100000; i += 1) {
                v.push(i as i64);
            }
            let s: i64 = 0;
            for (let x of v) {
                s = s.wrapping_add(x!);
            }
            return s;
        }
    "#;
    let out = compile_world(world_with(src));
    let prog = out.program.expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(50_000_000),
        heap_limit_bytes: Some(64 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    let v: i64 = vm.call("main", ()).expect("run");
    assert_eq!(v, (0i64..100000).sum::<i64>());
    // live elements cap at 131072 slots x 9 B = 1.18 MiB; the peak adds the
    // previous block + per-access transient opt mints (freed at once). The
    // boxed-cell era peaked at ~4+ MB for this exact loop.
    let peak = vm.heap_peak();
    assert!(
        peak < 2_600_000,
        "raw-store heap peak must stay near the block cost, got {peak} B"
    );
}
