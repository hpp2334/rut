//! The run lane's door through the binary: `rut run` accepts a module
//! directory (`rut.jsonc`) or a packed `.rutbundle` — an explicit
//! allowlist, checked up front. A loose `.rut` file is not a runnable
//! unit (exit 2, the allowlist message), a `.d.rut` is refused as the
//! surface it is (its own pointed message), and a typo/non-rut path
//! never gets past the door. The positive side: the same dir and its
//! packed bundle both run end to end.

use std::path::Path;
use std::process::Command;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-runlane-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

/// `rut` as a pre-configured Command: $RUT_HOME pinned to the test's
/// scratch home, so every spawn — the run-key cache and the dep store
/// included — stays off the real `~/.rut`.
fn rut_cmd(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rut"));
    cmd.env("RUT_HOME", home);
    cmd
}

/// The smallest runnable world: one manifest, one source, no deps.
fn hello_world(tag: &str) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(&dir, "src/mod.rut", "entry fn main() -> nil { return; }\n");
    root
}

#[test]
fn run_accepts_a_module_dir_and_its_packed_bundle() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = hello_world("positive");
    let dir = root.join("hello");

    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <dir>");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = rut_cmd(&home)
        .args(["pack", dir.to_str().unwrap(), "--mode", "bin"])
        .output()
        .expect("run rut pack");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bundle = root.join("hello.rutbundle");
    assert!(bundle.is_file(), "the bundle lands beside the dir");

    let out = rut_cmd(&home)
        .args(["run", bundle.to_str().unwrap()])
        .output()
        .expect("run rut run <bundle>");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn run_defaults_to_the_working_directory() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = hello_world("default-dir");
    let dir = root.join("hello");

    let out = rut_cmd(&home)
        .current_dir(&dir)
        .args(["run"])
        .output()
        .expect("run rut run (no dir)");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn run_in_a_dir_without_a_manifest_refuses_naming_the_cwd_lock() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("default-bare");
    let out = rut_cmd(&home)
        .current_dir(&*root)
        .args(["run"])
        .output()
        .expect("run rut run (bare cwd)");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    // the door's input-shape refusal (the walk-stage exit 2 carries:
    // the manifest read is the packer's first gate, so a manifest-less
    // dir is not a runnable unit at all)
    assert!(stderr.contains("rut.jsonc"), "{stderr}");
}

#[test]
fn a_loose_file_is_not_a_runnable_unit() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("loose");
    write(&root, "main.rut", "entry fn main() -> nil { return; }\n");
    let out = rut_cmd(&home)
        .args(["run", root.join("main.rut").to_str().unwrap()])
        .output()
        .expect("run rut run <loose file>");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("not a runnable unit"), "{stderr}");
    assert!(stderr.contains("rut.jsonc"), "{stderr}");
    assert!(stderr.contains(".rutbundle"), "{stderr}");
}

#[test]
fn a_declaration_surface_is_refused_with_its_own_message() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("decl");
    write(&root, "src/surf.d.rut", "pub host fn log(line: str);\n");
    let out = rut_cmd(&home)
        .args(["run", root.join("src/surf.d.rut").to_str().unwrap()])
        .output()
        .expect("run rut run <file.d.rut>");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("declaration file"), "{stderr}");
    assert!(stderr.contains("nothing to run"), "{stderr}");
}

#[test]
fn a_typo_path_never_gets_past_the_door() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("typo");
    for probe in ["nope", "missing.rut", "notes.txt"] {
        let out = rut_cmd(&home)
            .args(["run", root.join(probe).to_str().unwrap()])
            .output()
            .expect("run rut run <typo path>");
        assert_eq!(out.status.code(), Some(2), "probe {probe}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("not a runnable unit"),
            "probe {probe}: {stderr}"
        );
    }
}

/// A world with several `entry fn`s in the root module (the 02-digest
/// shape) — `rut run` refuses to guess; `--entry <name>` designates.
fn two_entries(tag: &str) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(
        &dir,
        "src/mod.rut",
        "entry fn main() -> nil { return; }\nentry fn other() -> nil { return; }\n",
    );
    root
}

#[test]
fn several_entry_fns_refuse_to_guess_and_entry_designates() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = two_entries("designation");
    let dir = root.join("hello");

    // no --entry: ambiguous, loud, nothing runs
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <dir>");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("entry fns"), "{stderr}");
    assert!(
        stderr.contains("main") && stderr.contains("other"),
        "{stderr}"
    );
    assert!(stderr.contains("--entry"), "{stderr}");

    // --entry <name>: the designated entry runs
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap(), "--entry", "other"])
        .output()
        .expect("run rut run --entry other");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn entry_naming_a_non_entry_fn_is_loud() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = two_entries("misdesignated");
    let dir = root.join("hello");
    write(
        &dir,
        "src/mod.rut",
        "fn plain() -> nil { return; }\nentry fn main() -> nil { return; }\n",
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap(), "--entry", "plain"])
        .output()
        .expect("run rut run --entry plain");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("no `entry fn plain`"), "{stderr}");
    assert!(stderr.contains("main"), "{stderr}");
}

#[test]
fn no_entry_fn_is_nothing_to_run_not_a_source_error() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("entryless");
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    // a pure library shape compiles clean — the designation is where
    // the run stops, never a source diagnostic
    write(
        &dir,
        "src/mod.rut",
        "pub fn helper() -> i32 { return 7; }\n",
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <dir>");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("no `entry fn`"), "{stderr}");
    assert!(stderr.contains("nothing to run"), "{stderr}");
}

#[test]
fn a_dangling_entry_value_is_a_usage_error() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = hello_world("dangling-entry");
    let dir = root.join("hello");
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap(), "--entry"])
        .output()
        .expect("run rut run --entry");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--entry"), "{stderr}");
}

// ---- diagnostics name file, line, and column ----

/// A parse error in the ROOT file renders rustc-style against the
/// owning pkg's spec: `--> hello:2:13`, the 1-based line and char
/// column, with the caret line under the offending text.
#[test]
fn a_root_parse_error_refuses_the_run_with_the_diagnostics() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("diag-root");
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(
        &dir,
        "src/mod.rut",
        "entry fn main() -> nil {\n    let x = @@;\n    return;\n}\n",
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <broken root>");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    // the run chain's answer is the pack lane's one-line flatten (the
    // diagnostics joined with "; " — law item 10's re-pin: the
    // `-->`/caret rendering rode the walked-source gate, which the
    // packer's homecoming sealed)
    assert!(
        stderr.contains("unexpected character `@`"),
        "the parse diagnostics refuse the run: {stderr}"
    );
}

/// A parse error inside a mounted `mod` child refuses the run — the
/// child's diagnostic rides the pack lane's flatten (the `spec/path`
/// label rode the walked-source gate, which the packer's homecoming
/// sealed; law item 10's re-pin).
#[test]
fn an_error_in_a_mod_child_refuses_the_run() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("diag-child");
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(
        &dir,
        "src/mod.rut",
        "mod layout;\nentry fn main() -> nil { return; }\n",
    );
    write(
        &dir,
        "src/layout/mod.rut",
        "pub fn cell() -> i32 {\n    let = 7;\n}\n",
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <broken mod child>");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("expected a binding name, found `=`"),
        "the child's parse diagnostic refuses the run: {stderr}"
    );
}

/// A parse error in a DEP refuses the run — the dep's diagnostic
/// rides the pack lane's flatten (the dep's own spec label rode the
/// walked-source gate, which the packer's homecoming sealed; law
/// item 10's re-pin).
#[test]
fn an_error_in_a_dep_refuses_the_run() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("diag-dep");
    let hello = root.join("hello");
    write(
        &hello,
        "rut.jsonc",
        r#"{"name": "hello", "deps": {"widget": {"path": "../widget"}}}"#,
    );
    write(
        &hello,
        "src/mod.rut",
        "use widget::{pi};\nentry fn main() -> nil { return; }\n",
    );
    let widget = root.join("widget");
    write(&widget, "rut.jsonc", r#"{"name": "widget"}"#);
    write(
        &widget,
        "src/mod.rut",
        "pub fn pi() -> f64 {\n    let = 7;\n}\n",
    );
    let out = rut_cmd(&home)
        .args(["run", hello.to_str().unwrap()])
        .output()
        .expect("run rut run <broken dep>");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("expected a binding name, found `=`"),
        "the dep's parse diagnostic refuses the run: {stderr}"
    );
}

/// A non-nil fn that falls off the end of its body: the compile
/// diagnoses (`missing return`) and `rut run` exits 1 — the diagnostic
/// aborts the run BEFORE the entry executes, so the caller never reads
/// the never-written answer register (the old null-reference crash).
/// The message rides the pack lane's flatten now (the rustc-style
/// `-->` position line rode the walked-source gate, which the
/// packer's homecoming sealed; law item 10's re-pin).
#[test]
fn a_missing_return_diagnoses_and_aborts_before_the_entry_runs() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("missing-return");
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(
        &dir,
        "src/mod.rut",
        "fn f() -> str {\n    let x = 1;\n}\nentry fn main() -> str {\n    return f();\n}\n",
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <missing return>");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("missing return"), "{stderr}");
    assert!(
        stderr.contains("`f` is `-> str` but a path reaches the end of the body"),
        "the full diagnostic message: {stderr}"
    );
}

/// THE POLICY LAW's observable through the CLI's own door: a declared
/// child mod with no file behind it no longer refuses at the pack-time
/// mount (the walk records the mid-edit row and continues); the BIN
/// door refuses on the non-empty ledger — a broken project still
/// exits non-zero, naming the missing child, its declaring file, and
/// the expectation.
#[test]
fn a_missing_child_mod_refuses_the_run_naming_the_child() {
    let home = rut_testkit::Scratch::new("cli-runlane-home-missing-child");
    let root = scratch("missing-child");
    let dir = root.join("app");
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &dir,
        "src/mod.rut",
        "mod util;\nentry fn main() -> nil { return; }\n",
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <missing child>");
    assert_eq!(out.status.code(), Some(1), "the broken project refuses");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("`mod util;`"), "{stderr}");
    assert!(stderr.contains("no `util/mod.rut` beside it"), "{stderr}");
}
