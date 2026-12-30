//! Pins the locked `wasmtime` version into the compiled crate so the
//! compiled-module cache key and public API can name the exact engine
//! version without guessing or reading `Cargo.lock` at runtime.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../../Cargo.lock");
    let lock_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    let lock = std::fs::read_to_string(&lock_path).unwrap_or_else(|e| {
        panic!(
            "rut-wasmtime build: cannot read workspace Cargo.lock at {}: {e}",
            lock_path.display()
        )
    });
    let mut version: Option<String> = None;
    let mut saw_wasmtime = false;
    let mut in_wasmtime = false;
    for line in lock.lines() {
        let line = line.trim();
        if line == "[[package]]" {
            in_wasmtime = false;
        } else if line == "name = \"wasmtime\"" {
            in_wasmtime = true;
            saw_wasmtime = true;
        } else if in_wasmtime {
            if let Some(rest) = line.strip_prefix("version = \"") {
                if let Some(v) = rest.strip_suffix('"') {
                    version = Some(v.to_owned());
                    in_wasmtime = false;
                }
            }
        }
    }
    if !saw_wasmtime {
        panic!(
            "rut-wasmtime build: workspace Cargo.lock at {} has no [[package]] named \"wasmtime\"",
            lock_path.display()
        );
    }
    let version = version.unwrap_or_else(|| {
        panic!(
            "rut-wasmtime build: wasmtime package entry in {} has no version field",
            lock_path.display()
        )
    });
    println!("cargo:rustc-env=RUT_WASMTIME_VERSION={version}");
}
