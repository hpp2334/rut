//! Manifest diagnostics through the CLI: `rut run` and `rut pack`
//! report the manifest path with its 1-based line and column in stderr
//! and exit 2 (the usage/package-refusal class), under the single
//! command prefix (`run: `/`pack: `, never `run: pack:`).

use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-manifest-diag-{tag}"))
}

fn write(dir: &Path, rel: &str, bytes: &[u8]) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, bytes).unwrap();
}

fn package(root: &rut_testkit::Scratch, tag: &str, manifest: &[u8]) -> PathBuf {
    let dir = root.join(tag);
    write(&dir, "rut.jsonc", manifest);
    write(
        &dir,
        "src/index.rut",
        b"offer function main() -> nil { return; }\n",
    );
    dir
}

fn rut_cmd(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rut"));
    cmd.env("RUT_HOME", home);
    cmd
}

/// Spawn `rut run` and `rut pack` on `dir`, asserting both refuse with
/// exit 2 under exactly one command prefix, and return their stderrs
/// in `[run, pack]` order.
fn run_and_pack_refusals(home: &Path, dir: &Path) -> [String; 2] {
    let mut stderrs = [String::new(), String::new()];
    for (i, (cmd, prefix)) in [("run", "run: "), ("pack", "pack: ")]
        .into_iter()
        .enumerate()
    {
        let out = rut_cmd(home)
            .args([cmd, dir.to_str().unwrap()])
            .output()
            .expect("spawn rut");
        assert_eq!(
            out.status.code(),
            Some(2),
            "{cmd}: a manifest refusal is usage-class (exit 2); stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            stderr.starts_with(prefix),
            "{cmd}: expected one `{prefix}` prefix: {stderr}"
        );
        assert!(
            !stderr.contains("run: pack:") && !stderr.contains("pack: pack:"),
            "{cmd}: no internal pack stage prefix: {stderr}"
        );
        stderrs[i] = stderr;
    }
    stderrs
}

#[test]
fn malformed_manifest_reports_path_line_column_and_exit_2() {
    let home = scratch("malformed-home");
    let root = scratch("malformed");
    let dir = package(&root, "bad", b"{\n  \"name\": \"bad\",\n  \"deps\": {\n");
    let expected = format!("{}:4:1", dir.join("rut.jsonc").display());
    for stderr in run_and_pack_refusals(&home, &dir) {
        assert!(
            stderr.contains(&expected),
            "stderr must name {expected}: {stderr}"
        );
        assert!(
            stderr.contains("EOF while parsing an object"),
            "stderr must name the offence: {stderr}"
        );
    }
}

#[test]
fn crlf_manifest_reports_the_original_line_column_and_exit_2() {
    let home = scratch("crlf-home");
    let root = scratch("crlf");
    let dir = package(
        &root,
        "bad",
        b"{\r\n  \"name\": \"bad\",\r\n  \"style\": {\"indent\": six},\r\n}\r\n",
    );
    let expected = format!("{}:3:23", dir.join("rut.jsonc").display());
    for stderr in run_and_pack_refusals(&home, &dir) {
        assert!(
            stderr.contains(&expected),
            "stderr must name {expected}: {stderr}"
        );
        assert!(stderr.contains("expected value"), "{stderr}");
    }
}

#[test]
fn value_law_errors_name_the_manifest_path_and_key_and_exit_2() {
    let home = scratch("value-home");
    let root = scratch("value");

    let wrong_type = package(
        &root,
        "wrong-type",
        b"{\n  \"name\": \"bad\",\n  \"version\": 12\n}\n",
    );
    let expected = format!(
        "{}: version: expected a string, found 12",
        wrong_type.join("rut.jsonc").display()
    );
    for stderr in run_and_pack_refusals(&home, &wrong_type) {
        assert!(stderr.contains(&expected), "{stderr}");
    }

    let unknown = package(
        &root,
        "unknown-key",
        b"{\n  \"name\": \"bad\",\n  \"whatever\": true\n}\n",
    );
    let expected = format!(
        "{}: manifest: unknown key 'whatever'",
        unknown.join("rut.jsonc").display()
    );
    for stderr in run_and_pack_refusals(&home, &unknown) {
        assert!(stderr.contains(&expected), "{stderr}");
    }
}

#[test]
fn bom_manifest_refuses_with_a_located_path_and_exit_2() {
    let home = scratch("bom-home");
    let root = scratch("bom");
    let dir = package(&root, "bom", b"\xEF\xBB\xBF{\"name\": \"bom\"}\n");
    let expected = format!("{}:1:1", dir.join("rut.jsonc").display());
    for stderr in run_and_pack_refusals(&home, &dir) {
        assert!(
            stderr.contains(&expected),
            "stderr must name {expected}: {stderr}"
        );
        assert!(stderr.contains("expected value"), "{stderr}");
    }
}

#[test]
fn invalid_utf8_manifest_refuses_naming_the_path_and_exit_2() {
    let home = scratch("nonutf8-home");
    let root = scratch("nonutf8");
    let dir = package(&root, "bad", b"{\"name\": \"bad\xFF\"}\n");
    let expected = format!(
        "cannot read {}: stream did not contain valid UTF-8",
        dir.join("rut.jsonc").display()
    );
    for stderr in run_and_pack_refusals(&home, &dir) {
        assert!(stderr.contains(&expected), "{stderr}");
    }
}
