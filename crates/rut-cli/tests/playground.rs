//! Playground classics gate — every `demo/src/examples/*/src/index.rut`
//! compiles AND runs clean through the full pipeline: the demo reads the
//! same sources raw, so what the page offers to run is exactly what the
//! native engine accepts and executes — never a hand-written guess.

mod common;

use rut_host::HostEngine as _;

fn examples_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo/src/examples")
}

#[test]
fn classics_run_clean() {
    let dir = examples_dir();
    // the dir-shaped classics: one module dir (rut.jsonc + src/index.rut) per
    // name — the snippet identity is the DIRECTORY name
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .map(|d| d.join("src/index.rut"))
        .collect();
    files.sort();
    assert!(
        files.len() >= 12,
        "the classics corpus is missing — found {} files in {}",
        files.len(),
        dir.display()
    );

    let mut failures: Vec<String> = Vec::new();
    let cache = common::test_module_cache();
    for path in &files {
        // the snippet identity is the EXAMPLE dir — `src/index.rut`'s
        // grandparent, not the `src/` shell
        let pkg = path.parent().unwrap().parent().unwrap();
        let name = pkg.file_name().unwrap().to_string_lossy().into_owned();
        let src = std::fs::read_to_string(path).unwrap();

        // the classics use the libraries offered beside the engine;
        // the core prelude auto-offers. The root DECLARES its uses
        // structurally — the classic's own rut.jsonc is the manifest
        // (the same file the page's manifest-honoring lane reads),
        // parsed at the door.
        let manifest = rut_driver::parse_manifest(
            &std::fs::read_to_string(pkg.join("rut.jsonc"))
                .unwrap_or_else(|e| panic!("{name}: read its rut.jsonc: {e}")),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut program = rut_driver::Bundle::builder().pkg(
            rut_driver::Pkg::builder("main", &src)
                .manifest(manifest)
                .build(),
        );
        program = common::mount_bundle(program, &common::ink_bundle());
        let program = program.root("main").build();
        let compiled = match rut_driver::Session::builder()
            .bundle(program)
            .build()
            .compile()
        {
            Ok(c) => c,
            Err(e) => {
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        if !compiled.diags().is_empty() {
            failures.push(format!("{name}: diags:\n{}", compiled.render_diags()));
            continue;
        }
        if compiled.emitted().is_none() {
            failures.push(format!("{name}: no binary emitted"));
            continue;
        }
        let mut engine = common::build_engine(
            &cache,
            compiled,
            rut_host::ProviderPolicy::new(),
            5_000_000,
            Some(4 * 1024 * 1024),
        );
        if let Err(t) = engine.call_offer::<_, ()>("main", ()) {
            failures.push(format!("{name}: trap: {} — {}", t.kind.name(), t.message));
            continue;
        }
        if let Err(t) = common::drive_idle(&mut engine) {
            failures.push(format!(
                "{name}: drive trap: {} — {}",
                t.kind.name(),
                t.message
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}
