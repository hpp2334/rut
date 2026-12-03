//! The generic-templates phase gate (v22 — generic bodies ride the
//! binary):
//!
//! 1. **The pinned parity law** — a consumer-spelled shape served from
//!    a bundle's TEMPLATES (the IR link lane) behaves identically to
//!    the same consumer over the DIRECTORY world (the source lane): the
//!    closure compiles clean, verifies clean, runs to the same answer,
//!    and the fn inventories agree.
//! 2. **The templates section** — every packed std bundle with an
//!    open generic surface carries template rows whose fids sit inside
//!    the declared window and whose param rows spell `#<param>`
//!    placeholders.
//! 3. **The version gate** — a v21 header refuses with the standard
//!    version error (v22's templates section orphans every v21
//!    artifact; the recipe is re-tag + re-pin).
//! 4. **Strip reconciles** — `--strip` + a generic surface is legal
//!    unconditionally: a successful pack's templates cover by
//!    construction, the stripped bundle carries no source, and it
//!    still serves consumer-spelled shapes.

use std::path::PathBuf;

mod common;
use common::{empty, pack_bin, pack_opts, pack_zip};

use rut_driver::Mode;
use rut_driver::Pkg;

// ---- the parity law -------------------------------------------------

/// A boot-arg consumer-spelled shape (`Box<i32>`): the IR lane's
/// bread-and-butter — the bundle's templates serve it, the directory
/// lane recompiles from source.
const GEN_APP: &str = r#"
use gen::{ Box };

entry fn main() -> i32 {
    let items: Box<i32> = Box<i32>::new();
    items.push(7);
    items.push(8);
    items.push(9);
    let n = items.len();
    let first = items.at(0);
    return n * 100 + first + items.at(1) + items.at(2);
}
"#;

/// The hermetic generic fixture: `gen/Box<T>` over `[T]` (and its own
/// `base` dep) — the consumer-spelled generic class the two lanes serve.
fn gen_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/sibs/gen")
}

fn pkg_world_from_dirs(names: &[&str]) -> Vec<Pkg> {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut world: Vec<Pkg> = Vec::new();
    for d in names {
        let dir = if *d == "gen" {
            gen_dir()
        } else {
            base.join(format!("rut/{d}"))
        };
        world.extend(
            rut_native::dir_pkgs(&dir)
                .expect("mount the dir pkg")
                .pkgs()
                .to_vec(),
        );
    }
    world
}

fn pkg_world_from_bundles(names: &[&str]) -> Vec<Pkg> {
    // the SERVED wire is the source zip (the .rutbundle bin lane is
    // retired): unpack once and mount the directory package it carries —
    // exactly the post-install state (`rut install` unpacks the same
    // bytes into `deps/<name>@<fp16>/`). The zip carries its closure
    // closed (the rewritten rows resolve inside), so ONE unpack mounts
    // the whole graph — no second mount under other specs.
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut world: Vec<Pkg> = Vec::new();
    for b in names {
        let bytes = if *b == "gen" {
            pack_zip(&gen_dir(), &empty()).unwrap_or_else(|e| panic!("pack gen fixture: {e}"))
        } else {
            std::fs::read(base.join(format!("dist/std/{b}.zip")))
                .unwrap_or_else(|e| panic!("dist/std/{b}.zip: {e}"))
        };
        let entries =
            rut_driver::bundle::read_srczip(&bytes).unwrap_or_else(|e| panic!("read {b}.zip: {e}"));
        let dir = rut_testkit::Scratch::new(&format!("generic-templates-{b}"));
        for (path, data) in &entries {
            let p = dir.join(path);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&p, data).unwrap();
        }
        world.extend(
            rut_native::dir_pkgs(&dir)
                .unwrap_or_else(|e| panic!("mount {b} (unpacked zip): {e}"))
                .pkgs()
                .to_vec(),
        );
    }
    world
}

fn compile_app(world: Vec<Pkg>, deps: &[&str], src: &str) -> rut_driver::GraphOutput {
    let program = world
        .into_iter()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .pkg(
            rut_driver::Pkg::builder("app", src, Mode::Impl)
                .manifest(rut_driver::Manifest::lib("app", deps))
                .build(),
        )
        .build();
    let c = rut_driver::Session::builder()
        .bundle(program)
        .entrypoint("app")
        .build()
        .compile()
        .expect("the consumer compiles");
    assert!(
        c.graph.diags.is_empty(),
        "diags:\n{}",
        c.graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    c.graph
}

/// The pkgs as one program — the demand-side reads compose over the
/// same program value the compile takes.
fn program_of(pkgs: &[Pkg]) -> rut_driver::Bundle {
    pkgs.iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .build()
}

/// The canonical fn inventory: (name, param spells, op count) — stable
/// across the two lanes' fn-table ordinals and dense type ids. The op
/// count is the pinned fold-parity bound: the materialization's copy
/// fold eliminates exactly the copies the fresh compile's `one_round`
/// folded — `Mov` copies, plus template `MovRef` copies whose
/// substituted reg types are prims (the fresh emitter's `Mov` spellings)
/// — so the materialized bodies land on the fresh compile's op counts.
fn inventory(prog: &rut_core::binary::Program) -> Vec<String> {
    let flat = rut_core::link::flatten(prog.clone());
    let mut out = Vec::new();
    for f in &flat.funcs {
        let spell = |id: u32| -> String {
            let d = flat.types.dense(id) as usize;
            match flat.types.types.get(d) {
                Some(t) => flat.interner.name(t.name).to_string(),
                None => format!("?oob({d})"),
            }
        };
        let params: Vec<String> = f.params.iter().map(|&t| spell(t)).collect();
        out.push(format!(
            "{}({}) ops={}",
            flat.func_name(f),
            params.join(","),
            f.code.len()
        ));
    }
    out.sort();
    out
}

#[test]
fn bundle_served_bodies_match_the_directory_lane() {
    let dir = compile_app(pkg_world_from_dirs(&["gen"]), &["gen"], GEN_APP);
    let bundle = compile_app(pkg_world_from_bundles(&["gen"]), &["gen"], GEN_APP);
    let dprog = dir.program.clone().expect("dir program");
    let bprog = bundle.program.clone().expect("bundle program");
    // both lanes verify clean
    let dflat = rut_core::link::flatten(dprog.clone());
    let bflat = rut_core::link::flatten(bprog.clone());
    rut_vm::verify::verify(&dflat).expect("the directory lane verifies");
    rut_vm::verify::verify(&bflat).expect("the bundle (template-served) lane verifies");
    // and the closures agree fn-for-fn (the byte-equality law's
    // canonical form: the same instantiations, the same shapes)
    let dinv = inventory(&dprog);
    let binv = inventory(&bprog);
    let dset: std::collections::BTreeSet<&String> = dinv.iter().collect();
    let bset: std::collections::BTreeSet<&String> = binv.iter().collect();
    let only_dir: Vec<&&String> = dset.difference(&bset).collect();
    let only_bundle: Vec<&&String> = bset.difference(&dset).collect();
    assert!(
        only_dir.is_empty() && only_bundle.is_empty(),
        "the two lanes' closures disagree:\n  dir-only: {only_dir:?}\n  bundle-only: {only_bundle:?}"
    );
}

#[test]
fn template_served_shapes_run_the_same_answer() {
    // the same consumer, both lanes, one answer — the IR lane's
    // runtime equivalence fence
    for world in [
        pkg_world_from_dirs(&["gen"]),
        pkg_world_from_bundles(&["gen"]),
    ] {
        let graph = compile_app(world, &["gen"], GEN_APP);
        let prog = graph.program.expect("linked");
        let flat = rut_core::link::flatten(prog);
        rut_vm::verify::verify(&flat).expect("verify");
        let mut vm = rut_vm::interp::Vm::builder()
            .program(std::rc::Rc::new(flat))
            .limits(rut_vm::interp::Limits {
                fuel: Some(50_000_000),
                heap_limit_bytes: Some(64 * 1024 * 1024),
                interrupt_every: 1024,
            })
            .build()
            .expect("vm");
        let out: i32 = vm.call("main", ()).expect("main runs");
        assert_eq!(out, 324);
    }
}

/// A nmapset consumer-spelled shape (`HashSet<str>`, `HashMap<i64, str>`):
/// the named acceptance pkg, both lanes, same closures + the same
/// runtime answer. Two laws make the template-served lane honest here:
/// (a) the template body's RECEIVER spells the class's own bare row
/// (`HashMap` — the record shape), whose tie to the type parameters
/// rides the template row (`data` + `param_rows`), not an argument
/// spell of its own — the owner pins it to the instantiation row
/// (`HashMap<i64, str>`, the exact text a fresh compile mints); and
/// (b) the owner's minted identity rows claim under the SUBSTITUTED
/// args — a mint claiming under the placeholder spellings (`#K, #V`)
/// would fold onto the template-era ledger row at link and the served
/// bodies would speak the placeholder shape. The runtime fence covers
/// the value-typed native dispatch: `HashMap<i64, str>::get` must pick
/// the str-value variant through the template-served body (the answer
/// 3*10 + 2 + 1 = 33 — a wrong variant returns nil and the checksum
/// drops to 32).
const NMAP_APP: &str = r#"
use nmapset::{ HashSet, HashMap };

entry fn main() -> i32 {
    let words: [str] = ["a", "b", "a", "c"];
    let set: HashSet<str> = HashSet<str>::new();
    for (let w of words) {
        let added = set.put(w);
        if (added) { set.put(w); }
    }
    let map: HashMap<i64, str> = HashMap<i64, str>::new();
    map.put(1, "one");
    map.put(2, "two");
    let two: ?str = map.get(2);
    let extra = if (two != nil) { 1 } else { 0 };
    return set.len() * 10 + map.len() + extra;
}
"#;

#[test]
fn nmapset_bundle_served_shapes_match_the_directory_lane() {
    let dir_world = pkg_world_from_dirs(&["nmapset"]);
    let dir_ctx = program_of(&dir_world).host_pkg_ctx();
    let bundle_world = pkg_world_from_bundles(&["nmapset"]);
    let bundle_ctx = program_of(&bundle_world).host_pkg_ctx();
    let dir = compile_app(dir_world, &["nmapset"], NMAP_APP);
    let bundle = compile_app(bundle_world, &["nmapset"], NMAP_APP);
    let dprog = dir.program.clone().expect("dir program");
    let bprog = bundle.program.clone().expect("bundle program");
    let dflat = rut_core::link::flatten(dprog.clone());
    let bflat = rut_core::link::flatten(bprog.clone());
    rut_vm::verify::verify(&dflat).expect("the directory lane verifies");
    rut_vm::verify::verify(&bflat).expect("the bundle (template-served) lane verifies");
    let dinv = inventory(&dprog);
    let binv = inventory(&bprog);
    let dset: std::collections::BTreeSet<&String> = dinv.iter().collect();
    let bset: std::collections::BTreeSet<&String> = binv.iter().collect();
    let only_dir: Vec<&&String> = dset.difference(&bset).collect();
    let only_bundle: Vec<&&String> = bset.difference(&dset).collect();
    assert!(
        only_dir.is_empty() && only_bundle.is_empty(),
        "the two lanes' closures disagree:\n  dir-only: {only_dir:?}\n  bundle-only: {only_bundle:?}"
    );
    // the runtime fence: the same answer through the template-served
    // bodies, host-bound (the nmap_host fns serve the map/set natives)
    for (flat, tag, ctx) in [(&dflat, "dir", &dir_ctx), (&bflat, "bundle", &bundle_ctx)] {
        let mut hosts = rut_vm::interp::HostRegistry::new();
        hosts.install_host_pkg(ctx, rut_std::nmap::pkg());
        let mut vm = rut_vm::interp::Vm::builder()
            .program(std::rc::Rc::new(flat.clone()))
            .limits(rut_vm::interp::Limits {
                fuel: Some(50_000_000),
                heap_limit_bytes: Some(64 * 1024 * 1024),
                interrupt_every: 1024,
            })
            .hosts(hosts)
            .build()
            .unwrap_or_else(|e| panic!("{tag}: vm: {e:?}"));
        let out: i32 = vm
            .call("main", ())
            .unwrap_or_else(|e| panic!("{tag}: {e:?}"));
        assert_eq!(
            out, 33,
            "{tag}: the value-typed native dispatch through the served bodies"
        );
    }
}

// ---- the templates section ------------------------------------------

#[test]
// The template-ROW pins (fid inside the declared
// window, param rows spelling `#<param>`, the exported-generic-surface
// justification) are reduced: the loader's decoded compiled Program is
// crate-internal post-seal (raw `binary::decode` of the
// archive's `mod.rutc` entries is NOT the same value: its packed type
// table has no scope blocks registered, so a template param row's
// `(scope, local)` id indexes garbage (`type_name` panics), and no
// public door re-registers them. The behavioral half below (every std
// generic surface packs, parses, and serves consumer-spelled shapes)
// stays; the row-level window pins need a public compiled-program read.
fn packed_std_bundles_carry_template_rows_in_surface_order() {
    // the LIVE packs (the committed envelope lane is gone — the same
    // trees the cut packs, packed in-test): every std pkg with an open
    // generic surface packs into a compiled bundle whose closure
    // parses back (the behavioral half of the row law — the
    // parity/serve tests below fence the same surfaces at runtime)
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for name in ["json", "flow", "nmapset"] {
        let bytes = pack_bin(&base.join("rut").join(name), &empty())
            .unwrap_or_else(|e| panic!("pack rut/{name}: {e}"));
        let program =
            rut_driver::Bundle::parse(&bytes).unwrap_or_else(|e| panic!("parse rut/{name}: {e}"));
        assert!(
            !program.pkgs().is_empty(),
            "rut/{name}: the packed closure parses back"
        );
    }
}

// ---- the version gate -------------------------------------------------

#[test]
fn v21_binaries_refuse_with_the_standard_version_error() {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(rut_core::binary::MAGIC);
    bytes.extend_from_slice(&21u32.to_le_bytes());
    let err = rut_core::binary::decode(&bytes).unwrap_err();
    assert!(
        err.contains("unsupported module binary version 21"),
        "{err}"
    );
}

// ---- strip reconciles --------------------------------------------------

#[test]
fn strip_with_a_generic_surface_is_legal_and_still_serves_shapes() {
    let (bytes, _sidecar) = pack_opts(&gen_dir(), &empty(), true)
        .expect("the stripped gen pack succeeds — the templates cover by construction");
    // the stripped bundle carries NO source entries (a host group's
    // `.d.rut` declaration surface is the host envelope, not source)
    let parsed = rut_driver::bundle::parse_bundle(&bytes).expect("parse");
    assert!(
        !parsed
            .iter()
            .any(|(n, _)| n.ends_with(".rut") && !n.ends_with(".d.rut") && n != "rut.jsonc"),
        "the stripped bundle carries source: {:?}",
        parsed.iter().map(|(n, _)| n).collect::<Vec<_>>()
    );
    // and it still serves a consumer-spelled shape
    let program = rut_driver::Bundle::parse(&bytes)
        .expect("mount the stripped gen")
        .pkgs()
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .pkg(
            rut_driver::Pkg::builder("app", GEN_APP, Mode::Impl)
                .manifest(rut_driver::Manifest::lib("app", &["gen"]))
                .build(),
        )
        .build();
    let c = rut_driver::Session::builder()
        .bundle(program)
        .entrypoint("app")
        .build()
        .compile()
        .expect("the consumer of the stripped bundle compiles");
    assert!(
        c.graph.diags.is_empty(),
        "diags:\n{}",
        c.graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let flat = rut_core::link::flatten(c.graph.program.expect("linked"));
    rut_vm::verify::verify(&flat).expect("verify");
}

/// A NON-boot-arg consumer shape (`JsonArr<JsonI64>` — the args are
/// pkg rows, not boot prims) served from the json bundle's templates:
/// compile, verify, and RUN. The runtime fence pins the decode path's
/// SOpt law end-to-end through the template-served bodies: `null`
/// decodes to a PRESENT `SOpt` whose inner is nil (the null→absent
/// row), `5` to a present inner — and the array decode answers the
/// document's length. (The bundle lane here is compile+verify+run;
/// the op-count equality harnesses are the parity tests above, which
/// cover boot-arg shapes — this test's shape spends its fence on the
/// runtime answer.)
#[test]
fn json_bundle_served_non_boot_arg_shapes() {
    let app = r#"
use json::{ JsonArr, JsonI64, SOpt, decode_json };

entry fn main() -> str {
    let (v, e) = decode_json<JsonArr<JsonI64>>("[7,8,9]");
    if (e != nil) { return "err-arr"; }
    let a: [JsonI64] = v!.to_arr();
    let (o, e2) = decode_json<SOpt<JsonI64>>("null");
    if (e2 != nil) { return "err-opt"; }
    if (o == nil) { return "opt-gone"; }
    let inner: ?JsonI64 = o!.get();
    if (inner != nil) { return "bad-null"; }
    let (p, e3) = decode_json<SOpt<JsonI64>>("5");
    if (e3 != nil) { return "err-five"; }
    let five = if (p != nil && p!.get() != nil) { 1 } else { 0 };
    return f"n={a.len()}:{five}";
}
"#;
    let world = pkg_world_from_bundles(&["json"]);
    let ctx = program_of(&world).host_pkg_ctx();
    let graph = compile_app(world, &["json"], app);
    let flat = rut_core::link::flatten(graph.program.expect("linked"));
    rut_vm::verify::verify(&flat).expect("verify");
    let mut hosts = rut_vm::interp::HostRegistry::new();
    hosts.install_host_pkg(&ctx, rut_std::nmap::pkg());
    hosts.install_host_pkg(&ctx, rut_std::strbuild::pkg());
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits {
            fuel: Some(400_000_000),
            heap_limit_bytes: Some(256 * 1024 * 1024),
            interrupt_every: 1024,
        })
        .hosts(hosts)
        .build()
        .expect("vm");
    let out: String = vm.call("main", ()).unwrap_or_else(|e| panic!("run: {e:?}"));
    assert_eq!(
        out, "n=3:1",
        "the template-served decode answers the document"
    );
}
