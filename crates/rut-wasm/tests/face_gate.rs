//! The browser-face API law: `rut-wasm` and `rut-wasmi` expose no Rust host
//! provider registration door (`RustProvider`/`rust_provider`), and neither
//! source reaches the native provider join. Browser mount/selection skips
//! `kind: "rust"` declarations; only `rut-wasmtime`'s native builder accepts
//! registrations.

use std::path::{Path, PathBuf};

const FORBIDDEN: [&str; 5] = [
    "RustProvider",
    "rust_provider",
    "RustProviderRegistration",
    "load_native_with_rust",
    "load_native",
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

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
fn browser_crates_expose_no_rust_provider_registration_api() {
    let root = workspace_root();
    let mut failures = Vec::new();
    for crate_name in ["rut-wasm", "rut-wasmi"] {
        let src = root.join("crates").join(crate_name).join("src");
        let mut files = Vec::new();
        rust_sources(&src, &mut files);
        assert!(
            !files.is_empty(),
            "the gate scanned {crate_name}'s production sources"
        );
        files.sort();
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
                            "{rel}:{}: browser face spells `{token}`",
                            line_no + 1
                        ));
                    }
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "rut-wasm/rut-wasmi expose no RustProvider registration API; \
         only the native rut-wasmtime builder registers a rust provider:\n{}",
        failures.join("\n")
    );
}
