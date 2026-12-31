//! The `rut-wasmi` face has no Rust host provider registration API: the
//! browser engine builder/factory never exposes `RustProvider`/`rust_provider`
//! and never reaches the host-engine provider join. In-process Rust host rows
//! are registered only on `rut-wasmtime`'s engine builder.

use std::path::{Path, PathBuf};

const FORBIDDEN: [&str; 5] = [
    "RustProvider",
    "rust_provider",
    "RustProviderRegistration",
    "load_native_with_rust",
    "load_native",
];

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn wasmi_engine_builder_and_factory_expose_no_rust_provider_registration() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root");
    let src = root.join("crates/rut-wasmi/src");
    let mut files = Vec::new();
    rust_sources(&src, &mut files);
    assert!(
        !files.is_empty(),
        "the gate scanned rut-wasmi's production sources"
    );
    files.sort();
    let mut failures = Vec::new();
    for file in files {
        let rel = file
            .strip_prefix(&root)
            .expect("file under repo root")
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(&file).expect("read rust source");
        for (line_no, line) in text.lines().enumerate() {
            for token in FORBIDDEN {
                if line.contains(token) {
                    failures.push(format!(
                        "{rel}:{}: wasmi face spells `{token}`",
                        line_no + 1
                    ));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "rut-wasmi exposes no RustProvider registration API:\n{}",
        failures.join("\n")
    );
}
