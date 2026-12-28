//! `rut provider build` lane: reproducible wasm check, provider.lock
//! validation and refusal of a missing package directory.

use std::path::Path;
use std::process::Command;

fn repo_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

fn rut() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rut"))
}

#[test]
fn provider_build_check_accepts_committed_ink_artifacts() {
    let root = repo_root();
    let home = rut_testkit::Scratch::new("provider-build-home");
    let out = rut()
        .current_dir(&root)
        .env("RUT_HOME", &*home)
        .args([
            "provider",
            "build",
            "--check",
            "--root",
            root.to_str().unwrap(),
            "pkgs/ink/rut",
        ])
        .output()
        .expect("run rut provider build --check");
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("ink"), "{text}");
    assert!(text.contains("--check"), "{text}");
}

#[test]
fn provider_build_refuses_a_bare_directory_or_empty_selection() {
    let scratch = rut_testkit::Scratch::new("provider-build-bare");
    let out = rut()
        .args(["provider", "build", scratch.to_str().unwrap()])
        .output()
        .expect("run bare provider build");
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("not a package directory"), "{err}");

    let out = rut()
        .args(["provider", "build"])
        .output()
        .expect("run empty provider build");
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("no package directories selected"), "{err}");
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn copy_repo_builder_env(root: &Path) {
    let src = repo_root().join("scripts/provider-builder.env");
    let text = std::fs::read_to_string(&src).expect("read repo builder env");
    std::fs::create_dir_all(root.join("scripts")).unwrap();
    std::fs::write(root.join("scripts/provider-builder.env"), text).unwrap();
}

struct ScratchPkg {
    _root: rut_testkit::Scratch,
    pkg: std::path::PathBuf,
    artifact: std::path::PathBuf,
    lock: std::path::PathBuf,
}

fn scratch_pkg(tag: &str) -> ScratchPkg {
    let root = rut_testkit::Scratch::new(tag);
    let pkg = root.join("pkg");
    let artifact_rel = "host/native/x86_64-unknown-linux-gnu/libnative_fixture_provider.so";
    let manifest = r#"{
  "name": "native_fixture",
  "version": "0.2.0",
  "host": {
    "providers": [
      { "kind": "native", "target": "x86_64-unknown-linux-gnu",
        "artifact": "host/native/x86_64-unknown-linux-gnu/libnative_fixture_provider.so", "abi": 1 }
    ]
  }
}
"#;
    let src = "export host function ping() -> bool;\n";
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join("rut.jsonc"), manifest).unwrap();
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::create_dir_all(pkg.join("provider/src")).unwrap();
    std::fs::create_dir_all(pkg.join("host/native/x86_64-unknown-linux-gnu")).unwrap();
    std::fs::write(pkg.join("src/index.rut"), src).unwrap();
    std::fs::write(
        pkg.join("provider/Cargo.toml"),
        r#"[package]
name = "native-fixture-provider"
version = "0.2.0"
edition = "2021"

[lib]
name = "rut_native_fixture_provider"
crate-type = ["cdylib"]
"#,
    )
    .unwrap();
    std::fs::write(pkg.join("provider/src/lib.rs"), "").unwrap();
    let source_so = rut_testkit::fixture_package_dir("print")
        .join("host/native/x86_64-unknown-linux-gnu/libprint_provider.so");
    let bytes = std::fs::read(&source_so).expect("read fixture native artifact");
    std::fs::write(pkg.join(artifact_rel), &bytes).unwrap();
    let fp = rut_driver::bundle::pkg_fp_with_providers(
        manifest.as_bytes(),
        &[("src/index.rut".to_string(), src.as_bytes().to_vec())],
        &[(artifact_rel.to_string(), bytes.clone())],
    );
    let lock = root.join("provider.lock.json");
    let doc = serde_json::json!({
        "version": 1,
        "artifacts": [{
            "package": "native_fixture",
            "spec_hash": format!("{fp:016x}"),
            "kind": "native",
            "target": "x86_64-unknown-linux-gnu",
            "artifact_path": artifact_rel,
            "sha256": hex(&rut_host::sha256(&bytes)),
            "recipe": "rut-provider-build-v1;toolchain=1.100.0;target=x86_64-unknown-linux-gnu;cargo-build --release --locked;panic=unwind"
        }]
    });
    std::fs::write(&lock, serde_json::to_string_pretty(&doc).unwrap() + "\n").unwrap();
    copy_repo_builder_env(&root);
    ScratchPkg {
        _root: root,
        pkg: pkg.clone(),
        artifact: pkg.join(artifact_rel),
        lock,
    }
}

fn run_check(sp: &ScratchPkg, extra: &[&str]) -> std::process::Output {
    let root = sp.pkg.parent().expect("scratch root");
    rut()
        .current_dir(root)
        .args([
            "provider",
            "build",
            "--check",
            "--root",
            root.to_str().unwrap(),
        ])
        .args(extra)
        .arg("pkg")
        .output()
        .expect("run provider build --check")
}

#[test]
fn provider_build_check_validates_native_abi_and_recipe() {
    let sp = scratch_pkg("provider-native-ok");
    let root = sp.pkg.parent().unwrap();
    let out = rut()
        .current_dir(root)
        .args([
            "provider",
            "build",
            "--check",
            "--root",
            root.to_str().unwrap(),
            "pkg",
        ])
        .output()
        .expect("run check");
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("native_fixture"), "{text}");
    assert!(text.contains("--check"), "{text}");
}

#[test]
fn provider_build_check_refuses_native_artifact_drift_and_bad_abi() {
    let sp = scratch_pkg("provider-native-drift");
    // appended byte: still valid ELF/ABI, but sha drifted from the lock pin
    let mut bytes = std::fs::read(&sp.artifact).unwrap();
    bytes.push(0);
    std::fs::write(&sp.artifact, &bytes).unwrap();
    let root = sp.pkg.parent().unwrap();
    let out = rut()
        .current_dir(root)
        .args([
            "provider",
            "build",
            "--check",
            "--root",
            root.to_str().unwrap(),
            "pkg",
        ])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("committed sha256") && err.contains("provider.lock.json pin"),
        "{err}"
    );

    let sp = scratch_pkg("provider-native-bad-abi");
    std::fs::write(&sp.artifact, b"not an ELF shared object").unwrap();
    let out = run_check(&sp, &[]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("not an ELF shared object"), "{err}");

    let sp = scratch_pkg("provider-native-missing-export");
    let bytes = std::fs::read(&sp.artifact).unwrap();
    let trimmed: Vec<u8> = bytes
        .windows(b"rut_host_abi_v1".len())
        .enumerate()
        .find(|(_, w)| *w == b"rut_host_abi_v1")
        .map(|(i, _)| {
            let mut b = bytes.clone();
            for x in &mut b[i..i + b"rut_host_abi_v1".len()] {
                *x = b'X';
            }
            b
        })
        .expect("symbol string present");
    // keep lock sha matching so only the ABI check can refuse
    std::fs::write(&sp.artifact, &trimmed).unwrap();
    let fp_doc = std::fs::read_to_string(&sp.lock).unwrap();
    let mut doc: serde_json::Value = serde_json::from_str(&fp_doc).unwrap();
    doc["artifacts"][0]["sha256"] = serde_json::Value::String(hex(&rut_host::sha256(&trimmed)));
    std::fs::write(&sp.lock, serde_json::to_string_pretty(&doc).unwrap() + "\n").unwrap();
    let out = run_check(&sp, &[]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("missing ABI v1 export") || err.contains("not an ELF"),
        "{err}"
    );
}

#[test]
fn provider_build_check_refuses_recipe_drift_and_missing_lock_rows() {
    let sp = scratch_pkg("provider-native-recipe");
    let text = std::fs::read_to_string(&sp.lock).unwrap();
    std::fs::write(&sp.lock, text.replace("panic=unwind", "panic=abort")).unwrap();
    let out = run_check(&sp, &[]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("recipe drifted"), "{err}");

    let sp = scratch_pkg("provider-native-missing-lock");
    std::fs::write(&sp.lock, r#"{"version":1,"artifacts":[]}"#).unwrap();
    let out = run_check(&sp, &[]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("no provider.lock.json entry"), "{err}");

    let sp = scratch_pkg("provider-native-bad-version");
    std::fs::write(&sp.lock, r#"{"version":2,"artifacts":[]}"#).unwrap();
    let out = run_check(&sp, &[]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("unsupported provider lock version 2"), "{err}");
}

#[test]
fn provider_build_check_refuses_placeholder_builder_digest() {
    let sp = scratch_pkg("provider-builder-placeholder");
    let root = sp.pkg.parent().unwrap();
    let zero = "sha256:0000000000000000000000000000000000000000000000000000000000000000";
    std::fs::write(
        root.join("scripts/provider-builder.env"),
        format!(
            "RUT_PROVIDER_BUILDER_DIGEST=\"{zero}\"\nRUT_PROVIDER_BUILDER_IMAGE=\"example/builder@{zero}\"\n"
        ),
    )
    .unwrap();
    let out = run_check(&sp, &[]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("all-zero placeholders are refused")
            || err.contains("not a real pinned sha256 digest"),
        "{err}"
    );
}

#[cfg(unix)]
#[test]
fn provider_build_check_refuses_a_symlinked_provider_ancestor() {
    let sp = scratch_pkg("provider-symlink-ancestor");
    let root = sp.pkg.parent().unwrap();
    let real = root.join("real-native");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::rename(&sp.artifact, real.join("libnative_fixture_provider.so")).unwrap();
    let parent = sp.artifact.parent().unwrap();
    std::fs::remove_dir_all(parent).unwrap();
    std::os::unix::fs::symlink(&real, parent).unwrap();
    let out = run_check(&sp, &[]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("symbolic link") && err.contains("path component"),
        "{err}"
    );
}

#[test]
fn provider_build_workspace_discovers_packages_with_providers() {
    let sp = scratch_pkg("provider-workspace");
    let root = sp.pkg.parent().unwrap();
    let out = rut()
        .current_dir(root)
        .args([
            "provider",
            "build",
            "--check",
            "--workspace",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("run workspace check");
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("native_fixture"), "{text}");
    assert!(text.contains("across 1 package(s)"), "{text}");
}

// ---- host.providers kind "rust": no artifact build/check/lock ------------

fn scratch_rust_only(tag: &str) -> (rut_testkit::Scratch, std::path::PathBuf) {
    let root = rut_testkit::Scratch::new(tag);
    let pkg = root.join("pkg");
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::write(
        pkg.join("rut.jsonc"),
        r#"{
  "name": "rust_only",
  "version": "0.2.0",
  "host": {
    "providers": [
      { "kind": "rust", "abi": 1 }
    ]
  }
}
"#,
    )
    .unwrap();
    std::fs::write(
        pkg.join("src/index.rut"),
        "export host function ping(x: i32) -> i32;\n",
    )
    .unwrap();
    (root, pkg)
}

#[test]
fn provider_build_treats_a_rust_only_package_as_a_clean_noop() {
    let (root, pkg) = scratch_rust_only("provider-rust-only");
    for args in [
        vec!["provider", "build"],
        vec!["provider", "build", "--check"],
    ] {
        let out = rut()
            .current_dir(&*root)
            .args(&args)
            .args(["--root", root.to_str().unwrap(), "pkg"])
            .output()
            .expect("run rust-only provider build");
        assert!(
            out.status.success(),
            "args {args:?}: stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(text.contains("0 artifact(s)"), "{text}");
        assert!(text.contains("across 0 package(s)"), "{text}");
    }
    // workspace discovery also handles a rust-only package without erroring
    let out = rut()
        .current_dir(&*root)
        .args([
            "provider",
            "build",
            "--workspace",
            "--root",
            root.to_str().unwrap(),
        ])
        .output()
        .expect("run workspace rust-only provider build");
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("0 artifact(s)"), "{text}");
    assert!(text.contains("across 0 package(s)"), "{text}");
    assert!(
        !root.join("provider.lock.json").exists(),
        "a rust-only provider build writes no provider.lock.json"
    );
    assert!(
        !pkg.join("host").exists(),
        "a rust-only provider build writes no artifact tree"
    );
}

#[test]
fn pack_accepts_rust_declared_package_source_only_and_identity_tracks_rust_row() {
    let (root, pkg) = scratch_rust_only("provider-pack-rust");
    let home = rut_testkit::Scratch::new("provider-pack-rust-home");
    let out1 = root.join("rust_only_1.zip");
    let first = rut()
        .current_dir(&*root)
        .env("RUT_HOME", &*home)
        .args(["pack", pkg.to_str().unwrap(), "-o", out1.to_str().unwrap()])
        .output()
        .expect("run rut pack on rust-only package");
    assert!(
        first.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&first.stdout),
        String::from_utf8_lossy(&first.stderr)
    );
    let zip1 = std::fs::read(&out1).expect("packed rust-only source zip");
    let entries1 = rut_driver::bundle::read_srczip(&zip1).expect("source zip reads");
    let names1: Vec<&str> = entries1.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names1,
        vec!["rut.jsonc", "src/index.rut"],
        "a rust declaration rides the manifest only — no provider artifact files: {names1:?}"
    );
    assert!(
        names1.iter().all(|n| !n.starts_with("host/")),
        "no host/rust or other artifact path is packed: {names1:?}"
    );
    let loaded1 = rut_driver::Bundle::parse(&zip1).expect("packed rust source parses");
    let spec1 = loaded1.root_spec().expect("root spec").hash();
    let pkg1 = loaded1.pkgs().first().expect("root package");
    assert_eq!(pkg1.manifest().host.providers.len(), 1);
    assert_eq!(
        pkg1.manifest().host.providers[0].kind,
        rut_driver::ProviderKind::Rust
    );
    assert!(
        pkg1.providers().is_empty(),
        "no provider file records ride a rust declaration"
    );

    // Change the rust row's manifest bytes (same valid declaration,
    // different spelling): the packed zip and package Spec must move.
    std::fs::write(
        pkg.join("rut.jsonc"),
        r#"{
  "name": "rust_only",
  "version": "0.2.0",
  "host": {
    "providers": [
      {"kind":"rust","abi":1}
    ]
  }
}
"#,
    )
    .unwrap();
    let out2 = root.join("rust_only_2.zip");
    let second = rut()
        .current_dir(&*root)
        .env("RUT_HOME", &*home)
        .args(["pack", pkg.to_str().unwrap(), "-o", out2.to_str().unwrap()])
        .output()
        .expect("run rut pack after rust row rewrite");
    assert!(
        second.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&second.stdout),
        String::from_utf8_lossy(&second.stderr)
    );
    let zip2 = std::fs::read(&out2).expect("repacked rust-only source zip");
    assert_ne!(
        zip1, zip2,
        "the rust row manifest bytes move the source zip"
    );
    let entries2 = rut_driver::bundle::read_srczip(&zip2).expect("repacked source zip reads");
    let names2: Vec<&str> = entries2.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names2, vec!["rut.jsonc", "src/index.rut"]);
    let loaded2 = rut_driver::Bundle::parse(&zip2).expect("repacked rust source parses");
    let spec2 = loaded2.root_spec().expect("root spec").hash();
    assert_ne!(
        spec1, spec2,
        "changing the rust row manifest bytes moves the package Spec"
    );
    assert!(
        !pkg.join("host").exists(),
        "packing a rust-declared package writes no artifact tree"
    );
    assert!(
        !root.join("provider.lock.json").exists(),
        "packing a rust-declared package writes no provider.lock.json"
    );
}

#[test]
fn provider_build_refuses_a_rust_provider_lock_entry() {
    let (root, _pkg) = scratch_rust_only("provider-rust-lock");
    let lock = serde_json::json!({
        "version": 1,
        "artifacts": [{
            "package": "rust_only",
            "spec_hash": "0000000000000000",
            "kind": "rust",
            "target": "",
            "artifact_path": "",
            "sha256": "",
            "recipe": ""
        }]
    });
    std::fs::write(
        root.join("provider.lock.json"),
        serde_json::to_string_pretty(&lock).unwrap() + "\n",
    )
    .unwrap();
    let out = rut()
        .current_dir(&*root)
        .args(["provider", "build", "--root", root.to_str().unwrap(), "pkg"])
        .output()
        .expect("run rust-lock refusal");
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("provider.lock.json has no entry for kind `rust`"),
        "{err}"
    );
}

const MINIMAL_WASM_PROVIDER_LIB: &str = r#"#![no_std]

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

#[no_mangle]
pub extern "C" fn rut_host_abi_v1() -> i32 { 1 }
#[no_mangle]
pub extern "C" fn rut_host_init_v1() -> i32 { 0 }
#[no_mangle]
pub extern "C" fn rut_host_reset_v1() -> i32 { 0 }
#[no_mangle]
pub extern "C" fn rut_host_alloc_v1(_len: usize) -> *mut u8 { core::ptr::null_mut() }
#[no_mangle]
pub extern "C" fn rut_host_free_v1(_ptr: *mut u8, _len: usize) -> i32 { 0 }
#[no_mangle]
pub extern "C" fn rut_host_result_free_v1(_ptr: *mut u8) -> i32 { 0 }
#[no_mangle]
pub extern "C" fn rut_host_describe_v1() -> i32 { 0 }
#[no_mangle]
pub extern "C" fn rut_host_call_v1(_row: u64, _p: *const u8, _len: usize) -> i32 { 0 }
#[no_mangle]
pub extern "C" fn rut_host_call_async_v1(_row: u64, _p: *const u8, _len: usize, _fut: u32) -> i32 { 0 }
#[no_mangle]
pub extern "C" fn rut_host_poll_async_v1(_fut: u32) -> i32 { 0 }
#[no_mangle]
pub extern "C" fn rut_host_cancel_async_v1(_fut: u32) -> i32 { 0 }
#[no_mangle]
pub extern "C" fn rut_host_opaque_drop_v1(_local: u32) -> i32 { 0 }

#[used]
static KEEP: u8 = 1;
"#;

#[test]
fn provider_build_mixed_rust_and_web_wasm_builds_and_checks_only_the_web_row() {
    let root = rut_testkit::Scratch::new("provider-mixed-rust-web");
    let pkg = root.join("pkg");
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::write(
        pkg.join("rut.jsonc"),
        r#"{
  "name": "mixed_host",
  "version": "0.2.0",
  "host": {
    "providers": [
      { "kind": "rust", "abi": 1 },
      { "kind": "web-wasm", "target": "wasm32-unknown-unknown",
        "artifact": "host/web-wasm/mixed_host.web.wasm", "abi": 1 }
    ]
  }
}
"#,
    )
    .unwrap();
    std::fs::write(
        pkg.join("src/index.rut"),
        "export host function ping(x: i32) -> i32;\n",
    )
    .unwrap();
    std::fs::create_dir_all(pkg.join("provider/src")).unwrap();
    std::fs::write(
        pkg.join("provider/Cargo.toml"),
        r#"[package]
name = "mixed-host-provider"
version = "0.2.0"
edition = "2021"

[lib]
name = "rut_mixed_host_provider"
crate-type = ["cdylib"]
"#,
    )
    .unwrap();
    std::fs::write(
        pkg.join("provider/Cargo.lock"),
        r#"# This file is automatically @generated by Cargo.
# It is not intended for manual editing.
version = 4

[[package]]
name = "mixed-host-provider"
version = "0.2.0"
"#,
    )
    .unwrap();
    std::fs::write(pkg.join("provider/src/lib.rs"), MINIMAL_WASM_PROVIDER_LIB).unwrap();

    let artifact = pkg.join("host/web-wasm/mixed_host.web.wasm");
    for check in [false, true] {
        let mut cmd = rut();
        cmd.current_dir(&*root);
        cmd.args(["provider", "build"]);
        if check {
            cmd.arg("--check");
        }
        let out = cmd
            .args(["--root", root.to_str().unwrap(), "pkg"])
            .output()
            .expect("run mixed provider build");
        assert!(
            out.status.success(),
            "check={check}: stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(text.contains("mixed_host: web-wasm"), "{text}");
        assert!(text.contains("host/web-wasm/mixed_host.web.wasm"), "{text}");
        assert!(text.contains("1 artifact(s)"), "{text}");
        assert!(text.contains("across 1 package(s)"), "{text}");
        assert!(!text.contains("rust"), "{text}");
    }
    let bytes = std::fs::read(&artifact).expect("web-wasm artifact built");
    assert_eq!(&bytes[..4], b"\0asm", "the web-wasm row was built");
    assert!(
        !root.join("provider.lock.json").exists(),
        "no lock entry (and no rust entry) is written for a rust + web-wasm package"
    );
    assert!(
        !pkg.join("host/rust").exists(),
        "the rust row writes no artifact directory"
    );
}

// ---- host.providers kind "wasi": wasm32-wasip3 component lane -----------

const WASIP3_WASI_IMPORTS: [&str; 3] = ["wasi:cli", "wasi:clocks", "wasi:random"];

const WASIP3_PROVIDER_LIB: &str = r#"use rut_provider::{provider, sync_row, RowOutcome};

fn ping() -> RowOutcome<i32> {
    RowOutcome::Ok(7)
}

provider!(package = "wasi_fixture", rows = [
    sync_row!(module = "index.rut", ping: () -> i32),
]);
"#;

const WASI_ARTIFACT_REL: &str = "host/wasi/wasm32-wasip3/wasi_fixture.wasi.wasm";

struct ScratchWasiPkg {
    _root: rut_testkit::Scratch,
    root: std::path::PathBuf,
    pkg: std::path::PathBuf,
    artifact: std::path::PathBuf,
    lock: std::path::PathBuf,
}

fn write_wasi_manifest(pkg: &Path, imports: &[&str]) {
    let imports_json = serde_json::to_string(imports).unwrap();
    let manifest = format!(
        r#"{{
  "name": "wasi_fixture",
  "version": "0.2.0",
  "host": {{
    "providers": [
      {{ "kind": "wasi", "target": "wasm32-wasip3",
        "artifact": "{WASI_ARTIFACT_REL}", "abi": 1,
        "imports": {imports_json} }}
    ]
  }}
}}
"#
    );
    std::fs::write(pkg.join("rut.jsonc"), manifest).unwrap();
}

fn scratch_wasi_pkg(tag: &str, imports: &[&str]) -> ScratchWasiPkg {
    let root = rut_testkit::Scratch::new(tag);
    let root_path = root.to_path_buf();
    let pkg = root.join("pkg");
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::create_dir_all(pkg.join("provider/src")).unwrap();
    write_wasi_manifest(&pkg, imports);
    std::fs::write(
        pkg.join("src/index.rut"),
        "export host function ping() -> i32;\n",
    )
    .unwrap();
    let provider_path = repo_root().join("crates/rut-provider");
    let provider_path = provider_path.to_string_lossy().replace('\\', "/");
    std::fs::write(
        pkg.join("provider/Cargo.toml"),
        format!(
            r#"[package]
name = "wasi-fixture-provider"
version = "0.2.0"
edition = "2021"

[lib]
name = "rut_wasi_fixture_provider"
crate-type = ["cdylib"]

[dependencies]
rut-provider = {{ path = "{provider_path}" }}

[workspace]
"#
        ),
    )
    .unwrap();
    std::fs::write(pkg.join("provider/src/lib.rs"), WASIP3_PROVIDER_LIB).unwrap();
    let gen = Command::new("cargo")
        .current_dir(pkg.join("provider"))
        .env("RUSTUP_TOOLCHAIN", "1.100.0")
        .args(["generate-lockfile", "--offline"])
        .output()
        .expect("run cargo generate-lockfile");
    assert!(
        gen.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&gen.stdout),
        String::from_utf8_lossy(&gen.stderr)
    );
    copy_repo_builder_env(&root);
    ScratchWasiPkg {
        artifact: pkg.join(WASI_ARTIFACT_REL),
        lock: root_path.join("provider.lock.json"),
        _root: root,
        root: root_path,
        pkg,
    }
}

fn run_wasi_build(sp: &ScratchWasiPkg, check: bool) -> std::process::Output {
    let mut cmd = rut();
    cmd.current_dir(&sp.root);
    cmd.args(["provider", "build"]);
    if check {
        cmd.arg("--check");
    }
    cmd.args(["--root", sp.root.to_str().unwrap(), "pkg"])
        .output()
        .expect("run wasi provider build")
}

#[test]
fn provider_build_wasi_p3_builds_checks_and_locks_component() {
    let sp = scratch_wasi_pkg("provider-wasi-ok", &WASIP3_WASI_IMPORTS);
    // A stale native lock row for the same package is replaced by the
    // component row on the normal build lane (no hand-edited lock).
    let stale = serde_json::json!({
        "version": 1,
        "artifacts": [{
            "package": "wasi_fixture",
            "spec_hash": "0000000000000000",
            "kind": "native",
            "target": "x86_64-unknown-linux-gnu",
            "artifact_path": "host/native/x86_64-unknown-linux-gnu/libwasi_fixture.so",
            "sha256": "0".repeat(64),
            "recipe": "rut-provider-build-v1;toolchain=1.100.0;target=x86_64-unknown-linux-gnu;cargo-build --release --locked;panic=unwind"
        }]
    });
    std::fs::write(
        &sp.lock,
        serde_json::to_string_pretty(&stale).unwrap() + "\n",
    )
    .unwrap();
    let out = run_wasi_build(&sp, false);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        text.contains(&format!(
            "wasi_fixture: wasi wasm32-wasip3 -> {WASI_ARTIFACT_REL}"
        )),
        "{text}"
    );
    assert!(text.contains("1 artifact(s)"), "{text}");
    assert!(text.contains("across 1 package(s)"), "{text}");

    let bytes = std::fs::read(&sp.artifact).expect("wasi component built");
    assert_eq!(
        &bytes[..8],
        b"\0asm\x0d\0\x01\0",
        "artifact is a component-model binary, not a core module"
    );

    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&sp.lock).expect("lock written")).unwrap();
    assert_eq!(doc["version"], 1);
    let rows = doc["artifacts"].as_array().expect("artifacts array");
    assert_eq!(rows.len(), 1, "one wasi lock row: {rows:?}");
    assert_eq!(rows[0]["package"], "wasi_fixture");
    assert_eq!(rows[0]["kind"], "wasi");
    assert_eq!(rows[0]["target"], "wasm32-wasip3");
    assert_eq!(rows[0]["artifact_path"], WASI_ARTIFACT_REL);
    assert_eq!(
        rows[0]["sha256"],
        hex(&rut_host::sha256(&bytes)),
        "lock pins the component sha256"
    );
    let recipe = rows[0]["recipe"].as_str().expect("recipe string");
    assert!(
        recipe
            .starts_with("rut-provider-build-v2;toolchain=1.100.0;target=wasm32-wasip3;RUSTFLAGS="),
        "{recipe}"
    );
    assert!(recipe.contains("-C debuginfo=0"), "{recipe}");
    assert!(recipe.contains("-C strip=symbols"), "{recipe}");
    assert!(
        !recipe.contains("--no-entry")
            && !recipe.contains("--export-memory")
            && !recipe.contains("target-cpu=mvp")
            && !recipe.contains("target-feature"),
        "wasi component recipe must not carry core-wasm provider flags: {recipe}"
    );

    let out = run_wasi_build(&sp, true);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("--check"), "{text}");
}

#[test]
fn provider_build_wasi_p3_check_refuses_artifact_and_lock_drift() {
    let sp = scratch_wasi_pkg("provider-wasi-drift", &WASIP3_WASI_IMPORTS);
    let out = run_wasi_build(&sp, false);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&sp.artifact).unwrap();
    let lock_text = std::fs::read_to_string(&sp.lock).unwrap();

    let mut tampered = bytes.clone();
    tampered.push(0);
    std::fs::write(&sp.artifact, &tampered).unwrap();
    let out = run_wasi_build(&sp, true);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("drifted"), "{err}");
    std::fs::write(&sp.artifact, &bytes).unwrap();

    let mut doc: serde_json::Value = serde_json::from_str(&lock_text).unwrap();
    doc["artifacts"][0]["sha256"] = serde_json::Value::String("0".repeat(64));
    std::fs::write(&sp.lock, serde_json::to_string_pretty(&doc).unwrap() + "\n").unwrap();
    let out = run_wasi_build(&sp, true);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("committed sha256") && err.contains("provider.lock.json pin"),
        "{err}"
    );
    std::fs::write(&sp.lock, &lock_text).unwrap();

    std::fs::remove_file(&sp.artifact).unwrap();
    let out = run_wasi_build(&sp, true);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("missing committed wasi component artifact"),
        "{err}"
    );
    std::fs::write(&sp.artifact, &bytes).unwrap();

    std::fs::write(&sp.lock, r#"{"version":1,"artifacts":[]}"#).unwrap();
    let out = run_wasi_build(&sp, true);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("no provider.lock.json entry"), "{err}");
    std::fs::write(&sp.lock, &lock_text).unwrap();

    std::fs::write(
        &sp.lock,
        lock_text.replace("rut-provider-build-v2", "rut-provider-build-v1"),
    )
    .unwrap();
    let out = run_wasi_build(&sp, true);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("recipe drifted"), "{err}");
    std::fs::write(&sp.lock, &lock_text).unwrap();

    let mut stale: serde_json::Value = serde_json::from_str(&lock_text).unwrap();
    stale["artifacts"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "package": "wasi_fixture",
            "spec_hash": "0000000000000000",
            "kind": "native",
            "target": "x86_64-unknown-linux-gnu",
            "artifact_path": "host/native/x86_64-unknown-linux-gnu/libwasi_fixture.so",
            "sha256": "0".repeat(64),
            "recipe": "rut-provider-build-v1"
        }));
    std::fs::write(
        &sp.lock,
        serde_json::to_string_pretty(&stale).unwrap() + "\n",
    )
    .unwrap();
    let out = run_wasi_build(&sp, true);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("stale provider.lock.json entry"), "{err}");
}

#[test]
fn provider_build_wasi_p3_validates_declared_capabilities() {
    let sp = scratch_wasi_pkg("provider-wasi-caps", &["wasi:cli"]);
    let out = run_wasi_build(&sp, false);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("component validation failed"), "{err}");
    assert!(err.contains("undeclared capability"), "{err}");
    assert!(
        !sp.artifact.exists(),
        "a rejected component is never written to the channel"
    );
    assert!(!sp.lock.exists(), "a rejected component writes no lock row");

    write_wasi_manifest(&sp.pkg, &WASIP3_WASI_IMPORTS);
    let out = run_wasi_build(&sp, false);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(sp.artifact.is_file());
    assert!(sp.lock.is_file());
}

#[test]
fn provider_build_refuses_a_preview1_wasi_lock_entry() {
    let sp = scratch_pkg("provider-preview1-lock");
    let lock = serde_json::json!({
        "version": 1,
        "artifacts": [{
            "package": "wasi_fixture",
            "spec_hash": "0000000000000000",
            "kind": "wasi",
            "target": "wasm32-wasip1",
            "artifact_path": "host/wasi/wasm32-wasip1/wasi_fixture.wasi.wasm",
            "sha256": "0".repeat(64),
            "recipe": "rut-provider-build-v1"
        }]
    });
    std::fs::write(
        &sp.lock,
        serde_json::to_string_pretty(&lock).unwrap() + "\n",
    )
    .unwrap();
    let out = run_check(&sp, &[]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("target `wasm32-wasip1` is not accepted for kind `wasi`"),
        "{err}"
    );
}
