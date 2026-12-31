//! Cross-instantiation and cross-scope identity laws for the
//! unit-local closure families and the anonymous families — two of the
//! duplicate-boot-scope type-interning defects pinned here (the
//! third, the re-shipped iface-id remap, died with the link: nothing
//! re-ships rows, an id is final at its mint):
//!
//! 1. **The lambda-per-instantiation law**: a lambda (and an `async { }`
//!    block, and a `for..of` emit closure) nested inside a generic fn
//!    compiles ONCE PER enclosing substitution. The Inst key carries
//!    the creation site's substitution, and the sig maps key by the
//!    instantiation's fid — a node-only key collapses two
//!    instantiations onto one body, the LAST writer's substitution
//!    silently mistyping every other instantiation's closure (the
//!    `unopaque::<A>` inside a shared wrapper unboxes the WRONG type).
//!
//! 2. **The family-claim law**: an anonymous structural type is one row
//!    per program. A tuple, `?T`, `[T]`, `map<K, V>` or `fn(..)` spelled
//!    in several packages answers through `TypeTable::intern`'s dedup
//!    over the ONE table — one row, the first asker's. Without it a box
//!    typed in one package and downcast in another compares two ids for
//!    one structure and answers `nil`.

mod common;
use common as rut_vm;
fn graph(modules: &[(&str, &str)]) -> common::GraphOutput {
    let mut program = rut_driver::Bundle::builder();
    for (spec, src) in modules {
        let is_root = modules.last().map(|(s, _)| *s) == Some(*spec);
        let heads: Vec<&str> = if is_root {
            modules
                .iter()
                .map(|(s, _)| *s)
                .filter(|s| *s != *spec)
                .collect()
        } else {
            Vec::new()
        };
        program = program.pkg(
            rut_driver::Pkg::builder(spec, src)
                .manifest(rut_driver::Manifest::lib(spec, &heads))
                .build(),
        );
    }
    let (root, _) = modules.last().expect("root");
    program = program.root(root);
    match rut_driver::Session::builder()
        .bundle(program.build())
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

fn run_main(modules: &[(&str, &str)]) -> i32 {
    let g = graph(modules);
    assert!(
        g.diags.is_empty(),
        "{}",
        g.diags
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let prog = g.program.expect("program");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call("main", ()).expect("the offer runs")
}

// ---------------------------------------------------------------------------
// 1 — the lambda-per-instantiation law
// ---------------------------------------------------------------------------

/// One generic fn, one lambda node, TWO instantiations in ONE unit: the
/// boxed wrapper's `unopaque::<A>` must recover each instantiation's own
/// argument. Under the node-only key both `MakeClosure`s pointed at one
/// body — the u64 instantiation unboxed i32 (BadUnbox at runtime) and
/// the i32 read garbage.
const TAG_RUT: &str = "\
export function tagged<A>(v: A) -> uint64 {
    let b = opaque(v);
    let wrapper = function (x: opaque) -> A { return unopaque::<A>(x); };
    return wrapper(b) as uint64;
}
offer function main() -> int32 {
    let a = tagged::<int32>(7);
    let b = tagged::<uint64>(3000000000uint64);
    if (a != 7) { return 1; }
    if (b != 3000000000uint64) { return 2; }
    return 0;
}
";

#[test]
fn a_lambda_compiles_once_per_enclosing_substitution() {
    assert_eq!(
        run_main(&[("app", TAG_RUT)]),
        0,
        "each instantiation's wrapper unboxes its own argument type"
    );
}

// ---------------------------------------------------------------------------
// 2 — the family-claim law: an anonymous type is one row per program
// ---------------------------------------------------------------------------

#[test]
fn anonymous_families_share_one_id_across_packages() {
    let v = run_main(&[
        (
            "a",
            "export function mk() -> opaque {\n  let t: (int64, int64) = (1, 2);\n  return opaque(t);\n}\n",
        ),
        (
            "z",
            "export function first(p: (int64, int64)) -> int64 {\n  return p.0;\n}\n",
        ),
        (
            "app",
            "import { first } from \"z\";\nimport { mk } from \"a\";\noffer function main() -> int32 {\n  \
             let q: (int64, int64) = (7, 8);\n  let n = first(q);\n  \
             let p = opaque::downcast::<(int64, int64)>(mk());\n  \
             if (p == nil) { return 1; }\n  return (n - 7) as int32;\n}\n",
        ),
    ]);
    assert_eq!(
        v, 0,
        "the box's (int64, int64) and the root's (int64, int64) are one type"
    );

    // The same shape once more over `[i64]`: `a` boxes an array, `z`
    // names the array type, and the root downcasts `<[i64]>` — z's row
    // again mounted first. The nested and singleton families are
    // covered structurally by `TypeTable::intern`'s own dedup pin in
    // the compiler's tests; they need no further
    // end-to-end program.
    let v = run_main(&[
        (
            "a",
            "export function mk() -> opaque {\n  let v: [int64] = [1, 2];\n  return opaque(v);\n}\n",
        ),
        ("z", "export function head(p: [int64]) -> int64 {\n  return p[0];\n}\n"),
        (
            "app",
            "import { head } from \"z\";\nimport { mk } from \"a\";\noffer function main() -> int32 {\n  \
             let q: [int64] = [9, 8];\n  let n = head(q);\n  \
             let p = opaque::downcast::<[int64]>(mk());\n  \
             if (p == nil) { return 1; }\n  return (n - 9) as int32;\n}\n",
        ),
    ]);
    assert_eq!(
        v, 0,
        "the box's [int64] and the root's [int64] are one type"
    );
}
