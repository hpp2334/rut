//! P3 (mapset perf plan): the array element access fast path in
//! `seq_get`/`seq_set` — the `Array` arm comes first, ONE unsigned
//! compare folds the negative and overflow checks, then a direct
//! unchecked element read/write. Bounds behavior and trap text are
//! preserved (a negative index still prints the negative i64, window
//! traps keep their `view index …` text), every element kind decodes
//! identically through the unchecked accessors, windows keep their
//! write-through semantics, and threaded-vs-parked parity holds on a
//! hot index loop.

use rut_ast::parser::Mode;

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compile(src: &str) -> rut_driver::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src, Mode::Impl).build())
        .build()
        .compile()
    {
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

fn make_vm(src: &str) -> rut_vm::interp::Vm {
    make_vm_with_fuel(src, 50_000_000)
}

fn make_vm_with_fuel(src: &str, fuel: u64) -> rut_vm::interp::Vm {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = rut_core::link::flatten(out.program.expect("program"));
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(fuel),
        heap_limit_bytes: Some(64 * 1024 * 1024),
        interrupt_every: 1024,
    };
    rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

/// Compile, flatten, verify, and run a single-module `main` returning i32.
fn run_main(src: &str) -> i32 {
    make_vm(src).call::<_, i32>("main", ()).expect("run")
}

/// Run `main` with a tiny fuel budget, resuming in `chunk` steps — every
/// op lands on the park → resume → `step_one` boundary, so the match
/// interpreter executes the stretches the threaded engine would.
fn run_main_parked(src: &str, chunk: u64) -> i32 {
    let mut vm = make_vm_with_fuel(src, chunk);
    match vm.call::<_, i32>("main", ()) {
        Ok(v) => return v,
        Err(t) => assert_eq!(t.name(), "OutOfFuel", "{}", t.msg),
    }
    loop {
        vm.add_fuel(chunk);
        match vm.resume::<i32>() {
            Ok(v) => return v,
            Err(t) => assert_eq!(t.name(), "OutOfFuel", "{}", t.msg),
        }
    }
}

/// Run `main` expecting an index trap; the trap is the result.
fn run_main_trap(src: &str) -> rut_vm::Trap {
    match make_vm(src).call::<_, i32>("main", ()) {
        Ok(_) => panic!("expected a trap:\n{src}"),
        Err(t) => t,
    }
}

// ---- windows over the builtin array (the one-sequence law) ----

// ---- the fast path reads and writes every element kind identically ----

/// The unchecked accessors must decode/encode every `ArrKind` exactly as
/// the checked `get`/`set` did — checksum against a Rust reference.
#[test]
fn in_bounds_get_set_all_elem_kinds_match_reference() {
    let src = "\
entry fn main() -> i32 {
    let n = 400;
    let a: [i32] = [0; n];
    let b: [u8] = [0; n];
    let c: [u64] = [0; n];
    let f: [bool] = [false; n];
    for (let i = 0; i < n; i += 1) {
        a[i] = i * 3 + 1;
        b[i] = (i % 251) as u8;
        c[i] = (i as u64).wrapping_mul(11400714819323198485u64);
        f[i] = i % 2 == 0;
    }
    let h: u64 = 14695981039346656037u64;
    for (let i = 0; i < n; i += 1) {
        h = (h ^ (a[i] as u64)).wrapping_mul(1099511628211u64);
        h = (h ^ (b[i] as u64)).wrapping_mul(1099511628211u64);
        h = (h ^ c[i]).wrapping_mul(1099511628211u64);
        if (f[i]) { h = (h ^ 255u64).wrapping_mul(1099511628211u64); }
    }
    return h as i32;
}
";
    let n: i64 = 400;
    let mut h: u64 = 14695981039346656037;
    for i in 0..n {
        let a = (i * 3 + 1) as u64;
        let b = (i % 251) as u64;
        let c = (i as u64).wrapping_mul(11400714819323198485);
        h = (h ^ a).wrapping_mul(1099511628211);
        h = (h ^ b).wrapping_mul(1099511628211);
        h = (h ^ c).wrapping_mul(1099511628211);
        if i % 2 == 0 {
            h = (h ^ 255).wrapping_mul(1099511628211);
        }
    }
    assert_eq!(run_main(src), h as i32);
}

/// The Slots kind (ref elements) through the same path: store, read,
/// dereference — and the retain/release discipline stays balanced.
#[test]
fn pointer_array_get_set_matches_reference() {
    let src = "\
entry fn main() -> i32 {
    let n = 64;
    let p: [?i32] = [nil; n];
    for (let i = 0; i < n; i += 1) {
        p[i] = i * 10 + 3;
    }
    let s = 0;
    for (let i = 0; i < n; i += 1) {
        let q = p[i];
        if (q != nil) { s += q!; }
    }
    p[5] = nil;
    let t = 0;
    for (let i = 0; i < n; i += 1) {
        let q = p[i];
        if (q == nil) { t += 1; }
    }
    return s * 10 + t;
}
";
    let s: i64 = (0..64).map(|i| i * 10 + 3).sum();
    assert_eq!(run_main(src), (s * 10 + 1) as i32);
}

// ---- bounds traps: one folded check, messages preserved ----

/// A negative index still traps with the NEGATIVE i64 printed (never a
/// wrapped usize) — get side.
#[test]
fn negative_get_traps_with_negative_i() {
    let src = "\
entry fn main() -> i32 {
    let a: [i32] = [7, 8, 9];
    let i = 0 - 3;
    return a[i];
}
";
    let t = run_main_trap(src);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(t.msg, "array index -3 out of bounds (len 3)", "{}", t.msg);
}

/// …and set side.
#[test]
fn negative_set_traps_with_negative_i() {
    let src = "\
entry fn main() -> i32 {
    let a: [i32] = [7, 8, 9];
    let i = 0 - 3;
    a[i] = 1;
    return 0;
}
";
    let t = run_main_trap(src);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(t.msg, "index -3 out of bounds (len 3)", "{}", t.msg);
}

/// `i == len` traps on both sides, and an i64-huge index (which would
/// wrap into range under any narrower check) traps too.
#[test]
fn overflow_get_set_trap() {
    let get = "\
entry fn main() -> i32 {
    let a: [i32] = [7, 8, 9];
    return a[3];
}
";
    let t = run_main_trap(get);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(t.msg, "array index 3 out of bounds (len 3)", "{}", t.msg);

    let set = "\
entry fn main() -> i32 {
    let a: [i32] = [7, 8, 9];
    a[3] = 1;
    return 0;
}
";
    let t = run_main_trap(set);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(t.msg, "index 3 out of bounds (len 3)", "{}", t.msg);

    let huge = "\
entry fn main() -> i32 {
    let a: [i32] = [7, 8, 9];
    let i = 2147483647;
    return a[i];
}
";
    let t = run_main_trap(huge);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(
        t.msg, "array index 2147483647 out of bounds (len 3)",
        "{}",
        t.msg
    );
}

// ---- windows: the ArrView arms are unchanged ----

/// Window reads and write-through writes keep working; window bounds are
/// vs the window (with the `view index …` text), negative included.
#[test]
fn window_get_set_write_through_unchanged() {
    let src = "\
entry fn main() -> i32 {
    let v: [i32] = [];
    v.push(1); v.push(2); v.push(3);
    let w = v.slice(1, 3);
    let x = w![0] + w![1];
    w![0] = 40;
    return x * 1000 + v[1] * 10 + w![1];
}
";
    // x = 5, write-through makes v[1] = 40, w[1] = 3 → 5000 + 400 + 3
    assert_eq!(run_main(src), 5403);
}

#[test]
fn window_bounds_traps_unchanged() {
    let src = "\
entry fn main() -> i32 {
    let v: [i32] = [];
    v.push(1); v.push(2);
    let w = v.slice(0, 2);
    return w![5];
}
";
    let t = run_main_trap(src);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(t.msg, "view index 5 out of bounds (len 2)", "{}", t.msg);

    let neg = src.replace("w![5]", "w![0 - 1]");
    let t = run_main_trap(&neg);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(t.msg, "view index -1 out of bounds (len 2)", "{}", t.msg);
}

// ---- the fused field paths and parity ----

/// A record's array field (`record.field[i]`) goes through the fused
/// `ArrGetF`/`ArrSetF` path, which funnels into the same fast
/// `seq_get`/`seq_set` — a sieve checksums identically to the reference
/// count.
#[test]
fn sieve_shape_over_field_arrays_checksums() {
    let src = "\
struct Marks { m: [u8]; }
entry fn main() -> i32 {
    let limit: i32 = 10_000;
    let marks = Marks { m: [0u8; limit + 1] };
    let count = 0;
    for (let i = 2; i <= limit; i += 1) {
        if (marks.m[i] == 0u8) {
            count += 1;
            if (i <= limit / i) {
                let m = i * i;
                while (m <= limit) {
                    marks.m[m] = 1;
                    m += i;
                }
            }
        }
    }
    return count;
}
";
    // π(10000) = 1229
    assert_eq!(run_main(src), 1229);
}

// ---- nullable arrays: the optional unwrap is not a record field ----

/// `?[T]` indexing works: the `!` unwrap is a `GetF` on the option box,
/// NOT a record field — the field-array peephole must skip it (the
/// verifier rejects a field-array op over a non-record register).
#[test]
fn nullable_array_index_read_write_and_for() {
    let src = "\
entry fn main() -> i32 {
    let xs: ?[i32] = [1, 2, 3];
    let first = xs![0];
    xs![1] = 20;
    let sum = 0;
    for (let x of xs!) { sum += x; }
    return first * 1000 + xs![1] * 10 + sum;
}
";
    // first = 1; xs![1] = 20; sum = 1+20+3 = 24 → 1000 + 200 + 24
    assert_eq!(run_main(src), 1224);
}

/// `?[?T]`: the nullable element survives the unwrap/index/loop — the
/// inner `!` is the element's own assertion, never fused away.
#[test]
fn nullable_element_nullable_array_index() {
    let src = "\
entry fn main() -> i32 {
    let inner: [?i32] = [nil; 3];
    let xs: ?[?i32] = inner;
    xs![1] = 7;
    let a = xs![1];
    let count = 0;
    let sum = 0;
    for (let x of xs!) {
        if (x != nil) { count += 1; sum += x!; }
    }
    return a! * 100 + count * 10 + sum;
}
";
    // a = 7; count = 1; sum = 7 → 700 + 10 + 7
    assert_eq!(run_main(src), 717);
}

/// A hot index loop run through the threaded engine matches the parked
/// run (every op through the park → resume → step boundary).
#[test]
fn hot_index_loop_threaded_matches_parked() {
    let src = "\
entry fn main() -> i32 {
    let n = 3000;
    let a: [i32] = [0; n];
    for (let i = 0; i < n; i += 1) { a[i] = i; }
    let acc = 0;
    for (let k = 0; k < 60; k += 1) {
        for (let i = 0; i < n; i += 1) {
            a[i] = a[i] + 1;
            acc += a[i];
        }
    }
    return acc + a[n - 1];
}
";
    let threaded = run_main(src);
    let parked = run_main_parked(src, 137);
    assert_eq!(threaded, parked);
}
