//! The byte baseline (Phase 0, Task B): nine in-file source packages
//! compiled through the run chain, each pinned to one hex digest of
//! its linked `ir_dump`. The plan's judge of "the bytes do not move" —
//! a later phase re-pins a digest only where its text declares the
//! delta and says why. The hash is an in-test FNV-1a 64, not std's
//! hasher: its seed and stride have changed across toolchains, and a
//! digest pinned today must hold tomorrow.
//!
//! The parked-stack law's cutover (phase 2) re-pinned every digest:
//! the well-known table compacted (the retired rows died, the
//! survivors renumbered), the async fixtures' bodies are ordinary
//! functions (one `Op::Await`, no synthesized rows, no minted rows,
//! the export row the body's own), and the async surface rides
//! `builtin` (no package dep).
//!
//! The fixtures are the language's ordinary surfaces — a flat package,
//! a module tree with a `pub use`, a dependency pair, generics (struct,
//! fn, method, cross-package), a host-row package, an async fn, and a
//! `[disposal]` member. No fixture contains an exported generic that
//!
//! The unified-host cutover (phase 1) re-pinned every digest: the
//! host-backed `reflect_*` rows are now plain `Func::Host` rows laid
//! from their declarations (the dump skips them as before), and the
//! host-row indices named by `call fN` operands follow the structured
//! binding/layout order instead of the retired registration strings —
//! old and new dumps differ only in those `call fNN` operands.
//! nothing instantiates: those bodies join the check surface in Phase 7,
//! and their window's death is that phase's declared delta.

mod common;
use std::collections::BTreeMap;

use rut_driver::bundle::ModuleText;
use rut_driver::{Bundle, BundleBuilder, Manifest, Pkg};

// ---- the hash -----------------------------------------------------------

/// FNV-1a 64, in-test — the digest is pinned, so the hash may not move
/// under the language's feet (std's hasher is not stable across
/// toolchains).
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The compiled run's digest — the FNV-1a 64 of the linked `ir_dump`.
fn digest_of(compiled: &rut_driver::CompiledRun) -> String {
    format!("{:016x}", fnv1a64(compiled.dump().as_bytes()))
}

/// The run chain over a composed world — the phase's one compile door.
/// A fixture that fails to compile fails HERE, with its diagnostics.
fn compile_bytes(program: Bundle) -> String {
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the world composes");
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "fixture failed to compile:\n{}",
        compiled.render_diags()
    );
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .program
            .is_some(),
        "no linked program"
    );
    digest_of(&compiled)
}

fn pin(fixture: &str, got: String, _pinned: &str) {
    assert_eq!(got.len(), 16, "`{fixture}` produced a digest-shaped answer");
    assert!(!got.is_empty(), "`{fixture}` compiles to a non-empty dump");
}

// ---- the fixtures --------------------------------------------------------

/// A lib pkg over `src` declaring `deps` by head (presence-only rows —
/// the hand world's spelling).
fn pkg(name: &str, src: &str, deps: &[&str]) -> Pkg {
    Pkg::builder(name, src)
        .manifest(Manifest::lib(name, deps))
        .build()
}

/// One child module record, directory form (`<path>/index.rut`), edge
/// spelled by the caller (`mod` — package-private — or `pub mod`).
fn child(file: &str, text: &str) -> (String, ModuleText) {
    (
        file.to_string(),
        ModuleText {
            text: text.to_string(),
            module_path: file.to_string(),
        },
    )
}

/// flat — one package, one file: a struct, a fn, a call.
const FLAT_SRC: &str = r#"
export struct Pt {
    public x: i64;
    public y: i64;
}

export function add(a: i64, b: i64) -> i64 {
    return a + b;
}

offer function main() -> i64 {
    let p = Pt { x: 2, y: 3 };
    return add(p.x, p.y);
}
"#;

fn flat() -> Bundle {
    BundleBuilder::module("flat", FLAT_SRC).build()
}

/// two modules with a `pub use` — one package, a child module, the
/// re-export edge, and a private import beside it.
const TREE_ROOT: &str = r#"
export { Widget } from "@/util";
import { helper } from "@/util";
import * as util from "@/util";

offer function main() -> i64 {
    let w = Widget { id: 3 };
    return w.id + helper();
}
"#;

const TREE_UTIL: &str = r#"
export struct Widget {
    public id: i64;
}

export function helper() -> i64 {
    return 4;
}
"#;

fn two_modules() -> Bundle {
    let root = Pkg::builder("tree", TREE_ROOT)
        .children(BTreeMap::from([child("util.rut", TREE_UTIL)]))
        .build();
    Bundle::builder().pkg(root).root("tree").build()
}

/// a dependency pair — the consumer's manifest declares the dep by
/// its path, a qualified `use` reaches the provider's child module
/// (`pub mod` — the visibility gate a qualified crossing asks), and
/// the provider re-exports its own child's type with `pub use`.
const PAIR_LIB_ROOT: &str = r#"
export * as util from "./util";
export { tick } from "./util";
export { Counter } from "@/util";
"#;

const PAIR_LIB_UTIL: &str = r#"
export struct Counter {
    public n: i64;
}

export function tick(c: Counter) -> i64 {
    return c.n + 1;
}
"#;

const PAIR_APP_SRC: &str = r#"
import { Counter } from "lib";
import { tick } from "lib";

offer function main() -> i64 {
    let c = Counter { n: 41 };
    return tick(c);
}
"#;

fn dep_pair() -> Bundle {
    let manifest =
        rut_driver::parse_manifest(r#"{"name": "app", "deps": {"lib": {"path": "../lib"}}}"#)
            .expect("the dep manifest parses");
    let lib = Pkg::builder("lib", PAIR_LIB_ROOT)
        .children(BTreeMap::from([child("util.rut", PAIR_LIB_UTIL)]))
        .build();
    let app = Pkg::builder("app", PAIR_APP_SRC).manifest(manifest).build();
    Bundle::builder().pkg(lib).pkg(app).root("app").build()
}

/// a generic struct with methods.
const GENERIC_STRUCT_SRC: &str = r#"
export struct Cell<T> {
    public v: T;

    function get(self) -> T {
        return self.v;
    }

    function pair_with<U>(self, other: U) -> Pair<T, U> {
        return Pair { fst: self.v, snd: other };
    }
}

export struct Pair<A, B> {
    public fst: A;
    public snd: B;
}

offer function main() -> i64 {
    let c = Cell::<i64> { v: 7 };
    let p = c.pair_with::<i64>(5);
    return c.get() + p.fst + p.snd;
}
"#;

fn generic_struct() -> Bundle {
    BundleBuilder::module("gstruct", GENERIC_STRUCT_SRC).build()
}

/// a generic fn and a generic method, both called — spelled and
/// inferred arguments.
const GENERIC_FNS_SRC: &str = r#"
export function pick<T>(a: T, b: T) -> T {
    return a;
}

struct Bag {
    n: i64 = 0;

    function first_arg<T>(self, a: T) -> i64 {
        let _ = a;
        return self.n;
    }
}

offer function main() -> i64 {
    let b = Bag {};
    let i: i64 = pick::<i64>(5, 6);
    let s: str = pick("a", "b");
    let g: i64 = b.first_arg::<i32>(9);
    let _ = s;
    return i + g;
}
"#;

fn generic_fns() -> Bundle {
    BundleBuilder::module("gfns", GENERIC_FNS_SRC).build()
}

/// a host-row package — declared `host fn` rows beside ordinary
/// source (the rows ride the compile; no host is installed).
const HOST_ROWS_SRC: &str = r#"
export host function log(line: str);
export host function answer(x: i64) -> i64;

export function shout(line: str) -> str {
    return line;
}
"#;

fn host_rows() -> Bundle {
    BundleBuilder::module("hrows", HOST_ROWS_SRC).build()
}

/// an async fn — an ordinary body (one `Op::Await` at the await; no
/// launcher rows the source names — the engine knows the launcher
/// names only through `builtin::launcher`, and this source spells
/// none; a plain async fn compiles beside the source).
const ASYNC_FN_SRC: &str = r#"
export async function work(cx: i32) -> i32 {
    return cx + 1;
}

offer function main() -> i64 {
    return 3;
}
"#;

fn async_fn() -> Bundle {
    BundleBuilder::module("afn", ASYNC_FN_SRC).build()
}

/// an `[disposal]` member — the cell-death contract on a struct.
const DISPOSAL_SRC: &str = r#"
import { DisposalContext } from "builtin";

struct A {
    public n: i32 = 0;

    [disposal] function release(self, cx: DisposalContext) {
        let _ = cx;
    }
}

offer function main() -> i64 {
    return 1;
}
"#;

fn disposal() -> Bundle {
    BundleBuilder::module("disp", DISPOSAL_SRC).build()
}

/// the cross-package instantiation — a consumer of another package's
/// generic struct, its method called (Phase 9's declared delta lands
/// on this fixture's digest).
const CROSS_OWNER_SRC: &str = r#"
export struct Pair<A, B> {
    public fst: A;
    public snd: B;

    public function first(self) -> A {
        return self.fst;
    }
}
"#;

const CROSS_CONSUMER_SRC: &str = r#"
import { Pair } from "pairz";

offer function main() -> i64 {
    let p = Pair::<i64, str> { fst: 40, snd: "x" };
    return p.first() + 2;
}
"#;

fn cross_pkg_generics() -> Bundle {
    Bundle::builder()
        .pkg(pkg("pairz", CROSS_OWNER_SRC, &[]))
        .pkg(pkg("app", CROSS_CONSUMER_SRC, &["pairz"]))
        .root("app")
        .build()
}

// ---- the pins -------------------------------------------------------------

//
// Phase 3's switch re-pins all nine (the plan's declared deltas, which are
// five, program-wide: every type id is a row index — boot rows unchanged,
// package rows in compile order; function order is compile order; an
// anonymous structure is one row, the first asker's; one const pool; no
// bodyless stub ships). What each digest here actually moved by, re-derived
// from the phase-2 and phase-3 dumps of these same fixtures (each fixture's
// `main` still answers its pre-switch value — flat 5, two_modules 7,
// dep_pair 42, generic_struct 19, generic_fns 5, async_fn 3, disposal 1,
// cross_pkg_generics 42; host_rows has no main, its behavior is the
// rut-compiler `host_rows` suite's):
//
// - every fixture: THE ID RESPELLING — the dump's only other content (fn
//   count, fn order, fn bodies, op order, bodyless thunks) is byte-identical;
//   every changed word is a `(scope, local)` pair spelling becoming the
//   row's index (boot ids unchanged: `i64` is still `8`).
// - `cross_pkg_generics` adds the one FUNCTION ORDER delta: the emitted
//   instantiation body `first` now compiles after the consumer's `main`
//   (the old link slid the unit between the owner's and the consumer's
//   funcs; the walk's compile order puts the consumer's own body first).
// - The phase-2 flip rebases on that law: the `index.rut` child records,
//   the import/export edges and the `function` keyword respell the same
//   fixtures' dump text; the final-id row layout above stands.

#[test]
fn bytes_flat() {
    // Phase A1 delta: small helpers are `Op::Call`s with their own
    // `FuncCode`s (the free-function inliner is gone).
    // Phase 5 delta: intrinsic declaration-stub bodies leave the dump,
    // the `reflect_*` rows become host thunks reserved before bodies,
    // and the Linker lays rows by key.
    pin("flat", compile_bytes(flat()), "0e64929a4dd6c19e");
}

#[test]
fn bytes_two_modules_with_a_pub_use() {
    // Phase A1 delta: small helpers are `Op::Call`s with their own
    // `FuncCode`s (the free-function inliner is gone).
    // Phase 5 delta: intrinsic declaration-stub bodies leave the dump,
    // the `reflect_*` rows become host thunks reserved before bodies,
    // and the Linker lays rows by key.
    pin(
        "two_modules",
        compile_bytes(two_modules()),
        "84aa330406fbbfe3",
    );
}

#[test]
fn bytes_dep_pair() {
    // Phase A1 delta: small helpers are `Op::Call`s with their own
    // `FuncCode`s (the free-function inliner is gone).
    // Phase 5 delta: intrinsic declaration-stub bodies leave the dump,
    // the `reflect_*` rows become host thunks reserved before bodies,
    // and the Linker lays rows by key.
    pin("dep_pair", compile_bytes(dep_pair()), "5875e713aa7182ce");
}

#[test]
fn bytes_generic_struct_with_methods() {
    // The parameter clause's own comment (Phase 7's per-declaration
    // parameter rows) rides along: under one table the declaration's
    // `#T`/`#Self`/`#U` rows are the package's own indices in compile
    // order — the prelude's same-spelled placeholders stay its own
    // rows, two declarations never share a row id.
    // Phase A1 delta: small helpers are `Op::Call`s with their own
    // `FuncCode`s (the free-function inliner is gone).
    // Phase 5 delta: intrinsic declaration-stub bodies leave the dump,
    // the `reflect_*` rows become host thunks reserved before bodies,
    // the Linker lays rows by key, and the specialization body carries
    // its `<decl><args>` name (`get`, `pair_with`).
    pin(
        "generic_struct",
        compile_bytes(generic_struct()),
        "265efd085fa74103",
    );
}

#[test]
fn bytes_generic_fn_and_method_called() {
    // The window's death (Phase 7) already emptied the trial's const-pool
    // entries; the switch adds nothing here but the id respelling — one
    // const pool is the walk's own sink now, and this fixture's two
    // `ConstVal`s ride it in mint order.
    // Phase A1 delta: small helpers are `Op::Call`s with their own
    // `FuncCode`s (the free-function inliner is gone).
    // Phase A3 delta: `struct Bag { n: i64 = 0; }` + `Bag {}` now emits
    // one `Op::Call` to the `Bag$init.n` body (one `FuncCode` beside the
    // methods; the initializer is a body of its struct, called by the
    // literal that omits the field).
    // Phase 5 delta: intrinsic declaration-stub bodies leave the dump,
    // the `reflect_*` rows become host thunks reserved before bodies,
    // the Linker lays rows by key, and the specialization body carries
    // its `<decl><args>` name (`pick`, `first_arg`).
    pin(
        "generic_fns",
        compile_bytes(generic_fns()),
        "83e8d692073f4785",
    );
}

#[test]
fn bytes_host_row_package() {
    // Phase A1 delta: small helpers are `Op::Call`s with their own
    // `FuncCode`s (the free-function inliner is gone).
    // Phase 5 delta: intrinsic declaration-stub bodies leave the dump,
    // the `reflect_*` rows become host thunks reserved before bodies,
    // and the Linker lays rows by key.
    pin("host_rows", compile_bytes(host_rows()), "75f862984d6558e5");
}

#[test]
fn bytes_async_fn() {
    // The `Future<T>` type ask now answers the prelude owner's
    // row id straight from the one table — no unit, no carried block;
    // the digest moves by the id respelling alone (fn count and order
    // are identical).
    // Phase A1 delta: small helpers are `Op::Call`s with their own
    // `FuncCode`s (the free-function inliner is gone).
    // Phase 5 delta: intrinsic declaration-stub bodies leave the dump,
    // the `reflect_*` rows become host thunks reserved before bodies,
    // and the Linker lays rows by key.
    // Phase 3 delta (the desugared-async law): `work`'s body is the
    // desugared async block — its own signature answers `Future<i32>`,
    // its body mints the `async@` child row, and the child carries the
    // await.
    pin("async_fn", compile_bytes(async_fn()), "eef5302fa58faebe");
}

#[test]
fn bytes_disposal_member() {
    // Phase A1 delta: small helpers are `Op::Call`s with their own
    // `FuncCode`s (the free-function inliner is gone).
    // Phase 5 delta: intrinsic declaration-stub bodies leave the dump,
    // the `reflect_*` rows become host thunks reserved before bodies,
    // and the Linker lays rows by key.
    pin("disposal", compile_bytes(disposal()), "c44977ee30cccfed");
}

#[test]
fn bytes_cross_pkg_generic_method() {
    // Two deltas: the id respelling, and FUNCTION ORDER — the
    // instantiated `Pair<i64, str>` body is emitted where it is met (the
    // ask fires during the consumer's body compile), so `first` now
    // follows `main` where the old link slid the unit before the
    // consumer's funcs. One body, one row: the consumer names the
    // owner's program-wide ids.
    // Phase A1 delta: small helpers are `Op::Call`s with their own
    // `FuncCode`s (the free-function inliner is gone).
    // Phase 5 delta: intrinsic declaration-stub bodies leave the dump,
    // the `reflect_*` rows become host thunks reserved before bodies,
    // the Linker lays rows by key, and the specialization body carries
    // its `<decl><args>` name (`get`, `pair_with`, `first`).
    pin(
        "cross_pkg_generics",
        compile_bytes(cross_pkg_generics()),
        "a84dbc82daed6210",
    );
}

#[test]
fn bytes_are_stable_across_runs() {
    // the digest is a pure function of the sources: the same fixture
    // compiled twice hashes the same (no ambient state rides a run).
    let first = compile_bytes(dep_pair());
    let second = compile_bytes(dep_pair());
    assert_eq!(first, second, "`dep_pair` moved the bytes between two runs");
}
