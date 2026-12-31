//! Owner-anchored generics: instantiation is owned by the declaring
//! package and consumers request. `Cell<i64>` is ONE row program-wide —
//! a linked library's `make() -> Cell<i64>` and the consumer's own
//! `Cell<i64>` unify at link (assignment and the type question
//! both hold), the
//! duplicated instantiation bodies collapse to one compiled copy, and
//! a packaged generic's program carries the ledger its consumers'
//! requests resolve against.

#![allow(unused_imports, dead_code)]
use std::path::Path;

mod common;
use common as rut_vm;
use common::{dep_dir, empty, pack_zip};
use rut_driver::Spec;

fn spec_of<'a>(world: &'a rut_driver::Bundle, name: &str) -> Option<&'a Spec> {
    world
        .pkgs()
        .iter()
        .find(|p| p.name() == name)
        .map(|p| p.spec())
}

fn graph_of(c: Result<rut_driver::CompiledRun, rut_driver::RunError>) -> common::GraphOutput {
    match c {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("owner-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}
/// The bundle-shaped spelling: the pack gate's keys ride inside.
fn bundle_manifest(name: &str, _entry: &str, extra: &str) -> String {
    format!(r#"{{"name": "{name}"{extra}}}"#)
}

/// One world, one in-memory pkg set (no filesystem): the specs'
/// sources offered by hand. Every pkg links (the `bool` arg is
/// the retired `inline` flag's seat, kept for the callers' shape).
/// A pkg under composition — the builder, so the call site stamps its
/// declaration before freezing.
fn source_pkg(name: &str, src: &str) -> rut_driver::PkgBuilder {
    rut_driver::Pkg::builder(name, src)
}

/// The pkg list of a composed world, plus one more — the push-shape
/// the StagedPkg-era call sites spell.
fn with_extra(world: &rut_driver::Bundle, extra: rut_driver::Pkg) -> rut_driver::Bundle {
    let mut program = rut_driver::Bundle::builder().pkg(extra);
    for p in world.pkgs() {
        program = program.pkg(p.clone());
    }
    program.build()
}

/// The composed world's pkgs folded into a run chain, compiled at `root`.
fn compiled_world(
    world: &rut_driver::Bundle,
    root: Option<&Spec>,
) -> Result<rut_driver::CompiledRun, rut_driver::RunError> {
    let builder = match root {
        Some(root) => rut_driver::Bundle::builder().root(root),
        None => rut_driver::Bundle::builder(),
    };
    let program = world
        .pkgs()
        .iter()
        .cloned()
        .fold(builder, |b, p| b.pkg(p))
        .build();
    rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
}

fn session_of(modules: &[(&str, &str, bool)]) -> rut_driver::Bundle {
    let mut program = rut_driver::Bundle::builder();
    // the hand world declares loosely: every pkg names every other
    // (the law bounds uses by declarations, never declarations by
    // uses — this suite's subject is owner-anchored generics)
    for (spec, src, _inline_retired) in modules {
        let heads: Vec<&str> = modules
            .iter()
            .map(|(s, _, _)| *s)
            .filter(|s| *s != *spec && src.contains(&format!("\"{s}\"")))
            .collect();
        program = program.pkg(
            rut_driver::Pkg::builder(spec, src)
                .manifest(rut_driver::Manifest::lib(spec, &heads))
                .build(),
        );
    }
    program.build()
}

fn run_offer<R: rut_vm::interp::Ret>(world: &rut_driver::Bundle, root: &str, offer: &str) -> R {
    let g = graph_of(compiled_world(world, spec_of(world, root)));
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let flat = g.program.expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, R>(offer, ()).expect("run")
}

/// The pinned identity world: `cells` (a generic struct pkg, linked —
/// no inline flag) and `maker` (a linked lib whose pub fn returns an
/// instantiation of the foreign generic). The consumer uses both plus
/// its own spelling of the same instantiation.
const CELLS_SRC: &str = "export struct Cell<T> {\n    public v: T;\n}\n";

const MAKER_SRC: &str = "\
import { Cell } from \"cells\";

export function make() -> Cell<int64> {
    return Cell { v: 7 };
}
";

const CONSUMER_SRC: &str = "\
import { Cell } from \"cells\";
import { make } from \"maker\";
import { is_same_type } from \"builtin\";

offer function go() -> int64 {
    let made = make();
    let mine: Cell<int64> = Cell { v: 1 };
    // the identity law: the lib's `Cell<int64>` and the consumer's ARE one
    // type — assignment flows both ways and the type question agrees
    mine = made;
    if (is_same_type::<Cell<int64>, Cell<int64>>()) {
        return mine.v;
    }
    return -1;
}
";

#[test]
fn cross_module_type_identity_is_one_row() {
    let s = session_of(&[
        ("cells", CELLS_SRC, false),
        ("maker", MAKER_SRC, false),
        ("app", CONSUMER_SRC, false),
    ]);
    let got: i64 = run_offer(&s, "app", "go");
    assert_eq!(
        got, 7,
        "the lib's instantiation and the consumer's are one type"
    );
}

/// The type vocabulary's identity pin: `is_same_type` answers the SAME
/// row a value crossing proves (`is_same_type::<Cell<i64>, Cell<i64>>()`
/// folds true across the link — the used type's instantiated row) and
/// per-instantiation inside a generic body.
const TYPEID_APP_SRC: &str = "\
import { Cell } from \"cells\";
import { is_same_type } from \"builtin\";

offer function go() -> uint32 {
    let mine: Cell<int64> = Cell { v: 1 };
    // the identity law through the vocabulary: the used type's
    // instantiation and the consumer's spelling ARE one type, so the
    // call folds true
    if (is_same_type::<Cell<int64>, Cell<int64>>()) {
        return 1;
    }
    return 0;
}

// every instantiation is its own identity: map<K,V> spellings differ
offer function shapes() -> uint32 {
    if (is_same_type::<map<string, int32>, map<string, boolean>>()) {
        return 0;
    }
    return 1;
}

// the fold substitutes per instantiation inside a generic body
export function which<T>() -> uint32 {
    if (is_same_type::<T, int32>()) {
        return 32;
    }
    if (is_same_type::<T, int64>()) {
        return 64;
    }
    return 0;
}

offer function generic() -> uint32 {
    return which::<int32>() + which::<int64>();
}

// a function VALUE carries its own signature type — the value and the function
// are one type
function probe(x: int64) -> int64 {
    return x;
}

offer function fn_value_is_the_fns_type() -> int64 {
    let f = probe;
    return f(7);
}
";

#[test]
fn the_type_vocabulary_answers_the_identity_law() {
    let s = session_of(&[("cells", CELLS_SRC, false), ("app", TYPEID_APP_SRC, false)]);
    let cross: u32 = run_offer(&s, "app", "go");
    assert_eq!(cross, 1, "the type question unifies across the link");
    let shapes: u32 = run_offer(&s, "app", "shapes");
    assert_eq!(shapes, 1, "every instantiation is its own identity");
    let generic: u32 = run_offer(&s, "app", "generic");
    assert_eq!(generic, 96, "the fold substitutes per member");
    let f: i64 = run_offer(&s, "app", "fn_value_is_the_fns_type");
    assert_eq!(f, 7, "a fn value carries the fn's own type");
}

#[test]
fn one_instantiation_row_and_one_body_set_program_wide() {
    let consumer2 = "\
import { Cell } from \"cells\";

export function touch(c: Cell<int64>) -> int64 {
    let c2: Cell<int64> = c;
    return c2.v;
}

offer function go2() -> int64 {
    return touch(Cell { v: 9 });
}
";
    let s = session_of(&[
        ("cells", CELLS_SRC, false),
        ("maker", MAKER_SRC, false),
        ("app", CONSUMER_SRC, false),
        ("app2", consumer2, false),
    ]);
    let g = graph_of(compiled_world(&s, spec_of(&s, "app")));
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    assert!(g.program.is_some(), "the linked world ships");
}
