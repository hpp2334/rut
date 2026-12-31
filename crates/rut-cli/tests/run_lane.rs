//! The run lane's door through the binary: `rut run` accepts a module
//! directory (`rut.jsonc`) or a packed source zip (`.zip`) — an explicit
//! allowlist, checked up front. A loose `.rut` file is not a runnable
//! unit (exit 2, the allowlist message), a stale `.d.rut` surface is
//! just another loose file the door never reads, and a typo/non-rut
//! path never gets past the door. The positive side: the same dir and
//! its packed source zip both run end to end — and every run compiles;
//! no cache is written anywhere.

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
/// scratch home, so every spawn — the dep store included — stays off
/// the real `~/.rut`.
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
    write(
        &dir,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    root
}

#[test]
fn run_accepts_a_module_dir_and_its_packed_zip() {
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
        .args(["pack", dir.to_str().unwrap()])
        .output()
        .expect("run rut pack");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let zip = root.join("hello.zip");
    assert!(zip.is_file(), "the source zip lands beside the dir");

    let out = rut_cmd(&home)
        .args(["run", zip.to_str().unwrap()])
        .output()
        .expect("run rut run <zip>");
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

/// Every run compiles the source it was given and writes no cache:
/// after a successful run nothing lands under `$RUT_HOME/run`, and a
/// second run reads the CURRENT source (an edited closure's diagnostic
/// surfaces — a cached artifact would have run clean).
#[test]
fn a_run_creates_no_cache_and_a_second_run_compiles_again() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = hello_world("no-cache");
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
    assert!(
        !home.join("run").exists(),
        "a run creates no $RUT_HOME/run directory — there is no run cache"
    );

    // the second run compiles again: break the source, and the fresh
    // compile's diagnostic refuses the run
    write(
        &dir,
        "src/index.rut",
        "offer function main() {\n    let n: Bogus = 10;\n}\n",
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <edited dir>");
    assert_eq!(
        out.status.code(),
        Some(1),
        "the second run compiles the edited source: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("unknown type `Bogus`"),
        "the fresh compile's diagnostic: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!home.join("run").exists(), "still no run cache");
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
    write(
        &root,
        "main.rut",
        "offer function main() -> nil { return; }\n",
    );
    let out = rut_cmd(&home)
        .args(["run", root.join("main.rut").to_str().unwrap()])
        .output()
        .expect("run rut run <loose file>");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("not a runnable unit"), "{stderr}");
    assert!(stderr.contains("rut.jsonc"), "{stderr}");
    assert!(stderr.contains(".zip"), "{stderr}");
}

#[test]
fn a_stale_surface_file_is_just_a_loose_file() {
    // the retired `.d.rut` spelling is an ordinary file — the loader
    // never reads it, and the run door refuses it like any loose input
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("decl");
    write(
        &root,
        "src/surf.d.rut",
        "export host function log(line: string);\n",
    );
    let out = rut_cmd(&home)
        .args(["run", root.join("src/surf.d.rut").to_str().unwrap()])
        .output()
        .expect("run rut run <loose file>");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("not a runnable unit"), "{stderr}");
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

/// A world with several `offer fn`s in the root module (the 02-digest
/// shape) — `rut run` refuses to guess; `--offer <name>` designates.
fn two_entries(tag: &str) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(
        &dir,
        "src/index.rut",
        "offer function main() -> nil { return; }\noffer function other() -> nil { return; }\n",
    );
    root
}

#[test]
fn several_offer_fns_refuse_to_guess_and_offer_designates() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = two_entries("designation");
    let dir = root.join("hello");

    // no --offer: ambiguous, loud, nothing runs
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <dir>");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("offer functions"), "{stderr}");
    assert!(
        stderr.contains("main") && stderr.contains("other"),
        "{stderr}"
    );
    assert!(stderr.contains("--offer"), "{stderr}");

    // --offer <name>: the designated offer runs
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap(), "--offer", "other"])
        .output()
        .expect("run rut run --offer other");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn offer_naming_a_non_offer_fn_is_loud() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = two_entries("misdesignated");
    let dir = root.join("hello");
    write(
        &dir,
        "src/index.rut",
        "function plain() -> nil { return; }\noffer function main() -> nil { return; }\n",
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap(), "--offer", "plain"])
        .output()
        .expect("run rut run --offer plain");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("no `offer function plain`"), "{stderr}");
    assert!(stderr.contains("main"), "{stderr}");
}

#[test]
fn no_offer_fn_is_nothing_to_run_not_a_source_error() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("offerless");
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    // a pure library shape compiles clean — the designation is where
    // the run stops, never a source diagnostic
    write(
        &dir,
        "src/index.rut",
        "export function helper() -> int32 { return 7; }\n",
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <dir>");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("no `offer function`"), "{stderr}");
    assert!(stderr.contains("nothing to run"), "{stderr}");
}

#[test]
fn a_dangling_offer_value_is_a_usage_error() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = hello_world("dangling-offer");
    let dir = root.join("hello");
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap(), "--offer"])
        .output()
        .expect("run rut run --offer");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("--offer"), "{stderr}");
}

// ---- diagnostics name file, line, and column ----

/// A parse error in the ROOT file refuses the run with the parse
/// diagnostic.
#[test]
fn a_root_parse_error_refuses_the_run_with_the_diagnostics() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("diag-root");
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(
        &dir,
        "src/index.rut",
        "offer function main() -> nil {\n    let x = @@;\n    return;\n}\n",
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <broken root>");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("unexpected character `@`"),
        "the parse diagnostics refuse the run: {stderr}"
    );
}

/// A parse error inside a mounted `mod` child refuses the run.
#[test]
fn an_error_in_a_mod_child_refuses_the_run() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("diag-child");
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(
        &dir,
        "src/index.rut",
        "import { cell } from \"@/layout\";\noffer function main() -> nil { return; }\n",
    );
    write(
        &dir,
        "src/layout/index.rut",
        "export function cell() -> int32 {\n    let = 7;\n}\n",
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

/// A parse error in a DEP refuses the run.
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
        "src/index.rut",
        "import { pi } from \"widget\";\noffer function main() -> nil { return; }\n",
    );
    let widget = root.join("widget");
    write(&widget, "rut.jsonc", r#"{"name": "widget"}"#);
    write(
        &widget,
        "src/index.rut",
        "export function pi() -> float64 {\n    let = 7;\n}\n",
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
/// aborts the run BEFORE the offer executes, so the caller never reads
/// the never-written answer register (the old null-reference crash).
#[test]
fn a_missing_return_diagnoses_and_aborts_before_the_offer_runs() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("missing-return");
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(
        &dir,
        "src/index.rut",
        "function f() -> string {\n    let x = 1;\n}\noffer function main() -> string {\n    return f();\n}\n",
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <missing return>");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("missing return"), "{stderr}");
    assert!(
        stderr.contains("`f` is `-> string` but a path reaches the end of the body"),
        "the full diagnostic message: {stderr}"
    );
}

/// THE POLICY LAW's observable through the CLI's own door: a declared
/// child mod with no file behind it no longer refuses at the pack-time
/// mount (the walk records the mid-edit row and continues) — the run
/// does not add a second refusal for the ledger; the program compiles
/// and the unbound `use` is the normal `NoModule` diagnostic.
#[test]
fn a_missing_child_mod_is_the_normal_unbound_use_diagnostic() {
    let home = rut_testkit::Scratch::new("cli-runlane-home-missing-child");
    let root = scratch("missing-child");
    let dir = root.join("app");
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &dir,
        "src/index.rut",
        "import { seven } from \"@/util\";\nimport * as util from \"@/util\";\noffer function main() -> nil { return; }\n",
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <missing child>");
    assert_eq!(out.status.code(), Some(1), "the unbound use refuses");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("no `util.rut` or `util/index.rut` resolves `@/util`"),
        "the resolver's R1 specifier diagnostic, never a ledger refusal: {stderr}"
    );
}

/// A generic instantiation crossing a path-dep package line runs — the
/// closure is packed from source and compiled in the run lane.
#[test]
fn a_generic_path_dep_closure_runs() {
    let root = scratch("generic-path");
    let gen = root.join("gen");
    write(&gen, "rut.jsonc", r#"{"name": "gen"}"#);
    write(
        &gen,
        "src/index.rut",
        r#"export struct Box<T> {
    v: T,


    public function new(v: T) -> Self {
        return Self { v };
    }

    public function get(self) -> T {
        return self.v;
    }
}

"#,
    );
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"gen": {"path": "../gen"}}}"#,
    );
    write(
        &app,
        "src/index.rut",
        r#"import { Box } from "gen";

offer function main() -> nil {
    let b: Box<int64> = Box::new(42);
    let n = b.get();
    return;
}
"#,
    );
    let home = root.join("home");
    let out = rut_cmd(&home)
        .args(["run", app.to_str().unwrap()])
        .output()
        .expect("run rut run <generic path dep>");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn run_of_a_rust_declared_package_fails_boot_naming_the_rust_provider_registration() {
    let home = rut_testkit::Scratch::new("cli-runlane-rust-home");
    let root = scratch("rust-provider");
    let dir = root.join("rust_host");
    let manifest = r#"{
  "name": "rust_host",
  "version": "0.2.0",
  "host": {
    "providers": [
      { "kind": "rust", "abi": 1 }
    ]
  }
}
"#;
    let source = "export host function ping(x: int32) -> int32;\n\noffer function main() -> int32 {\n    return ping(1);\n}\n";
    write(&dir, "rut.jsonc", manifest);
    write(&dir, "src/index.rut", source);
    let expected = rut_driver::Spec::new(
        "rust_host",
        rut_driver::pkg_fp(
            manifest.as_bytes(),
            &[("src/index.rut".to_string(), source.as_bytes().to_vec())],
        ),
    );

    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <rust-declared package>");
    assert_eq!(
        out.status.code(),
        Some(1),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    let expected_line = format!(
        "boot: missing rust provider registration for package `rust_host` spec {:016x}",
        expected.hash()
    );
    assert!(
        stderr.contains(&expected_line),
        "CLI run names the package Spec and the missing rust registration: {stderr}"
    );
    assert!(
        stderr.contains("manifest declares `kind:\"rust\"`"),
        "the refusal names the rust manifest declaration: {stderr}"
    );
    assert!(
        stderr.contains("register one explicitly on the native engine builder"),
        "the refusal tells the user a Rust engine embedder must register it: {stderr}"
    );
}

/// The CLI has no native-provider flag: the retired spelling is refused
/// as an unknown argument (exit 2).
#[test]
fn the_retired_allow_native_provider_flag_is_an_unknown_argument() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = hello_world("no-native-flag");
    let dir = root.join("hello");
    let out = rut_cmd(&home)
        .args([
            "run",
            "--allow-native-provider",
            "foo",
            dir.to_str().unwrap(),
        ])
        .output()
        .expect("run rut run --allow-native-provider foo");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("--allow-native-provider"),
        "the retired flag is refused as an unknown argument: {stderr}"
    );
}

/// The run door's help names exactly the two accepted shapes, and the
/// top-level help names the same: a package directory or a packed
/// source zip — no compiled archive, no bin mode.
#[test]
fn the_help_names_only_directories_and_zips() {
    let out = Command::new(env!("CARGO_BIN_EXE_rut"))
        .args(["run", "--help"])
        .output()
        .expect("rut run --help");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("directory"), "{text}");
    assert!(text.contains(".zip"), "{text}");
    assert!(!text.contains("--symbols"), "{text}");
    assert!(!text.contains("--no-cache"), "{text}");

    let out = Command::new(env!("CARGO_BIN_EXE_rut"))
        .args(["--help"])
        .output()
        .expect("rut --help");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("source zip"), "{text}");
}

#[test]
fn an_unclosed_main_refuses_the_run_with_the_missing_closer_diagnostic() {
    let home = rut_testkit::Scratch::new("cli-runlane-home");
    let root = scratch("unclosed-main");
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(
        &dir,
        "src/index.rut",
        "offer function main() {\n    let x = 1;\n",
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <unclosed main>");
    assert_eq!(
        out.status.code(),
        Some(1),
        "the unclosed brace refuses the run: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("unclosed `{` — expected `}` before end of file"),
        "the missing-closer diagnostic: {stderr}"
    );
}

// ---- error contract: one prefix, named manifests, source vs input ----

/// A manifest grammar error is a usage refusal (exit 2) naming the
/// manifest path with line:column, prefixed `run: `/`pack: ` exactly
/// once — never `run: pack:`.
#[test]
fn a_manifest_error_exits_2_with_a_named_location_in_run_and_pack() {
    let home = rut_testkit::Scratch::new("cli-runlane-manifest-error-home");
    let root = scratch("manifest-error");
    let dir = root.join("bad");
    write(
        &dir,
        "rut.jsonc",
        "{\n  \"name\": \"bad\",\n  \"deps\": {,}\n}\n",
    );
    write(
        &dir,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );

    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <bad manifest>");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("run: "), "{stderr}");
    assert!(stderr.contains("rut.jsonc:3:"), "{stderr}");
    assert!(!stderr.contains("run: pack:"), "{stderr}");

    let out = rut_cmd(&home)
        .args(["pack", dir.to_str().unwrap()])
        .output()
        .expect("run rut pack <bad manifest>");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("pack: "), "{stderr}");
    assert!(stderr.contains("rut.jsonc:3:"), "{stderr}");
    assert!(!stderr.contains("pack: pack:"), "{stderr}");
}

/// Source diagnostics render once as the shared diagnostic block, exit
/// 1, in BOTH run and pack (no `pack:`/`run:` command prefix).
#[test]
fn source_diagnostics_exit_1_without_a_command_prefix_in_run_and_pack() {
    let home = rut_testkit::Scratch::new("cli-runlane-source-diag-home");
    let root = scratch("source-diag");
    let dir = root.join("bad");
    write(&dir, "rut.jsonc", r#"{"name": "bad"}"#);
    write(
        &dir,
        "src/index.rut",
        "offer function main() -> nil {\n    let x = @@;\n    return;\n}\n",
    );

    for cmd in ["run", "pack"] {
        let out = rut_cmd(&home)
            .args([cmd, dir.to_str().unwrap()])
            .output()
            .expect("run rut with a broken source");
        assert_eq!(
            out.status.code(),
            Some(1),
            "{cmd}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("unexpected character `@`"),
            "{cmd}: {stderr}"
        );
        assert!(!stderr.contains("run: pack:"), "{cmd}: {stderr}");
        assert!(!stderr.starts_with("run: "), "{cmd}: {stderr}");
        assert!(!stderr.starts_with("pack: "), "{cmd}: {stderr}");
        assert!(!stderr.contains("pack: "), "{cmd}: {stderr}");
    }
}

#[cfg(unix)]
#[test]
fn permission_denied_directory_and_manifest_are_io_errors() {
    use std::os::unix::fs::PermissionsExt;

    let home = rut_testkit::Scratch::new("cli-runlane-perm-home");
    let root = scratch("perm");

    // an unreadable package directory (manifest read is denied)
    let perm = root.join("perm");
    write(&perm, "rut.jsonc", r#"{"name": "perm"}"#);
    write(
        &perm,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    std::fs::set_permissions(&perm, std::fs::Permissions::from_mode(0o000)).unwrap();
    let out = rut_cmd(&home)
        .args(["run", perm.to_str().unwrap()])
        .output()
        .expect("run rut run <perm>");
    std::fs::set_permissions(&perm, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("run: cannot read "), "{stderr}");
    assert!(stderr.contains("Permission denied"), "{stderr}");
    assert!(
        !stderr.contains("not a runnable unit"),
        "permission is IO, not a missing manifest: {stderr}"
    );

    // an unreadable manifest file in a readable directory
    let manifest = root.join("unreadable_manifest");
    write(&manifest, "rut.jsonc", r#"{"name": "m"}"#);
    write(
        &manifest,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    let manifest_file = manifest.join("rut.jsonc");
    std::fs::set_permissions(&manifest_file, std::fs::Permissions::from_mode(0o000)).unwrap();
    let out = rut_cmd(&home)
        .args(["run", manifest.to_str().unwrap()])
        .output()
        .expect("run rut run <unreadable manifest>");
    std::fs::set_permissions(&manifest_file, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("run: cannot read "), "{stderr}");
    assert!(stderr.contains("rut.jsonc"), "{stderr}");
    assert!(stderr.contains("Permission denied"), "{stderr}");

    // an unreadable source file under src/
    let srcpkg = root.join("unreadable_source");
    write(&srcpkg, "rut.jsonc", r#"{"name": "s"}"#);
    write(
        &srcpkg,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    let src_file = srcpkg.join("src/index.rut");
    std::fs::set_permissions(&src_file, std::fs::Permissions::from_mode(0o000)).unwrap();
    let out = rut_cmd(&home)
        .args(["run", srcpkg.to_str().unwrap()])
        .output()
        .expect("run rut run <unreadable source>");
    std::fs::set_permissions(&src_file, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("run: cannot read "), "{stderr}");
    assert!(stderr.contains("Permission denied"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn a_recovery_lock_refusal_keeps_the_command_prefix_and_never_duplicates() {
    use std::os::unix::fs::PermissionsExt;

    let home = rut_testkit::Scratch::new("cli-runlane-recovery-prefix-home");
    let root = scratch("recovery-prefix");
    let dir = root.join("perm");
    write(&dir, "rut.jsonc", r#"{"name": "perm"}"#);
    write(
        &dir,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    // both the manifest and the lock are under the unreadable directory:
    // the primary refusal is the manifest read; the recovery lock probe
    // fails too and must stay on the same `run: ` prefix
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <perm>");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("run: cannot read "), "{stderr}");
    for line in stderr.lines() {
        assert!(
            line.starts_with("run: "),
            "every recovery line carries the one prefix: {stderr}"
        );
    }
    assert!(
        stderr.lines().count() <= 2,
        "no extra unprefixed or duplicated recovery line: {stderr}"
    );
}
