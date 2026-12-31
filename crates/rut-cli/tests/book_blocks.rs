//! Book code-block gate — every ```rut fenced block under docs/src whose
//! content contains `offer function main` compiles AND runs to completion,
//! driven through the source-only pipeline: pack the package closure into a
//! `Bundle`, compile to one guest core-wasm module + metadata, convert to
//! `EngineInput`, build the native wasmtime engine under the provider
//! policy/limits, call `main`, and drive the virtual clock to idle.
//!
//! The gate is anti-rot: a book block that claims to be a whole program
//! must stay a whole program. It passes on any block the language surface
//! accepts today; blocks that are broken FOR DOCUMENTED REASONS (the
//! tutorial walking the reader through building a package, excerpts that
//! omit their setup) live in SKIP below with the reason.

use std::collections::HashMap;
use std::sync::Arc;

use rut_host::{ClockMode, DriveOutcome, EngineInput, HostEngine, Limits, ProviderPolicy, Wait};

/// Blocks that cannot run today, each with the reason it is left out.
/// Format: (path relative to the repo root, rut-block index (1-based),
/// reason). Clearing entries is the book lane's job, never the gate's.
const SKIP: &[(&str, u32, &str)] = &[
    // the chapter's walk-through imports the reader-built `greet`
    // package (constructed earlier in the same page) — never a mounted
    // pkg, so this block is a fragment of a larger project
    (
        "docs/src/tutorial/modules.md",
        4,
        "imports `greet`, the package the reader builds earlier in the chapter",
    ),
    // compiler defect outside this task: `import { math } from "builtin"`
    // followed by `math::PI` diagnoses "`math` is already bound in
    // `index.rut`" even though the doc block uses the documented spelling
    (
        "docs/src/tutorial/packages.md",
        11,
        "`import { math } from \"builtin\"; math::PI` hits the compiler's namespace-binding defect",
    ),
    (
        "docs/src/tutorial/packages.md",
        14,
        "`import { math } from \"builtin\"; math::PI` hits the compiler's namespace-binding defect",
    ),
];

fn docs_src() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src")
}

/// Every fenced block whose info string starts with `rut`, in document
/// order (the index the SKIP table and the per-block lines cite).
fn fenced_rut_blocks(src: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut lines = src.lines();
    while let Some(line) = lines.next() {
        let Some(info) = line.trim_start().strip_prefix("```") else {
            continue;
        };
        let is_rut = info.trim().starts_with("rut");
        let mut body = Vec::new();
        for l in lines.by_ref() {
            if l.trim_start().starts_with("```") {
                break;
            }
            body.push(l);
        }
        if is_rut {
            blocks.push(body.join("\n"));
        }
    }
    blocks
}

fn collect_markdown(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect_markdown(&p, out);
        } else if p.extension().is_some_and(|e| e == "md") {
            out.push(p);
        }
    }
}

fn provider_policy(compiled: &rut_driver::CompiledRun) -> Result<ProviderPolicy, String> {
    let mut policy = ProviderPolicy::new();
    for t in compiled.provider_targets() {
        if t.kind == rut_driver::ProviderKind::Native {
            policy
                .allow_native(&t.package_name, t.package_hash, t.artifact_sha256)
                .map_err(|e| format!("policy: {}", e.0))?;
        }
    }
    Ok(policy)
}

#[test]
fn book_blocks_compile_and_run() {
    let mut files = Vec::new();
    collect_markdown(&docs_src(), &mut files);
    assert!(
        files.len() >= 35,
        "expected the book corpus under {}, found {} pages",
        docs_src().display(),
        files.len()
    );

    let cache: Arc<dyn rut_wasmtime::ModuleCache> =
        Arc::new(rut_testkit::DiskModuleCache::new().expect("disk cache"));
    let mut pkg_rows: HashMap<&'static str, Vec<rut_driver::Pkg>> = HashMap::new();
    let mut compiled_blocks: HashMap<(String, Vec<&'static str>), (EngineInput, ProviderPolicy)> =
        HashMap::new();

    let mut seen_runnable = 0usize;
    let mut failures: Vec<String> = Vec::new();
    for path in &files {
        let rel = format!(
            "docs/src/{}",
            path.strip_prefix(docs_src())
                .unwrap()
                .to_string_lossy()
                .replace("\\", "/")
        );
        let src = std::fs::read_to_string(path).unwrap();
        for (n, body) in fenced_rut_blocks(&src).into_iter().enumerate() {
            let n = (n + 1) as u32;
            if !body.contains("offer function main") {
                continue; // fragments and surfaces are not the gate's business
            }
            seen_runnable += 1;
            if let Some((_, _, why)) = SKIP.iter().find(|(p, i, _)| *p == rel && *i == n) {
                println!("{rel}#{n}: skipped — {why}");
                continue;
            }

            // the book's host lane: mount the repo packages the block
            // imports by bare specifier (source zips with their declared
            // provider artifacts) and compile the root module.
            let mut heads: Vec<&'static str> = Vec::new();
            for name in ["ink", "flow", "json", "http"] {
                if body.contains(&format!("from \"{name}\"")) {
                    heads.push(name);
                }
            }
            let key = (body.clone(), heads.clone());
            let (input, policy) = if let Some((input, policy)) = compiled_blocks.get(&key) {
                (input.clone(), policy.clone())
            } else {
                let mut program = rut_driver::Bundle::builder();
                for &name in &heads {
                    if !pkg_rows.contains_key(name) {
                        let zip = rut_testkit::package_zip(name);
                        let mounted = rut_driver::Bundle::parse(&zip)
                            .unwrap_or_else(|e| panic!("{rel}#{n}: mount {name}: {e}"));
                        pkg_rows.insert(name, mounted.pkgs().to_vec());
                    }
                    for p in &pkg_rows[name] {
                        program = program.pkg(p.clone());
                    }
                }
                program = program.pkg(
                    rut_driver::Pkg::builder("main", &body)
                        .manifest(rut_driver::Manifest::lib("main", &heads))
                        .build(),
                );
                let program = program.root("main").build();
                let compiled = match rut_driver::Session::builder()
                    .bundle(program)
                    .build()
                    .compile()
                {
                    Ok(c) => c,
                    Err(e) => {
                        failures.push(format!("{rel}#{n}: compile: {e}"));
                        continue;
                    }
                };
                if !compiled.diags().is_empty() {
                    failures.push(format!("{rel}#{n}: diags:\n{}", compiled.render_diags()));
                    continue;
                }
                let policy = match provider_policy(&compiled) {
                    Ok(p) => p,
                    Err(e) => {
                        failures.push(format!("{rel}#{n}: {e}"));
                        continue;
                    }
                };
                let input = match compiled.into_engine_input() {
                    Ok(i) => i,
                    Err(e) => {
                        failures.push(format!("{rel}#{n}: engine input: {e}"));
                        continue;
                    }
                };
                compiled_blocks.insert(key, (input.clone(), policy.clone()));
                (input, policy)
            };

            // generous per-block budget: fuel is checkpoint units (function
            // entries/loop bodies + runtime loop checkpoints), heap 64 MiB.
            let limits = Limits {
                fuel: 50_000_000,
                cancel_fuel: 1_000_000,
                heap_limit_bytes: Some(64 * 1024 * 1024),
            };
            let mut engine = match rut_wasmtime::Engine::builder(input)
                .module_cache(cache.clone())
                .provider_policy(policy)
                .limits(limits)
                .build()
            {
                Ok(e) => e,
                Err(t) => {
                    failures.push(format!("{rel}#{n}: boot: {}", t.message));
                    continue;
                }
            };
            engine.clock_mode(ClockMode::Virtual);
            engine.set_now(0);
            if let Err(t) = engine.call_offer::<_, ()>("main", ()) {
                failures.push(format!("{rel}#{n}: trap: {:?} — {}", t.kind, t.message));
                continue;
            }
            // drive the deterministic virtual clock to idle: ready tasks,
            // timer deadlines, and any host-future wake sources.
            let mut now = 0u64;
            let mut turns = 0usize;
            let mut failed = false;
            loop {
                match engine.drive(Wait::NonBlock) {
                    Ok(DriveOutcome::Idle) => break,
                    Ok(DriveOutcome::Blocked { next_deadline }) => {
                        now = match next_deadline {
                            Some(d) => d.max(now + 1),
                            None => {
                                // a host wake source: let a native provider
                                // worker settle, then advance a millisecond.
                                std::thread::sleep(std::time::Duration::from_millis(1));
                                now + 1
                            }
                        };
                        engine.set_now(now);
                    }
                    Ok(DriveOutcome::Unwakeable) => {
                        failures.push(format!("{rel}#{n}: UnwakeablePending"));
                        failed = true;
                        break;
                    }
                    Err(t) => {
                        failures.push(format!(
                            "{rel}#{n}: drive trap: {:?} — {}",
                            t.kind, t.message
                        ));
                        failed = true;
                        break;
                    }
                }
                turns += 1;
                if turns > 1_000_000 {
                    failures.push(format!("{rel}#{n}: driver made no progress"));
                    failed = true;
                    break;
                }
            }
            if failed {
                continue;
            }
            let lines = engine.take_output_lines();
            println!("{rel}#{n}: ok ({} lines)", lines.len());
        }
    }
    assert!(
        seen_runnable >= 10,
        "expected the runnable-book corpus, found {seen_runnable} qualifying blocks"
    );
    assert!(
        failures.is_empty(),
        "{} of the book's runnable blocks failed:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}
