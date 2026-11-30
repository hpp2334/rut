//! The `nmap_host` host experiment, driven end to end the way the
//! `nmapset` wrapper drives it — rut code calls the host surface and the
//! payload lives Rust-side in `Opaque<NativeTable>`.
//! (nmap-hostvals P5 + the boxed-key law: the table is a real `HashMap`,
//! the VALUES live in the entries, and every key SEALS at the call —
//! `opaque(k)` is the wrapper's box, the host opens it for hash/eq and
//! never stores it. The typed `_i/_u/_b/_s/_y` lanes are gone; one
//! boxed-key family (`map_hput`/`map_hfind`/`map_hremove`), the str-
//! range sv twins, and the valued `hv` family over the same boxes.
//! `map_cap` is retired with the sidecar it pre-sized.)
//!
//! Covered per the phase: insert / replace / find / miss / remove with
//! the packed `(handle << 1) | newly` answers, the dead-handle +
//! re-birth law (handles are never recycled), the boxed str/bytes key
//! flavors with lane-crossing content equality, the sv range lanes
//! (declared; their host registrations land with the std lane's
//! binding work), the valued lanes (bits — including a stored zero,
//! never the miss — and record cells with the release balance measured
//! on the heap accounting), and the payload Drop law at rc-0,
//! including through a wrapper record's `opaque` field.

use std::rc::Rc;

use rut_vm::interp::Vm;
use rut_vm::OpaqueRef;

const PKG_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/nmap_host");

const SRC: &str = r#"
use nmap_host::{ map_new, map_len,
            map_hput, map_hfind, map_hremove,
            map_hput_sv, map_hfind_sv, map_hremove_sv,
            map_hvput, map_hvget, map_hvremove,
            map_iter_new, map_iter_next };

entry fn new_map(cap: i64) -> opaque { return map_new(cap); }

entry fn put_i64(t: opaque, k: i64) -> i64 {
    return map_hput(t, opaque(k));
}

entry fn find_i64(t: opaque, k: i64) -> i32 {
    return map_hfind(t, opaque(k));
}

entry fn count(t: opaque) -> i32 { return map_len(t); }

// insert / replace / find / miss / remove — a fails accumulator the
// test asserts at zero. Growth is std's: internal, invisible to the
// packed answers. THE KEY SEALS: every key crosses as its own
// `opaque(k)` box (the boxed-key law — the typed `_i/_s/_y` lanes are
// gone), and the host opens it; the literal keys seal with an explicit
// `as i64` (a bare literal's box holds its own default width).
entry fn basic_lifecycle() -> i64 {
    let t = map_new(8);
    let fails: i64 = 0;
    let first: [i32] = [0; 10];
    let i: i64 = 0;
    while (i < 10) {
        let ans = map_hput(t, opaque(i));
        if (ans & 1 != 1) { fails += 100; }   // fresh keys must answer newly
        first[i as i32] = (ans >> 1) as i32;
        i += 1;
    }
    if (map_len(t) != 10) { fails += 1; }
    // replace: the SAME handle back, newly = false
    let ans = map_hput(t, opaque(3 as i64));
    if (ans & 1 != 0) { fails += 10; }
    if ((ans >> 1) as i32 != first[3]) { fails += 20; }
    if (map_len(t) != 10) { fails += 40; }
    // hit and miss
    if (map_hfind(t, opaque(7 as i64)) != first[7]) { fails += 100; }
    if (map_hfind(t, opaque(99 as i64)) != -1) { fails += 200; }
    // remove: the dead key's OWN handle back, then a miss, then a remove-miss
    let rm = map_hremove(t, opaque(7 as i64));
    if (rm != first[7]) { fails += 1000; }
    if (map_len(t) != 9) { fails += 2000; }
    if (map_hfind(t, opaque(7 as i64)) != -1) { fails += 4000; }
    if (map_hremove(t, opaque(7 as i64)) != -1) { fails += 8000; }
    if (map_len(t) != 9) { fails += 16000; }
    // re-insert: a NEW birth, never the recycled 7
    let ans = map_hput(t, opaque(7 as i64));
    if (ans & 1 != 1) { fails += 32000; }
    if ((ans >> 1) as i32 <= first[9]) { fails += 64000; }
    if (map_len(t) != 10) { fails += 128000; }
    return fails;
}

// a removed key re-lands as a NEW birth — handles are monotonic
// births, never recycled (the removed slot's sidecar nil stays correct)
entry fn remove_rebirth() -> i64 {
    let t = map_new(8);
    if (map_hput(t, opaque(11 as i64)) & 1 != 1) { return -1; }
    if (map_hput(t, opaque(22 as i64)) & 1 != 1) { return -2; }
    let before = map_hfind(t, opaque(11 as i64));
    if (before < 0) { return -3; }
    if (map_hremove(t, opaque(11 as i64)) != before) { return -4; }
    if (map_len(t) != 1) { return -5; }
    let ans = map_hput(t, opaque(11 as i64));
    if (ans & 1 != 1) { return -6; }
    if ((ans >> 1) as i32 <= before) { return -7; }   // a NEW birth
    // the untouched key keeps its handle
    if (map_hfind(t, opaque(22 as i64)) < 0) { return -8; }
    return 0;
}

// str keys: content equality — a fresh instance of the same text finds
// the same handle, replaces answer it not-newly, remove kills it
// (the sealed-box spelling: the str key crosses as `opaque(s)`)
entry fn str_keys() -> i64 {
    let t = map_new(8);
    let fails: i64 = 0;
    let a: str = "alpha";
    let b: str = "beta";
    let c: str = "gamma";
    if (map_hput(t, opaque(a)) & 1 != 1) { fails += 1; }
    if (map_hput(t, opaque(b)) & 1 != 1) { fails += 1; }
    if (map_hput(t, opaque(c)) & 1 != 1) { fails += 1; }
    if (map_len(t) != 3) { fails += 2; }
    // content equality: a fresh instance of the same text finds the handle
    let again: str = "beta";
    let beta = map_hfind(t, opaque(again));
    if (beta < 0) { fails += 4; }
    let miss: str = "delta";
    if (map_hfind(t, opaque(miss)) != -1) { fails += 8; }
    // replace: the found handle back, not newly
    let ans = map_hput(t, opaque(a));
    if (ans & 1 != 0) { fails += 16; }
    if (map_hfind(t, opaque(a)) != (ans >> 1) as i32) { fails += 32; }
    if (map_len(t) != 3) { fails += 64; }
    if (map_hremove(t, opaque(c)) < 0) { fails += 128; }
    if (map_len(t) != 2) { fails += 256; }
    if (map_hfind(t, opaque(c)) != -1) { fails += 512; }
    return fails;
}

// bytes keys: octet equality, same shape
entry fn bytes_keys() -> i64 {
    let t = map_new(8);
    let fails: i64 = 0;
    let b1 = bytes::from([1, 2, 3]);
    let b2 = bytes::from([9, 9]);
    if (map_hput(t, opaque(b1)) & 1 != 1) { fails += 1; }
    if (map_hput(t, opaque(b2)) & 1 != 1) { fails += 1; }
    if (map_len(t) != 2) { fails += 2; }
    // octet equality on a fresh copy
    let again = bytes::from([1, 2, 3]);
    if (map_hfind(t, opaque(again)) < 0) { fails += 4; }
    let miss = bytes::from([4, 5]);
    if (map_hfind(t, opaque(miss)) != -1) { fails += 8; }
    if (map_hput(t, opaque(b1)) & 1 != 0) { fails += 16; }
    if (map_hremove(t, opaque(b2)) < 0) { fails += 32; }
    if (map_len(t) != 1) { fails += 64; }
    return fails;
}

// the wrapper-record shape: each iteration mints a table behind an
// opaque field and lets both die — the payload must Drop through the
// record's field release
class Bag {
    t: opaque;
}
impl Bag {
    fn adopt(t: opaque) -> Self { return Self { t: t }; }
}

entry fn churn_tables(n: i64) -> nil {
    let i: i64 = 0;
    while (i < n) {
        let b = Bag::adopt(map_new(16));
        map_hput(b.t, opaque(i));
        i += 1;
    }
}

// ---- the sv lanes (strings-round1, phase 1) -------------------------
// keys carve BYTE ranges out of a str parent; the host hashes/compares
// over the range, and the entry + HANDLE are the plain lanes'. The sv
// trio stays a DECLARED surface (nmapset's `has_range`/`remove_range`
// ride it); the Rust-side registration of these three rows is landing
// with the std lane's host-binding work — the entries here are spelled
// and ready, the boot gate is the only thing they wait on.

// the parity law end to end: sv keys and boxed-str keys of the same
// content are THE SAME key — same handles, replaces/removes cross
// lanes, and a slice VIEW reads as its range through the boxed lane
entry fn sv_parity() -> i64 {
    let t1 = map_new(8);
    let t2 = map_new(8);
    let parent: str = "alpha-beta-gamma-delta";
    let fails: i64 = 0;
    // sv inserts into t1; boxed-str inserts of the same texts into t2
    if (map_hput_sv(t1, parent, 0, 5) & 1 != 1) { fails += 1; }    // alpha
    if (map_hput_sv(t1, parent, 6, 4) & 1 != 1) { fails += 1; }    // beta
    if (map_hput_sv(t1, parent, 11, 5) & 1 != 1) { fails += 1; }   // gamma
    let a: str = "alpha";
    let b: str = "beta";
    let g: str = "gamma";
    if (map_hput(t2, opaque(a)) & 1 != 1) { fails += 2; }
    if (map_hput(t2, opaque(b)) & 1 != 1) { fails += 2; }
    if (map_hput(t2, opaque(g)) & 1 != 1) { fails += 2; }
    if (map_len(t1) != 3 || map_len(t2) != 3) { fails += 4; }
    // same content either way: the handles agree, and each lane
    // finds what the other stored
    let s1 = map_hfind_sv(t1, parent, 0, 5);
    let s2 = map_hfind(t2, opaque(a));
    if (s1 < 0 || s1 != s2) { fails += 8; }
    if (map_hfind(t1, opaque(a)) != s1) { fails += 16; }
    if (map_hfind_sv(t2, parent, 0, 5) != s2) { fails += 32; }
    // a slice VIEW crosses the boxed lane as its range (zero-copy read)
    let view = parent.slice(6, 10);
    if (map_hfind(t1, opaque(view)) < 0) { fails += 64; }
    if (map_hfind(t1, opaque(view)) != map_hfind_sv(t1, parent, 6, 4)) { fails += 128; }
    // replace through the opposite lane: the found handle back, not newly
    if (map_hput(t1, opaque(b)) != ((map_hfind_sv(t1, parent, 6, 4) as i64) << 1)) { fails += 256; }
    if (map_len(t1) != 3) { fails += 512; }
    // remove through the sv lane
    let rm = map_hremove_sv(t1, parent, 0, 5);
    if (rm < 0 || rm != s1) { fails += 1024; }
    if (map_len(t1) != 2) { fails += 2048; }
    if (map_hfind_sv(t1, parent, 0, 5) != -1) { fails += 4096; }
    if (map_hfind(t2, opaque(g)) != map_hfind_sv(t2, parent, 11, 5)) { fails += 8192; }
    return fails;
}

// the empty range is a legal key at every boundary, and the owned ""
// key finds it
entry fn sv_empty_range() -> i64 {
    let t = map_new(8);
    let s: str = "abc";
    if (map_hput_sv(t, s, 0, 0) & 1 != 1) { return 1; }
    if (map_len(t) != 1) { return 2; }
    if (map_hfind_sv(t, s, 3, 0) < 0) { return 3; }
    let e: str = "";
    if (map_hfind(t, opaque(e)) < 0) { return 4; }
    return 0;
}

// a mid-codepoint window: the host's UTF-8 boundary trap
entry fn sv_boundary_trap(t: opaque) -> i32 {
    let utf8: str = "héllo";
    return map_hfind_sv(t, utf8, 0, 2);
}

// off+len past the parent's octets: the range trap
entry fn sv_range_trap(t: opaque) -> i32 {
    let s: str = "abc";
    return map_hfind_sv(t, s, 1, 3);
}

// a legal sv put, for the after-trap intactness check
entry fn sv_put_ok(t: opaque) -> i64 {
    let s: str = "abc";
    return map_hput_sv(t, s, 0, 3);
}

// ---- the valued lanes (nmap-hostvals P5; the seal law, 2a) ----------
// the value SEALS at the call — `opaque(v)` mints the erasure box, the
// map stores it, and a hit answers the SAME box (`?opaque`) for the
// caller's `opaque::downcast<V>` to open: a box holding ZERO still
// reads as a hit (Some/None is the answer's own tag now, never the
// raw word), a miss answers nil, replace keeps the handle and stores
// the new box, remove answers the dead key's handle and kills the box.

entry fn valued_bits(t: opaque) -> i64 {
    let fails: i64 = 0;
    // the box TAGS the payload's type (the downcast law): seal an
    // explicit i64, or `opaque(0 as i64)` faithfully holds the
    // literal's own width and downcast<i64> correctly misses. THE KEY
    // SEALS too (the boxed-key law) — the typed-key valued lanes are
    // gone; every valued crossing spells `map_hvput(t, opaque(k), v)`.
    if (map_hvput(t, opaque(1 as i64), opaque(0 as i64)) & 1 != 1) { fails += 1; }   // fresh; the box holds 0
    let raw = map_hvget(t, opaque(1 as i64));
    if (raw == nil) { fails += 10; }                             // a hit, never the miss
    let z: ?i64 = opaque::downcast<i64>(raw!);
    if (z! != 0) { fails += 100; }                                // the box holds a zero
    if (map_hvget(t, opaque(2 as i64)) != nil) { fails += 1000; }             // the miss
    if (map_hvput(t, opaque(1 as i64), opaque(5 as i64)) & 1 != 0) { fails += 10000; }  // replace: not newly
    let raw2 = map_hvget(t, opaque(1 as i64));
    if (raw2 == nil) { fails += 100000; }
    let v: ?i64 = opaque::downcast<i64>(raw2!);
    if (v! != 5) { fails += 1000000; }
    if (map_hvremove(t, opaque(1 as i64)) < 0) { fails += 10000000; }
    if (map_hvget(t, opaque(1 as i64)) != nil) { fails += 100000000; }
    if (map_hvremove(t, opaque(1 as i64)) != -1) { fails += 1000000000; }
    return fails;
}

// an hput birth (the Empty placeholder) read through a valued lane
// traps loudly — a caller bug, never a silent nil (§0.8 g)
entry fn empty_read_trap(t: opaque) -> i64 {
    let _ = map_hput(t, opaque(7 as i64));
    let _ = map_hvget(t, opaque(7 as i64));   // TRAPS: the placeholder is not a box
    return 0;
}

// str values: the put seals the str's cell INSIDE a fresh box, the get
// answers that box and the downcast opens it (the aliasing law rides
// the box), and the replace's displaced box releases exactly once —
// the balance is measured Rust-side.
entry fn valued_strs(t: opaque) -> i64 {
    let fails: i64 = 0;
    let a: str = "alpha-alpha-alpha-alpha";
    if (map_hvput(t, opaque(1 as i64), opaque(a)) & 1 != 1) { fails += 1; }
    let got: ?str = opaque::downcast<str>(map_hvget(t, opaque(1 as i64))!);
    if (got! != a) { fails += 10; }
    if (map_hvput(t, opaque(2 as i64), opaque("beta-value")) & 1 != 1) { fails += 100; }
    if (map_hvput(t, opaque(1 as i64), opaque("gamma-value")) & 1 != 0) { fails += 1000; }   // replace
    let g: ?str = opaque::downcast<str>(map_hvget(t, opaque(1 as i64))!);
    if (g! != "gamma-value") { fails += 10000; }
    let b: ?str = opaque::downcast<str>(map_hvget(t, opaque(2 as i64))!);
    if (b! != "beta-value") { fails += 100000; }
    return fails;
}

// ---- the iteration lanes (the `for..of` law) ------------------------
// `type_id<K>()` is the mint's exact type id: the walk answers each key
// as a fresh `?opaque` box the downcast opens, in BIRTH order (the
// never-recycled handle IS the order), nil at the walk's end.

// birth order, not bucket order: 30, 10, 20 inserted in that order
entry fn iter_walk(t: opaque) -> i64 {
    let fails: i64 = 0;
    map_hput(t, opaque(30 as i64));
    map_hput(t, opaque(10 as i64));
    map_hput(t, opaque(20 as i64));
    let cur = map_iter_new(t, type_id<i64>());
    let word: [i64] = [0, 0, 0];
    let n: i32 = 0;
    let cell = map_iter_next(cur);
    while (cell != nil) {
        if (n >= 3) { fails += 1; break; }
        word[n] = opaque::downcast<i64>(cell!)!;
        n += 1;
        cell = map_iter_next(cur);
    }
    if (n != 3) { fails += 2; }
    if (word[0] != 30 || word[1] != 10 || word[2] != 20) { fails += 4; }
    return fails;
}

// the mint's widths: an i8 key sealed as -5 walks back -5 under
// type_id<i8>() — the sign-extended word rides the raw slot law
entry fn iter_i8_width(t: opaque) -> i64 {
    map_hput(t, opaque(-5 as i8));
    let cur = map_iter_new(t, type_id<i8>());
    let cell = map_iter_next(cur);
    if (cell == nil) { return 1; }
    if (opaque::downcast<i8>(cell!)! != -5) { return 2; }
    if (map_iter_next(cur) != nil) { return 3; }
    return 0;
}

// a u64 key keeps its high bit through the box
entry fn iter_u64_high_bit(t: opaque) -> i64 {
    let big: u64 = 18446744073709551615u64;
    map_hput(t, opaque(big));
    let cur = map_iter_new(t, type_id<u64>());
    let cell = map_iter_next(cur);
    if (cell == nil) { return 1; }
    if (opaque::downcast<u64>(cell!)! != big) { return 2; }
    return 0;
}

// str keys: content equality in, equal-content boxes out
entry fn iter_str_keys(t: opaque) -> i64 {
    let a: str = "alpha";
    let b: str = "beta";
    map_hput(t, opaque(a));
    map_hput(t, opaque(b));
    let cur = map_iter_new(t, type_id<str>());
    let fails: i64 = 0;
    let first: str = "";
    let n: i64 = 0;
    let cell = map_iter_next(cur);
    while (cell != nil) {
        let k = opaque::downcast<str>(cell!)!;
        if (n == 0) { first = k; }
        n += 1;
        cell = map_iter_next(cur);
    }
    if (n != 2) { fails += 1; }
    if (first != "alpha") { fails += 2; }
    return fails;
}

// an empty table walks to nil immediately
entry fn iter_empty(t: opaque) -> i64 {
    let cur = map_iter_new(t, type_id<i64>());
    if (map_iter_next(cur) != nil) { return 1; }
    return 0;
}

// THE SNAPSHOT LAW at the raw lane: removes behind the cursor's back
// never touch the walk — the keys were taken at iter_new
entry fn iter_snapshot_survives_removal(t: opaque) -> i64 {
    map_hput(t, opaque(1 as i64));
    map_hput(t, opaque(2 as i64));
    let cur = map_iter_new(t, type_id<i64>());
    let c1 = map_iter_next(cur);
    map_hremove(t, opaque(1 as i64));
    map_hremove(t, opaque(2 as i64));
    if (opaque::downcast<i64>(c1!)! != 1) { return 1; }
    let c2 = map_iter_next(cur);
    if (c2 == nil) { return 2; }
    if (opaque::downcast<i64>(c2!)! != 2) { return 3; }
    if (map_iter_next(cur) != nil) { return 4; }
    if (map_len(t) != 0) { return 5; }
    return 0;
}

// the flavor check traps by name: a Bits table walked under the str
// type is a host/wrapper bug, never a silent walk
entry fn iter_flavor_trap(t: opaque) -> opaque {
    map_hput(t, opaque(1 as i64));
    return map_iter_new(t, type_id<str>());
}
"#;

fn vm_with_nmap() -> Vm {
    let mut program = rut_driver::Bundle::builder();
    // `nmap_host` — this test's host pkg, declared in tests/data/nmap_host
    let walked = rut_native::dir_pkgs(std::path::Path::new(PKG_DIR)).expect("mount nmap_host");
    for p in walked.pkgs() {
        program = program.pkg(p.clone());
    }
    // the root DECLARES its use (the nmap_host surface's names)
    program = program.pkg(
        rut_driver::Pkg::builder("app", SRC, rut_driver::Mode::Impl)
            .manifest(rut_driver::Manifest::lib("app", &["nmap_host"]))
            .build(),
    );
    let program = program.build();
    let ctx = program.host_pkg_ctx();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .entrypoint("app")
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "{}",
        compiled
            .graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let prog = compiled.graph.program.expect("compile");
    rut_vm::verify::verify(&prog).unwrap();
    let limits = rut_vm::interp::Limits {
        fuel: Some(20_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    // bindings BEFORE the Vm: install + contract + boot
    let mut hosts = rut_vm::interp::HostRegistry::new();
    hosts.install_host_pkg(&ctx, rut_std::nmap::pkg());
    hosts.verify_against(&ctx.flatten()); // tests/data/nmap_host/nmap.d.rut ↔ the bodies
    rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .unwrap()
}

#[test]
fn insert_replace_find_miss_remove_lifecycle() {
    let mut vm = vm_with_nmap();
    assert_eq!(vm.call::<_, i64>("basic_lifecycle", ()).unwrap(), 0);
}

#[test]
fn removal_then_reinsert_is_a_new_birth_never_a_recycled_handle() {
    let mut vm = vm_with_nmap();
    assert_eq!(vm.call::<_, i64>("remove_rebirth", ()).unwrap(), 0);
}

#[test]
fn str_and_bytes_keys_work_content_equal_and_remove() {
    let mut vm = vm_with_nmap();
    assert_eq!(vm.call::<_, i64>("str_keys", ()).unwrap(), 0);
    assert_eq!(vm.call::<_, i64>("bytes_keys", ()).unwrap(), 0);
}

#[test]
fn tables_release_at_rc0_including_through_wrapper_records() {
    let mut vm = vm_with_nmap();
    let base = vm.heap_usage();

    // direct handles: the payload lives while the host holds the handle
    // (each box charges its shallow payload — size_of::<NativeTable>(),
    // pinned at 40 by the rut-std unit test)
    let held: Vec<OpaqueRef> = (0..4000)
        .map(|_| vm.call::<_, OpaqueRef>("new_map", (16i64,)).unwrap())
        .collect();
    let held_usage = vm.heap_usage();
    assert!(
        held_usage > base + 4000 * 32,
        "host boxes must charge their payload: {base} -> {held_usage}"
    );

    // rc-0: the last handle drop frees the cells and the
    // payloads — NativeTable is pure Rust data, nothing leaks
    drop(held);
    let after = vm.heap_usage();
    assert!(
        after <= base + 4096,
        "tables must free at rc-0: base {base}, after {after}"
    );

    // the wrapper-record path: each iteration's Bag record releases its
    // opaque field at rc-0, which drops the box and its payload
    vm.call::<_, ()>("churn_tables", (2000i64,)).unwrap();
    let after_churn = vm.heap_usage();
    assert!(
        after_churn <= base + 4096,
        "wrapper records must release table boxes at rc-0: base {base}, after {after_churn}"
    );
}

// ---- the sv lanes (strings-round1, phase 1) -------------------------

/// The parity law end to end: sv keys and s keys of the same content
/// land the same handles and each lane finds what the other stored —
/// including a slice VIEW crossing the s lane as its range.
#[test]
fn sv_lanes_parity_with_the_s_lanes_end_to_end() {
    let mut vm = vm_with_nmap();
    assert_eq!(vm.call::<_, i64>("sv_parity", ()).unwrap(), 0);
    assert_eq!(vm.call::<_, i64>("sv_empty_range", ()).unwrap(), 0);
}

/// The sv range check traps with the house `Invalid` shape through the
/// VM — a mid-codepoint window and an out-of-range window are loud,
/// and neither stores anything.
#[test]
fn sv_lanes_trap_mid_codepoint_and_out_of_range() {
    let mut vm = vm_with_nmap();
    let t: OpaqueRef = vm.call("new_map", (8i64,)).unwrap();
    let err = vm
        .call::<_, i32>("sv_boundary_trap", (t.clone(),))
        .unwrap_err();
    assert_eq!(err.kind, rut_vm::TrapKind::Invalid);
    assert!(
        err.msg.contains("nmap") && err.msg.contains("not a UTF-8 boundary"),
        "{}",
        err.msg
    );
    let err = vm
        .call::<_, i32>("sv_range_trap", (t.clone(),))
        .unwrap_err();
    assert!(
        err.msg.contains("nmap") && err.msg.contains("out of range"),
        "{}",
        err.msg
    );
    // the traps stored nothing and the table still works
    assert_eq!(vm.call::<_, i32>("count", (t.clone(),)).unwrap(), 0);
    assert!(vm.call::<_, i64>("sv_put_ok", (t.clone(),)).unwrap() & 1 == 1);
    assert_eq!(vm.call::<_, i32>("count", (t.clone(),)).unwrap(), 1);
}

// ---- the valued lanes (nmap-hostvals P5) ----------------------------

/// Bits values end to end: a stored ZERO is some(0) — never the miss —
/// the miss is nil, replace answers not-newly with the new bits, and
/// remove answers the dead key's handle once and a miss after.
#[test]
fn valued_bits_round_trip_and_a_stored_zero_is_never_the_miss() {
    let mut vm = vm_with_nmap();
    let t: OpaqueRef = vm.call("new_map", (8i64,)).unwrap();
    assert_eq!(vm.call::<_, i64>("valued_bits", (t,)).unwrap(), 0);
}

/// An hput birth holds the `Empty` placeholder; a valued read of it
/// traps loudly with the §0.8 g message and never answers a silent nil.
#[test]
fn an_empty_entry_read_through_a_valued_lane_traps_loudly() {
    let mut vm = vm_with_nmap();
    let t: OpaqueRef = vm.call("new_map", (8i64,)).unwrap();
    let err = vm.call::<_, i64>("empty_read_trap", (t,)).unwrap_err();
    assert_eq!(err.kind, rut_vm::TrapKind::Invalid);
    assert!(
        err.msg.contains("Empty") && err.msg.contains("placeholder"),
        "{}",
        err.msg
    );
}

/// The release balance of the valued lanes: str values retain their
/// arg cells on store, the displaced cell releases exactly once on
/// replace (a double release would panic the rc walk in debug; a leak
/// would show here), and the entry death's `finalize` releases every
/// held value — the heap accounting must close on the base.
#[test]
fn valued_lanes_release_exactly_once_through_replace_and_finalize() {
    let mut vm = vm_with_nmap();
    let t: OpaqueRef = vm.call("new_map", (8i64,)).unwrap();
    let base = vm.heap_usage();
    assert_eq!(vm.call::<_, i64>("valued_strs", (t.clone(),)).unwrap(), 0);
    assert_eq!(vm.call::<_, i32>("count", (t.clone(),)).unwrap(), 2);
    // rc-0: the payload's finalize releases every held value cell with it
    drop(t);
    let after = vm.heap_usage();
    assert!(
        after <= base + 4096,
        "valued tables must free at rc-0: base {base}, after {after}"
    );
}

// ---- the iteration lanes (the `for..of` law) ------------------------

/// The snapshot walks BIRTH order — insertion order of live entries —
/// and nils at the end; empty tables walk zero times.
#[test]
fn iter_walks_birth_order_and_empty_tables_walk_zero_times() {
    let mut vm = vm_with_nmap();
    let t: OpaqueRef = vm.call("new_map", (8i64,)).unwrap();
    assert_eq!(vm.call::<_, i64>("iter_empty", (t.clone(),)).unwrap(), 0);
    assert_eq!(vm.call::<_, i64>("iter_walk", (t,)).unwrap(), 0);
}

/// The mint's widths: an i8 key reads -5, a u64 key keeps its high bit,
/// str keys answer equal-content boxes — the type_id<K>() law.
#[test]
fn iter_mint_reads_every_width_bit_for_bit() {
    let mut vm = vm_with_nmap();
    let t: OpaqueRef = vm.call("new_map", (8i64,)).unwrap();
    assert_eq!(vm.call::<_, i64>("iter_i8_width", (t.clone(),)).unwrap(), 0);
    let t2: OpaqueRef = vm.call("new_map", (8i64,)).unwrap();
    assert_eq!(
        vm.call::<_, i64>("iter_u64_high_bit", (t2.clone(),))
            .unwrap(),
        0
    );
    let t3: OpaqueRef = vm.call("new_map", (8i64,)).unwrap();
    assert_eq!(vm.call::<_, i64>("iter_str_keys", (t3,)).unwrap(), 0);
}

/// The snapshot law at the raw lane: removes behind the cursor's back
/// never touch the walk.
#[test]
fn iter_snapshot_survives_removal_behind_the_cursor() {
    let mut vm = vm_with_nmap();
    let t: OpaqueRef = vm.call("new_map", (8i64,)).unwrap();
    assert_eq!(
        vm.call::<_, i64>("iter_snapshot_survives_removal", (t,))
            .unwrap(),
        0
    );
}

/// The flavor check traps `Invalid` by name before any cursor exists —
/// a Bits table walked under the str type.
#[test]
fn iter_flavor_mismatch_traps_invalid_by_name() {
    let mut vm = vm_with_nmap();
    let t: OpaqueRef = vm.call("new_map", (8i64,)).unwrap();
    let err = vm
        .call::<_, OpaqueRef>("iter_flavor_trap", (t,))
        .unwrap_err();
    assert_eq!(err.kind, rut_vm::TrapKind::Invalid);
    assert!(
        err.msg.contains("nmap") && err.msg.contains("mixed key kinds"),
        "{}",
        err.msg
    );
}

/// The cursor and its per-yield key boxes charge and free: a full walk
/// over a churned table closes on the heap accounting (the boxes and
/// the cursor are rc-managed — a leak would show here).
#[test]
fn iter_cursors_and_key_boxes_free_at_rc0() {
    let mut vm = vm_with_nmap();
    let t: OpaqueRef = vm.call("new_map", (8i64,)).unwrap();
    let base = vm.heap_usage();
    assert_eq!(vm.call::<_, i64>("iter_walk", (t.clone(),)).unwrap(), 0);
    let after = vm.heap_usage();
    assert!(
        after <= base + 4096,
        "the walk must free its cursor and key boxes: base {base}, after {after}"
    );
}
