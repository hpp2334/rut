//! The run chain — TWO LANES over ONE closure (survey §2.4), both
//! spelled as offers:
//!
//! THE MANIFEST (the native lane's truth): `rut/biz/` is the project
//! root — the TWO-PACKAGE law's biz side — and every package it names
//! (ui, and through ui pouch/nmapset/nmap_host) is walked by
//! [`walk_dir`] over the primed closed world (`std_depot`;
//! dist/std plays the depot — the PINNED artifacts, so no gate
//! networks). The four passes run FOR
//! REAL. The manifest, not a Rust fn, is the pkg list. [`probe_dir`]
//! walks a test probe the same way.
//!
//! THE MIRROR (the wasm lane): wasm has no filesystem, so
//! [`mirror_pkgs`] offers the same closure by hand — one [`Pkg`] per
//! package, the same mount properties the manifests state, everything
//! `include_str!`/`include_bytes!` (the rut-wasm ink/ink_host
//! precedent). Nothing here knows the app's SOURCE: the root's TREE
//! crosses the ABI (loader.js hands over the module rows wire) and
//! [`compile_app`] compiles it as the root.
//!
//! `tests/mount_lane.rs` (the P3 proof) pins the two lanes to the same
//! mounted-name set, the same host surface, and the same compiled
//! binary. The `limits()`/compile halves below are shared by both
//! lanes.
//!
//! THE HOST DECL SURFACE: `web.d.rut` lives in `web/` as a proper host
//! pkg (the shape law folded it in; it still rides NO deps row — the
//! two-package law's count is unchanged, and the host crossing is not
//! a mounted package). BOTH lanes offer it by hand: the embedder
//! offers what the closure uses — [`web_pkg`], already part of every
//! `*_run` chain here. The DECLARATION is structural: `web` has no
//! artifact and no pathable row, so the consumers that name it (the
//! app root, ui, the crossing harness) carry a presence-only deps row
//! stamped in Rust (`declare_web`) — the hand lane's only spelling
//! while the pathless-descriptor grammar stays deferred.
//!
//! What died here before this file's current shape: the old
//! concatenation module (ONE module fabricated from the store
//! and t1 sources) — dep-kinds landed and the workaround's reason was
//! gone (survey §2.5, P1/P2/P3). What the
//! TWO-PACKAGE law retired on top: the sixteen per-concept manifests —
//! t1's three, the components' eight, the store's three, the app's
//! three — merged into ui (framework) and biz (domain + app), one
//! module each, because rut's landed visibility is `pub` or
//! module-private and each layer keeps its privates private for real
//! in one file.

use rut_ast::parser::Mode;
use rut_core::binary::Program;
use rut_driver::{Compiled, Pkg, SessionBuilder};
use std::collections::BTreeMap;

// ---- the packages, embedded verbatim --------------------------------
// The mirror reads the SAME files the manifest names. wasm32 has no
// filesystem, so everything rides `include_str!` — one code path for
// both lanes, the ink/pouch precedent.

/// The `web` pkg's surface, verbatim — the contract the bodies bind.
pub const WEB_D_RUT: &str = include_str!("../web/src/web.d.rut");

// the url-dep mounts, from the COMMITTED CDN artifacts — the std-v26
// SOURCE ZIPS the locks pin (the sha256 is law at the mount door).
// THE OFFER LAW: the mirror mounts `Bundle::parse_srczip` per
// artifact — the in-memory twin of the walk's cache lane over the
// SAME bytes, so both lanes compile the same mounted programs
// (mount_lane's byte pin; the old bundle twin's pack-closure
// subtleties are gone — source in, source compiled, both sides).
// nmap_host rides INSIDE nmapset.zip as the embedded
// `deps/nmap_host@<fp16>/` group — the std lane's own host-pkg
// treatment (the calc_host precedent: a host surface ships in its
// consumer's zip, no standalone artifact) — its identity verified
// against the group's bytes at the mount; its BODIES still cross as
// the embedder's registration (`rut_std::nmap::pkg()`, the offer
// lane's install below).
// the PINNED envelope (`dist/std`) — the same bytes the offline
// cache primes below, so the mirror's offers and the manifest lane's
// walk ride ONE wire; the committed pins name the std-v26 bytes
// (pack-std --check's mirror == envelope is the byte law).
const POUCH_ZIP: &[u8] = include_bytes!("../../../dist/std/pouch.zip");
const NMAPSET_ZIP: &[u8] = include_bytes!("../../../dist/std/nmapset.zip");

// the module trees, verbatim: root + every mounted child — the
// mirror's whole job is an independent embedder spelling what the
// manifest's `mod` declarations say (mount_lane pins the two together)
const UI_ROOT: &str = include_str!("../rut/ui/src/mod.rut");
const UI_STORE: &str = include_str!("../rut/ui/src/store/mod.rut");
const UI_WIDGET: &str = include_str!("../rut/ui/src/widget/mod.rut");
const UI_LOWERING: &str = include_str!("../rut/ui/src/lowering/mod.rut");
const UI_DIFF: &str = include_str!("../rut/ui/src/diff/mod.rut");
const UI_COMPONENTS: &str = include_str!("../rut/ui/src/components/mod.rut");
const BIZ_ROOT: &str = include_str!("../rut/biz/src/mod.rut");
const BIZ_DOMAIN: &str = include_str!("../rut/biz/src/domain/mod.rut");
const BIZ_WORLD: &str = include_str!("../rut/biz/src/world/mod.rut");
const BIZ_APP: &str = include_str!("../rut/biz/src/app/mod.rut");

/// One mounted child module — the mirror's `mod NAME;` edge, spelled
/// as the loader would mount it (the vis carried faithfully).
fn child_mod(path: &str, vis: rut_ast::Vis, text: &str) -> (String, rut_driver::ModSource) {
    (
        path.to_string(),
        rut_driver::ModSource {
            path: path.to_string(),
            vis,
            text: text.to_string(),
            file: "mod.rut".to_string(),
        },
    )
}

/// The structural `web` row — the declaration law's answer for the
/// embedder-registered host decl surface. `web` has no artifact and no
/// path/url (a WALKED run can't mount it; the embedder offers the
/// surface itself), so a consumer that `use web::` declares it with a
/// PRESENCE-ONLY deps row stamped onto the parsed manifest in Rust —
/// the same empty-descriptor shape [`rut_driver::Manifest::lib`]
/// spells, and the one spelling rut.jsonc text cannot carry (the
/// grammar still refuses a pathless descriptor; the grammar change
/// stays deferred). Declarations bound uses, never the reverse: the
/// row is legal on a consumer even before any law fires.
fn declare_web(mut m: rut_driver::Manifest) -> rut_driver::Manifest {
    m.deps.entry("web".to_string()).or_default();
    m
}

/// The specs that name `web` in this project — the walk lane stamps
/// [`declare_web`] onto exactly these walked manifests (their
/// rut.jsonc text cannot carry the row). The WALK is native-only, so
/// the table rides its cfg (the wasm lane offers the surface itself).
#[cfg(not(target_arch = "wasm32"))]
const WEB_CONSUMERS: [&str; 3] = ["app", "ui", "harness"];

/// ui's manifest, from its REAL rut.jsonc (the same text the walk lane
/// parses — one source of truth) plus the structural `web` row: ui is
/// a NON-ROOT library pkg whose diff layer crosses `web::*`.
fn ui_manifest() -> rut_driver::Manifest {
    declare_web(
        rut_driver::parse_manifest(include_str!("../rut/ui/rut.jsonc"))
            .expect("the ui manifest is valid"),
    )
}

/// biz's manifest, from its REAL rut.jsonc (the root's own — its
/// `name` is the ABI spec `app`) plus the structural `web` row: the
/// app shell crosses `tim_after`. `pub(crate)`: the WASM lane's
/// `boot_page` (`web_dom.rs`) states the SAME declaration for the
/// handed-over rows — nameability is declaration-scoped, so an app
/// pkg composed without its manifest refuses its own `use ui::` /
/// `use web::` crossings at the link.
pub(crate) fn biz_manifest() -> rut_driver::Manifest {
    declare_web(
        rut_driver::parse_manifest(include_str!("../rut/biz/rut.jsonc"))
            .expect("the biz manifest is valid"),
    )
}

/// ui's module tree, offered whole: the root module plus its five
/// mounted children (all `pub mod` — biz crosses into each). The pkg
/// rides its real manifest (`ui_manifest`) — the mirror states the
/// same declaration the walk reads.
pub fn ui_pkg() -> Pkg {
    let mods: std::collections::BTreeMap<String, rut_driver::ModSource> = [
        child_mod("store", rut_ast::Vis::Pub, UI_STORE),
        child_mod("widget", rut_ast::Vis::Pub, UI_WIDGET),
        child_mod("lowering", rut_ast::Vis::Pub, UI_LOWERING),
        child_mod("diff", rut_ast::Vis::Pub, UI_DIFF),
        child_mod("components", rut_ast::Vis::Pub, UI_COMPONENTS),
    ]
    .into();
    Pkg::builder("ui", UI_ROOT, Mode::Impl)
        .children(mods)
        .manifest(ui_manifest())
        .build()
}

/// biz's module tree, offered whole: the root module (the law header +
/// the `mod` declarations) plus its three children (`domain`/`world`
/// pub — the probe's use paths cross — `app` private). This is the
/// handed-over ABI TREE both the native mirror (mount_lane) and the
/// wasm lane (loader.js's rows wire) compose. The pkg rides its real
/// manifest (`biz_manifest`) — the root declares exactly what its
/// modules `use`.
pub fn biz_pkg() -> Pkg {
    let mods: std::collections::BTreeMap<String, rut_driver::ModSource> = [
        child_mod("domain", rut_ast::Vis::Pub, BIZ_DOMAIN),
        child_mod("world", rut_ast::Vis::Pub, BIZ_WORLD),
        child_mod("app", rut_ast::Vis::Self_, BIZ_APP),
    ]
    .into();
    Pkg::builder("app", BIZ_ROOT, Mode::Impl)
        .children(mods)
        .manifest(biz_manifest())
        .build()
}

/// The rut/ project root — the manifest lane's walk point. Native
/// only: the wasm lane has no filesystem and uses the mirror.
#[cfg(not(target_arch = "wasm32"))]
pub fn project_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("rut")
        .join("biz")
}

/// A probe's module dir — `tests/<probe>/`. Each probe under tests/ is
/// its own rut program (its own `rut.jsonc`), the manifest lane's truth
/// for the test suites exactly like `rut/` is for the app.
#[cfg(not(target_arch = "wasm32"))]
pub fn probe_dir(probe: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(probe)
}

/// The `web` host surface as a pkg — the embedder half both lanes
/// offer (the registration scope IS the package name: `web::*`, the
/// prefix every crossing's host id carries). The pkg rides the
/// structural constructor's manifest: `web` is an embedder-registered
/// surface with no artifact and no path/url, so [`rut_driver::Manifest::lib`]
/// is its only declaration spelling (it `use`s nothing — the row set
/// is empty).
pub fn web_pkg() -> Result<Pkg, String> {
    Ok(
        rut_driver::Pkg::host_surface("web", WEB_D_RUT, "web.d.rut", BTreeMap::new())?
            .manifest(rut_driver::Manifest::lib("web", &[]))
            .build(),
    )
}

/// THE MIRROR — every package `rut/biz/rut.jsonc` names, offered by
/// hand (the wasm lane; also mount_lane's comparison world): `web`
/// (the crossing surface) + `pouch` + `nmapset` (the committed CDN
/// source zips — the url-dep mounts' in-memory twin) + the embedded
/// `nmap_host` group + `ui`. Every offer rides its real manifest —
/// the same rut.jsonc text the zip carries. The ROOT is deliberately
/// absent: the app's SOURCE crosses the ABI ([`compile_app`] offers
/// and compiles it).
pub fn mirror_pkgs() -> Result<Vec<Pkg>, String> {
    // every CDN row the manifest spells, mounted from the committed
    // source zip — `Bundle::parse_srczip` over the SAME bytes the
    // walk's cache
    // lane serves, so the two offered closures are the same programs
    // (mount_lane's byte pin). The embedded nmap_host group rides
    // with its identity spec — the archive's own
    // `deps/nmap_host@<fp16>/` spelling, verified against the group's
    // bytes at the mount — and the host registration still spells the
    // bare name half (`identity::mount_name`).
    let mut pkgs = vec![web_pkg()?];
    for zip in [POUCH_ZIP, NMAPSET_ZIP] {
        let program = rut_driver::Bundle::parse_srczip(zip).map_err(|e| e.to_string())?;
        pkgs.extend(program.pkgs().iter().cloned());
    }
    pkgs.push(ui_pkg());
    Ok(pkgs)
}

/// The mirror as a run: the mirror pkgs + nmap's bodies (the listener
/// table rides the val-column row `HashMap<str, i64>` — a mounted decl
/// pkg's rows demand bodies).
pub fn mirror_run() -> Result<SessionBuilder, String> {
    let mut program = rut_driver::Bundle::builder();
    for p in mirror_pkgs()? {
        program = program.pkg(p);
    }
    Ok(rut_driver::Session::builder()
        .bundle(program.build())
        .host(rut_std::nmap::pkg()))
}

/// dist/std plays the depot: the pinned artifacts prime a
/// closed-world [`rut_native::MemDepot`] (the dep is data — the
/// artifact bytes and their extracted tree; the sha derives at the
/// put), and every manifest-lane walk rides it — a miss NEVER
/// touches the network, so the gate cannot network by construction.
/// The pin's bytes are the committed bytes (`pack-std --check` green);
/// the CDN is only the human lane.
#[cfg(not(target_arch = "wasm32"))]
fn std_depot() -> rut_native::MemDepot {
    // every manifest this example loads with deps — the app's two
    // packages and the two probes that name the std closure
    // (harness/softfail are dep-free) — walked for url rows exactly
    // like the loader's own prefetch walks
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let dist = base.join("../../dist/std");
    let mut urls = std::collections::BTreeSet::new();
    for rel in [
        "rut/biz/rut.jsonc",
        "rut/ui/rut.jsonc",
        "tests/store_probe/rut.jsonc",
        "tests/t1_harness/rut.jsonc",
    ] {
        let Ok(text) = std::fs::read_to_string(base.join(rel)) else {
            continue;
        };
        let Ok(manifest) = rut_driver::bundle::parse_manifest(&text) else {
            continue;
        };
        for desc in manifest.deps.values() {
            if let Some(url) = desc.get("url") {
                urls.insert(url.clone());
            }
        }
    }
    let mut depot = rut_native::MemDepot::new();
    for url in &urls {
        let artifact = url.rsplit('/').next().unwrap_or_default();
        let bytes = std::fs::read(dist.join(artifact))
            .unwrap_or_else(|e| panic!("the committed artifact is the depot — {artifact}: {e}"));
        let tree = match rut_native::cache_ext(url) {
            ".zip" => rut_driver::bundle::read_srczip(&bytes)
                .unwrap_or_else(|e| panic!("unzip {artifact}: {e}")),
            _ => rut_driver::bundle::parse_bundle(&bytes)
                .unwrap_or_else(|e| panic!("parse {artifact}: {e}")),
        };
        // the spec is the manifest's own key for the url — the lock's
        // `pkg` column names the same row (the dep key IS the first
        // collector's spec; these fixtures name them alike)
        let spec = artifact
            .rsplit_once('.')
            .map(|(stem, _)| stem.to_string())
            .unwrap_or_else(|| artifact.to_string());
        use rut_driver::Depot as _;
        depot
            .put(&spec, url, &bytes, &tree)
            .expect("prime the depot");
    }
    depot
}

/// The manifest lane's directory walk over the primed closed world —
/// the same embedder shape the other examples spell, with the
/// closed-world depot swapped in. Every url row is a primed depot hit,
/// so nothing ever reaches the wire. After the walk, the embedder stamps
/// the structural `web` row (`declare_web`) onto the walked
/// consumers that name the surface (`WEB_CONSUMERS`) — their
/// rut.jsonc text cannot carry it, and the embedder's registration is
/// what puts `web` in these worlds.
#[cfg(not(target_arch = "wasm32"))]
pub fn walk_dir(dir: &std::path::Path) -> Result<rut_driver::Bundle, String> {
    let depot = std_depot();
    let fs = rut_native::Disk::new();
    let key = dir.to_string_lossy().into_owned();
    // the Source-mode pack stages the closure WITHOUT compiling (the
    // no-compile discovery lane's shape); the bytes parse back as the
    // program value
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .mode(rut_driver::PackMode::Source)
        .build()
        .pack(&key)
        .map_err(|e| e.to_string())?;
    let walked = rut_driver::Bundle::parse_srczip(packed.bytes()).map_err(|e| e.to_string())?;
    let mut program = rut_driver::Bundle::builder();
    for p in walked.pkgs() {
        // the structural `web` row stamps onto the consumers that name
        // it — their rut.jsonc cannot carry the pathless descriptor
        // (the walked key fingerprints the dep's content; the bare
        // name-half is the consumer row the table spells). The walk's
        // dep keys ride CONTENT IDENTITIES (`ui@fp16` — the archive
        // group lane's law); the mirror spells BARE names, and the two
        // lanes must compile one program — so every pkg renames to its
        // bare name-half (the rename door keeps the body kind: a host
        // surface stays a host surface)
        let bare = rut_driver::bundle::identity::mount_name(p.name()).to_string();
        let stamped = WEB_CONSUMERS.contains(&bare.as_str());
        let manifest = stamped.then(|| declare_web(p.manifest().clone()));
        let p = match manifest {
            Some(m) => p.clone().named(&bare).with_manifest(m),
            None => p.clone().named(&bare),
        };
        program = program.pkg(p);
    }
    Ok(program.build())
}

/// THE MANIFEST LANE — the rut/biz project root walked for real (the
/// four passes), answered as the yield plus its root name. Offer with
/// [`offer`], compile with [`compile_walk`].
#[cfg(not(target_arch = "wasm32"))]
pub fn project() -> Result<rut_driver::Bundle, String> {
    walk_dir(&project_dir())
}

/// A probe's manifest lane — `tests/<probe>/` walked for real, the
/// probe's own manifest naming its deps (the sibling ui row stays a
/// local `path`; the std rows are pinned jsDelivr urls; the `web` head
/// rides the walk's structural stamp, see [`walk_dir`]). The softfail
/// fixture is the deliberate exception: no crossings is its point, so
/// its test loads bare.
#[cfg(not(target_arch = "wasm32"))]
pub fn probe(probe: &str) -> Result<rut_driver::Bundle, String> {
    walk_dir(&probe_dir(probe))
}

/// The embedder half every lane owns, as chain steps: the walked
/// program and the `web` surface and nmap's bodies WHEN the closure
/// declares the `nmap_host` scope (the listener table rides the
/// val-column row `HashMap<str, i64>` — a mounted decl pkg's rows
/// demand bodies; probes without the scope skip the install, the
/// blanket law's gate). The core prelude auto-offers at `.compile()`.
/// DEGRADE, never a panic: the `web` surface's lowering refusal is the
/// Err — the refusal TEXT rides the boot path's error channel (the
/// twin's harness asserts on the compile Err; the wasm boot threads it
/// to `rut_web_last_error` and the loader renders it), so a compose
/// refusal is a rendered error state, never a panic.
pub fn offer(
    mut run: SessionBuilder,
    program: &rut_driver::Bundle,
) -> Result<SessionBuilder, String> {
    let web_extra = rut_driver::Bundle::builder().pkg(web_pkg()?).build();
    run = run.bundle(clone_pkgs(&web_extra));
    run = run.bundle(clone_pkgs(program));
    if program
        .pkgs()
        .iter()
        .any(|p| rut_driver::bundle::identity::mount_name(p.name()) == "nmap_host")
    {
        run = run.host(rut_std::nmap::pkg());
    }
    Ok(run)
}

/// The walked program's pkgs, cloned into a fresh compose lane.
fn clone_pkgs(program: &rut_driver::Bundle) -> rut_driver::Bundle {
    let mut out = rut_driver::Bundle::builder();
    for p in program.pkgs() {
        out = out.pkg(p.clone());
    }
    out.build()
}

/// The declared host rows of a walked world + the `web` surface — the
/// `.d.rut` ↔ binding contract's expected table (`verify_against`).
/// DEGRADE, never a panic: a refused `web` surface contributes no rows
/// — the table answers the world's own rows, truthfully, never a
/// fabricated one — while the refusal TEXT renders through the boot
/// path that consumes the same surface ([`offer`]'s Err: a contract
/// check fed this degraded table fires its loud mismatch arm naming
/// the unbound `web` rows, and the same boot's compile half carries
/// the refusal itself).
pub fn expected_host_fns(program: &rut_driver::Bundle) -> rut_vm::interp::ExpectedHostFns {
    let mut expected = rut_driver::Bundle::builder();
    for p in program.pkgs() {
        expected = expected.pkg(p.clone());
    }
    let mut rows = expected.build().expected_host_fns();
    if let Ok(web) = web_pkg() {
        rows.extend(
            rut_driver::Bundle::builder()
                .pkg(web)
                .build()
                .expected_host_fns(),
        );
    }
    rows
}

/// Compile a run with a handed-in root pkg — the mirror lane's compile
/// half for the ABI tree (the pkg's root module is its body, its
/// `mod` children its tree). Diags are the error text; the compiled
/// run comes back (its registry carries every `.host_pkg` install).
pub fn compile_root_pkg(run: SessionBuilder, pkg: Pkg) -> Result<Compiled, String> {
    let spec = pkg.name().to_string();
    let compiled = run
        .bundle(rut_driver::Bundle::builder().pkg(pkg).build())
        .entrypoint(&spec)
        .build()
        .compile()
        .map_err(|e| format!("the app does not compile: {e}"))?;
    checked(compiled)
}

/// [`compile_root_pkg`] over the biz tree.
pub fn compile_app(run: SessionBuilder) -> Result<Compiled, String> {
    compile_root_pkg(run, biz_pkg())
}

/// Compile a walked world from its root pkg — THE MANIFEST LANE's
/// compile half ([`offer`] runs inside). The entrypoint is the FIRST
/// pkg (the mount-order law: the root mounts first; a composed program
/// carries its root there).
pub fn compile_walk(program: &rut_driver::Bundle) -> Result<Compiled, String> {
    let root = program
        .pkgs()
        .first()
        .expect("the walked world mounts its root first")
        .name()
        .to_string();
    let compiled = offer(rut_driver::Session::builder(), program)?
        .entrypoint(&root)
        .build()
        .compile()
        .map_err(|e| format!("the app does not compile: {e}"))?;
    checked(compiled)
}

/// The shared tail of both compile halves: diags are the error text,
/// and the binary must decode and verify before it is a program.
fn checked(compiled: Compiled) -> Result<Compiled, String> {
    if !compiled.graph.diags.is_empty() {
        return Err(format!(
            "the app does not compile: {}",
            compiled
                .graph
                .diags
                .iter()
                .map(|d| d.msg.clone())
                .collect::<Vec<_>>()
                .join("; ")
        ));
    }
    if compiled.graph.program.is_none() {
        return Err("the app compiled to no binary".to_string());
    }
    Ok(compiled)
}

/// The binary half of a compiled run: encode → decode → verify — the
/// same bytes a run lane would cross.
pub fn verified(compiled: &Compiled) -> Result<Program, String> {
    let prog = compiled.graph.program.as_ref().expect("checked() ran");
    let bin = rut_core::binary::encode(prog);
    let prog = rut_core::binary::decode(&bin).map_err(|e| format!("binary decode: {e}"))?;
    rut_vm::verify::verify(&prog).map_err(|e| format!("verify: {e}"))?;
    Ok(prog)
}

/// The twin's budgets (survey §5.5 — the 00-todolist numbers; each turn
/// is bounded, so latency never feeds fuel).
pub fn limits() -> rut_vm::interp::Limits {
    rut_vm::interp::Limits {
        // fuel is DISABLED for this example: fuel is an embedding-host
        // scheduling slice (a turn that outlives one parks and waits
        // for the host to resume), and this page's pump runs turns to
        // completion — a slice cap here only means long journeys die
        // mid-turn the moment the board grows past the budget (the
        // crash the long-journey tests pin). The heap limit stays: the
        // resource guard that matters is memory, not instructions.
        fuel: None,
        heap_limit_bytes: Some(4 * 1024 * 1024),
        interrupt_every: 1024,
    }
}
