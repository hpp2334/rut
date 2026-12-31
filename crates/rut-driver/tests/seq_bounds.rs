//! P3 (mapset perf plan): the array element access fast path in
//! `seq_get`/`seq_set` — the `Array` arm comes first, ONE unsigned
//! compare folds the negative and overflow checks, then a direct
//! unchecked element read/write. Bounds behavior and trap text are
//! preserved (a negative index still prints the negative i64, a slice
//! bounds trap prints the array text), every element kind decodes
//! identically through the unchecked accessors, a slice's first write
//! copies its window out, and uncapped-vs-fuel-chunked parity holds on a
//! hot index loop.

mod common;
use common as rut_vm;
/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compile(src: &str) -> common::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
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
    let prog = out.program.expect("program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(fuel),
        heap_limit_bytes: Some(64 * 1024 * 1024),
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

/// Run `main` under a fuel budget: the charge is enforced per drive step.
fn run_main_limited(src: &str, fuel: u64) -> Result<i32, rut_vm::Trap> {
    make_vm_with_fuel(src, fuel).call::<_, i32>("main", ())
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
offer function main() -> int32 {
    let n = 400;
    let a: [int32] = [0; n];
    let b: [uint8] = [0; n];
    let c: [uint64] = [0; n];
    let f: [boolean] = [false; n];
    for (let i = 0; i < n; i += 1) {
        a[i] = i * 3 + 1;
        b[i] = (i % 251) as uint8;
        c[i] = (i as uint64).wrapping_mul(11400714819323198485uint64);
        f[i] = i % 2 == 0;
    }
    let h: uint64 = 14695981039346656037uint64;
    for (let i = 0; i < n; i += 1) {
        h = (h ^ (a[i] as uint64)).wrapping_mul(1099511628211uint64);
        h = (h ^ (b[i] as uint64)).wrapping_mul(1099511628211uint64);
        h = (h ^ c[i]).wrapping_mul(1099511628211uint64);
        if (f[i]) { h = (h ^ 255uint64).wrapping_mul(1099511628211uint64); }
    }
    return h as int32;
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
offer function main() -> int32 {
    let n = 64;
    let p: [?int32] = [nil; n];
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
offer function main() -> int32 {
    let a: [int32] = [7, 8, 9];
    let i = 0 - 3;
    return a[i];
}
";
    let t = run_main_trap(src);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(
        t.message, "array.get: index -3 out of bounds (len 3)",
        "{}",
        t.message
    );
}

/// …and set side.
#[test]
fn negative_set_traps_with_negative_i() {
    let src = "\
offer function main() -> int32 {
    let a: [int32] = [7, 8, 9];
    let i = 0 - 3;
    a[i] = 1;
    return 0;
}
";
    let t = run_main_trap(src);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(
        t.message, "array.set: index -3 out of bounds (len 3)",
        "{}",
        t.message
    );
}

/// `i == len` traps on both sides, and an i64-huge index (which would
/// wrap into range under any narrower check) traps too.
#[test]
fn overflow_get_set_trap() {
    let get = "\
offer function main() -> int32 {
    let a: [int32] = [7, 8, 9];
    return a[3];
}
";
    let t = run_main_trap(get);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(
        t.message, "array.get: index 3 out of bounds (len 3)",
        "{}",
        t.message
    );

    let set = "\
offer function main() -> int32 {
    let a: [int32] = [7, 8, 9];
    a[3] = 1;
    return 0;
}
";
    let t = run_main_trap(set);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(
        t.message, "array.set: index 3 out of bounds (len 3)",
        "{}",
        t.message
    );

    let huge = "\
offer function main() -> int32 {
    let a: [int32] = [7, 8, 9];
    let i = 2147483647;
    return a[i];
}
";
    let t = run_main_trap(huge);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(
        t.message, "array.get: index 2147483647 out of bounds (len 3)",
        "{}",
        t.message
    );
}

// ---- slices: ordinary arrays sharing blocks ----

/// A slice reads through its window and its first write copies the
/// window out, leaving the parent unchanged.
#[test]
fn slice_get_set_are_independent() {
    let src = "\
offer function main() -> int32 {
    let v: [int32] = [];
    v.push(1); v.push(2); v.push(3);
    let w = v.slice(1, 3);
    let x = w[0] + w[1];
    w[0] = 40;
    return x * 1000 + v[1] * 10 + w[1];
}
";
    // x = 5, the write copies w only, so v[1] = 2 and w[1] = 3 → 5000 + 20 + 3
    assert_eq!(run_main(src), 5023);
}

#[test]
fn slice_bounds_trap_with_the_array_text() {
    let src = "\
offer function main() -> int32 {
    let v: [int32] = [];
    v.push(1); v.push(2);
    let w = v.slice(0, 2);
    return w[5];
}
";
    let t = run_main_trap(src);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(
        t.message, "array.get: index 5 out of bounds (len 2)",
        "{}",
        t.message
    );

    let neg = src.replace("w[5]", "w[0 - 1]");
    let t = run_main_trap(&neg);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(
        t.message, "array.get: index -1 out of bounds (len 2)",
        "{}",
        t.message
    );
}

// ---- the fused field paths and parity ----

/// A record's array field (`record.field[i]`) goes through the fused
/// `ArrGetF`/`ArrSetF` path, which funnels into the same fast
/// `seq_get`/`seq_set` — a sieve checksums identically to the reference
/// count.
#[test]
fn sieve_shape_over_field_arrays_checksums() {
    let src = "\
struct Marks { m: [uint8]; }
offer function main() -> int32 {
    let limit: int32 = 10_000;
    let marks = Marks { m: [0uint8; limit + 1] };
    let count = 0;
    for (let i = 2; i <= limit; i += 1) {
        if (marks.m[i] == 0uint8) {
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
/// compiler never emits a field-array op over a non-record register).
#[test]
fn nullable_array_index_read_write_and_for() {
    let src = "\
offer function main() -> int32 {
    let xs: ?[int32] = [1, 2, 3];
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
offer function main() -> int32 {
    let inner: [?int32] = [nil; 3];
    let xs: ?[?int32] = inner;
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

/// A hot index loop run uncapped matches the fuel-chunked run (every op
/// through the same threaded handler, with a park → resume boundary
/// between fuel chunks).
#[test]
fn hot_index_loop_uncapped_matches_fuel_chunked() {
    let src = "\
offer function main() -> int32 {
    let n = 3000;
    let a: [int32] = [0; n];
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
    let uncapped = run_main(src);
    let funded = run_main_limited(src, 50_000_000).expect("funded run");
    assert_eq!(uncapped, funded);
    let err = run_main_limited(src, 100).expect_err("a tiny fuel budget traps");
    assert_eq!(err.name(), "OutOfFuel", "{err:?}");
}
