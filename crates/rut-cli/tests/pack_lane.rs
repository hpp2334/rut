//! The `rut pack` lane through the binary: source zip emission, output
//! symlink refusal, atomic overwrite, write-failure class, and the one
//! CLI prefix/exit contract.

use std::path::Path;
use std::process::Command;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-packlane-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn rut_cmd(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rut"));
    cmd.env("RUT_HOME", home);
    cmd
}

fn hello(tag: &str) -> (rut_testkit::Scratch, std::path::PathBuf) {
    let root = scratch(tag);
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(
        &dir,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    (root, dir)
}

#[test]
fn pack_writes_the_default_artifact_and_overwrites_a_regular_output() {
    let home = scratch("html-home");
    let (root, dir) = hello("overwrite");
    let out_zip = root.join("out.zip");
    write(&root, "out.zip", "old bytes");

    let out = rut_cmd(&home)
        .args([
            "pack",
            dir.to_str().unwrap(),
            "-o",
            out_zip.to_str().unwrap(),
        ])
        .output()
        .expect("run rut pack");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&out_zip).unwrap();
    assert_ne!(bytes, b"old bytes");
    let entries = rut_driver::bundle::read_srczip(&bytes).expect("packed source zip reads");
    assert!(entries.iter().any(|(n, _)| n == "rut.jsonc"), "{entries:?}");
    assert!(
        entries.iter().any(|(n, _)| n == "src/index.rut"),
        "{entries:?}"
    );
    // no sibling temp survives the atomic rename
    let leftovers: Vec<String> = std::fs::read_dir(&*root)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with('.'))
        .collect();
    assert!(leftovers.is_empty(), "no temp survives: {leftovers:?}");
}

#[cfg(unix)]
#[test]
fn pack_refuses_a_symlink_output_and_touches_nothing() {
    let home = scratch("symlink-home");
    let (root, dir) = hello("symlink");
    let target = root.join("target.bin");
    std::fs::write(&target, b"keep me").unwrap();
    let link = root.join("symlink-out.zip");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    let out = rut_cmd(&home)
        .args(["pack", dir.to_str().unwrap(), "-o", link.to_str().unwrap()])
        .output()
        .expect("run rut pack -o symlink");
    assert_eq!(
        out.status.code(),
        Some(1),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&format!(
            "pack: refusing to write through symbolic link {}",
            link.display()
        )),
        "{stderr}"
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"keep me");
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "the symlink itself is untouched"
    );
    // no temp sibling landed beside it
    let leftovers: Vec<String> = std::fs::read_dir(&*root)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with('.'))
        .collect();
    assert!(leftovers.is_empty(), "nothing touched: {leftovers:?}");
}

#[test]
fn pack_output_write_failures_are_exit_1_with_one_pack_prefix() {
    let home = scratch("write-fail-home");
    let (root, dir) = hello("write-fail");
    let directory_out = root.join("taken.zip");
    std::fs::create_dir(&directory_out).unwrap();
    let out = rut_cmd(&home)
        .args([
            "pack",
            dir.to_str().unwrap(),
            "-o",
            directory_out.to_str().unwrap(),
        ])
        .output()
        .expect("run rut pack -o dir");
    assert_eq!(
        out.status.code(),
        Some(1),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("pack: cannot write "), "{stderr}");
    assert!(stderr.contains("taken.zip"), "{stderr}");
    assert!(!stderr.contains("pack: pack:"), "{stderr}");

    let missing_parent = root.join("no-such-dir").join("out.zip");
    let out = rut_cmd(&home)
        .args([
            "pack",
            dir.to_str().unwrap(),
            "-o",
            missing_parent.to_str().unwrap(),
        ])
        .output()
        .expect("run rut pack -o missing parent");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("pack: cannot write "), "{stderr}");
    assert!(stderr.contains("out.zip"), "{stderr}");
}

#[test]
fn pack_source_diagnostics_are_exit_1_without_a_pack_prefix() {
    let home = scratch("source-diag-home");
    let (root, _dir) = hello("source-diag");
    let bad = root.join("bad");
    write(&bad, "rut.jsonc", r#"{"name": "bad"}"#);
    write(
        &bad,
        "src/index.rut",
        "offer function main() -> nil {\n    let x = @@;\n}\n",
    );
    let out = rut_cmd(&home)
        .args(["pack", bad.to_str().unwrap()])
        .output()
        .expect("run rut pack broken source");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("unexpected character `@`"), "{stderr}");
    assert!(!stderr.contains("pack: "), "{stderr}");
}
