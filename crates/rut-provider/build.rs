//! Prepares the `rut:provider` WIT contract for the WASI 0.3 component
//! bindings lane.
//!
//! The contract text is owned by `rut-abi` (`crates/rut-abi/wit/rut-provider.wit`)
//! and embedded there as `RUT_PROVIDER_WIT`. `wit-bindgen` needs a world to
//! generate bindings for, so this build script derives a world exporting the
//! `api` interface from that one contract file into `OUT_DIR` (never a second
//! hand-kept copy).

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../rut-abi/wit/rut-provider.wit");
    println!("cargo:rerun-if-changed=build.rs");

    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let contract = manifest.join("../rut-abi/wit/rut-provider.wit");
    let source = fs::read_to_string(&contract).expect("read rut-abi rut-provider.wit contract");
    assert!(
        source.contains("package rut:provider@1.0.0;"),
        "rut-abi WIT contract package spelling drifted"
    );
    assert!(
        source.contains("interface api {"),
        "rut-abi WIT contract interface spelling drifted"
    );

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("wit");
    fs::create_dir_all(&out_dir).expect("create derived WIT dir");
    let world = format!("{source}\nworld provider {{\n    export api;\n}}\n");
    fs::write(out_dir.join("rut-provider.wit"), world).expect("write derived WIT contract");
}
