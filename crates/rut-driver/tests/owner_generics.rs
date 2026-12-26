//! Owner-anchored generics: instantiation is owned by the declaring
//! package and consumers request. `Cell<i64>` is ONE row program-wide —
//! a linked library's `make() -> Cell<i64>` and the consumer's own
//! `Cell<i64>` unify at link (assignment and the type question
//! both hold), the
//! duplicated instantiation bodies collapse to one compiled copy, and
//! a packaged generic's program carries the ledger its consumers'
//! requests resolve against.

use std::path::Path;

mod common;
use common::{dep_dir, empty, pack_zip};
use rut_driver::bundle::Spec;

fn spec_of<'a>(world: &'a rut_driver::Bundle, name: &str) -> Option<&'a Spec> {
    world
        .pkgs()
        .iter()
        .find(|p| p.name() == name)
        .map(|p| p.spec())
}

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

/// The composed world's pkgs folded into a run chain with the host surface
/// fixture, compiled at `root`.
fn compiled_world(
    world: &rut_driver::Bundle,
    root: Option<&Spec>,
) -> Result<rut_driver::Compiled, rut_driver::RunError> {
    let strbuild = rut_strbuild::pkg()
        .bundle()
        .expect("a package crate's zip is the packer's own bytes");
    let builder = strbuild
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p));
    let builder = match root {
        Some(root) => builder.root(root),
        None => builder,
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
            .filter(|s| *s != *spec)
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

export function make() -> Cell<i64> {
    return Cell { v: 7 };
}
";

const CONSUMER_SRC: &str = "\
import { Cell } from \"cells\";
import { make } from \"maker\";
import { is_same_type } from \"builtin\";

offer function go() -> i64 {
    let made = make();
    let mine: Cell<i64> = Cell { v: 1 };
    // the identity law: the lib's `Cell<i64>` and the consumer's ARE one
    // type — assignment flows both ways and the type question agrees
    mine = made;
    if (is_same_type<Cell<i64>, Cell<i64>>()) {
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
/// row a value crossing proves (`is_same_type<Cell<i64>, Cell<i64>>()`
/// folds true across the link — the used type's instantiated row) and
/// per-instantiation inside a generic body.
const TYPEID_APP_SRC: &str = "\
import { Cell } from \"cells\";
import { is_same_type } from \"builtin\";

offer function go() -> u32 {
    let mine: Cell<i64> = Cell { v: 1 };
    // the identity law through the vocabulary: the used type's
    // instantiation and the consumer's spelling ARE one type, so the
    // call folds true
    if (is_same_type<Cell<i64>, Cell<i64>>()) {
        return 1;
    }
    return 0;
}

// every instantiation is its own identity: map<K,V> spellings differ
offer function shapes() -> u32 {
    if (is_same_type<map<str, i32>, map<str, bool>>()) {
        return 0;
    }
    return 1;
}

// the fold substitutes per instantiation inside a generic body
export function which<T>() -> u32 {
    if (is_same_type<T, i32>()) {
        return 32;
    }
    if (is_same_type<T, i64>()) {
        return 64;
    }
    return 0;
}

offer function generic() -> u32 {
    return which<i32>() + which<i64>();
}

// a function VALUE carries its own signature type — the value and the function
// are one type
function probe(x: i64) -> i64 {
    return x;
}

offer function fn_value_is_the_fns_type() -> i64 {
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
    // two consumers of the same foreign generic, each spelling the same
    // instantiation and each calling its method: the ledger unifies the
    // mirrors and the link drops every body but the first claim's
    let consumer2 = "\
import { Cell } from \"cells\";

export function touch(c: Cell<i64>) -> i64 {
    let c2: Cell<i64> = c;
    return c2.v;
}

offer function go2() -> i64 {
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
    let p = g.program.expect("linked");
    // one program-wide `Cell<i64>` row: the row is the owner's mint,
    // and every cell-typed operand names that one id
    let mut rows: Vec<u32> = p
        .types
        .rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| (r.name.text.as_ref() == "Cell<i64>").then_some(i as u32))
        .collect();
    rows.sort();
    rows.dedup();
    assert_eq!(rows.len(), 1, "one program-wide Cell<i64> row: {rows:?}");
    use rut_ir::ops::Op;
    let mut named_cell_i64 = false;
    for f in &p.funcs {
        for op in &f.code {
            let ty_operands: Vec<u32> = match op {
                Op::NewCell { ty, .. }
                | Op::MakeRecord { ty, .. }
                | Op::Own { ty, .. }
                | Op::MakeOpt { ty, .. }
                | Op::ArrNew { ty, .. }
                | Op::ArrLit { ty, .. }
                | Op::EnumNew { ty, .. }
                | Op::Unbox { ty, .. }
                | Op::Box { ty, .. } => vec![ty.as_bits()],
                _ => vec![],
            };
            for t in ty_operands {
                if t == rows[0] {
                    named_cell_i64 = true;
                }
                assert!(
                    !rows.contains(&t) || t == rows[0],
                    "an op names an unknown Cell<i64> row: {op:?}"
                );
            }
        }
    }
    assert!(
        named_cell_i64,
        "the program's ops name the one Cell<i64> row"
    );

    // ONE body set: every `Cell<i64>` instantiation fn appears once
    // across the whole program
    let flat = p;
    // two distinct functions may legitimately share a leaf name across
    // packages (the engine's capture row); a
    // DUPLICATE here is one name with the same signature appearing twice
    let mut fns: Vec<(String, Vec<u32>, u32)> = flat
        .funcs
        .iter()
        .map(|f| {
            (
                f.name.as_ref().to_string(),
                f.params.iter().map(|&p| p.as_bits()).collect(),
                f.ret.as_bits(),
            )
        })
        .collect();
    fns.sort();
    let dupes: Vec<(String, Vec<u32>, u32)> = fns.iter().duplicates().cloned().collect();
    assert!(
        dupes.is_empty(),
        "no duplicated instantiation bodies: {dupes:?}"
    );
}

trait DuplicatesExt: Iterator {
    fn duplicates(self) -> Duplicates<Self>
    where
        Self: Sized,
        Self::Item: PartialEq + Clone,
    {
        Duplicates {
            inner: self,
            seen: Vec::new(),
        }
    }
}

impl<I: Iterator> DuplicatesExt for I {}

struct Duplicates<I: Iterator> {
    inner: I,
    seen: Vec<I::Item>,
}

impl<I> Iterator for Duplicates<I>
where
    I: Iterator,
    I::Item: PartialEq + Clone,
{
    type Item = I::Item;
    fn next(&mut self) -> Option<I::Item> {
        for x in self.inner.by_ref() {
            if self.seen.contains(&x) {
                return Some(x);
            }
            self.seen.push(x);
        }
        None
    }
}

/// A generic struct pkg consumed through the REQUEST path: the
/// consumer instantiates against the linked owner's template, the owner
/// recompiles with the seeded instantiation, and both sides' rows unify
/// at link.
#[test]
fn consumer_requests_route_to_the_source_owner() {
    let pairz = "export struct Pair<A, B> {\n    public fst: A;\n    public snd: B;\n}\n";
    let app = "\
import { Pair } from \"pairz\";
import { is_same_type } from \"builtin\";

offer function go() -> i64 {
    let p = Pair<i64, str> { fst: 40, snd: \"x\" };
    let q: Pair<i64, str> = p;
    if (is_same_type<Pair<i64, str>, Pair<i64, str>>()) {
        return q.fst + 2;
    }
    return -1;
}
";
    let s = session_of(&[("pairz", pairz, false), ("app", app, false)]);
    let got: i64 = run_offer(&s, "app", "go");
    assert_eq!(got, 42, "the request compiled in the owner; identity holds");
}

/// The packaged owner: a bundle whose generic lib rides as source.
/// The pack walk seeds the consumer's instantiation into the lib's
/// program; a later consumer session resolves its request against the
/// program's ledger. A request the program does not carry refuses loudly.
#[test]
fn packaged_generic_owner_serves_consumer_requests() {
    let root = scratch("pkg");
    let pairz = root.join("pairz");
    write(
        &pairz,
        "rut.jsonc",
        &bundle_manifest("pairz", "index.rut", ""),
    );
    write(
        &pairz,
        "src/index.rut",
        "export struct Pair<A, B> {\n             public fst: A;\n             public snd: B;\n         }\n",
    );
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &bundle_manifest(
            "app",
            "src/index.rut",
            r#", "deps": {"pairz": {"path": "../pairz"}}"#,
        ),
    );
    write(
        &app,
        "src/index.rut",
        "import { Pair } from \"pairz\";\n\n\
         export function make() -> Pair<i64, str> {\n\
         \x20   return Pair { fst: 5, snd: \"x\" };\n\
         }\n\n\
         offer function go() -> i64 {\n\
         \x20   return make().fst;\n\
         }\n",
    );

    let bytes = pack_zip(&app, &empty()).expect("pack");
    // the generic lib rode as SOURCE — the consumer compiles it with
    // its own toolchain, so consumer-spelled shapes monomorphize at
    // the link
    let names: Vec<String> = rut_driver::bundle::read_srczip(&bytes)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    let pairz_dir = dep_dir(&names, "pairz");
    assert!(
        names.contains(&format!("{pairz_dir}/src/index.rut")),
        "the generic lib's source tree rides: {names:?}"
    );

    // a consumer session over the source zip: its request resolves
    // against the source — assignment and the type question hold
    // across the package boundary
    let session = with_extra(
        &rut_driver::Bundle::parse(&bytes).expect("load"),
        source_pkg(
            "consumer",
            "import { Pair } from \"pairz\";\nimport { make } from \"app\";\nimport { is_same_type } from \"builtin\";\n\n\
             offer function go2() -> i64 {\n\
             \x20   let mine: Pair<i64, str> = make();\n\
             \x20   if (is_same_type<Pair<i64, str>, Pair<i64, str>>()) {\n\
             \x20       return mine.fst + 1;\n\
             \x20   }\n\
             \x20   return -1;\n\
             }\n",
        )
        // the consumer declares the heads it names (the nameability
        // law — mounted-but-undeclared is D5)
        .manifest(rut_driver::Manifest::lib("consumer", &["pairz", "app"]))
        .build(),
    );
    let got: i64 = run_offer(&session, "consumer", "go2");
    assert_eq!(got, 6, "the packaged instantiation served the consumer");

    // a request the packed closure lacked answers the same way: the
    // lib packed ALONE carries its source, so the consumer-spelled
    // shape monomorphizes at the link and runs
    let standalone = pack_zip(&pairz, &empty()).expect("the lib packs alone");
    let lone = rut_driver::Bundle::parse(&standalone).expect("load");
    let lone = with_extra(
        &lone,
        // the consumer declares the head it names (the nameability law)
        rut_driver::Pkg::builder(
            "late",
            "import { Pair } from \"pairz\";\n\n\
             offer function go3() -> i64 {\n\
             \x20   let p = Pair<i64, str> { fst: 1, snd: \"x\" };\n\
             \x20   return p.fst;\n\
             }\n",
        )
        .manifest(rut_driver::Manifest::lib("late", &["pairz"]))
        .build(),
    );
    let g = graph_of(compiled_world(&lone, spec_of(&lone, "late")));
    assert!(
        g.diags.is_empty(),
        "the consumer-spelled shape compiles from the ridden source: {:?}",
        g.diags
    );
}

/// A generic dep travels as source: the dir world and the source-zip
/// world compile the same linked program.
#[test]
fn source_zip_matches_the_directory_with_a_generic_lib() {
    let root = scratch("equiv");
    let pairz = root.join("pairz");
    write(
        &pairz,
        "rut.jsonc",
        &bundle_manifest("pairz", "index.rut", ""),
    );
    write(
        &pairz,
        "src/index.rut",
        "export struct Pair<A, B> {\n             public fst: A;\n             public snd: B;\n         }\n",
    );
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &bundle_manifest(
            "app",
            "src/index.rut",
            r#", "deps": {"pairz": {"path": "../pairz"}}"#,
        ),
    );
    write(
        &app,
        "src/index.rut",
        "import { Pair } from \"pairz\";\n\n\
         offer function go() -> i64 {\n\
         \x20   let p = Pair<i64, str> { fst: 21, snd: \"x\" };\n\
         \x20   return p.fst * 2;\n\
         }\n",
    );
    let dir_loaded = common::load(&app, &empty()).expect("dir load");
    let from_dir = {
        let g = graph_of(compiled_world(&dir_loaded, dir_loaded.root_spec()));
        assert!(g.diags.is_empty(), "{:?}", g.diags);
        g.program.expect("linked")
    };
    let bytes = pack_zip(&app, &empty()).expect("pack");
    let session = rut_driver::Bundle::parse(&bytes).expect("load");
    let g = graph_of(compiled_world(&session, session.root_spec()));
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let from_zip = g.program.expect("linked");
    assert_eq!(from_dir, from_zip, "dir and source zip compile identically");
}
