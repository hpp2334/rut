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
