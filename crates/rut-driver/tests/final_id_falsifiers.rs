//! The final-id law's falsifiers (Phase 0, Task A): the three programs
//! the plan fixed as the judge of every later phase. Each passes
//! against TODAY'S compiler and must pass UNCHANGED after Phase 3 —
//! a shared sink keyed by a spelling, a check whose rows survive its
//! rollback, or a duplicated instantiation body fails one of these
//! loudly. The helpers follow `cross_traits.rs` (`linked`,
//! `run_main`), except each module spells its own deps: the first
//! falsifier's `lib` must arrive at `app` THROUGH `mid` — the
//! transitive crossing is the scenario.

mod common;

/// Compile a world of `(name, src, deps)` rooted at the last module
/// and hand the linked program back — a diagnostic fails HERE.
fn linked(modules: &[(&str, &str, &[&str])]) -> rut_driver::Compiled {
    let mut program = rut_driver::Bundle::builder();
    for (spec, src, deps) in modules {
        program = program.pkg(
            rut_driver::Pkg::builder(spec, src)
                .manifest(rut_driver::Manifest::lib(spec, deps))
                .build(),
        );
    }
    let (root, _, _) = modules.last().expect("root module");
    let program = program.root(root);
    let compiled = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("the world links");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    compiled
}

/// Compile a graph's linked program down to a runnable VM and answer
/// `main`'s return.
fn run_main(p: rut_ir::program::Program) -> i64 {
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(p))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call("main", ()).expect("main runs")
}

// ---- falsifier 1: same names, two packages, own bodies -------------------

/// `lib` declares the spellings `tag`, `pick` and `Cart`.
const LIB: &str = "\
export function tag() -> i64 {
    return 1;
}

export function pick<T>(a: T, b: T) -> T {
    return a;
}

export struct Cart {
    public n: i64;

    public function get(self) -> i64 {
        return self.n + 10;
    }
}
";

/// `mid` reaches `lib`'s names and re-exports them under its own.
const MID: &str = "\
import { tag, pick, Cart } from \"lib\";

export function lib_tag() -> i64 {
    return tag();
}

export function lib_pick(a: i64, b: i64) -> i64 {
    let r: i64 = pick<i64>(a, b);
    return r;
}

export function lib_cart(n: i64) -> i64 {
    let c = Cart { n: n };
    return c.get();
}
";

/// `app` declares its OWN `tag`, `pick` and `Cart` — it never `use`s a
/// name it also declares (the one-name law) — and reaches `lib`'s
/// twins only through `mid`.
const APP: &str = "\
import { lib_tag, lib_pick, lib_cart } from \"mid\";

function tag() -> i64 {
    return 2;
}

function pick<T>(a: T, b: T) -> T {
    return b;
}

struct Cart {
    public n: i64;

    function get(self) -> i64 {
        return self.n + 20;
    }
}

offer function main() -> i64 {
    let own = Cart { n: 5 };
    let mine: i64 = pick<i64>(1, 2);
    return tag() + lib_tag() + own.get() + lib_cart(3) + mine + lib_pick(1, 2);
}
";

#[test]
fn same_named_declarations_in_two_packages_keep_their_own_bodies() {
    // 44 = 2 + 1 + 25 + 13 + 2 + 1: app's own tag (2), lib's through
    // mid (1), app's own Cart::get over 5 (25), lib's over 3 (13),
    // app's own pick returning b (2), lib's returning a (1). A shared
    // sink keyed by a spelling hands `app` the body of `lib::tag`
    // (then 43), of `lib::Cart::get` (then 34) or of `lib::pick`
    // (then 43) — only each declaration's own body answers 44.
    let compiled = linked(&[
        ("lib", LIB, &[]),
        ("mid", MID, &["lib"]),
        ("app", APP, &["mid"]),
    ]);
    let got = run_main(compiled.graph.program.expect("linked program"));
    assert_eq!(got, 44, "each package keeps its own body");
}

// ---- falsifier 2: the check's rows die with its rollback ------------------

/// `util` owns the generic struct the checked bodies instantiate.
const UTIL: &str = "\
export struct Holder<T> {
    public item: T;
}
";

/// `lib` exports two generics whose bodies meet the FOREIGN
/// `Holder<T>` under a placeholder argument.
const WRAP_LIB: &str = "\
import { Holder } from \"util\";

export function wrap_a<T>(v: T) -> Holder<T> {
    return Holder { item: v };
}

export function wrap_b<T>(v: T) -> Holder<T> {
    return Holder { item: v };
}
";

/// `app` instantiates both for real.
const WRAP_APP: &str = "\
import { wrap_a, wrap_b } from \"lib\";
import { Holder } from \"util\";

offer function main() -> i64 {
    let a = wrap_a<i64>(5);
    let b = wrap_b<i64>(6);
    return a.item + b.item;
}
";

#[test]
fn a_checked_generic_body_leaves_nothing_in_the_program() {
    // the generic CHECK compiles `wrap_a`/`wrap_b` under placeholder
    // arguments (a foreign generic instantiated at `Holder<#T>`); the
    // rows it mints must die with its rollback — a survivor poisons
    // the real instantiations. `linked` asserts the compile is clean;
    // the run asserts the real bodies answer.
    let compiled = linked(&[
        ("util", UTIL, &[]),
        ("lib", WRAP_LIB, &["util"]),
        ("app", WRAP_APP, &["lib", "util"]),
    ]);
    let got = run_main(compiled.graph.program.expect("linked program"));
    assert_eq!(got, 11, "wrap_a<i64>(5).item + wrap_b<i64>(6).item");
}

// ---- falsifier 3: one body per instantiation, program-wide ----------------

/// the owner: `Pair` and its own `Pair<i64, str>::first` call.
const PAIRZ: &str = "\
export struct Pair<A, B> {
    public fst: A;
    public snd: B;

    public function first(self) -> A {
        return self.fst;
    }
}

export function own_first() -> i64 {
    let p = Pair<i64, str> { fst: 40, snd: \"x\" };
    return p.first();
}
";

/// the consumer: the same instantiation spelled in another package.
const PAIR_APP: &str = "\
import { Pair } from \"pairz\";

offer function main() -> i64 {
    let p = Pair<i64, str> { fst: 40, snd: \"x\" };
    return p.first() + 2;
}
";

#[test]
fn one_body_per_instantiation_program_wide_is_kept() {
    // the owner's own `Pair<i64, str>::first` call and a consumer's:
    // exactly one body ships for the instantiation, and it carries ops
    // — the scenario of
    // `owner_generics.rs::one_instantiation_row_and_one_body_set_program_wide`,
    // read through the program's funcs instead of the ledger. The
    // assertion counts the name a shipped body carries — its
    // declaration's own spelling (`body/compile.rs:478`; `place`
    // replaces the whole function, `build.rs:207-208`) — not the
    // `Pair$first` reservation label (`mono::inst_name`), which is the
    // ledger's rendering and dies with the ledger in Phase 3.
    let compiled = linked(&[("pairz", PAIRZ, &[]), ("app", PAIR_APP, &["pairz"])]);
    let p = compiled.graph.program.expect("linked program");
    let fid = common::fn_named(&p, "first").expect("the Pair<i64, str>::first body ships");
    assert!(
        !p.funcs[fid as usize].code.is_empty(),
        "the kept body carries ops"
    );
    let named = p
        .funcs
        .iter()
        .filter(|f| f.name.as_ref() == "first")
        .count();
    assert_eq!(named, 1, "one body per instantiation, program-wide");
}
