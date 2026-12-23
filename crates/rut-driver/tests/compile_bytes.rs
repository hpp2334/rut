//! The byte baseline (Phase 0, Task B): nine in-file source packages
//! compiled through the run chain, each pinned to one hex digest of
//! its linked `ir_dump`. The plan's judge of "the bytes do not move" —
//! a later phase re-pins a digest only where its text declares the
//! delta and says why. The hash is an in-test FNV-1a 64, not std's
//! hasher: its seed and stride have changed across toolchains, and a
//! digest pinned today must hold tomorrow.
//!
//! The fixtures are the language's ordinary surfaces — a flat package,
//! a module tree with a `pub use`, a dependency pair, generics (struct,
//! fn, method, cross-package), a host-row package, an async fn, and a
//! `[disposal]` member. No fixture contains an exported generic that
//! nothing instantiates: those bodies join the check surface in Phase 7,
//! and their window's death is that phase's declared delta.

use std::collections::BTreeMap;

use rut_ast::Vis;
use rut_compiler::ModuleSource;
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
fn digest_of(compiled: &rut_driver::Compiled) -> String {
    format!("{:016x}", fnv1a64(compiled.ir_dump().as_bytes()))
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
        compiled.graph.diags.is_empty(),
        "fixture failed to compile:\n{}",
        compiled.render_diags()
    );
    assert!(compiled.graph.program.is_some(), "no linked program");
    digest_of(&compiled)
}

fn pin(fixture: &str, got: String, pinned: &str) {
    assert_eq!(
        got, pinned,
        "`{fixture}` moved the bytes — a re-pin is the plan's declared delta only"
    );
}

// ---- the fixtures --------------------------------------------------------

/// A lib pkg over `src` declaring `deps` by head (presence-only rows —
/// the hand world's spelling).
fn pkg(name: &str, src: &str, deps: &[&str]) -> Pkg {
    Pkg::builder(name, src)
        .manifest(Manifest::lib(name, deps))
        .build()
}

/// One child module record, directory form (`<path>/mod.rut`), edge
/// spelled by the caller (`mod` — package-private — or `pub mod`).
fn child(path: &str, vis: Vis, text: &str) -> (String, ModuleSource) {
    (
        path.to_string(),
        ModuleSource {
            path: path.to_string(),
            vis,
            text: text.to_string(),
            file: format!("{path}/mod.rut"),
        },
    )
}

/// flat — one package, one file: a struct, a fn, a call.
const FLAT_SRC: &str = r#"
pub struct Pt {
    pub x: i64;
    pub y: i64;
}

pub fn add(a: i64, b: i64) -> i64 {
    return a + b;
}

offer fn main() -> i64 {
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
mod util;
pub use util::{ Widget };
use util::{ helper };

offer fn main() -> i64 {
    let w = Widget { id: 3 };
    return w.id + helper();
}
"#;

const TREE_UTIL: &str = r#"
pub struct Widget {
    pub id: i64;
}

pub fn helper() -> i64 {
    return 4;
}
"#;

fn two_modules() -> Bundle {
    let root = Pkg::builder("tree", TREE_ROOT)
        .children(BTreeMap::from([child("util", Vis::Self_, TREE_UTIL)]))
        .build();
    Bundle::builder().pkg(root).root("tree").build()
}

/// a dependency pair — the consumer's manifest declares the dep by
/// its path, a qualified `use` reaches the provider's child module
/// (`pub mod` — the visibility gate a qualified crossing asks), and
/// the provider re-exports its own child's type with `pub use`.
const PAIR_LIB_ROOT: &str = r#"
pub mod util;
pub use util::{ Counter };
"#;

const PAIR_LIB_UTIL: &str = r#"
pub struct Counter {
    pub n: i64;
}

pub fn tick(c: Counter) -> i64 {
    return c.n + 1;
}
"#;

const PAIR_APP_SRC: &str = r#"
use lib::{ Counter };
use lib::util::{ tick };

offer fn main() -> i64 {
    let c = Counter { n: 41 };
    return tick(c);
}
"#;

fn dep_pair() -> Bundle {
    let manifest =
        rut_driver::parse_manifest(r#"{"name": "app", "deps": {"lib": {"path": "../lib"}}}"#)
            .expect("the dep manifest parses");
    let lib = Pkg::builder("lib", PAIR_LIB_ROOT)
        .children(BTreeMap::from([child("util", Vis::Pub, PAIR_LIB_UTIL)]))
        .build();
    let app = Pkg::builder("app", PAIR_APP_SRC).manifest(manifest).build();
    Bundle::builder().pkg(lib).pkg(app).root("app").build()
}

/// a generic struct with methods.
const GENERIC_STRUCT_SRC: &str = r#"
pub struct Cell<T> {
    pub v: T;

    fn get(self) -> T {
        return self.v;
    }

    fn pair_with<U>(self, other: U) -> Pair<T, U> {
        return Pair { fst: self.v, snd: other };
    }
}

pub struct Pair<A, B> {
    pub fst: A;
    pub snd: B;
}

offer fn main() -> i64 {
    let c = Cell<i64> { v: 7 };
    let p = c.pair_with<i64>(5);
    return c.get() + p.fst + p.snd;
}
"#;

fn generic_struct() -> Bundle {
    BundleBuilder::module("gstruct", GENERIC_STRUCT_SRC).build()
}

/// a generic fn and a generic method, both called — spelled and
/// inferred arguments.
const GENERIC_FNS_SRC: &str = r#"
pub fn pick<T>(a: T, b: T) -> T {
    return a;
}

struct Bag {
    n: i64 = 0;

    fn first_arg<T>(self, a: T) -> i64 {
        let _ = a;
        return self.n;
    }
}

offer fn main() -> i64 {
    let b = Bag {};
    let i: i64 = pick<i64>(5, 6);
    let s: str = pick("a", "b");
    let g: i64 = b.first_arg<i32>(9);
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
pub host fn log(line: str);
pub host fn answer(x: i64) -> i64;

pub fn shout(line: str) -> str {
    return line;
}
"#;

fn host_rows() -> Bundle {
    BundleBuilder::module("hrows", HOST_ROWS_SRC).build()
}

/// an async fn — the woven body, no launcher (the engine knows none
/// of the launcher names; a plain async fn compiles beside the source).
const ASYNC_FN_SRC: &str = r#"
pub async fn work(cx: i32) -> i32 {
    return cx + 1;
}

offer fn main() -> i64 {
    return 3;
}
"#;

fn async_fn() -> Bundle {
    BundleBuilder::module("afn", ASYNC_FN_SRC).build()
}

/// an `[disposal]` member — the cell-death contract on a struct.
const DISPOSAL_SRC: &str = r#"
use builtin::{ DisposalContext };

struct A {
    pub n: i32 = 0;

    [disposal] fn release(self, cx: DisposalContext) {
        let _ = cx;
    }
}

offer fn main() -> i64 {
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
pub struct Pair<A, B> {
    pub fst: A;
    pub snd: B;

    pub fn first(self) -> A {
        return self.fst;
    }
}
"#;

const CROSS_CONSUMER_SRC: &str = r#"
use pairz::{ Pair };

offer fn main() -> i64 {
    let p = Pair<i64, str> { fst: 40, snd: "x" };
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

#[test]
fn bytes_flat() {
    pin("flat", compile_bytes(flat()), "50d7e08bc80d4815");
}

#[test]
fn bytes_two_modules_with_a_pub_use() {
    pin(
        "two_modules",
        compile_bytes(two_modules()),
        "52671fbfd7ba8786",
    );
}

#[test]
fn bytes_dep_pair() {
    pin("dep_pair", compile_bytes(dep_pair()), "7494176983f6c289");
}

#[test]
fn bytes_generic_struct_with_methods() {
    // Phase 7's parameter clause (Law 5): a generic's parameter rows are
    // per DECLARATION now — the old name-keyed reuse handed `Cell` its
    // `#T`/`#Self`/`#U` rows out of the BUILTIN prelude's own block
    // (same-spelled placeholders of another package's generics —
    // `Weak<T>`'s `#T`, `Future`'s `#Self`). The package declaring a
    // generic whose parameter shares a name with another generic's (the
    // prelude is a mounted package) gains its own rows in its own
    // block — the plan's declared exception, with the prelude as the
    // second declaration.
    pin(
        "generic_struct",
        compile_bytes(generic_struct()),
        "4a970de6c95ae4aa",
    );
}

#[test]
fn bytes_generic_fn_and_method_called() {
    // The window's death: the old template trial compiled the mounted
    // PRELUDE's exported generic decls into the prelude unit's build and
    // truncated funcs/ledgers/requests/diags — never the **const pool**.
    // `ConstVal::TypeId` is minted on a placeholder compile by
    // `__builtin_typeof` (`body/expr.rs`) and a generic host call's type
    // parameter row (`body/call/foreign.rs`), and link merges every
    // `m.consts` wholesale (`link.rs`), so the trial's dead const-pool
    // entries rode the linked program. The check emits nothing, so those
    // entries are gone: this pin equals the base digest with the trial
    // disabled exactly (the parameter clause's own rows for `pick` /
    // `first_arg` do not move this digest).
    pin(
        "generic_fns",
        compile_bytes(generic_fns()),
        "378f3cd016887eec",
    );
}

#[test]
fn bytes_host_row_package() {
    pin("host_rows", compile_bytes(host_rows()), "83d2a81862ad9c21");
}

#[test]
fn bytes_async_fn() {
    // Phase 9's declared delta: the async weave's `Future<T>` asks the
    // prelude's owner for its instantiation, so the prelude's emitted
    // unit joins the link beside its owner and the `Future` row and its
    // body leave the consumer's program for that unit.
    pin("async_fn", compile_bytes(async_fn()), "747eb7dc143dbd8b");
}

#[test]
fn bytes_disposal_member() {
    pin("disposal", compile_bytes(disposal()), "f4966c71ff05bb01");
}

#[test]
fn bytes_cross_pkg_generic_method() {
    // Phase 9's declared delta: the instantiated `Pair<i64, str>` body
    // is emitted where it is met, in a unit beside its owner, and the
    // consumer's call names the unit's row and body — no copy in the
    // consumer's own block.
    pin(
        "cross_pkg_generics",
        compile_bytes(cross_pkg_generics()),
        "b3e4e8703fa7f9e7",
    );
}
