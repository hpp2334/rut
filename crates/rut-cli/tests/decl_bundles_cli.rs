//! Host rows ride ANY package: `rut pack <dir>` over a pkg whose root
//! declares `pub host fn log(line: str);` works (the source zip lands),
//! `rut run <pkg.zip>` answers the ordinary no-entry diagnostic (a
//! host-rows-only program has nothing to call — no `offer fn`), and `rut
//! install <dir>` works (a source pkg is a legal install input).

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

fn host_row_world(tag: &str) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let dir = root.join("logger");
    write(&dir, "rut.jsonc", r#"{"name": "logger"}"#);
    write(
        &dir,
        "src/index.rut",
        "export host function log(line: string);\n",
    );
    root
}

#[test]
fn pack_a_host_row_pkg_run_answers_no_offer_and_install_accepts_the_dir() {
    let home = rut_testkit::Scratch::new("cli-decl-home");
    let root = host_row_world("cliface");
    let dir = root.join("logger");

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
    let zip = root.join("logger.zip");
    assert!(zip.is_file(), "the packed source zip lands");
    assert!(String::from_utf8_lossy(&out.stdout).contains("logger.zip"));

    // `rut run` on the host-rows-only program refuses with the ordinary
    // missing-offer diagnostic — the rows compile, there is just no
    // `offer fn` to call
    let out = rut_cmd(&home)
        .args(["run", zip.to_str().unwrap()])
        .output()
        .expect("run rut run");
    assert!(!out.status.success(), "no `offer fn` — nothing to run");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("no `offer function`"), "{stderr}");
    assert!(stderr.contains("nothing to run"), "{stderr}");

    // install accepts the directory — its closure is empty, and the
    // source pack validates the module tree
    let out = rut_cmd(&home)
        .args(["install", dir.to_str().unwrap()])
        .output()
        .expect("run rut install");
    assert!(
        out.status.success(),
        "install must accept the directory: stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
