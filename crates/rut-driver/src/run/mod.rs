//! The run chain — `Session::builder()` → `CompiledRun` → neutral `EngineInput`.
//!
//! `Session` stages a frozen program (`Bundle`: source zips / hand-built pkg
//! rows, provider artifacts keyed by exact package `Spec`) and calls the pure
//! compiler once. The source-zip entry-to-row load lives in `bundle::load`;
//! this module owns `Session`, `SessionBuilder`, `RutRun`, `Walk`,
//! `CompiledRun`, `Diag`, `RunError`, the compile act and
//! `CompiledRun::into_engine_input()`. `CompiledRun` carries the compiler's
//! `Emitted` artifact plus the diagnostics and parsed-doc doors, and converts
//! into the engine-neutral `rut_host::EngineInput`. No host bodies are
//! statically injected: host rows call manifest-declared provider artifacts
//! loaded by the engines under policy.

use std::collections::BTreeMap;

use crate::package::manifest::{Manifest, ProviderDecl, ProviderKind};
use crate::package::module::{source_text, PackageData};
use crate::package::provider_files::{validate_provider_files, ProviderFileRecord};
use crate::package::Package;
use crate::program::Bundle;
use crate::provider::{ProviderTarget, RustProviderTarget};
use rut_compiler::{Compilation, Compiler, Emitted, ModuleEdges, Spec};
use rut_host::{EngineDemand, EngineInput, EngineOffer, ProviderRecord, RustProviderDecl};

mod diag;
mod dump;

/// A walk's yield: the pkgs in the closure (root included), the root package
/// key, and the driver-side provider files keyed by exact `Spec`.
#[derive(Debug)]
pub(crate) struct Walk {
    pub pkgs: Vec<PackageData>,
    pub root: Option<Spec>,
    pub providers: BTreeMap<Spec, Vec<ProviderFileRecord>>,
}

/// Why a run refused to compose: a shape failure (a package or source zip
/// that does not parse, a missing entrypoint, the `builtin` reserved-name
/// refusal, or a provider manifest/file mismatch). Graph compile diagnostics
/// are NOT here: they live on [`CompiledRun::diags`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunError {
    pub message: String,
}

impl RunError {
    pub fn law(msg: impl Into<String>) -> RunError {
        RunError {
            message: msg.into(),
        }
    }
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RunError {}

/// One compiler diagnostic in the public driver shape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diag {
    pub file: String,
    pub start: u32,
    pub end: u32,
    pub kind: String,
    pub message: String,
}

#[derive(Clone)]
struct CompiledProvider {
    spec: Spec,
    decl: ProviderDecl,
    bytes: Vec<u8>,
    sha256: [u8; 32],
}

/// A composed, compiled run: the emitted core-wasm artifact + metadata, the
/// diagnostics and parsed-doc doors delegated from the compiler, and the
/// driver-side provider records. Feeds an engine through
/// [`CompiledRun::into_engine_input`].
#[derive(Clone)]
pub struct CompiledRun {
    emitted: Result<Emitted, RunError>,
    diags: Vec<Diag>,
    rendered_diags: String,
    ast_json: Option<String>,
    dump: String,
    providers: Vec<CompiledProvider>,
    targets: Vec<ProviderTarget>,
    rust_targets: Vec<RustProviderTarget>,
    /// Loaded source text keyed by the trace/diagnostic display file key
    /// (`label` for a root module, `label/module-name` for a child).
    sources: BTreeMap<String, String>,
}

impl std::fmt::Debug for CompiledRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompiledRun")
            .field("diags", &self.diags.len())
            .field("has_emitted", &self.emitted.is_ok())
            .field("providers", &self.providers.len())
            .field("rust_targets", &self.rust_targets.len())
            .finish()
    }
}

impl CompiledRun {
    /// Package-keyed diagnostics in the public driver shape.
    pub fn diags(&self) -> &[Diag] {
        &self.diags
    }

    /// The diagnostics rendered against the compile's own parsed mounted
    /// files (empty for none).
    pub fn render_diags(&self) -> String {
        self.rendered_diags.clone()
    }

    /// Root package flattened tagged AST JSON (`None` when the root
    /// package itself has more than one module or the compile broke).
    pub fn ast_json(&self) -> Option<&str> {
        self.ast_json.as_deref()
    }

    /// Render a trap block against the loaded sources: kind+message, the
    /// primary site with its source line/caret when that module is loaded,
    /// and one `at module:line:column` line per frame (unknown modules render
    /// as `?`; site/frames are never dropped).
    pub fn render_trap(&self, trap: &rut_host::Trap) -> String {
        let mut out = format!("trap: {} — {}", trap.kind.name(), trap.message);
        if let Some(site) = &trap.site {
            let label = if self.sources.contains_key(&site.module) {
                site.module.as_str()
            } else {
                "?"
            };
            out.push_str(&format!("\n  --> {label}:{}:{}", site.line, site.column));
            if let Some(src) = self.sources.get(&site.module) {
                if site.line > 0 {
                    if let Some(line_text) = src.lines().nth((site.line - 1) as usize) {
                        let width = site.line.to_string().len();
                        let gutter = " ".repeat(width + 2);
                        out.push_str(&format!("\n{gutter}|"));
                        out.push_str(&format!(
                            "\n {site_line} | {line_text}",
                            site_line = site.line
                        ));
                        let col0 = site.column.max(1).saturating_sub(1) as usize;
                        out.push_str(&format!("\n{gutter}| {}{}", " ".repeat(col0), "^"));
                    }
                }
            }
        }
        for frame in &trap.frames {
            let label = if self.sources.contains_key(&frame.module) {
                frame.module.as_str()
            } else {
                "?"
            };
            out.push_str(&format!("\n  at {label}:{}:{}", frame.line, frame.column));
        }
        out
    }

    /// Structured wasm/text summary of the emitted artifact (functions/
    /// imports/exports/offers/demands/table/static sizes); never old Op
    /// bytecode.
    pub fn dump(&self) -> &str {
        &self.dump
    }

    /// Each declared provider target `{package_name, package_hash, kind,
    /// target, artifact_path, artifact_sha256}` for host policy authoring.
    /// Artifact kinds only (`wasi`/`web-wasm`); a `rust`
    /// declaration has no artifact target row and rides
    /// [`CompiledRun::rust_provider_targets`].
    pub fn provider_targets(&self) -> &[ProviderTarget] {
        &self.targets
    }

    /// Each manifest `kind: "rust"` declaration with its exact package
    /// `Spec` identity and compiled host-row demand count, for a Rust
    /// embedder to enumerate packages needing a `rust_provider`
    /// registration. Carries no artifact path/sha.
    pub fn rust_provider_targets(&self) -> &[RustProviderTarget] {
        &self.rust_targets
    }

    /// The emitted compiler artifact (the offer names/signatures live here);
    /// `None` when the compile refused.
    pub fn emitted(&self) -> Option<&Emitted> {
        self.emitted.as_ref().ok()
    }

    /// Convert the compiler artifact + exact-Spec driver provider records
    /// into the engine-neutral `EngineInput`.
    pub fn into_engine_input(self) -> Result<EngineInput, RunError> {
        let emitted = self.emitted?;
        let offers = emitted
            .offers
            .into_iter()
            .map(|o| EngineOffer {
                name: o.name,
                export_symbol: o.export_symbol,
                params: o.params,
                ret: o.ret,
            })
            .collect();
        let demands = emitted
            .host_demands
            .into_iter()
            .map(|d| EngineDemand {
                package_name: d.package_name,
                package_hash: d.package.hash(),
                module_path: d.module_path,
                leaf: d.leaf,
                row_hash: d.row_hash,
                binding_id: d.binding_id,
                type_params: d.type_params,
                params: d.params,
                ret: d.ret,
                is_async: d.is_async,
            })
            .collect();
        let providers = self
            .providers
            .into_iter()
            .map(|p| ProviderRecord {
                package_name: p.spec.pkg().to_string(),
                package_hash: p.spec.hash(),
                kind: p.decl.kind,
                target: p.decl.target,
                artifact_path: p.decl.artifact,
                abi: p.decl.abi,
                imports: p.decl.imports,
                artifact_sha256: p.sha256,
                artifact_bytes: p.bytes,
            })
            .collect();
        let rust_declarations = self
            .rust_targets
            .into_iter()
            .map(|t| RustProviderDecl {
                package_name: t.package_name,
                package_hash: t.package_hash,
                abi: rut_abi::provider::RUST_PROVIDER_ABI,
            })
            .collect();
        Ok(EngineInput {
            module: emitted.module,
            static_end: emitted.static_end,
            table_size: emitted.table_size,
            offers,
            demands,
            providers,
            rust_declarations,
        })
    }
}

/// The fluent run builder — private to `Session::builder()`.
#[derive(Default)]
pub(crate) struct RutRun {
    pkgs: BTreeMap<String, PackageData>,
    packages: Vec<Package>,
    providers: BTreeMap<Spec, Vec<ProviderFileRecord>>,
    entrypoint: Option<Spec>,
}

/// The one first-mount-wins mount: a pkg whose name is already in the table
/// is ignored. Spelled here and nowhere else.
fn offer_pkg(table: &mut BTreeMap<String, PackageData>, pkg: PackageData) -> bool {
    let name = pkg.spec.pkg().to_string();
    match table.entry(name) {
        std::collections::btree_map::Entry::Vacant(slot) => {
            slot.insert(pkg);
            true
        }
        std::collections::btree_map::Entry::Occupied(_) => false,
    }
}

fn offer_providers(
    map: &mut BTreeMap<Spec, Vec<ProviderFileRecord>>,
    spec: &Spec,
    files: Vec<ProviderFileRecord>,
) {
    if files.is_empty() || map.contains_key(spec) {
        return;
    }
    map.insert(spec.clone(), files);
}

impl RutRun {
    pub(crate) fn new() -> RutRun {
        RutRun::default()
    }

    pub(crate) fn mount(mut self, pkg: PackageData) -> Self {
        offer_pkg(&mut self.pkgs, pkg);
        self
    }

    pub(crate) fn entrypoint(mut self, spec: Spec) -> Self {
        self.entrypoint = Some(spec);
        self
    }

    pub(crate) fn compile(self) -> Result<CompiledRun, RunError> {
        let RutRun {
            mut pkgs,
            packages,
            mut providers,
            entrypoint,
        } = self;
        // auto-offer the toolchain's builtin tree unless the program offered
        // one under that name (first-pkg-wins override)
        if !pkgs.contains_key(crate::builtin::BUILTIN_PKG) {
            pkgs.insert(
                crate::builtin::BUILTIN_PKG.to_string(),
                crate::builtin::builtin_pkg(),
            );
        }
        // fold every offered source package as a LIBRARY (root dropped)
        for pkg in packages {
            let bundle = pkg.bundle()?;
            let walk = bundle.into_walk();
            for member in walk.pkgs {
                offer_pkg(&mut pkgs, member);
            }
            for (spec, files) in walk.providers {
                offer_providers(&mut providers, &spec, files);
            }
        }
        let mut name_counts: BTreeMap<String, usize> = BTreeMap::new();
        for pkg in pkgs.values() {
            *name_counts.entry(pkg.spec.pkg().to_string()).or_default() += 1;
        }
        let mut sources: BTreeMap<String, String> = BTreeMap::new();
        for pkg in pkgs.values() {
            let label = if name_counts.get(pkg.spec.pkg()).copied().unwrap_or(0) == 1 {
                pkg.spec.pkg().to_string()
            } else {
                pkg.spec.to_string()
            };
            for file in &pkg.modules {
                let module_name = ModuleEdges::name_of(&file.module_path);
                let key = if module_name.is_empty() {
                    label.clone()
                } else {
                    format!("{label}/{module_name}")
                };
                sources.insert(key, source_text(&file.doc).to_string());
            }
        }
        let mut loaded: Vec<(Spec, Manifest)> = Vec::with_capacity(pkgs.len());
        let mut packages: Vec<PackageData> = Vec::with_capacity(pkgs.len());
        for (_name, mut pkg) in pkgs {
            crate::builtin::admit(&mut pkg).map_err(RunError::law)?;
            let spec = pkg.spec.clone();
            let manifest = pkg.manifest.clone();
            loaded.push((spec, manifest));
            packages.push(pkg);
        }
        let root = entrypoint.ok_or_else(|| {
            RunError::law("no entrypoint — .bundle(..) a rooted program to name the root pkg")
        })?;
        // driver-side provider records: key by exact Spec, validate the file
        // set against the manifest rows, sha256 each artifact once
        let mut compiled_providers: Vec<CompiledProvider> = Vec::new();
        let mut targets: Vec<ProviderTarget> = Vec::new();
        let mut rust_specs: Vec<Spec> = Vec::new();
        for (spec, manifest) in &loaded {
            if manifest.host.providers.is_empty() {
                continue;
            }
            let files = providers.get(spec).cloned().unwrap_or_default();
            let rows: Vec<(String, Vec<u8>)> = files
                .iter()
                .map(|f| (f.path.clone(), f.bytes.clone()))
                .collect();
            validate_provider_files(spec.pkg(), &manifest.host.providers, &rows)
                .map_err(RunError::law)?;
            for decl in &manifest.host.providers {
                // a rust row is a declaration, not an artifact file: no
                // provider file record and no external target row
                if decl.kind == ProviderKind::Rust {
                    rust_specs.push(spec.clone());
                    continue;
                }
                let file = files
                    .iter()
                    .find(|f| f.path == decl.artifact)
                    .ok_or_else(|| {
                        RunError::law(format!(
                            "package `{}`: missing provider file `{}`",
                            spec.pkg(),
                            decl.artifact
                        ))
                    })?;
                let sha256 = rut_host::sha256(&file.bytes);
                compiled_providers.push(CompiledProvider {
                    spec: spec.clone(),
                    decl: decl.clone(),
                    bytes: file.bytes.clone(),
                    sha256,
                });
                targets.push(ProviderTarget {
                    package_name: spec.pkg().to_string(),
                    package_hash: spec.hash(),
                    kind: decl.kind,
                    target: decl.target.clone(),
                    artifact_path: decl.artifact.clone(),
                    artifact_sha256: sha256,
                });
            }
        }
        let compilation: Compilation = Compiler::compile(&packages, &root);
        let mut diags: Vec<Diag> = compilation
            .diags()
            .iter()
            .map(|d| Diag {
                file: d.file.clone(),
                start: d.start,
                end: d.end,
                kind: d.kind.clone(),
                message: d.message.clone(),
            })
            .collect();
        let mut rendered_diags = diag::render(compilation.diags(), &sources);
        let emit_result = compilation.emit_wasm();
        let dump = match &emit_result {
            Ok(emitted) => dump::dump_of(emitted),
            Err(_) => String::new(),
        };
        let rust_targets: Vec<RustProviderTarget> = rust_specs
            .iter()
            .map(|spec| {
                let row_count = emit_result
                    .as_ref()
                    .map(|emitted| {
                        emitted
                            .host_demands
                            .iter()
                            .filter(|d| d.package == *spec)
                            .count()
                    })
                    .unwrap_or(0);
                RustProviderTarget {
                    package_name: spec.pkg().to_string(),
                    package_hash: spec.hash(),
                    row_count: u32::try_from(row_count).unwrap_or(u32::MAX),
                }
            })
            .collect();
        let emitted = match emit_result {
            Ok(emitted) => Ok(emitted),
            Err(e) => {
                let msg = e.to_string();
                if diags.is_empty() {
                    if let Some(d) = e.diag {
                        let file = d.file.unwrap_or_default();
                        let span = rut_ast::lexer::span::Span::new(d.span.lo, d.span.hi);
                        let row = rut_compiler::PackageDiag {
                            pkg: root.clone(),
                            file: file.clone(),
                            start: span.lo,
                            end: span.hi,
                            kind: "emit".into(),
                            message: d.message.clone(),
                        };
                        diags.push(Diag {
                            file,
                            start: span.lo,
                            end: span.hi,
                            kind: "emit".into(),
                            message: d.message,
                        });
                        let rendered = diag::render(std::slice::from_ref(&row), &sources);
                        if !rendered.is_empty() {
                            if !rendered_diags.is_empty() && !rendered_diags.ends_with('\n') {
                                rendered_diags.push('\n');
                            }
                            rendered_diags.push_str(&rendered);
                            if !rendered_diags.ends_with('\n') {
                                rendered_diags.push('\n');
                            }
                        }
                    } else {
                        diags.push(Diag {
                            file: String::new(),
                            start: 0,
                            end: 0,
                            kind: "emit".into(),
                            message: msg.clone(),
                        });
                        if !rendered_diags.is_empty() && !rendered_diags.ends_with('\n') {
                            rendered_diags.push('\n');
                        }
                        rendered_diags.push_str(&format!("error: {msg}\n"));
                    }
                }
                Err(RunError::law(msg))
            }
        };
        // a broken compile emits no AST JSON: computed only when clean
        let ast_json = if diags.is_empty() && emitted.is_ok() {
            root_ast_json(&packages, &root)
        } else {
            None
        };
        Ok(CompiledRun {
            emitted,
            diags,
            rendered_diags,
            ast_json,
            dump,
            providers: compiled_providers,
            targets,
            rust_targets,
            sources,
        })
    }
}

/// The root package's flattened tagged AST JSON when that package is a
/// clean single-module root; `None` for a multi-module or broken root.
fn root_ast_json(packages: &[PackageData], root: &Spec) -> Option<String> {
    let pkg = packages.iter().find(|pkg| &pkg.spec == root)?;
    if pkg.modules.len() != 1 {
        return None;
    }
    let doc = &pkg.modules[0].doc;
    doc.ast()
        .is_clean()
        .then(|| rut_ast::AstPrinter::json_of(doc))
}

/// The run — the FIXED, compiled-from world. Composed ONLY through
/// [`Session::builder()`]; `compile` is its one act.
pub struct Session {
    run: RutRun,
}

impl Session {
    pub fn builder() -> SessionBuilder {
        SessionBuilder { run: RutRun::new() }
    }

    /// Compile the fixed world — the one terminal.
    pub fn compile(self) -> Result<CompiledRun, RunError> {
        self.run.compile()
    }
}

/// The run's compose lane — mount bundles, fold source packages, freeze.
pub struct SessionBuilder {
    run: RutRun,
}

impl SessionBuilder {
    /// Mount a whole program's pkgs (first-mount wins; a rooted bundle's
    /// root claims the entrypoint — with several, the last rooted bundle
    /// wins). Provider records ride the bundle's exact package keys.
    pub fn bundle(mut self, bundle: Bundle) -> SessionBuilder {
        let walk = bundle.into_walk();
        for p in walk.pkgs {
            self.run = self.run.mount(p);
        }
        for (spec, files) in walk.providers {
            offer_providers(&mut self.run.providers, &spec, files);
        }
        if let Some(root) = walk.root {
            self.run = self.run.entrypoint(root);
        }
        self
    }

    /// Fold one source package into the run: its closure mounts as a
    /// LIBRARY (it never claims the entrypoint; a name the bundles already
    /// mounted wins).
    pub fn package(mut self, pkg: Package) -> SessionBuilder {
        self.run.packages.push(pkg);
        self
    }

    /// Freeze — the fixed run.
    pub fn build(self) -> Session {
        Session { run: self.run }
    }
}
