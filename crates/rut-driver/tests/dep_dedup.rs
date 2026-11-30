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
//! (`sib_a`/`sib_b` share the transitive `pouch` dep; `cons_sibs`
//! imports both).

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use rut_ast::parser::Mode;

const SIBS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/sibs");

mod common;
use common::{empty, pack_bin, pack_bin_primed};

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
                rut_driver::Bundle::builder()
                    .pkg(
                        rut_driver::Pkg::builder(spec, src, Mode::Impl)
                            .manifest(rut_driver::Manifest::lib(spec, &["calc_host"]))
                            .build(),
                    )
                    .pkg(
                        rut_native::tree_pkg("calc_host")
                            .expect("the toolchain tree's rut/calc_host"),
                    )
                    .build(),
            )
            .entrypoint(spec)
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

/// One world: `root` plus its declared deps, each dep a source pkg —
/// the root's manifest names the heads it uses (the nameability law)
/// and the graph builds each dep's surface from its source, linking
/// internally.
fn world(root: &str, src: &str, deps: &[(&str, &str)]) -> rut_driver::GraphOutput {
    let names: Vec<&str> = deps.iter().map(|(n, _)| *n).collect();
    let mut program = rut_driver::BundleBuilder::module(root, src, Mode::Impl)
        .manifest(rut_driver::Manifest::lib(root, &names));
    for (name, dep_src) in deps {
        program = program.pkg(rut_driver::Pkg::builder(name, dep_src, Mode::Impl).build());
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
        dir.join("src/mod.rut"),
        format!("pub fn tag() -> i64 {{ return {version}; }}\n"),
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
        dir.join("src/mod.rut"),
        format!("use util::{{tag}};\n{fndecl}\n"),
    )
    .unwrap();
    let mut lock = std::collections::BTreeMap::new();
    lock.insert(url.to_string(), bytes.to_vec());
    common::write_lock(&dir, &lock);
}

fn identity_pkgs<'a>(loaded: &'a rut_driver::Bundle, name: &str) -> Vec<&'a rut_driver::Pkg> {
    loaded
        .pkgs()
        .iter()
        .filter(|p| rut_driver::bundle::parse_identity(p.name()).map(|(n, _)| n) == Some(name))
        .collect()
}

#[test]
fn same_name_two_identities_one_program() {
    // THE COEXISTENCE LAW: two archives carry a group of the SAME name
    // with different content — both mount side by side (each under its
    // content identity), each consumer binds its own, and one program
    // runs over both. The diamond dissolves: first-mount-wins was
    // per-name; it is per-identity now.
    let root = rut_testkit::Scratch::new("coexist");

    write_util(&root, "util_7", 7, "the v1 build");
    write_util(&root, "util_9", 9, "the v2 build");
    let u1 = pack_bin(&root.join("util_7"), &empty()).expect("pack util v1");
    let u2 = pack_bin(&root.join("util_9"), &empty()).expect("pack util v2");
    let url1 = "https://fixtures.test/util-v1.rutbundle";
    let url2 = "https://fixtures.test/util-v2.rutbundle";

    write_consumer(
        &root,
        "a",
        url1,
        &u1,
        "pub fn from_a() -> i64 { return tag(); }",
    );
    write_consumer(
        &root,
        "b",
        url2,
        &u2,
        "pub fn from_b() -> i64 { return tag(); }",
    );
    let mut fetch_map = std::collections::BTreeMap::new();
    fetch_map.insert(url1.to_string(), u1.clone());
    fetch_map.insert(url2.to_string(), u2.clone());
    let a = pack_bin_primed(&root.join("a"), &fetch_map).expect("pack a");
    let b = pack_bin_primed(&root.join("b"), &fetch_map).expect("pack b");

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
        app.join("src/mod.rut"),
        "use a::{from_a};\nuse b::{from_b};\nentry fn main() -> i64 { return from_a() * 10 + from_b(); }\n",
    )
    .unwrap();
    let mut map = std::collections::BTreeMap::new();
    map.insert(url1.to_string(), a);
    map.insert(url2.to_string(), b);
    common::write_lock(&app, &map);
    let loaded = common::load(&app, &common::Table::from(map).depot()).expect("the diamond loads");
    // both identities of `util` mounted
    let utils = identity_pkgs(&loaded, "util");
    assert_eq!(
        utils.len(),
        2,
        "two identities of one name: {:?}",
        loaded
            .pkgs()
            .iter()
            .map(|p| p.name().to_string())
            .collect::<Vec<_>>()
    );
    // and the program runs over BOTH (v1 answers 7, v2 answers 9)
    let mut program = rut_driver::Bundle::builder();
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let root = loaded.root().to_string();
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(&root)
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
    let flat = rut_core::link::flatten(g.graph.program.expect("linked"));
    rut_vm::verify::verify(&flat).expect("verify");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits {
            fuel: Some(2_000_000),
            heap_limit_bytes: Some(16 * 1024 * 1024),
            interrupt_every: 1024,
        })
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(
        vm.call::<_, i64>("main", ()).expect("run"),
        79,
        "v1's 7 and v2's 9 both bind"
    );
}

#[test]
fn same_identity_via_two_routes_mounts_once() {
    // THE EXACT-DEDUP LAW: two routes carry the SAME group (same name,
    // same bytes ⇒ same identity) — it mounts ONCE, and both consumers
    // bind the one body.
    let root = rut_testkit::Scratch::new("exact-dedup");

    write_util(&root, "util_7", 7, "one build");
    write_util(&root, "util_7b", 7, "one build");
    let u1 = pack_bin(&root.join("util_7"), &empty()).expect("pack util");
    let u1b = pack_bin(&root.join("util_7b"), &empty()).expect("pack util again");
    assert_eq!(
        u1, u1b,
        "same content ⇒ byte-identical bundle (the determinism law)"
    );
    let url1 = "https://fixtures.test/util-v1.rutbundle";
    let url2 = "https://fixtures.test/util-v1-again.rutbundle";

    write_consumer(
        &root,
        "a",
        url1,
        &u1,
        "pub fn from_a() -> i64 { return tag(); }",
    );
    write_consumer(
        &root,
        "c",
        url2,
        &u1b,
        "pub fn from_c() -> i64 { return tag(); }",
    );
    let mut fetch_map = std::collections::BTreeMap::new();
    fetch_map.insert(url1.to_string(), u1.clone());
    fetch_map.insert(url2.to_string(), u1b.clone());
    let a = pack_bin_primed(&root.join("a"), &fetch_map).expect("pack a");
    let c = pack_bin_primed(&root.join("c"), &fetch_map).expect("pack c");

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
        app.join("src/mod.rut"),
        "use a::{from_a};\nuse c::{from_c};\nentry fn main() -> i64 { return from_a() + from_c(); }\n",
    )
    .unwrap();
    let mut map = std::collections::BTreeMap::new();
    map.insert(url1.to_string(), a);
    map.insert(url2.to_string(), c);
    common::write_lock(&app, &map);
    let loaded =
        common::load(&app, &common::Table::from(map).depot()).expect("the shared-dep world loads");
    eprintln!(
        "SPECS: {:?}",
        loaded.pkgs().iter().map(|p| p.name()).collect::<Vec<_>>()
    );
    let utils = identity_pkgs(&loaded, "util");
    assert_eq!(
        utils.len(),
        1,
        "one identity mounts once: {:?}",
        loaded
            .pkgs()
            .iter()
            .map(|p| p.name().to_string())
            .collect::<Vec<_>>()
    );
    let mut program = rut_driver::Bundle::builder();
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let root = loaded.root().to_string();
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(&root)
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
    let flat = rut_core::link::flatten(g.graph.program.expect("linked"));
    rut_vm::verify::verify(&flat).expect("verify");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits {
            fuel: Some(2_000_000),
            heap_limit_bytes: Some(16 * 1024 * 1024),
            interrupt_every: 1024,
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
    let mut program = rut_driver::Bundle::builder();
    for p in loaded.pkgs().iter().cloned() {
        program = program.pkg(p);
    }
    let root = loaded.root().to_string();
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .entrypoint(&root)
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
    let flat = rut_core::link::flatten(g.graph.program.expect("linked program"));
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
    vm.call::<_, i64>("main", ()).expect("run")
}

#[test]
fn t10_sibling_imports_of_a_shared_inline_pkg_compile() {
    // the t1 collision shape: cons_sibs imports sib_a AND sib_b; both
    // are inline units whose leaves carry the shared transitive dep
    // (pouch). Under dedup-by-origin pouch splices once, `Vec` is
    // defined once, and the consumer compiles green and runs — the
    // `appkit` workaround retires as a NECESSITY (it stays legal; the
    // example is another lane's property and is not touched).
    let loaded = load("cons_sibs").expect("mount");
    assert_eq!(loaded.root(), "cons_sibs");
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
    // `pouch` mounts ONCE under sib_a's pull even though sib_b
    // declares it too.
    let loaded = load("cons_sibs").expect("mount");
    let by_spec: BTreeMap<_, _> = loaded
        .pkgs()
        .iter()
        .map(|p| (rut_driver::bundle::mount_name(p.name()), p))
        .collect();
    let root = by_spec["cons_sibs"];
    assert_eq!(root.manifest().name.as_deref(), Some("cons_sibs"));
    assert!(
        root.manifest().deps.contains_key("sib_a"),
        "the root's own dep rows ride"
    );
    let sib_a = by_spec["sib_a"];
    assert_eq!(sib_a.manifest().name.as_deref(), Some("sib_a"));
    assert!(sib_a.manifest().deps.contains_key("pouch"));
    // the sibling declaring the same dep rides its own row too — and
    // the first mount wins: exactly ONE pouch pkg mounts
    let sib_b = by_spec["sib_b"];
    assert!(sib_b.manifest().deps.contains_key("pouch"));
    let pouch = by_spec["pouch"];
    assert_eq!(
        loaded
            .pkgs()
            .iter()
            .map(|p| rut_driver::bundle::mount_name(p.name()))
            .filter(|n| *n == "pouch")
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        1,
        "first mount wins — the shared dep mounts under ONE identity"
    );
    assert!(
        pouch.manifest().deps.contains_key("base"),
        "pouch's own dep rows ride"
    );
}

#[test]
fn t10_the_collision_was_real() {
    // the control: WITHOUT dedup this exact shape spliced pouch's text
    // twice into one unit — and a doubly-spliced text does not compile
    // (duplicate type definitions). The fixture only goes green because
    // the dedup removed the second splice. Through the door the doubled
    // text mounts as its own root with the real base fixture as the
    // declared dep: the doubled `use base::{base_tag}` heads resolve,
    // so the closure check passes and the duplicate error surfaces in
    // the graph's diags.
    let pouch_src = std::fs::read_to_string(Path::new(&format!("{SIBS}/pouch/src/mod.rut")))
        .expect("pouch fixture source");
    let base_src = std::fs::read_to_string(Path::new(&format!("{SIBS}/base/src/mod.rut")))
        .expect("base fixture source");
    let twice = format!("{pouch_src}\n\n{pouch_src}");
    let out = world("twice", &twice, &[("base", &base_src)]);
    assert!(
        out.program.is_none()
            && out
                .diags
                .iter()
                .any(|d| d.msg.contains("duplicate name `Vec`")),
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
pub class Cell<T> {
    v: T;
}

impl<T> Cell<T> {
    pub fn make(v: T) -> Self {
        return Self { v: v };
    }

    pub fn get(self) -> T {
        return self.v;
    }
}
";
    let wrap_src = "\
use cell::{Cell};

pub class Wrap {
    c: Cell<i64>;
}

impl Wrap {
    pub fn make(v: i64) -> Self {
        let inner = Cell<i64>::make(v);
        return Self { c: inner };
    }

    pub fn get(self) -> i64 {
        return self.c.get();
    }
}
";
    let app_src = "\
use wrap::{Wrap};

entry fn main() -> i64 {
    let w = Wrap::make(5);
    return w.get();
}
";

    // the chain world: app -> wrap (inline) -> cell (generic export)
    // `inline` marks the splice law's input explicitly now: the generic
    // export alone no longer forces it (owner-anchored instantiation)
    // each hand pkg declares the head it names (the nameability law —
    // the declarations bound uses, never the reverse)
    let program = rut_driver::Bundle::builder()
        .pkg(rut_driver::Pkg::builder("cell", cell_src, Mode::Impl).build())
        .pkg(
            rut_driver::Pkg::builder("wrap", wrap_src, Mode::Impl)
                .manifest(rut_driver::Manifest::lib("wrap", &["cell"]))
                .build(),
        )
        .pkg(
            rut_driver::Pkg::builder("app", app_src, Mode::Impl)
                .manifest(rut_driver::Manifest::lib("app", &["wrap"]))
                .build(),
        )
        .build();
    let g = graph_of(
        rut_driver::Session::builder()
            .bundle(program)
            .entrypoint("app")
            .build()
            .compile(),
    );
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let chain = g.program.expect("linked program");

    // one compilation model: the graph compiles each owner once and the
    // consumers request instantiations — the chain's law is behavior
    // (it runs), plus the single-instantiation ledger proving the
    // bodies materialized once
    let flat = rut_core::link::flatten(chain.clone());
    rut_vm::verify::verify(&flat).expect("verify");
    let insts: Vec<String> = chain
        .inst_fns
        .iter()
        // the template window (v22) is not instantiation bodies: those
        // rows are the placeholder compilations (subst = `#<param>`
        // rows) the bundle link lane materializes from
        .filter(|r| r.fid < chain.template_first_fid)
        .filter(|r| chain.interner.name(r.owner) == "cell")
        .map(|r| match &r.kind {
            rut_core::binary::InstFnKind::Method { data, name, .. } => {
                format!(
                    "{}${}",
                    chain.interner.name(*data),
                    chain.interner.name(*name)
                )
            }
            _ => String::new(),
        })
        .collect();
    assert_eq!(
        insts.len(),
        insts.iter().cloned().collect::<HashSet<String>>().len(),
        "one compiled body per instantiation: {insts:?}"
    );
}

#[test]
fn t13_no_collision_multi_dep_composition_compiles_clean() {
    // the multi-dep variant: TWO inline deps, each with its own
    // transitive inline leaf — the extension order (first dep's leaves,
    // then second's) composes, compiles clean through the graph, and
    // one body materializes per instantiation (the ledger's cell rows
    // are unique)
    let cell_src = "\
pub class Cell<T> {
    v: T;
}

impl<T> Cell<T> {
    pub fn make(v: T) -> Self {
        return Self { v: v };
    }

    pub fn get(self) -> T {
        return self.v;
    }
}
";
    let wrap_src = "\
use cell::{Cell};

pub class Wrap {
    c: Cell<i64>;
}

impl Wrap {
    pub fn make(v: i64) -> Self {
        let inner = Cell<i64>::make(v);
        return Self { c: inner };
    }

    pub fn get(self) -> i64 {
        return self.c.get();
    }
}
";
    let box_src = "\
pub class Boxx<T> {
    v: T;
}

impl<T> Boxx<T> {
    pub fn make(v: T) -> Self {
        return Self { v: v };
    }

    pub fn get(self) -> T {
        return self.v;
    }
}
";
    let held_src = "\
use boxx::{Boxx};

pub class Held {
    b: Boxx<i64>;
}

impl Held {
    pub fn make(v: i64) -> Self {
        let inner = Boxx<i64>::make(v);
        return Self { b: inner };
    }

    pub fn get(self) -> i64 {
        return self.b.get();
    }
}
";
    let app_src = "\
use wrap::{Wrap};
use held::{Held};

entry fn main() -> i64 {
    let w = Wrap::make(5);
    let h = Held::make(7);
    return w.get() + h.get();
}
";
    // `inline` marks the splice law's input explicitly now: the generic
    // export alone no longer forces it (owner-anchored instantiation)
    // each hand pkg declares the heads it names (the nameability law)
    let g = graph_of(
        rut_driver::Session::builder()
            .bundle(
                rut_driver::Bundle::builder()
                    .pkg(rut_driver::Pkg::builder("cell", cell_src, Mode::Impl).build())
                    .pkg(
                        rut_driver::Pkg::builder("wrap", wrap_src, Mode::Impl)
                            .manifest(rut_driver::Manifest::lib("wrap", &["cell"]))
                            .build(),
                    )
                    .pkg(rut_driver::Pkg::builder("boxx", box_src, Mode::Impl).build())
                    .pkg(
                        rut_driver::Pkg::builder("held", held_src, Mode::Impl)
                            .manifest(rut_driver::Manifest::lib("held", &["boxx"]))
                            .build(),
                    )
                    .pkg(
                        rut_driver::Pkg::builder("app", app_src, Mode::Impl)
                            .manifest(rut_driver::Manifest::lib("app", &["wrap", "held"]))
                            .build(),
                    )
                    .build(),
            )
            .entrypoint("app")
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
    // the two generic exports' bodies materialized once each (the
    // ledger's cell rows are unique)
    let chain = g.program.expect("linked program");
    let flat = rut_core::link::flatten(chain);
    rut_vm::verify::verify(&flat).expect("verify");
    let insts: Vec<String> = flat
        .inst_fns
        .iter()
        .filter(|r| flat.interner.name(r.owner) == "cell")
        .map(|r| match &r.kind {
            rut_core::binary::InstFnKind::Method { data, name, .. } => {
                format!(
                    "{}${}",
                    flat.interner.name(*data),
                    flat.interner.name(*name)
                )
            }
            _ => String::new(),
        })
        .collect();
    assert_eq!(
        insts.len(),
        insts.iter().cloned().collect::<HashSet<String>>().len(),
        "one compiled body per instantiation: {insts:?}"
    );
}
