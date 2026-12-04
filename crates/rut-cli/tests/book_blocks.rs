//! Book code-block gate — every ```rut fenced block under docs/src whose
//! content contains `entry fn main` compiles AND runs to completion, driven
//! the way the playground's wasm host drives them (the std closure plus
//! the tree packages the block's `use` lines name,
//! math/logger/async host fns bound — the same set the wasm host
//! mounts, which is what the book's ▶ Run buttons ride).
//!
//! The gate is anti-rot: a book block that claims to be a whole program
//! must stay a whole program. It passes on any block the language
//! surface accepts today; blocks that are broken FOR DOCUMENTED REASONS
//! (the tutorial walking the reader through building a package, excerpts
//! that omit their setup) live in SKIP below with the reason — phase 3
//! (converting the book to runnable blocks) clears that list.

use std::cell::RefCell;
use std::rc::Rc;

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
    // the code tour's boot-entry excerpt: `app.rut`'s one entry names
    // the package's other modules (`World`/`world_boot`/`AppRoot`) —
    // a fragment of the 05 page's project, never a whole program
    (
        "docs/src/examples/05-todolist-web.md",
        1,
        "the code-tour excerpt of `app.rut` — `World`/`world_boot`/`AppRoot` live in the package's other modules",
    ),
    // the stdlib rewrite is Phase 7: these blocks still spell the
    // deleted `nmapset` package (a set is `map<K, nil>` now)
    (
        "docs/src/reference/builtin-generic-types.md",
        3,
        "still spells the deleted `nmapset` package; the stdlib rewrite (phase 7) clears this",
    ),
    (
        "docs/src/tutorial/stdlib.md",
        7,
        "still spells the deleted `nmapset` package; the stdlib rewrite (phase 7) clears this",
    ),
    (
        "docs/src/tutorial/errors.md",
        2,
        "still spells the deleted `nmapset` package; the stdlib rewrite (phase 7) clears this",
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

#[test]
fn book_blocks_compile_and_run() {
    let mut files = Vec::new();
    collect_markdown(&docs_src(), &mut files);
    assert!(
        files.len() >= 50,
        "expected the book corpus under {}, found {} pages",
        docs_src().display(),
        files.len()
    );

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
            if !body.contains("entry fn main") {
                continue; // fragments and surfaces are not the gate's business
            }
            seen_runnable += 1;
            if let Some((_, _, why)) = SKIP.iter().find(|(p, i, _)| *p == rel && *i == n) {
                println!("{rel}#{n}: skipped — {why}");
                continue;
            }

            // the book's host lane: offer what the block names — and
            // DECLARE what was offered on the root (the structural
            // form the wasm host stamps; the world's heads are the
            // declaration's rows, calc included)
            let tree = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let mut program = rut_driver::Bundle::builder();
            let mut heads: Vec<&str> = Vec::new();
            for (name, dir) in [
                ("ink_host", "rut/ink_host"),
                ("ink", "rut/ink"),
                ("flow", "rut/flow"),
                ("json", "rut/json"),
                ("strbuild", "rut/strbuild"),
                ("async_host", "rut/async_host"),
                ("futures", "rut/futures"),
                ("http_host", "rut/http_host"),
                ("http", "rut/http"),
                ("calc", "rut/calc"),
                ("calc_host", "rut/calc_host"),
            ] {
                if body.contains(&format!("use {name}::")) {
                    let walked = rut_native::dir_pkgs(&tree.join(dir))
                        .unwrap_or_else(|e| panic!("{rel}#{n}: mount {name}: {e}"));
                    for p in walked.pkgs() {
                        program = program.pkg(p.clone());
                    }
                    heads.push(name);
                }
            }
            program = program.pkg(
                rut_driver::Pkg::builder("main", &body, rut_driver::Mode::Impl)
                    .manifest(rut_driver::Manifest::lib("main", &heads))
                    .build(),
            );
            let program = program.build();
            // the rows snapshot the installs answer to (the offered
            // world's rows — main carries none)
            let ctx = program.host_pkg_ctx();

            let compiled = match rut_driver::Session::builder()
                .bundle(program)
                .entrypoint("main")
                .build()
                .compile()
            {
                Ok(c) => c,
                Err(e) => {
                    failures.push(format!("{rel}#{n}: {e}"));
                    continue;
                }
            };
            if !compiled.graph.diags.is_empty() {
                failures.push(format!(
                    "{rel}#{n}: diags:\n{}",
                    rut_lexer::diag::render_diags(&body, &compiled.graph.diags)
                ));
                continue;
            }
            let Some(prog) = compiled.graph.program else {
                failures.push(format!("{rel}#{n}: no binary emitted"));
                continue;
            };
            if let Err(e) = rut_vm::verify::verify(&prog) {
                failures.push(format!("{rel}#{n}: verify: {e}"));
                continue;
            }

            // the budgets the playground test pins (5M fuel / 4 MiB heap)
            let lines: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
            let sink = lines.clone();
            let limits = rut_vm::interp::Limits {
                fuel: Some(5_000_000),
                heap_limit_bytes: Some(4 * 1024 * 1024),
                interrupt_every: 1024,
            };
            // the bindings BEFORE the Vm: the same set the wasm
            // host's RutEngine::run installs — the buttons' answers are the truth
            let mut hosts = rut_vm::interp::HostRegistry::new();
            hosts.install_host_pkg(
                &ctx,
                rut_std::logger::pkg(move |msg| sink.borrow_mut().push(msg.to_string())),
            );
            hosts.install_host_pkg(&ctx, rut_std::math::pkg());
            hosts.install_host_pkg(&ctx, rut_std::async_host::pkg());
            hosts.install_host_pkg(&ctx, rut_std::strbuild::pkg());
            let mut vm = match rut_vm::interp::Vm::builder()
                .program(Rc::new(prog))
                .limits(limits)
                .hosts(hosts)
                .build()
            {
                Ok(vm) => vm,
                Err(t) => {
                    failures.push(format!("{rel}#{n}: boot: {}", t.msg));
                    continue;
                }
            };
            if let Err(t) = vm.call::<_, ()>("main", ()) {
                failures.push(format!("{rel}#{n}: trap: {} — {}", t.name(), t.msg));
                continue;
            }
            // the async driving loop (the wasm host's own): drain ready
            // tasks and advance the virtual clock — idle without launches
            if !vm.is_running() {
                for _ in 0..1_000_000 {
                    if (vm.run_ready().is_err() || vm.next_deadline().is_none())
                        && vm.pending_tasks() == 0
                    {
                        break;
                    }
                }
            }
            println!("{rel}#{n}: ok ({} lines)", lines.borrow().len());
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
