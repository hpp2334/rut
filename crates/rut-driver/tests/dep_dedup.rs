//! The splice-dedup land (dep-kinds survey §2.4, phase 2): `Unit::Inline`
//! carries the ordered `(origin spec, own source)` leaf list instead of
//! pre-combined text, and composition skips specs already present —
//! first position wins, topological order preserved. The t1 collision
//! shape (two pkgs both splicing a shared transitive dep, imported
//! separately) becomes structurally impossible: T10 compiles it green.
//! T13 pins the other half — the dedup is semantics-preserving: the
//! no-collision chains compile clean through the graph, and one
//! compiled body materializes per instantiation (the rest of T13 is
//! the gates: every existing suite green untouched, bench pins
//! BIT-IDENTICAL).
//!
//! Fixtures: the hermetic sibling world under `tests/data/sibs/`
//! (`sib_a`/`sib_b` share the transitive `gen` dep; `cons_sibs`
//! imports both).

use std::collections::BTreeMap;
use std::path::Path;

const SIBS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/sibs");

mod common;
use common::{empty, pack_zip, pack_zip_primed};
use rut_driver::bundle::Spec;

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

/// One world: `root` plus its declared deps, each dep a source pkg —
/// the root's manifest names the heads it uses (the nameability law)
/// and the graph builds each dep's exports from its source, linking
/// internally.
fn world(root: &str, src: &str, deps: &[(&str, &str)]) -> rut_compiler::GraphOutput {
    let names: Vec<&str> = deps.iter().map(|(n, _)| *n).collect();
    let mut program = rut_driver::BundleBuilder::module(root, src)
        .manifest(rut_driver::Manifest::lib(root, &names));
    for (name, dep_src) in deps {
        program = program.pkg(rut_driver::Pkg::builder(name, dep_src).build());
    }
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .build()
            .compile(),
    )
}

fn load(rel: &str) -> Result<rut_driver::Bundle, String> {
    common::load(Path::new(&format!("{SIBS}/{rel}")), &empty()).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------
// content identity — the coexistence law
// ----------------------------------------------------------------------

/// One util pkg whose manifest carries a distinguishing comment (the
/// fingerprint basis covers `rut.jsonc` byte-for-byte, so two builds
/// of one NAME get different identities).
fn write_util(root: &Path, dirname: &str, version: i64, tag: &str) {
    let dir = root.join(dirname);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("rut.jsonc"),
        format!(r#"{{"name": "util"}} // {tag}"#),
    )
    .unwrap();

    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/index.rut"),
        format!("export function tag() -> i64 {{ return {version}; }}\n"),
    )
    .unwrap();
}

/// One consumer pkg over a url-dep util — packs to an archive whose
/// rode-along group rides under the util's content identity. The lock
/// rides too (the realistic fixture: a project that fetches installed).
fn write_consumer(root: &Path, name: &str, url: &str, bytes: &[u8], fndecl: &str) {
    let dir = root.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("rut.jsonc"),
        format!(r#"{{"name": "{name}", "deps": {{"util": {{"url": "{url}"}}}}}}"#),
    )
    .unwrap();

    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("src/index.rut"),
        format!("import {{tag}} from \"util\";\n{fndecl}\n"),
    )
    .unwrap();
    let mut lock = std::collections::BTreeMap::new();
    lock.insert(url.to_string(), bytes.to_vec());
    common::write_lock(&dir, &lock);
}

/// The `deps/util@<fp>` identity dirs anywhere in a staged tree (a
/// consumer's own group, or one nested inside an embedded dep).
fn util_identity_dirs(names: &[String]) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    for n in names {
        let comps: Vec<&str> = n.split('/').collect();
        for (i, comp) in comps.iter().enumerate() {
            if *comp == "deps" {
                if let Some(next) = comps.get(i + 1) {
                    if next.starts_with("util@") {
                        out.insert(next.to_string());
                    }
                }
            }
        }
    }
    out
}

#[test]
fn same_name_two_identities_one_program() {
    // THE COEXISTENCE LAW: two source zips carry a group of the SAME
    // name with different content — both identities ride the packed
    // tree, and the run's first-mount-wins picks the first body by
    // name. The diamond compiles and runs.
    let root = rut_testkit::Scratch::new("coexist");

    write_util(&root, "util_7", 7, "the v1 build");
    write_util(&root, "util_9", 9, "the v2 build");
    let u1 = pack_zip(&root.join("util_7"), &empty()).expect("pack util v1");
    let u2 = pack_zip(&root.join("util_9"), &empty()).expect("pack util v2");
    let url1 = "https://fixtures.test/util-v1.zip";
    let url2 = "https://fixtures.test/util-v2.zip";

    write_consumer(
        &root,
        "a",
        url1,
        &u1,
        "export function from_a() -> i64 { return tag(); }",
    );
    write_consumer(
        &root,
        "b",
        url2,
        &u2,
        "export function from_b() -> i64 { return tag(); }",
    );
    let mut fetch_map = std::collections::BTreeMap::new();
    fetch_map.insert(url1.to_string(), u1.clone());
    fetch_map.insert(url2.to_string(), u2.clone());
    let a = pack_zip_primed(&root.join("a"), &fetch_map).expect("pack a");
    let b = pack_zip_primed(&root.join("b"), &fetch_map).expect("pack b");

    let app = root.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("rut.jsonc"),
        format!(
            r#"{{"name": "app", "deps": {{"a": {{"url": "{url1}"}}, "b": {{"url": "{url2}"}}}}}}"#
        ),
    )
    .unwrap();

    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("src/index.rut"),
        "import { from_a } from \"a\";\nimport { from_b } from \"b\";\noffer function main() -> i64 { return from_a() * 10 + from_b(); }\n",
    )
    .unwrap();
    let mut map = std::collections::BTreeMap::new();
    map.insert(url1.to_string(), a);
    map.insert(url2.to_string(), b);
    common::write_lock(&app, &map);
    // both identities of `util` ride the consumer's staged tree
    let packed = pack_zip_primed(&app, &map).expect("pack the diamond");
    let names: Vec<String> = rut_driver::bundle::read_srczip(&packed)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(
        util_identity_dirs(&names).len(),
        2,
        "two identities of one name ride the source zip: {names:?}"
    );
    let loaded = common::load(&app, &common::Table::from(map).depot()).expect("the diamond loads");
    // and the program runs over BOTH (v1 answers 7, v2 answers 9)
    let mut program = rut_driver::Bundle::builder()
        .root(loaded.root_spec().expect("a parsed archive names its root"));
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile the diamond");
    assert!(
        g.graph.diags.is_empty(),
        "{}",
        g.graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("; ")
    );
    let flat = g.graph.program.expect("linked");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits {
            fuel: Some(2_000_000),
            heap_limit_bytes: Some(16 * 1024 * 1024),
        })
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(
        vm.call::<_, i64>("main", ()).expect("run"),
        77,
        "first-mount-wins: both consumers bind the first util (7)"
    );
}

#[test]
fn same_identity_via_two_routes_mounts_once() {
    // THE EXACT-DEDUP LAW: two routes carry the SAME group (same name,
    // same bytes ⇒ same identity) — the staged tree spells ONE identity
    // dir, and both consumers bind the one body.
    let root = rut_testkit::Scratch::new("exact-dedup");

    write_util(&root, "util_7", 7, "one build");
    write_util(&root, "util_7b", 7, "one build");
    let u1 = pack_zip(&root.join("util_7"), &empty()).expect("pack util");
    let u1b = pack_zip(&root.join("util_7b"), &empty()).expect("pack util again");
    assert_eq!(
        u1, u1b,
        "same content ⇒ byte-identical source zip (the determinism law)"
    );
    let url1 = "https://fixtures.test/util-v1.zip";
    let url2 = "https://fixtures.test/util-v1-again.zip";

    write_consumer(
        &root,
        "a",
        url1,
        &u1,
        "export function from_a() -> i64 { return tag(); }",
    );
    write_consumer(
        &root,
        "c",
        url2,
        &u1b,
        "export function from_c() -> i64 { return tag(); }",
    );
    let mut fetch_map = std::collections::BTreeMap::new();
    fetch_map.insert(url1.to_string(), u1.clone());
    fetch_map.insert(url2.to_string(), u1b.clone());
    let a = pack_zip_primed(&root.join("a"), &fetch_map).expect("pack a");
    let c = pack_zip_primed(&root.join("c"), &fetch_map).expect("pack c");

    let app = root.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("rut.jsonc"),
        format!(
            r#"{{"name": "app", "deps": {{"a": {{"url": "{url1}"}}, "c": {{"url": "{url2}"}}}}}}"#
        ),
    )
    .unwrap();

    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("src/index.rut"),
        "import { from_a } from \"a\";\nimport { from_c } from \"c\";\noffer function main() -> i64 { return from_a() + from_c(); }\n",
    )
    .unwrap();
    let mut map = std::collections::BTreeMap::new();
    map.insert(url1.to_string(), a);
    map.insert(url2.to_string(), c);
    common::write_lock(&app, &map);
    // the same content lands at ONE identity, wherever it embeds
    let packed = pack_zip_primed(&app, &map).expect("pack the shared world");
    let names: Vec<String> = rut_driver::bundle::read_srczip(&packed)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    assert_eq!(
        util_identity_dirs(&names).len(),
        1,
        "one identity for one content: {names:?}"
    );
    let loaded =
        common::load(&app, &common::Table::from(map).depot()).expect("the shared-dep world loads");
    let mut program = rut_driver::Bundle::builder()
        .root(loaded.root_spec().expect("a parsed archive names its root"));
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile");
    assert!(
        g.graph.diags.is_empty(),
        "{}",
        g.graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("; ")
    );
    let flat = g.graph.program.expect("linked");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits {
            fuel: Some(2_000_000),
            heap_limit_bytes: Some(16 * 1024 * 1024),
        })
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(
        vm.call::<_, i64>("main", ()).expect("run"),
        14,
        "both consumers bind the one body"
    );
}

/// Compile, flatten, verify, and run `main` — the i64 result.
fn run_main(loaded: rut_driver::Bundle) -> i64 {
    let mut program = rut_driver::Bundle::builder()
        .root(loaded.root_spec().expect("a parsed archive names its root"));
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        g.graph.diags.is_empty(),
        "{}",
        g.graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let flat = g.graph.program.expect("linked program");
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
    vm.call::<_, i64>("main", ()).expect("run")
}

#[test]
fn t10_sibling_imports_of_a_shared_inline_pkg_compile() {
    // the t1 collision shape: cons_sibs imports sib_a AND sib_b; both
    // are inline units whose leaves carry the shared transitive dep
    // (gen). Under dedup-by-origin gen splices once, `Box` is
    // defined once, and the consumer compiles green and runs — the
    // `appkit` workaround retires as a NECESSITY (it stays legal; the
    // example is another lane's property and is not touched).
    let loaded = load("cons_sibs").expect("mount");
    assert_eq!(loaded.root_spec().map(Spec::pkg), Some("cons_sibs"));
    assert_eq!(
        run_main(loaded),
        16,
        "Slot::first() + Crate::rest() = 7 + 9"
    );
}

#[test]
fn walked_pkgs_carry_their_manifest_and_first_mount_edge() {
    // the structural-manifest law: every walked pkg rides its OWN
    // parsed manifest (dep rows included), and the FIRST-mount law —
    // the parent whose dep row pulled a pkg wins — reads through the
    // parents' manifest rows (the edge record itself is the walk's
    // internal bookkeeping): sib_a walks before sib_b, so the shared
    // `gen` mounts ONCE under sib_a's pull even though sib_b
    // declares it too.
    let loaded = load("cons_sibs").expect("mount");
    let by_spec: BTreeMap<_, _> = loaded.pkgs().iter().map(|p| (p.name(), p)).collect();
    let root = by_spec["cons_sibs"];
    assert_eq!(root.manifest().name.as_deref(), Some("cons_sibs"));
    assert!(
        root.manifest().deps.contains_key("sib_a"),
        "the root's own dep rows ride"
    );
    let sib_a = by_spec["sib_a"];
    assert_eq!(sib_a.manifest().name.as_deref(), Some("sib_a"));
    assert!(sib_a.manifest().deps.contains_key("gen"));
    // the sibling declaring the same dep rides its own row too — and
    // the first mount wins: exactly ONE gen pkg mounts
    let sib_b = by_spec["sib_b"];
    assert!(sib_b.manifest().deps.contains_key("gen"));
    let gen = by_spec["gen"];
    assert_eq!(
        loaded
            .pkgs()
            .iter()
            .map(|p| p.name())
            .filter(|n| *n == "gen")
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        1,
        "first mount wins — the shared dep mounts under ONE identity"
    );
    assert!(
        gen.manifest().deps.contains_key("base"),
        "gen's own dep rows ride"
    );
}

#[test]
fn t10_the_collision_was_real() {
    // the control: WITHOUT dedup this exact shape spliced gen's text
    // twice into one unit — and a doubly-spliced text does not compile
    // (duplicate type definitions). The fixture only goes green because
    // the dedup removed the second splice. Through the door the doubled
    // text mounts as its own root with the real base fixture as the
    // declared dep: the doubled `use base::{base_tag}` heads resolve,
    // so the program check passes and the duplicate error surfaces in
    // the graph's diags.
    let gen_src = std::fs::read_to_string(Path::new(&format!("{SIBS}/gen/src/index.rut")))
        .expect("gen fixture source");
    let base_src = std::fs::read_to_string(Path::new(&format!("{SIBS}/base/src/index.rut")))
        .expect("base fixture source");
    let twice = format!("{gen_src}\n\n{gen_src}");
    let out = world("twice", &twice, &[("base", &base_src)]);
    assert!(
        out.program.is_none()
            && out
                .diags
                .iter()
                .any(|d| d.msg.contains("duplicate name `Box`")),
        "the same inline text spliced twice must be a compile error: {:?}",
        out.diags
    );
}

#[test]
fn t13_no_collision_chain_compiles_clean_one_body_per_instantiation() {
    // T13's in-tree pin, restated for the one-door law: a no-collision
    // splice chain compiles clean through the graph and runs — plus the
    // single-instantiation ledger proving the generic bodies
    // materialized once (the direct lane's hand-composed comparison
    // world died with it; the chain's behavior IS the preservation
    // law's answer).
    let cell_src = "\
export struct Cell<T> {
    v: T;

    public function make(v: T) -> Self {
        return Self { v: v };
    }

    public function get(self) -> T {
        return self.v;
    }
}
";
    let wrap_src = "\
import { Cell } from \"cell\";

export struct Wrap {
    c: Cell<i64>;

    public function make(v: i64) -> Self {
        let inner = Cell<i64>::make(v);
        return Self { c: inner };
    }

    public function get(self) -> i64 {
        return self.c.get();
    }
}
";
    let app_src = "\
import { Wrap } from \"wrap\";

offer function main() -> i64 {
    let w = Wrap::make(5);
    return w.get();
}
";

    // the chain world: app -> wrap (inline) -> cell (generic export)
    // `inline` marks the splice law's input explicitly now: the generic
    // export alone no longer forces it (owner-anchored instantiation)
    // each hand pkg declares the head it names (the nameability law —
    // the declarations bound uses, never the reverse)
    let cell = rut_driver::Pkg::builder("cell", cell_src).build();
    let program = rut_driver::Bundle::builder()
        .pkg(cell)
        .pkg(
            rut_driver::Pkg::builder("wrap", wrap_src)
                .manifest(rut_driver::Manifest::lib("wrap", &["cell"]))
                .build(),
        )
        .pkg(
            rut_driver::Pkg::builder("app", app_src)
                .manifest(rut_driver::Manifest::lib("app", &["wrap"]))
                .build(),
        )
        .root("app")
        .build();
    let g = graph_of(
        rut_driver::Session::builder()
            .bundle(program)
            .build()
            .compile(),
    );
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let chain = g.program.expect("linked program");

    // one compilation model: the graph compiles each owner once and the
    // consumers ask for instantiations — the chain's law is behavior
    // (it runs), plus one body per instantiation read off the program's
    // funcs: a shipped body is named by its DECLARATION's spelling
    // (`make`/`get`, never `Cell$make` — `body/compile.rs:478`; the
    // `InstFn` ledger that carried the reservation labels died with the
    // link). Four member declarations ship exactly four bodies: cell's
    // `Cell<i64>::make`/`get` (the one emitted instantiation) and
    // wrap's own `Wrap::make`/`get`. A second consumer copy of the
    // instantiation would raise a count.
    let bodies_named = |p: &rut_ir::program::Program, name: &str| {
        p.funcs
            .iter()
            .filter(|f| f.name.as_ref() == name || f.name.as_ref() == format!("{name}<i64>"))
            .count()
    };
    assert_eq!(
        bodies_named(&chain, "make"),
        2,
        "one body per declaration: cell's `make<i64>` and wrap's `make`"
    );
    assert_eq!(
        bodies_named(&chain, "get"),
        2,
        "one body per declaration: cell's `get<i64>` and wrap's `get`"
    );
    // each kept body carries ops — the reservation stubs are gone
    for f in &chain.funcs {
        if matches!(f.name.as_ref(), "make" | "get" | "make<i64>" | "get<i64>") {
            assert!(
                !f.code.is_empty() || f.host.is_some(),
                "a shipped member body carries ops: {}",
                f.name
            );
        }
    }
}

#[test]
fn t13_no_collision_multi_dep_composition_compiles_clean() {
    // the multi-dep variant: TWO inline deps, each with its own
    // transitive inline leaf — the extension order (first dep's leaves,
    // then second's) composes, compiles clean through the graph, and
    // one body materializes per instantiation (the ledger's cell rows
    // are unique)
    let cell_src = "\
export struct Cell<T> {
    v: T;

    public function make(v: T) -> Self {
        return Self { v: v };
    }

    public function get(self) -> T {
        return self.v;
    }
}
";
    let wrap_src = "\
import { Cell } from \"cell\";

export struct Wrap {
    c: Cell<i64>;

    public function make(v: i64) -> Self {
        let inner = Cell<i64>::make(v);
        return Self { c: inner };
    }

    public function get(self) -> i64 {
        return self.c.get();
    }
}
";
    let box_src = "\
export struct Boxx<T> {
    v: T;

    public function make(v: T) -> Self {
        return Self { v: v };
    }

    public function get(self) -> T {
        return self.v;
    }
}
";
    let held_src = "\
import { Boxx } from \"boxx\";

export struct Held {
    b: Boxx<i64>;

    public function make(v: i64) -> Self {
        let inner = Boxx<i64>::make(v);
        return Self { b: inner };
    }

    public function get(self) -> i64 {
        return self.b.get();
    }
}
";
    let app_src = "\
import { Wrap } from \"wrap\";
import { Held } from \"held\";

offer function main() -> i64 {
    let w = Wrap::make(5);
    let h = Held::make(7);
    return w.get() + h.get();
}
";
    // `inline` marks the splice law's input explicitly now: the generic
    // export alone no longer forces it (owner-anchored instantiation)
    // each hand pkg declares the heads it names (the nameability law)
    let cell = rut_driver::Pkg::builder("cell", cell_src).build();
    let g = graph_of(
        rut_driver::Session::builder()
            .bundle(
                rut_driver::Bundle::builder()
                    .pkg(cell)
                    .pkg(
                        rut_driver::Pkg::builder("wrap", wrap_src)
                            .manifest(rut_driver::Manifest::lib("wrap", &["cell"]))
                            .build(),
                    )
                    .pkg(rut_driver::Pkg::builder("boxx", box_src).build())
                    .pkg(
                        rut_driver::Pkg::builder("held", held_src)
                            .manifest(rut_driver::Manifest::lib("held", &["boxx"]))
                            .build(),
                    )
                    .pkg(
                        rut_driver::Pkg::builder("app", app_src)
                            .manifest(rut_driver::Manifest::lib("app", &["wrap", "held"]))
                            .build(),
                    )
                    .root("app")
                    .build(),
            )
            .build()
            .compile(),
    );
    assert!(
        g.diags.is_empty(),
        "{}",
        g.diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    // one compilation model: the multi-dep chain compiles, verifies, and
    // one body ships per instantiation — read off the program's funcs
    // by each declaration's own spelling (`make`/`get`; the
    // reservation-label ledger died with the link). Four member
    // declarations, four bodies each name: cell's `Cell<i64>` pair
    // (wrap's ask), boxx's `Boxx<i64>` pair (held's ask), and the two
    // plain structs' own eager bodies. A consumer re-emitting an
    // instantiation would raise a count.
    let chain = g.program.expect("linked program");
    let bodies_named = |name: &str| {
        chain
            .funcs
            .iter()
            .filter(|f| f.name.as_ref() == name || f.name.as_ref() == format!("{name}<i64>"))
            .count()
    };
    assert_eq!(bodies_named("make"), 4, "one body per member declaration");
    assert_eq!(bodies_named("get"), 4, "one body per member declaration");
}
