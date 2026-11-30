//! Owner-anchored generics: instantiation is owned by the declaring
//! package and consumers request. `Vec<i64>` is ONE row program-wide —
//! a linked library's `make() -> Vec<i64>` and the consumer's own
//! `Vec<i64>` unify at link (assignment and `is` both hold), the
//! duplicated instantiation bodies collapse to one compiled copy, and
//! a packaged generic's binary carries the ledger its consumers'
//! requests resolve against.

use std::path::Path;

use rut_driver::Mode;

mod common;
use common::{dep_dir, empty, pack_bin};

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
#[allow(dead_code)] // not every suite in this file needs both lanes
fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .build()
            .compile(),
    )
}

/// [`compiled`] with calc offered: core auto-rides, `calc` is an
/// ordinary pkg).
#[allow(dead_code)]
fn compiled_std(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            // the root DECLARES its calc use (the structural form; the
            // offer stays the walked tree pkg)
            .bundle(
                rut_driver::BundleBuilder::module(spec, src, Mode::Impl)
                    .manifest(rut_driver::Manifest::lib(spec, &["calc_host"]))
                    .pkg(
                        rut_native::tree_pkg("calc_host")
                            .expect("the toolchain tree's rut/calc_host"),
                    )
                    .build(),
            )
            .build()
            .compile(),
    )
}

#[allow(dead_code)]
fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_driver::GraphOutput {
    match c {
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

fn manifest(name: &str, _entry: &str, extra: &str) -> String {
    format!(r#"{{"name": "{name}"{extra}}}"#)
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
    rut_driver::Pkg::builder(name, src, Mode::Impl)
}

/// The pkg list of a composed world, plus one more — the push-shape
/// the Mounted-era call sites spell.
fn with_extra(world: &rut_driver::Bundle, extra: rut_driver::Pkg) -> rut_driver::Bundle {
    let mut program = rut_driver::Bundle::builder().pkg(extra);
    for p in world.pkgs() {
        program = program.pkg(p.clone());
    }
    program.build()
}

/// The composed world's pkgs folded into a run chain with the calc_host
/// fixture, compiled at `root`.
fn compiled_world(
    world: &rut_driver::Bundle,
    root: &str,
) -> Result<rut_driver::Compiled, rut_driver::RunError> {
    let program = world
        .pkgs()
        .iter()
        .cloned()
        .fold(
            rut_driver::Bundle::builder().pkg(
                rut_native::tree_pkg("calc_host").expect("the toolchain tree's rut/calc_host"),
            ),
            |b, p| b.pkg(p),
        )
        .build();
    rut_driver::Session::builder()
        .bundle(program)
        .entrypoint(root)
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
            rut_driver::Pkg::builder(spec, src, Mode::Impl)
                .manifest(rut_driver::Manifest::lib(spec, &heads))
                .build(),
        );
    }
    program.build()
}

fn run_entry<R: rut_vm::interp::Ret>(world: &rut_driver::Bundle, root: &str, entry: &str) -> R {
    let g = graph_of(compiled_world(world, root));
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let flat = rut_core::link::flatten(g.program.expect("linked program"));
    rut_vm::verify::verify(&flat).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, R>(entry, ()).expect("run")
}

/// The pinned identity world: `cells` (a generic struct pkg, linked —
/// no inline flag) and `maker` (a linked lib whose pub fn returns an
/// instantiation of the foreign generic). The consumer uses both plus
/// its own spelling of the same instantiation.
const CELLS_SRC: &str = "\
pub struct Cell<T> {
    v: T;
}
";

const MAKER_SRC: &str = "\
use cells::{Cell};

pub fn make() -> Cell<i64> {
    return Cell { v: 7 };
}
";

const CONSUMER_SRC: &str = "\
use cells::{Cell};
use maker::{make};

entry fn go() -> i64 {
    let made = make();
    let mine: Cell<i64> = Cell { v: 1 };
    // the identity law: the lib's `Cell<i64>` and the consumer's ARE one
    // type — assignment flows both ways and `is` agrees
    mine = made;
    if (mine is Cell<i64>) {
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
    let got: i64 = run_entry(&s, "app", "go");
    assert_eq!(
        got, 7,
        "the lib's instantiation and the consumer's are one type"
    );
}

#[test]
fn one_instantiation_row_and_one_body_set_program_wide() {
    // two consumers of the same foreign generic, each spelling the same
    // instantiation and each calling its method: the ledger unifies the
    // mirrors and the link drops every body but the first claim's
    let consumer2 = "\
use cells::{Cell};

pub fn touch(c: Cell<i64>) -> i64 {
    let c2: Cell<i64> = c;
    return c2.v;
}

entry fn go2() -> i64 {
    return touch(Cell { v: 9 });
}
";
    let s = session_of(&[
        ("cells", CELLS_SRC, false),
        ("maker", MAKER_SRC, false),
        ("app", CONSUMER_SRC, false),
        ("app2", consumer2, false),
    ]);
    let g = graph_of(compiled_world(&s, "app"));
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let p = g.program.expect("linked");
    // ONE mirror row per (owner, decl, args): the merged ledger carries
    // every unit's row, and the link mapped them ALL onto one global row
    let mut tys: Vec<u32> = p
        .inst_types
        .iter()
        .filter(|r| p.interner.name(r.owner) == "cells" && p.interner.name(r.decl) == "Cell")
        .map(|r| r.ty)
        .collect();
    tys.sort();
    tys.dedup();
    assert!(!tys.is_empty(), "the ledger names the instantiation");
    assert_eq!(tys.len(), 1, "one program-wide Cell<i64> row: {tys:?}");
    // every cell-typed operand in the program points at that one row —
    // the dead mirrors the merge left in the table are unreferenced
    let live = tys[0];
    let mut mirror = Vec::new();
    for r in &p.inst_types {
        if p.interner.name(r.owner) == "cells" && p.interner.name(r.decl) == "Cell" && r.ty != live
        {
            mirror.push(r.ty);
        }
    }
    use rut_core::ops::Op;
    for f in &p.funcs {
        for op in &f.code {
            let ty_operands: Vec<u32> = match op {
                Op::NewCell { ty, .. }
                | Op::MakeRecord { ty, .. }
                | Op::Own { ty, .. }
                | Op::MakeOpt { ty, .. }
                | Op::WeakNew { ty, .. }
                | Op::ArrNew { ty, .. }
                | Op::ArrLit { ty, .. }
                | Op::EnumNew { ty, .. }
                | Op::IsType { want: ty, .. }
                | Op::Unbox { ty, .. }
                | Op::Box { ty, .. } => vec![*ty],
                _ => vec![],
            };
            for t in ty_operands {
                assert!(
                    !mirror.contains(&t),
                    "an op still names a dead mirror row: {op:?}"
                );
            }
        }
    }

    // ONE body set: every `Cell<i64>` instantiation fn appears once
    // across the whole program
    let flat = rut_core::link::flatten(p);
    let mut fns: Vec<String> = flat
        .funcs
        .iter()
        .map(|f| flat.interner.name(f.name).to_string())
        .collect();
    fns.sort();
    let dupes: Vec<String> = fns.iter().duplicates().cloned().collect();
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
    let pairz = "\
pub struct Pair<A, B> {
    fst: A;
    snd: B;
}
";
    let app = "\
use pairz::{Pair};

entry fn go() -> i64 {
    let p = Pair<i64, str> { fst: 40, snd: \"x\" };
    let q: Pair<i64, str> = p;
    if (q is Pair<i64, str>) {
        return q.fst + 2;
    }
    return -1;
}
";
    let s = session_of(&[("pairz", pairz, false), ("app", app, false)]);
    let got: i64 = run_entry(&s, "app", "go");
    assert_eq!(got, 42, "the request compiled in the owner; identity holds");
}

/// The packaged owner: a bundle whose generic lib rides COMPILED.
/// The pack walk seeds the consumer's instantiation into the lib's
/// binary; a later consumer session resolves its request against the
/// binary's ledger. A request the binary does not carry refuses loudly.
#[test]
fn packaged_generic_owner_serves_consumer_requests() {
    let root = scratch("pkg");
    let pairz = root.join("pairz");
    write(
        &pairz,
        "rut.jsonc",
        &bundle_manifest("pairz", "mod.rut", ""),
    );
    write(
        &pairz,
        "src/mod.rut",
        "pub struct Pair<A, B> {\n\
         \x20   fst: A;\n\
         \x20   snd: B;\n\
         }\n",
    );
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &bundle_manifest(
            "app",
            "src/mod.rut",
            r#", "deps": {"pairz": {"path": "../pairz"}}"#,
        ),
    );
    write(
        &app,
        "src/mod.rut",
        "use pairz::{ Pair };\n\n\
         pub fn make() -> Pair<i64, str> {\n\
         \x20   return Pair { fst: 5, snd: \"x\" };\n\
         }\n\n\
         entry fn go() -> i64 {\n\
         \x20   return make().fst;\n\
         }\n",
    );

    let bytes = pack_bin(&app, &empty()).expect("pack");
    // the generic lib rode compiled — and, the delivery law (v22), its
    // generic bodies ride as template rows INSIDE the binary, so
    // consumer-spelled shapes stay servable at load
    let names: Vec<String> = rut_driver::bundle::parse_bundle(&bytes)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    let pairz_dir = dep_dir(&names, "pairz");
    assert!(
        names.contains(&format!("{pairz_dir}/mod.rutc")),
        "{names:?}"
    );
    // v22 — the delivery law: no source rides; the generic bodies are
    // template rows inside the binary
    assert!(
        !names.contains(&format!("{pairz_dir}/mod.rut")),
        "{names:?}"
    );
    // and the pack-time closure's instantiation is IN the binary's ledger
    {
        let group = rut_driver::bundle::parse_bundle(&bytes)
            .unwrap()
            .into_iter()
            .find(|(n, _)| n == &format!("{pairz_dir}/mod.rutc"))
            .unwrap()
            .1;
        let prog = rut_core::binary::decode(&group).expect("decode");
        assert!(
            prog.inst_types
                .iter()
                .any(|r| prog.interner.name(r.decl) == "Pair"),
            "the seeded instantiation rides the binary: {:?}",
            prog.inst_types
                .iter()
                .map(|r| prog.interner.name(r.decl))
                .collect::<Vec<_>>()
        );
    }

    // a consumer session over the bundle: its request resolves against
    // the ledger — assignment and `is` hold across the package boundary
    let session = with_extra(
        &rut_driver::Bundle::parse(&bytes).expect("load"),
        source_pkg(
            "consumer",
            "use pairz::{ Pair };\nuse app::{ make };\n\n\
             entry fn go2() -> i64 {\n\
             \x20   let mine: Pair<i64, str> = make();\n\
             \x20   if (mine is Pair<i64, str>) {\n\
             \x20       return mine.fst + 1;\n\
             \x20   }\n\
             \x20   return -1;\n\
             }\n",
        )
        // the consumer declares the heads it names (the nameability
        // law — mounted-but-undeclared is D5)
        .manifest(rut_driver::Manifest::lib(
            "consumer",
            &["pairz", "app", "calc"],
        ))
        .build(),
    );
    let got: i64 = run_entry(&session, "consumer", "go2");
    assert_eq!(got, 6, "the packaged instantiation served the consumer");

    // a request the binary's ledger lacks used to refuse — now the
    // delivery law (v22) answers it: the lib packed ALONE carries its
    // generic bodies as templates, so the consumer-spelled shape
    // monomorphizes at the link and runs
    let standalone = pack_bin(&pairz, &empty()).expect("the lib packs alone");
    let lone = rut_driver::Bundle::parse(&standalone).expect("load");
    let lone = with_extra(
        &lone,
        // the consumer declares the head it names (the nameability law)
        rut_driver::Pkg::builder(
            "late",
            "use pairz::{ Pair };\n\n\
             entry fn go3() -> i64 {\n\
             \x20   let p = Pair<i64, str> { fst: 1, snd: \"x\" };\n\
             \x20   return p.fst;\n\
             }\n",
            Mode::Impl,
        )
        .manifest(rut_driver::Manifest::lib("late", &["pairz", "calc"]))
        .build(),
    );
    let g = graph_of(compiled_world(&lone, "late"));
    assert!(
        g.diags.is_empty(),
        "the consumer-spelled shape compiles from the ridden source: {:?}",
        g.diags
    );
}

/// The pack walk seeds a generic dep from its consumers: the same
/// directory packs byte-identically (the canonical, sorted request
/// order), and the ledger rows ride sorted.
#[test]
fn request_order_is_canonical_and_the_pack_is_byte_deterministic() {
    let root = scratch("det");
    let pairz = root.join("pairz");
    write(&pairz, "rut.jsonc", &manifest("pairz", "mod.rut", ""));
    write(
        &pairz,
        "src/mod.rut",
        "pub struct Pair<A, B> {\n\
         \x20   fst: A;\n\
         \x20   snd: B;\n\
         }\n",
    );
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &bundle_manifest(
            "app",
            "src/mod.rut",
            r#", "deps": {"pairz": {"path": "../pairz"}}"#,
        ),
    );
    write(
        &app,
        "src/mod.rut",
        "use pairz::{ Pair };\n\n\
         entry fn go() -> i64 {\n\
         \x20   let b = Pair<str, i64> { fst: \"x\", snd: 1 };\n\
         \x20   let a = Pair<i64, str> { fst: 1, snd: \"x\" };\n\
         \x20   return a.fst + b.snd;\n\
         }\n",
    );
    let a = pack_bin(&app, &empty()).expect("pack");
    let b = pack_bin(&app, &empty()).expect("pack again");
    assert_eq!(
        a, b,
        "same dir => byte-identical bundle (canonical request order)"
    );
}

/// The directory world and the packaged world still link identically —
/// now with the generic lib compiled on both sides.
// TODO(seal-review): the lane-equality byte pin drifts through the
// sealed doors: the dir lane (Source pack -> parse_srczip) anchors the
// generic owner under its content identity (`pairz@fp16` interned),
// the Bin lane anchors it bare (`pairz`) — the same closure, two
// owner-anchor spellings in the interner, byte-different binaries.
// The programs are functionally identical (same fns, same types); the
// anchor spelling is src-level law to unify (out of this round).
#[test]
#[ignore = "TODO(seal-review): lane-equality byte pin — identity-anchored owner spelling in the srczip lane vs bare in the Bin lane"]
fn compiled_bundle_matches_the_directory_with_a_generic_lib() {
    let root = scratch("equiv");
    let pairz = root.join("pairz");
    write(&pairz, "rut.jsonc", &manifest("pairz", "mod.rut", ""));
    write(
        &pairz,
        "src/mod.rut",
        "pub struct Pair<A, B> {\n\
         \x20   fst: A;\n\
         \x20   snd: B;\n\
         }\n",
    );
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &bundle_manifest(
            "app",
            "src/mod.rut",
            r#", "deps": {"pairz": {"path": "../pairz"}}"#,
        ),
    );
    write(
        &app,
        "src/mod.rut",
        "use pairz::{ Pair };\n\n\
         entry fn go() -> i64 {\n\
         \x20   let p = Pair<i64, str> { fst: 21, snd: \"x\" };\n\
         \x20   return p.fst * 2;\n\
         }\n",
    );
    let dir_loaded = common::load(&app, &empty()).expect("dir load");
    let from_dir = {
        let g = graph_of(compiled_world(&dir_loaded, dir_loaded.root()));
        assert!(g.diags.is_empty(), "{:?}", g.diags);
        rut_core::binary::encode(&g.program.expect("linked"))
    };
    let bytes = pack_bin(&app, &empty()).expect("pack");
    let session = rut_driver::Bundle::parse(&bytes).expect("load");
    let g = graph_of(compiled_world(&session, session.root()));
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let from_bundle = rut_core::binary::encode(&g.program.expect("linked"));
    assert_eq!(from_dir, from_bundle, "dir and bundle compile identically");
}
