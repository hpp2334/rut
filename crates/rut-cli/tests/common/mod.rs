//! The crate's one test-fixture home: a scratch `RUT_HOME` guard, the
//! project writers, and the store's layout observers — no test module
//! defines its own copy.
//!
//! The layout twins below are observation only: the address law is
//! `FileDepot`'s private layout, so the prod lanes never spell it; the
//! fixtures spell it to OBSERVE what the depot laid.

#![allow(dead_code)] // the shared fixture home: each suite uses its subset

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use rut_driver::{Depot, EntryMeta};

use rut_cli::logic::deps::store;

/// A test's scratch directory.
pub fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-cache-{tag}"))
}

/// A temp `$RUT_HOME` for the test's lifetime — the store lanes never
/// touch the real `~/.rut`. Mutating the process env here is safe
/// under nextest's one-process-per-test model (the suite's runner),
/// which is the only runner this repo uses.
pub struct Home(rut_testkit::Scratch);

impl Home {
    pub fn new(tag: &str) -> Home {
        let d = scratch(tag);
        std::env::set_var("RUT_HOME", &*d);
        Home(d)
    }

    /// The scratch home's directory.
    pub fn dir(&self) -> &Path {
        &self.0
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        std::env::remove_var("RUT_HOME");
    }
}

/// Write `text` at `dir/rel`, creating the parents.
pub fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

// ---- the layout twins (observation only) ----
//
// The address law is `FileDepot`'s private layout; the prod lanes
// never spell it (the depot owns the reads). These fixtures spell
// it only to OBSERVE what the depot laid — the same twins the
// url-deps suite keeps.

/// `<name>@<sha256[:16]>` — the pin IS the address, lowercase.
pub fn store_dir(name: &str, pin: &str) -> String {
    let pin = pin.to_ascii_lowercase();
    format!("{name}@{}", &pin[..pin.len().min(16)])
}

/// `<rut_home>/deps` — the store root.
pub fn store_root() -> PathBuf {
    PathBuf::from(rut_native::rut_home()).join("deps")
}

/// The store dir for one pinned row: `<deps>/<spec>@<pin16>/`.
pub fn store_dep_dir(spec: &str, pin: &str) -> PathBuf {
    store_root().join(store_dir(spec, pin))
}

/// A dep dir's meta, parsed — `None` on any absence or parse
/// refusal.
pub fn store_meta_of(dir: &Path) -> Option<EntryMeta> {
    let text = std::fs::read_to_string(dir.join("meta.json")).ok()?;
    EntryMeta::parse(&text).ok()
}

/// The depot's vouching read over the real home — the staged tree
/// (the read lane's twin of the store hit: the meta vouches, the
/// reader never re-hashes).
pub fn store_hit(spec: &str, url: &str, pin: &str) -> Option<Vec<(String, Vec<u8>)>> {
    let mut fs = rut_native::Disk::new();
    let depot = store::depot(&mut fs).ok()?;
    depot.entry(spec, pin, url).map(|e| e.tree().to_vec())
}

/// A leaf package packed through the one packer — the served source
/// zip.
pub fn leaf_zip(tag: &str, name: &str, body: &str) -> Vec<u8> {
    let dir = scratch(tag);
    write(&dir, "rut.jsonc", &format!(r#"{{"name": "{name}"}}"#));
    write(&dir, "src/index.rut", body);
    let fs = rut_native::Disk::new();
    let depot = rut_native::MemDepot::new();
    rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&rut_native::resolve_cwd(&dir).expect("resolve dir"))
        .expect("pack the leaf")
        .bytes()
        .to_vec()
}

/// A hello-world package directory.
pub fn hello_world(tag: &str) -> rut_testkit::Scratch {
    let dir = scratch(tag);
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(
        &dir,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    dir
}

/// A project whose lock pins `rows` — the eviction law's input
/// (the poisoning entry is always lock-referenced).
pub fn locked_project(tag: &str, rows: &[(&str, &str, &str)]) -> rut_testkit::Scratch {
    let dir = scratch(tag);
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &dir,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    let lock = rut_driver::LockFile::from_rows(
        rows.iter()
            .map(|(pkg, url, sha)| rut_driver::LockRow {
                pkg: (*pkg).into(),
                version: None,
                url: (*url).into(),
                sha256: (*sha).into(),
            })
            .collect(),
    );
    write(&dir, "rut.lock", &rut_driver::render_lock(&lock));
    dir
}

/// The publish lane as install spells it: the tree derived from the
/// artifact bytes, then the depot's `put` — one lane, the store's own
/// door.
pub fn publish(
    depot: &mut rut_driver::FileDepot<'_>,
    spec: &str,
    url: &str,
    bytes: &[u8],
) -> Result<EntryMeta, String> {
    store::publish(depot, spec, url, bytes)
}

// ---- the new-engine harness shared by the compile-and-run suites ----

/// The `ink` logger package as a parsed source bundle (the packer's
/// own bytes through the test kit's one door).
pub fn ink_bundle() -> rut_driver::Bundle {
    rut_driver::Bundle::parse(&rut_testkit::package_zip("ink")).expect("the ink package zip parses")
}

/// Add every package of `bundle` to the compose builder (the bundle's
/// root package included as a library row).
pub fn mount_bundle(
    mut program: rut_driver::BundleBuilder,
    bundle: &rut_driver::Bundle,
) -> rut_driver::BundleBuilder {
    for p in bundle.pkgs() {
        program = program.pkg(p.clone());
    }
    program
}

/// The bare package heads a source imports (`from "name"` and
/// `import "name"`), skipping relative/own-package paths and `builtin`.
/// Test worlds declare manifest edges from their real imports so the
/// compiler's package-cycle law never sees a synthetic cycle.
pub fn imported_heads(src: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = src;
    while let Some(pos) = rest.find("from \"") {
        let after = &rest[pos + 6..];
        let Some(end) = after.find('"') else { break };
        let name = &after[..end];
        if !name.starts_with('.') && !name.starts_with('@') && name != "builtin" {
            let name = name.to_string();
            if !out.contains(&name) {
                out.push(name);
            }
        }
        rest = &after[end + 1..];
    }
    let mut rest = src;
    while let Some(pos) = rest.find("import \"") {
        let after = &rest[pos + 8..];
        let Some(end) = after.find('"') else { break };
        let name = &after[..end];
        if !name.starts_with('.') && !name.starts_with('@') && name != "builtin" {
            let name = name.to_string();
            if !out.contains(&name) {
                out.push(name);
            }
        }
        rest = &after[end + 1..];
    }
    out
}

/// Compile a composed bundle and require a clean diagnostic panel —
/// panicking with the rendered diagnostics on refusal.
pub fn compile_clean(program: rut_driver::Bundle) -> rut_driver::CompiledRun {
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the program composes");
    assert!(
        compiled.diags().is_empty(),
        "unexpected diags:\n{}",
        compiled.render_diags()
    );
    compiled
}

/// The CLI test harness's one compiled-module cache, owned by this test
/// module. It is backed by the shared workspace `.rut-wt-cache` directory
/// across processes; isolated tests that need their own directory use
/// `DiskModuleCache::with_root` explicitly.
pub fn test_module_cache() -> Arc<dyn rut_wasmtime::ModuleCache> {
    static CACHE: OnceLock<Arc<dyn rut_wasmtime::ModuleCache>> = OnceLock::new();
    CACHE
        .get_or_init(|| Arc::new(rut_testkit::DiskModuleCache::new().expect("disk cache")))
        .clone()
}

/// Build the native wasmtime engine from a compiled program under a
/// provider policy and limits, using the injected module cache.
pub fn build_engine(
    cache: &Arc<dyn rut_wasmtime::ModuleCache>,
    compiled: rut_driver::CompiledRun,
    policy: rut_host::ProviderPolicy,
    fuel: u64,
    heap_limit_bytes: Option<u64>,
) -> rut_wasmtime::Engine {
    let input = compiled
        .into_engine_input()
        .expect("the compile emitted an engine input");
    let limits = rut_host::Limits {
        fuel,
        cancel_fuel: 1_000_000,
        heap_limit_bytes,
    };
    rut_wasmtime::Engine::builder(input)
        .module_cache(cache.clone())
        .provider_policy(policy)
        .limits(limits)
        .build()
        .expect("the engine boots")
}

/// Drive pending work to idle (the CLI drive lane's loop, bounded).
pub fn drive_idle(engine: &mut rut_wasmtime::Engine) -> Result<(), rut_host::Trap> {
    use rut_host::HostEngine as _;
    let mut turns = 0usize;
    loop {
        match engine.drive(rut_host::Wait::Block)? {
            rut_host::DriveOutcome::Idle => return Ok(()),
            rut_host::DriveOutcome::Blocked { .. } => {
                turns += 1;
                if turns > 1_000_000 {
                    return Err(rut_host::Trap::new(
                        rut_host::TrapKind::Busy,
                        "driver made no progress",
                    ));
                }
            }
            rut_host::DriveOutcome::Unwakeable => {
                return Err(rut_host::Trap::new(
                    rut_host::TrapKind::UnwakeablePending,
                    "pending work has no wake source",
                ));
            }
        }
    }
}

/// Compile a program with the ink logger mounted and an extra package
/// closure, then a helper to call an offer with no args and collect
/// stdout lines. Used by the flow/member suites.
pub fn run_program_main(
    program: rut_driver::Bundle,
    policy: rut_host::ProviderPolicy,
    fuel: u64,
    heap_limit_bytes: Option<u64>,
) -> Result<(Vec<String>, u64), (rut_host::TrapKind, String)> {
    use rut_host::HostEngine as _;
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .map_err(|e| (rut_host::TrapKind::Invalid, e.message))?;
    if !compiled.diags().is_empty() {
        return Err((
            rut_host::TrapKind::Invalid,
            format!("compile diags:\n{}", compiled.render_diags()),
        ));
    }
    let cache = test_module_cache();
    let mut engine = build_engine(&cache, compiled, policy, fuel, heap_limit_bytes);
    let res = engine
        .call_offer::<_, ()>("main", ())
        .map_err(|t| (t.kind, t.message));
    let lines = engine.take_output_lines();
    if res.is_ok() {
        if let Err(t) = drive_idle(&mut engine) {
            return Err((t.kind, t.message));
        }
    }
    let mut all = lines;
    all.extend(engine.take_output_lines());
    res.map(|()| (all, engine.fuel_used()))
}
