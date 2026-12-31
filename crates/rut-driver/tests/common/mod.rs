//! The url-dep tests' shared harness: the closed-world fixture depot
//! (the ex-`Table` — a primed [`rut_native::MemDepot`]: one pinned row
//! per fixture url, the sha AS THE LOCK SPELLS IT — a different sha
//! misses, the pin gate by construction), the load helper over the
//! editor's dep-walk doors, and the PACK helpers over the driver's
//! [`Packer`](rut_driver::Packer) — the pack shapes the lanes' tests
//! spell (`pack_zip`, plus the depot-priming sugar
//! `pack_zip_primed`). The layer split under test everywhere it is
//! used: the CALL SITE primes HOW the depot holds bytes (here: the
//! committed fixture bytes), the PACKER owns WHAT they are — the pin
//! is lock law, vouched at the depot door on every load.

// Each test binary compiles this module separately — a helper another
// binary uses looks dead here.
#![allow(dead_code, unused_imports)]

pub mod memfs;
pub mod myhost;

use std::collections::BTreeMap;
use std::path::Path;

use rut_driver::{Depot, PackError};

/// Write `<dir>/rut.lock` pinning every url in the table to the
/// sha256 of its fixture bytes — the realistic fixture: the walk
/// vouches through the depot against the lock now, and a project that
/// fetches is a project that installed.
pub fn write_lock(dir: &Path, table: &BTreeMap<String, Vec<u8>>) {
    let rows = table
        .iter()
        .map(|(url, bytes)| rut_driver::LockRow {
            pkg: spec_of(url),
            version: None,
            url: url.clone(),
            sha256: rut_driver::EntryMeta::sha256_of(bytes),
        })
        .collect();
    std::fs::write(
        dir.join("rut.lock"),
        rut_driver::render_lock(&rut_driver::LockFile::from_rows(rows)),
    )
    .unwrap();
}

/// The fixture row's spec: the url's basename sans its artifact
/// extension — the manifest dep key the url-dep fixtures spell (the
/// lock's `pkg` column names the same row).
fn spec_of(url: &str) -> String {
    let base = url.rsplit('/').next().unwrap_or(url);
    match base.rsplit_once('.') {
        Some((stem, _)) => stem.to_string(),
        None => base.to_string(),
    }
}

/// The fixture world: url → bytes, primed into a closed-world depot on
/// demand.
pub struct Table(BTreeMap<String, Vec<u8>>);

impl Table {
    pub fn new() -> Self {
        Table(BTreeMap::new())
    }

    pub fn insert(&mut self, url: &str, bytes: Vec<u8>) {
        self.0.insert(url.to_string(), bytes);
    }

    /// The closed world over the fixture bytes: one pinned row per
    /// url — the NAME the lock's own derivation spells (the basename
    /// sans its artifact extension: the `pkg` column [`write_lock`]
    /// writes, the manifest dep key the fixtures use), the sha the
    /// put derives (the bytes' hash — the same value the lock pins),
    /// the tree the source zip's staged entries. A different sha
    /// misses.
    pub fn depot(&self) -> rut_native::MemDepot {
        let mut depot = rut_native::MemDepot::new();
        for (url, bytes) in &self.0 {
            let name = spec_of(url);
            let tree = tree_of(url, bytes);
            depot
                .put(&name, url, bytes, &tree)
                .expect("prime the depot");
        }
        depot
    }
}

impl From<BTreeMap<String, Vec<u8>>> for Table {
    fn from(map: BTreeMap<String, Vec<u8>>) -> Self {
        Table(map)
    }
}

impl From<&BTreeMap<String, Vec<u8>>> for Table {
    fn from(map: &BTreeMap<String, Vec<u8>>) -> Self {
        Table(map.clone())
    }
}

/// The empty closed world — the dep-free lanes' depot.
pub fn empty() -> rut_native::MemDepot {
    rut_native::MemDepot::new()
}

/// The packer's head over the two seams — the test's own fs instance
/// and the handed-in depot (the STATELESS-MEDIA law: the reader and
/// the depot are separate instances; the depot may borrow nothing).
pub(crate) fn packer<'a>(
    fs: &'a rut_native::Disk,
    depot: &'a dyn Depot,
) -> rut_driver::PackerBuilder<'a> {
    rut_driver::Packer::builder(fs, depot)
}

/// The SOURCE-ZIP pack — the directory packed as the source zip over
/// `depot` (the one artifact kind).
pub fn pack_zip(dir: &Path, depot: &dyn Depot) -> Result<Vec<u8>, PackError> {
    let fs = rut_native::Disk::new();
    let root = rut_native::resolve_cwd(dir).expect("resolve the package root");
    packer(&fs, depot)
        .build()
        .pack(&root)
        .map(|p| p.bytes().to_vec())
}

/// The SOURCE-ZIP pack over a depot primed from a bytes map (the depot
/// priming sugar: the map's rows prime the closed world, then the plain
/// pack runs).
pub fn pack_zip_primed(dir: &Path, map: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, PackError> {
    pack_zip(dir, &Table::from(map).depot())
}

/// The staged tree a dep artifact rides: a source zip's entries via
/// the driver's pure reader (CRC, grammar, zip64 all enforced).
pub fn tree_of(_url: &str, bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    rut_driver::bundle::read_srczip(bytes).expect("unzip the source zip")
}

/// The load lane: the fixture dir's whole closure packed as a source
/// zip and parsed back as the program value; url rows served by
/// `depot` — a miss is RECORDED on the pack's answer, the program
/// loads partial.
pub fn load(
    dir: &Path,
    depot: &dyn rut_driver::Depot,
) -> Result<rut_driver::Bundle, rut_driver::RunError> {
    load_packed(dir, depot).map(|(program, _)| program)
}

/// The same lane WITH the walk's recorded url-dep miss ledger — the
/// source lane hands the rows to its door (the editor).
pub fn load_packed(
    dir: &Path,
    depot: &dyn rut_driver::Depot,
) -> Result<(rut_driver::Bundle, Vec<rut_driver::MissingDep>), rut_driver::RunError> {
    let fs = rut_native::Disk::new();
    let root = rut_native::resolve_cwd(dir).expect("resolve the package root");
    let packed = rut_driver::Packer::builder(&fs, depot)
        .build()
        .pack(&root)
        .map_err(|e| rut_driver::RunError::law(e.to_string()))?;
    let missing = packed.missing().to_vec();
    let program = rut_driver::Bundle::parse(packed.bytes())?;
    Ok((program, missing))
}

/// The two-shape load: a module directory packed + parsed over
/// `depot`, a source-zip `.zip` parsed directly. A loose file (or any
/// other extension) is neither shape: the loud refusal.
pub fn load_path(
    path: &Path,
    depot: &dyn rut_driver::Depot,
) -> Result<rut_driver::Bundle, rut_driver::RunError> {
    if path.is_dir() {
        return load(path, depot);
    }
    if path.extension().is_some_and(|e| e == "zip") {
        let bytes = std::fs::read(path).map_err(|e| {
            rut_driver::RunError::law(format!("cannot read {}: {e}", path.display()))
        })?;
        return rut_driver::Bundle::parse(&bytes);
    }
    Err(rut_driver::RunError::law(format!(
        "{} is neither a module directory (no `rut.jsonc`) nor a source zip (`.zip`)",
        path.display()
    )))
}

/// The archive group a named pkg rode under — `deps/<name>@<fp16>`,
/// nested under its declaring package's own group when the closure is
/// deeper than one level (`deps/<m>@<fp16>/deps/<s>@<fp16>`). Tests
/// derive the identity dir from the packed entry names (the fp16 is the
/// content's, never a constant here).
#[allow(dead_code)]
pub fn dep_dir(names: &[String], pkg: &str) -> String {
    for n in names {
        let comps: Vec<&str> = n.split('/').collect();
        for (i, comp) in comps.iter().enumerate() {
            if i == 0 || comps[i - 1] != "deps" {
                continue;
            }
            if rut_driver::parse_identity(comp).is_some_and(|(n, _)| n == pkg) {
                return comps[..=i].join("/");
            }
        }
    }
    panic!("no deps/ group for `{pkg}` in the archive");
}

/// The program pkg whose bare name is `name`; single-instance worlds only.
#[allow(dead_code)]
pub fn pkg_named<'a>(program: &'a rut_driver::Bundle, name: &str) -> &'a rut_driver::Pkg {
    program
        .pkgs()
        .iter()
        .find(|p| p.name() == name)
        .unwrap_or_else(|| {
            panic!(
                "no pkg named `{name}` (mounted: {:?})",
                program.pkgs().iter().map(|p| p.name()).collect::<Vec<_>>()
            )
        })
}

// ---- the test harness facade ------------------------------------------
/// The `rut_vm`-shaped facade for the migrated suites:
/// `use common as rut_vm;` makes `rut_vm::interp::{Vm, Limits, ...}`
/// resolve to the new engine harness below.
pub mod interp {
    pub use super::{HostRegistry, Idle, Limits, TestTrap as Trap, TestVm as Vm, Wait};
    pub use rut_host::HostRet as Ret;
}

pub use rut_host::HostOpaque as OpaqueRef;
pub use rut_host::TrapKind;
pub use rut_host::Wait;
pub use TestTrap as Trap;

/// The committed repo package's pkgs from its source zip.
pub fn zip_pkgs(name: &str) -> Vec<rut_driver::Pkg> {
    let bytes = rut_testkit::package_zip(name);
    rut_driver::Bundle::parse(&bytes)
        .unwrap_or_else(|e| panic!("parse package zip {name}: {e}"))
        .pkgs()
        .to_vec()
}

/// A policy allowing every native provider declared by the given pkgs.
pub fn policy_for_pkgs(pkgs: &[rut_driver::Pkg]) -> ProviderPolicy {
    let mut policy = ProviderPolicy::new();
    for pkg in pkgs {
        for decl in &pkg.manifest().host.providers {
            if decl.kind != rut_driver::ProviderKind::Native {
                continue;
            }
            let Some(file) = pkg.providers().iter().find(|f| f.path == decl.artifact) else {
                continue;
            };
            let sha = rut_host::sha256(&file.bytes);
            policy
                .allow_native(pkg.name(), pkg.spec().hash(), sha)
                .unwrap_or_else(|e| panic!("policy_for_pkgs({}): {e}", pkg.name()));
        }
    }
    policy
}

pub fn policy_for_bundle(bundle: &rut_driver::Bundle) -> ProviderPolicy {
    policy_for_pkgs(bundle.pkgs())
}

fn to_ast_diag(d: &rut_driver::Diag) -> rut_ast::lexer::diag::Diag {
    let mut out = rut_ast::lexer::diag::Diag::new(
        rut_ast::lexer::span::Span::new(d.start, d.end),
        d.msg.clone(),
    );
    if !d.file.is_empty() {
        out.file = Some(d.file.clone());
    }
    out
}

pub fn render_diags(src: &str, diags: &[rut_driver::Diag]) -> String {
    let old: Vec<_> = diags.iter().map(to_ast_diag).collect();
    rut_ast::lexer::diag::render_diags(src, &old)
}

pub fn render_diags_grouped(
    diags: &[rut_driver::Diag],
    sources: &BTreeMap<String, &str>,
    default_label: Option<&str>,
) -> String {
    let old: Vec<_> = diags.iter().map(to_ast_diag).collect();
    rut_ast::lexer::diag::render_diags_grouped(&old, sources, default_label)
}

/// A committed fixture package with only its native provider rows kept
/// (the native engine selects a declared wasi row first even when it is
/// sync-only; the fixture policy allowlists native).
pub fn fixture_pkgs(name: &str) -> Vec<rut_driver::Pkg> {
    let bundle = rut_testkit::fixture_package(name);
    bundle
        .pkgs()
        .iter()
        .map(|p| {
            let mut manifest = p.manifest().clone();
            manifest
                .host
                .providers
                .retain(|d| d.kind == rut_driver::ProviderKind::Native);
            let files: Vec<rut_driver::ProviderFileRecord> = p
                .providers()
                .iter()
                .filter(|f| manifest.host.providers.iter().any(|d| d.artifact == f.path))
                .cloned()
                .collect();
            rut_driver::Pkg::builder(p.name(), p.src())
                .children(p.children())
                .manifest(manifest)
                .provider_files(files)
                .build()
        })
        .collect()
}

pub fn fixture_policy(name: &str) -> ProviderPolicy {
    policy_for_pkgs(&fixture_pkgs(name))
}

/// The demand rows of a bundle compiled as its own rooted program.
/// Compile and boot a whole bundle with the provider policy its native
/// provider rows require.
pub fn boot_program(
    program: rut_driver::Bundle,
    limits: Limits,
    sink: Option<Rc<RefCell<Vec<String>>>>,
) -> TestVm {
    let policy = policy_for_bundle(&program);
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the program composes");
    assert!(
        compiled.diags().is_empty(),
        "unexpected diags: {}",
        compiled.render_diags()
    );
    let mut builder = TestVm::builder()
        .program(TestProgram::from_compiled(compiled).expect("emitted"))
        .limits(limits)
        .policy(policy);
    if let Some(sink) = sink {
        builder = builder.sink(sink);
    }
    builder.build().expect("vm")
}

pub fn host_demands(bundle: &rut_driver::Bundle) -> Vec<rut_driver::HostDemandRow> {
    let compiled = rut_driver::Session::builder()
        .bundle(bundle.clone())
        .build()
        .compile()
        .expect("the bundle composes");
    compiled
        .emitted()
        .map(|e| e.host_demands.clone())
        .unwrap_or_default()
}

use rut_host::{HostArgs, HostEngine, HostRet, ProviderPolicy};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

static TEST_MODULE_CACHE: OnceLock<Arc<dyn rut_wasmtime::ModuleCache>> = OnceLock::new();

/// Test-harness-only compiled-module cache shared by the driver's test
/// binaries through the workspace-local `.rut-wt-cache` default
/// (`RUT_TEST_CACHE_DIR` overrides it). This is test state, never a
/// production hook; a test needing isolation builds its own
/// `rut_testkit::DiskModuleCache::with_root`.
pub fn test_module_cache() -> Arc<dyn rut_wasmtime::ModuleCache> {
    TEST_MODULE_CACHE
        .get_or_init(|| Arc::new(rut_testkit::DiskModuleCache::new().expect("disk cache")))
        .clone()
}

/// Build a VM over an empty-depot repo fixture with the injected module
/// cache. Compilation failures become rendered-diagnostic traps.
pub fn fixture_vm(
    dir: &Path,
    limits: Limits,
    cache: &Arc<dyn rut_wasmtime::ModuleCache>,
) -> Result<TestVm, TestTrap> {
    let loaded = load(dir, &empty()).map_err(|e| TestTrap {
        kind: rut_host::TrapKind::Invalid,
        msg: e.msg,
        site: None,
        frames: Vec::new(),
        truncated: false,
    })?;
    let program = loaded
        .pkgs()
        .iter()
        .cloned()
        .fold(
            rut_driver::Bundle::builder()
                .root(loaded.root_spec().expect("a parsed archive names its root")),
            |b, p| b.pkg(p),
        )
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .map_err(|e| TestTrap {
            kind: rut_host::TrapKind::Invalid,
            msg: e.msg,
            site: None,
            frames: Vec::new(),
            truncated: false,
        })?;
    let output = GraphOutput::from_compiled(compiled.clone());
    if !output.diags.is_empty() {
        return Err(TestTrap {
            kind: rut_host::TrapKind::Invalid,
            msg: compiled.render_diags(),
            site: None,
            frames: Vec::new(),
            truncated: false,
        });
    }
    let program = output.program.expect("linked program");
    TestVm::builder()
        .program(program)
        .limits(limits)
        .cache(cache.clone())
        .build()
}

/// Test-facing limits shape used by the migrated behavior tests.
#[derive(Clone, Debug, Default)]
pub struct Limits {
    pub fuel: Option<u64>,
    pub heap_limit_bytes: Option<u64>,
}

impl Limits {
    pub fn to_new(&self) -> rut_host::Limits {
        rut_host::Limits {
            fuel: self.fuel.unwrap_or(0),
            cancel_fuel: 1_000_000,
            heap_limit_bytes: self.heap_limit_bytes,
        }
    }
}

/// Trap in the test-facing shape.
#[derive(Debug, Clone)]
pub struct TestTrap {
    pub kind: rut_host::TrapKind,
    pub msg: String,
    pub site: Option<rut_host::TrapSite>,
    pub frames: Vec<rut_host::TrapFrame>,
    pub truncated: bool,
}

impl TestTrap {
    pub fn name(&self) -> String {
        format!("{:?}", self.kind)
    }
}

impl std::fmt::Display for TestTrap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.msg)
    }
}

fn map_trap(t: rut_host::Trap) -> TestTrap {
    TestTrap {
        kind: t.kind,
        msg: t.message,
        site: t.site,
        frames: t.frames,
        truncated: t.truncated,
    }
}

pub fn test_diag(msg: impl Into<String>) -> rut_driver::Diag {
    rut_driver::Diag {
        file: String::new(),
        start: 0,
        end: 0,
        kind: "error".into(),
        msg: msg.into(),
    }
}
pub use test_diag as TestDiagFromMessage;

#[derive(Clone, Debug)]
pub struct TestProgram {
    compiled: rut_driver::CompiledRun,
}

impl TestProgram {
    pub fn from_compiled(compiled: rut_driver::CompiledRun) -> Option<TestProgram> {
        compiled.emitted()?;
        Some(TestProgram { compiled })
    }
    pub fn compiled(&self) -> &rut_driver::CompiledRun {
        &self.compiled
    }
}

impl PartialEq for TestProgram {
    fn eq(&self, other: &Self) -> bool {
        self.compiled.dump() == other.compiled.dump()
            && self.compiled.emitted() == other.compiled.emitted()
    }
}

#[derive(Clone)]
pub struct GraphOutput {
    pub diags: Vec<rut_driver::Diag>,
    pub program: Option<TestProgram>,
}

impl GraphOutput {
    pub fn from_compiled(compiled: rut_driver::CompiledRun) -> GraphOutput {
        let mut diags = compiled.diags().to_vec();
        let mut program = if diags.is_empty() {
            TestProgram::from_compiled(compiled.clone())
        } else {
            None
        };
        if diags.is_empty() && program.is_none() {
            let msg = compiled
                .clone()
                .into_engine_input()
                .err()
                .map(|e| e.msg)
                .unwrap_or_else(|| "no emitted artifact".to_string());
            diags.push(test_diag(format!("emit: {msg}")));
            program = None;
        }
        GraphOutput { diags, program }
    }
    pub fn from_err(e: rut_driver::RunError) -> GraphOutput {
        GraphOutput {
            diags: vec![test_diag(e.msg)],
            program: None,
        }
    }
}

/// Dummy host registry (the migrated pure-rut suite registers no callbacks).
pub struct HostRegistry;

impl HostRegistry {
    pub fn new() -> HostRegistry {
        HostRegistry
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Idle {
    Drained,
    WouldBlock,
}

pub trait ProgramArg {
    fn into_program(self) -> TestProgram;
}

impl ProgramArg for TestProgram {
    fn into_program(self) -> TestProgram {
        self
    }
}
impl ProgramArg for std::rc::Rc<TestProgram> {
    fn into_program(self) -> TestProgram {
        (*self).clone()
    }
}

pub struct VmBuilder {
    compiled: Option<rut_driver::CompiledRun>,
    program: Option<TestProgram>,
    limits: Limits,
    policy: Option<ProviderPolicy>,
    sink: Option<Rc<RefCell<Vec<String>>>>,
    cache: Option<Arc<dyn rut_wasmtime::ModuleCache>>,
    init_err: Option<TestTrap>,
}

pub struct TestVm {
    engine: rut_wasmtime::Engine,
    lines: Rc<RefCell<Vec<String>>>,
}

impl TestVm {
    pub fn builder() -> VmBuilder {
        VmBuilder {
            compiled: None,
            program: None,
            limits: Limits::default(),
            policy: None,
            sink: None,
            cache: None,
            init_err: None,
        }
    }

    pub fn new_from_compiled(compiled: rut_driver::CompiledRun) -> Result<VmBuilder, TestTrap> {
        Ok(VmBuilder {
            compiled: Some(compiled),
            program: None,
            limits: Limits::default(),
            policy: None,
            sink: None,
            cache: None,
            init_err: None,
        })
    }

    pub fn reset(&mut self) -> Result<(), TestTrap> {
        let result = HostEngine::reset(&mut self.engine).map_err(map_trap);
        let _ = self.engine.take_output_lines();
        self.lines.borrow_mut().clear();
        result
    }

    fn drain_lines(&mut self) {
        let mut lines = self.lines.borrow_mut();
        lines.extend(self.engine.take_output_lines());
    }

    pub fn output_lines(&self) -> Vec<String> {
        self.lines.borrow().clone()
    }

    pub fn take_output_lines(&mut self) -> Vec<String> {
        self.drain_lines();
        self.lines.borrow_mut().clone()
    }

    pub fn call<A: HostArgs, R: HostRet>(&mut self, offer: &str, args: A) -> Result<R, TestTrap> {
        let r = self.engine.call_offer(offer, args).map_err(map_trap);
        self.drain_lines();
        r
    }

    pub fn call_value(
        &mut self,
        offer: &str,
        args: &[rut_host::HostValue],
    ) -> Result<rut_host::HostValue, TestTrap> {
        let r = self.engine.call_offer_value(offer, args).map_err(map_trap);
        self.drain_lines();
        r
    }

    pub fn fuel_used(&mut self) -> u64 {
        self.engine.fuel_used()
    }

    pub fn heap_usage(&mut self) -> u64 {
        self.engine.heap_used()
    }

    pub fn heap_peak(&mut self) -> u64 {
        self.engine.heap_used()
    }

    pub fn run_until_idle(&mut self, wait: Wait) -> Result<Idle, TestTrap> {
        let outcome = self.engine.drive(wait).map_err(map_trap)?;
        self.drain_lines();
        match outcome {
            rut_host::DriveOutcome::Idle => Ok(Idle::Drained),
            rut_host::DriveOutcome::Blocked { .. } => Ok(Idle::WouldBlock),
            rut_host::DriveOutcome::Unwakeable => Err(TestTrap {
                kind: rut_host::TrapKind::UnwakeablePending,
                msg: "unwakeable pending".into(),
                site: None,
                frames: Vec::new(),
                truncated: false,
            }),
        }
    }

    pub fn run_ready(&mut self) -> Result<(), TestTrap> {
        let r = self
            .engine
            .drive(Wait::NonBlock)
            .map(|_| ())
            .map_err(map_trap);
        self.drain_lines();
        r
    }

    pub fn pending_tasks(&self) -> u32 {
        self.engine.pending()
    }

    pub fn next_deadline(&self) -> Option<u64> {
        self.engine.next_deadline()
    }

    pub fn set_fuel(&mut self, fuel: u64) -> Result<(), rut_host::FuelError> {
        self.engine.set_fuel(fuel)
    }

    pub fn now_ms(&self) -> u64 {
        self.engine.now_ms()
    }

    pub fn set_now(&mut self, now_ms: u64) {
        self.engine.set_now(now_ms);
    }
}

impl VmBuilder {
    pub fn program<P: ProgramArg>(mut self, program: P) -> VmBuilder {
        self.program = Some(program.into_program());
        self
    }

    pub fn limits(mut self, limits: Limits) -> VmBuilder {
        self.limits = limits;
        self
    }

    pub fn hosts(self, _hosts: HostRegistry) -> VmBuilder {
        self
    }

    pub fn policy(mut self, policy: ProviderPolicy) -> VmBuilder {
        self.policy = Some(policy);
        self
    }

    pub fn sink(mut self, sink: Rc<RefCell<Vec<String>>>) -> VmBuilder {
        self.sink = Some(sink);
        self
    }

    pub fn cache(mut self, cache: Arc<dyn rut_wasmtime::ModuleCache>) -> VmBuilder {
        self.cache = Some(cache);
        self
    }

    pub fn build(mut self) -> Result<TestVm, TestTrap> {
        if let Some(e) = self.init_err.take() {
            return Err(e);
        }
        let compiled = if let Some(c) = self.compiled.take() {
            c
        } else if let Some(p) = self.program.take() {
            p.compiled
        } else {
            return Err(TestTrap {
                kind: rut_host::TrapKind::Invalid,
                msg: "no program".into(),
                site: None,
                frames: Vec::new(),
                truncated: false,
            });
        };
        if !compiled.diags().is_empty() {
            return Err(TestTrap {
                kind: rut_host::TrapKind::Invalid,
                msg: compiled.render_diags(),
                site: None,
                frames: Vec::new(),
                truncated: false,
            });
        }
        let input = compiled.into_engine_input().map_err(|e| TestTrap {
            kind: rut_host::TrapKind::Invalid,
            msg: e.msg,
            site: None,
            frames: Vec::new(),
            truncated: false,
        })?;
        let cache = self.cache.unwrap_or_else(test_module_cache);
        let mut engine = rut_wasmtime::Engine::builder(input)
            .provider_policy(self.policy.unwrap_or_default())
            .limits(self.limits.to_new())
            .module_cache(cache)
            .build()
            .map_err(map_trap)?;
        engine.clock_mode(rut_host::ClockMode::Virtual);
        Ok(TestVm {
            engine,
            lines: self
                .sink
                .unwrap_or_else(|| Rc::new(RefCell::new(Vec::new()))),
        })
    }
}

impl TestVm {
    pub fn from_compiled_build(compiled: rut_driver::CompiledRun) -> Result<TestVm, TestTrap> {
        TestVm::new_from_compiled(compiled)?.build()
    }
}
