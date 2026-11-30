//! Playground classics gate — every `demo/src/examples/*/src/mod.rut`
//! compiles AND runs clean through the full pipeline: the demo reads the
//! same sources raw, so what the page offers to run is exactly what the
//! native engine accepts and executes — never a hand-written guess.

use std::rc::Rc;

fn examples_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo/src/examples")
}

#[test]
fn classics_run_clean() {
    let dir = examples_dir();
    // the dir-shaped classics: one module dir (rut.jsonc + src/mod.rut) per
    // name — the snippet identity is the DIRECTORY name
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .map(|d| d.join("src/mod.rut"))
        .collect();
    files.sort();
    assert!(
        files.len() >= 12,
        "the classics corpus is missing — found {} files in {}",
        files.len(),
        dir.display()
    );

    let mut failures: Vec<String> = Vec::new();
    for path in &files {
        // the snippet identity is the EXAMPLE dir — `src/mod.rut`'s
        // grandparent, not the `src/` shell
        let pkg = path.parent().unwrap().parent().unwrap();
        let name = pkg.file_name().unwrap().to_string_lossy().into_owned();
        let src = std::fs::read_to_string(path).unwrap();

        // the classics use the toolchain libs (`ink`+`ink_host`, `pouch`) —
        // third-party pkgs mounted from the tree (the driver doesn't
        // know them); `nmapset` is the map lane — it pulls `nmap_host`
        // through its own `[deps]` row, so that pkg mounts with it
        let tree = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        // the classics use the toolchain libs offered from the tree;
        // calc rides beside; the core prelude auto-offers. The root
        // DECLARES its uses structurally — the classic's own rut.jsonc
        // is the manifest (the same file the page's manifest-honoring
        // lane reads), parsed at the door.
        let manifest = rut_driver::parse_manifest(
            &std::fs::read_to_string(pkg.join("rut.jsonc"))
                .unwrap_or_else(|e| panic!("{name}: read its rut.jsonc: {e}")),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut program = rut_driver::Bundle::builder().pkg(
            rut_driver::Pkg::builder("main", &src, rut_driver::Mode::Impl)
                .manifest(manifest)
                .build(),
        );
        for d in ["rut/ink", "rut/pouch", "rut/nmapset", "rut/calc"] {
            let pkgs =
                rut_native::dir_pkgs(&tree.join(d)).unwrap_or_else(|e| panic!("mount {d}: {e}"));
            for p in pkgs.pkgs() {
                program = program.pkg(p.clone());
            }
        }
        let out = match rut_driver::Session::builder()
            .bundle(program.build())
            .entrypoint("main")
            .build()
            .compile()
        {
            Ok(c) => c,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        if !out.graph.diags.is_empty() {
            failures.push(format!(
                "{name}: diags:\n{}",
                rut_lexer::diag::render_diags(&src, &out.graph.diags)
            ));
            continue;
        }
        let Some(prog) = out.graph.program else {
            failures.push(format!("{name}: no binary emitted"));
            continue;
        };
        if let Err(e) = rut_vm::verify::verify(&prog) {
            failures.push(format!("{name}: verify: {e}"));
            continue;
        }
        let limits = rut_vm::interp::Limits {
            fuel: Some(5_000_000),
            heap_limit_bytes: Some(4 * 1024 * 1024),
            interrupt_every: 1024,
        };
        // the bindings BEFORE the Vm: the compiled program
        // carries calc's and ink_host's thunks (mount = declare =
        // install); the nmap pkg rides like the CLI's — reached only
        // by a program that declares the nmap lane. The log sink
        // discards: the run's truth here is the trap channel, not the
        // bytes.
        // the installs against the offered world's rows snapshot
        let mut program = rut_driver::Bundle::builder();
        for d in ["rut/ink", "rut/pouch", "rut/nmapset"] {
            let walked =
                rut_native::dir_pkgs(&tree.join(d)).unwrap_or_else(|e| panic!("mount {d}: {e}"));
            for p in walked.pkgs() {
                program = program.pkg(p.clone());
            }
        }
        let walked = rut_native::dir_pkgs(&tree.join("rut/calc"))
            .unwrap_or_else(|e| panic!("mount calc: {e}"));
        for p in walked.pkgs() {
            program = program.pkg(p.clone());
        }
        let ctx = program.build().host_pkg_ctx();
        let mut hosts = rut_vm::interp::HostRegistry::new();
        hosts.install_host_pkg(&ctx, rut_std::logger::pkg(|_| {}));
        hosts.install_host_pkg(&ctx, rut_std::math::pkg());
        hosts.install_host_pkg(&ctx, rut_std::nmap::pkg());
        let mut vm = match rut_vm::interp::Vm::builder()
            .program(Rc::new(prog))
            .limits(limits)
            .hosts(hosts)
            .build()
        {
            Ok(vm) => vm,
            Err(t) => {
                failures.push(format!("{name}: boot: {}", t.msg));
                continue;
            }
        };
        if let Err(t) = vm.call::<_, ()>("main", ()) {
            failures.push(format!("{name}: trap: {} — {}", t.name(), t.msg));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
