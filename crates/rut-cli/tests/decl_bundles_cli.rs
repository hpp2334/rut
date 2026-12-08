//! The decl root's CLI face: `rut pack <host-dir>` works (the source zip
//! lands), `rut run <host.zip>` refuses with intent (a host package
//! carries a declaration surface — nothing to run), and `rut install
//! <host-dir>` works (its declaration surface is a legal package
//! input). The mechanism tests are pinned driver-side
//! (`decl_bundles.rs`).

use std::path::Path;
use std::process::Command;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-decl-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

/// `rut` as a pre-configured Command: $RUT_HOME pinned to the test's
/// scratch home, so every spawn — the dep store included — stays off
/// the real `~/.rut`.
fn rut_cmd(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rut"));
    cmd.env("RUT_HOME", home);
    cmd
}

fn host_world(tag: &str) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let dir = root.join("logger_host");
    write(
        &dir,
        "rut.jsonc",
        r#"{"name": "logger_host", "type": "host", "entry": {"type": "./logger_host.d.rut"}}"#,
    );
    write(
        &dir,
        "src/logger_host.d.rut",
        "pub host fn log(line: str);\n",
    );
    root
}

#[test]
fn pack_a_host_dir_run_refuses_the_zip_and_install_accepts_the_dir() {
    let home = rut_testkit::Scratch::new("cli-decl-home");
    let root = host_world("cliface");
    let dir = root.join("logger_host");

    // pack works, prints the output path
    let out = rut_cmd(&home)
        .args(["pack", dir.to_str().unwrap()])
        .output()
        .expect("run rut pack");
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let zip = root.join("logger_host.zip");
    assert!(zip.is_file(), "the packed source zip lands");
    assert!(String::from_utf8_lossy(&out.stdout).contains("logger_host.zip"));

    // `rut run` on the host zip refuses with intent — nothing to run,
    // bind the rows from the embedder
    let out = rut_cmd(&home)
        .args(["run", zip.to_str().unwrap()])
        .output()
        .expect("run rut run");
    assert!(!out.status.success(), "a host package has nothing to run");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("host package"), "{stderr}");
    assert!(stderr.contains("declaration surface"), "{stderr}");
    assert!(stderr.contains("nothing to run"), "{stderr}");
    assert!(stderr.contains("logger_host"), "{stderr}");

    // install accepts the declaration directory — its closure is empty
    // (a host manifest refuses dep tables), and the source pack
    // validates the surface
    let out = rut_cmd(&home)
        .args(["install", dir.to_str().unwrap()])
        .output()
        .expect("run rut install");
    assert!(
        out.status.success(),
        "install must accept a host directory: stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
