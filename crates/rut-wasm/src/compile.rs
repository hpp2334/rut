//! The browser compile world and the compile -> EngineInput pipeline:
//! mounted driver `Pkg` rows (fixed embedded zips + `mount_package`
//! zips), the frozen `Bundle` composed through the driver's ONE compile
//! door `Session::builder().bundle(..).build().compile()`, the `Compiled`
//! read doors, provider boot validation through `rut-wasmi`, and the
//! pinned `CompileResult` outcome.

use std::collections::BTreeMap;
use std::sync::Arc;

use rut_abi::shape::{Node, Shape, TY_STR};
use rut_compiler::{ModuleSource, StagedPkg};
use rut_driver::bundle::{parse_manifest, Spec};
use rut_driver::{Bundle, BundleBuilder, Diag, Manifest, Pkg, ProviderKind, Session, BUILTIN_PKG};
use rut_host::{CapabilityHost, EngineInput, HostValue, Limits, ProviderPolicy};

fn same_content(a: &Pkg, b: &Pkg) -> bool {
    a.spec() == b.spec()
        && a.manifest() == b.manifest()
        && a.src() == b.src()
        && a.children() == b.children()
        && a.providers() == b.providers()
}

/// Project a driver `Pkg` onto the compiler's public input face for the
/// mount-time `host_rows` declaration probe only (never the compile
/// path — compiles go through the driver's `Session`).
fn probe_staged(pkg: &Pkg) -> StagedPkg {
    let mut files = Vec::new();
    files.push(ModuleSource::root(pkg.src().to_string()));
    files.extend(pkg.children().into_values());
    StagedPkg {
        spec: pkg.spec().clone(),
        files,
        manifest: pkg.manifest().clone(),
        declared_by: None,
        engine_builtin: false,
    }
}

/// Parse one source zip into its root key + driver package rows.
pub fn packages_from_zip(bytes: &[u8]) -> Result<(Spec, Vec<Pkg>), String> {
    let bundle = Bundle::parse(bytes).map_err(|e| e.msg)?;
    let root = bundle
        .root_spec()
        .cloned()
        .ok_or_else(|| "source zip names no root package".to_string())?;
    Ok((root, bundle.pkgs().to_vec()))
}

/// Validate that a package carrying host rows has a matching web-wasm
/// provider row so browser mount cannot silently produce an unbootable
/// provider-bearing package.
fn validate_browser_provider_rows(pkg: &Pkg) -> Result<(), String> {
    let declared = rut_compiler::host_rows(vec![probe_staged(pkg)]);
    let has_host_rows = declared.iter().any(|(_, rows)| !rows.is_empty());
    if !has_host_rows {
        return Ok(());
    }
    let has_web = pkg.manifest().host.providers.iter().any(|decl| {
        decl.kind == ProviderKind::WebWasm && decl.target == rut_abi::provider::WEB_WASM_TARGET
    });
    if !has_web {
        return Err(format!(
            "package `{}` spec {:016x} declares host rows but no matching web-wasm provider artifact",
            pkg.spec().pkg(),
            pkg.spec().hash()
        ));
    }
    Ok(())
}

/// The browser engine world: fixed embedded packages + `mount_package`
/// additions, stored as driver `Pkg` values. Same `(name,Spec)` is
/// idempotent first-wins; same name different `Spec` is retained and
/// reported as a resolver ambiguity at compile.
#[derive(Default)]
pub struct World {
    pub packages: Vec<Pkg>,
}

impl World {
    /// Add the fixed embedded packages (build-time zips, trusted).
    pub fn mount_embedded(&mut self, bytes: &[u8]) {
        let (_, pkgs) = packages_from_zip(bytes).expect("embedded package zip is valid");
        for pkg in pkgs {
            if !self
                .packages
                .iter()
                .any(|existing| existing.spec() == pkg.spec())
            {
                self.packages.push(pkg);
            }
        }
    }

    /// Mount one source zip. Idempotent first-wins for an exact
    /// `(name, Spec)`; conflicting bytes are rejected; same name with a
    /// different Spec stays side-by-side (compile reports ambiguity).
    pub fn mount_zip(&mut self, zip: &[u8]) -> Result<(String, String), String> {
        let (root, incoming) = packages_from_zip(zip)?;
        let mut staged: Vec<Pkg> = Vec::with_capacity(incoming.len());
        for pkg in &incoming {
            validate_browser_provider_rows(pkg)?;
            let mut duplicate_exact = false;
            for existing in self.packages.iter().chain(staged.iter()) {
                if existing.spec() == pkg.spec() {
                    if !same_content(existing, pkg) {
                        return Err(format!("conflicting bytes for package {}", pkg.spec()));
                    }
                    duplicate_exact = true;
                    break;
                }
            }
            if !duplicate_exact {
                staged.push(pkg.clone());
            }
        }
        self.packages.extend(staged);
        Ok((root.pkg().to_string(), format!("{:016x}", root.hash())))
    }

    /// Names offered by the fixed/mounted world (excluding the prelude).
    pub fn lib_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .packages
            .iter()
            .map(|p| p.name().to_string())
            .filter(|n| n != BUILTIN_PKG)
            .collect();
        names.sort();
        names.dedup();
        names
    }
}

/// One successful compiled state retained by `RutEngine` for `run`.
#[derive(Clone)]
pub struct CompiledState {
    pub input: EngineInput,
    pub main_is_err_pair: bool,
}

pub struct CompileOutcome {
    pub diags: Vec<Diag>,
    pub ast_json: Option<String>,
    pub dump: String,
    pub runnable: bool,
    pub error: Option<String>,
    pub state: Option<CompiledState>,
}

fn span_zero_diag(msg: impl Into<String>) -> Diag {
    Diag {
        file: String::new(),
        start: 0,
        end: 0,
        kind: "error".to_string(),
        msg: msg.into(),
    }
}

fn shape_len(nodes: &[Node], at: usize) -> Option<usize> {
    let node = nodes.get(at)?;
    match node {
        Node::Elem(_) => Some(at + 1),
        Node::Opt | Node::Future => shape_len(nodes, at + 1),
        Node::Array => shape_len(nodes, at + 1),
        Node::Map => {
            let after_key = shape_len(nodes, at + 1)?;
            shape_len(nodes, after_key)
        }
        Node::Tuple(n) => {
            let mut cur = at + 1;
            for _ in 0..*n {
                cur = shape_len(nodes, cur)?;
            }
            Some(cur)
        }
    }
}

fn is_err_pair_shape(shape: &Shape) -> bool {
    let nodes = shape.nodes();
    if !matches!(nodes.first(), Some(Node::Tuple(2))) {
        return false;
    }
    if !matches!(nodes.get(1), Some(Node::Opt)) {
        return false;
    }
    let Some(second) = shape_len(nodes, 1) else {
        return false;
    };
    second + 1 == nodes.len() && nodes.get(second) == Some(&Node::Elem(TY_STR))
}

fn decode_main_err(is_pair_shape: bool, value: &HostValue) -> Option<String> {
    if !is_pair_shape {
        return None;
    }
    if let HostValue::Tuple(parts) = value {
        if parts.len() == 2 {
            if let HostValue::Str(err) = &parts[1] {
                let text = err.as_str();
                if !text.is_empty() {
                    return Some(text.to_string());
                }
            }
        }
    }
    None
}

pub fn decode_err(is_pair_shape: bool, value: &HostValue) -> Option<String> {
    decode_main_err(is_pair_shape, value)
}

fn refusal(msg: String, ast_json: Option<String>, dump: String) -> CompileOutcome {
    CompileOutcome {
        diags: vec![span_zero_diag(msg.clone())],
        ast_json,
        dump,
        runnable: false,
        error: Some(msg),
        state: None,
    }
}

/// Report a side-by-side same-name ambiguity using the compiler's
/// resolver wording (the driver's `Session` mount table is name-keyed,
/// so `rut-wasm` detects the world's coexisting identities before
/// composing the bundle).
fn ambiguity_outcome(name: &str, specs: &[&Spec]) -> CompileOutcome {
    let list = specs
        .iter()
        .map(|s| format!("`{s}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let msg = format!(
        "cannot resolve `{name}` — {} identities of that name are loaded ({list}); a bare use head is ambiguous under coexistence — load one of them under its bare name, or declare the dep row your consumer reaches it through",
        specs.len()
    );
    refusal(msg, None, String::new())
}

pub fn compile_world(
    world: &World,
    src: &str,
    manifest_text: Option<&str>,
    cap: Arc<dyn CapabilityHost>,
    policy: &ProviderPolicy,
) -> CompileOutcome {
    let manifest = match manifest_text {
        Some(text) => match parse_manifest(text) {
            Ok(m) => m,
            Err(e) => {
                return refusal(
                    format!("the manifest does not parse: {e}"),
                    None,
                    String::new(),
                );
            }
        },
        None => {
            let names = world.lib_names();
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            Manifest::lib("main", &refs)
        }
    };
    if !manifest.host.providers.is_empty() {
        return refusal(
            "root package `main` cannot declare `host.providers` in the browser string compile door — mount a package zip carrying its provider artifacts".to_string(),
            None,
            String::new(),
        );
    }

    // Same-name different-Spec identities coexist in the world; the
    // driver's name-keyed mount table cannot carry both, so surface the
    // resolver's loud ambiguity at compile before composing the bundle.
    let mut by_name: BTreeMap<&str, Vec<&Spec>> = BTreeMap::new();
    for pkg in &world.packages {
        let spec = pkg.spec();
        by_name.entry(spec.pkg()).or_default().push(spec);
    }
    for (name, specs) in &by_name {
        if specs.len() > 1 {
            return ambiguity_outcome(name, specs);
        }
    }

    let mut builder = BundleBuilder::module("main", src).manifest(manifest);
    for pkg in &world.packages {
        builder = builder.pkg(pkg.clone());
    }
    let bundle = builder.build();
    let root_spec = bundle
        .root_spec()
        .cloned()
        .expect("the main module roots the bundle");

    let compiled = match Session::builder().bundle(bundle).build().compile() {
        Ok(c) => c,
        Err(e) => return refusal(e.msg, None, String::new()),
    };
    let mut diags: Vec<Diag> = compiled.diags().to_vec();
    let ast_json = compiled.ast_json().map(str::to_owned);
    let dump = compiled.dump().to_owned();
    let Some(emitted) = compiled.emitted().cloned() else {
        return CompileOutcome {
            diags,
            ast_json,
            dump,
            runnable: false,
            error: None,
            state: None,
        };
    };
    if emitted.host_demands.iter().any(|d| d.package == root_spec) {
        let msg = "root package `main` declares host rows but the browser string compile door cannot supply root provider bytes — mount a package zip carrying its provider artifact".to_string();
        diags.push(span_zero_diag(msg.clone()));
        return CompileOutcome {
            diags,
            ast_json,
            dump,
            runnable: false,
            error: Some(msg),
            state: None,
        };
    }
    let Some(main_offer) = emitted.offers.iter().find(|o| o.name == "main") else {
        return CompileOutcome {
            diags,
            ast_json,
            dump,
            runnable: false,
            error: Some("no `main` offer emitted".to_string()),
            state: None,
        };
    };
    let main_is_err_pair = is_err_pair_shape(&main_offer.ret);

    let input = match compiled.into_engine_input() {
        Ok(input) => input,
        Err(e) => {
            let msg = e.msg;
            diags.push(span_zero_diag(msg.clone()));
            return CompileOutcome {
                diags,
                ast_json,
                dump,
                runnable: false,
                error: Some(msg),
                state: None,
            };
        }
    };

    // Provider/capability/missing-artifact/boot validation: build a real
    // wasmi engine under the current policy before reporting runnable.
    match rut_wasmi::Engine::builder(input.clone())
        .provider_policy(policy.clone())
        .limits(Limits::default())
        .capability_host(cap)
        .build()
    {
        Ok(engine) => drop(engine),
        Err(trap) => {
            let msg = format!("provider validation failed: {}", trap.message);
            diags.push(span_zero_diag(msg.clone()));
            return CompileOutcome {
                diags,
                ast_json,
                dump,
                runnable: false,
                error: Some(msg),
                state: None,
            };
        }
    }

    CompileOutcome {
        diags,
        ast_json,
        dump,
        runnable: true,
        error: None,
        state: Some(CompiledState {
            input,
            main_is_err_pair,
        }),
    }
}
