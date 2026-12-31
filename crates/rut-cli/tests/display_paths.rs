//! The display-path law through the CLI's own door: a diagnostic names a
//! module's file by its PATH RELATIVE TO THE PACKAGE'S ROOT-FILE
//! DIRECTORY — `imp.rut`, `m/a/b.rut`, `m/b.rut` — never the
//! directory-form guess (`imp/index.rut`, `imp/imp.rut`, `m/a/b/b.rut`).
//!
//! One real file must be spelled one way by every message: the
//! own-package visibility refusal, the checker's not-declared hint, the
//! mount refusal, and the dependency lane's walked-module hint all read
//! the same record.
//!
//! The four layouts (ground truth 6 and 10):
//! - a single-file child of the root (`src/imp.rut`);
//! - the nested single-file child `src/m/a/b.rut` (a directory-form
//!   parent);
//! - the child of a single-file parent (`src/m/a.rut` declares `b`,
//!   mounted beside its declaring file as `src/m/b.rut`);
//! - the dependency lane: a path dep's single-file child
//!   (`src/math.rut`).

use std::path::Path;
use std::process::Command;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-display-paths-{tag}"))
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

/// `rut run <dir>`'s stderr through a scratch home — the CLI's own door.
fn run(tag: &str, dir: &Path) -> String {
    let home = rut_testkit::Scratch::new(&format!("cli-display-paths-home-{tag}"));
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <dir>");
    assert!(!out.status.success(), "the project must refuse");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// `rut pack <dir>`'s stderr through a scratch home — the pack lane's
/// own door (a pack failure exits 2 through `pack_failed`). The source
/// pack validates the manifest, the closure walk, the pin door, and the
/// source-zip grammar — a type error is the run lane's, not pack's.
fn pack(tag: &str, dir: &Path) -> String {
    let home = rut_testkit::Scratch::new(&format!("cli-display-paths-home-{tag}"));
    let out = rut_cmd(&home)
        .args(["pack", dir.to_str().unwrap()])
        .output()
        .expect("run rut pack <dir>");
    assert!(!out.status.success(), "the pack must refuse");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Assert the refusal names `file` and never the directory-form guess.
fn names(stderr: &str, file: &str, wrong: &str) {
    assert!(
        stderr.contains(file),
        "the diagnostic must name `{file}`; stderr:\n{stderr}"
    );
    assert!(
        !stderr.contains(wrong),
        "the diagnostic must not name the non-existent `{wrong}`; stderr:\n{stderr}"
    );
}

#[test]
fn a_single_file_child_is_named_by_its_file_in_every_message() {
    // `src/imp.rut` (the root's single-file child): the visibility
    // refusal, the checker's hint and the mount refusal all name
    // `imp.rut`.

    // the own-package visibility refusal
    let root = scratch("single-vis");
    let dir = root.join("app");
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &dir,
        "src/index.rut",
        "import { Task } from \"@/imp\";\nimport * as imp from \"@/imp\";\noffer function main() {}\n",
    );
    write(&dir, "src/imp.rut", "struct Task { public id: int64; }\n");
    names(&run("single-vis", &dir), "imp.rut", "imp/index.rut");

    // the checker's not-declared hint (a qualified value path): the
    // leaf lives in the single-file child, so the S8 row names its
    // record in `it lives in`
    let root = scratch("single-check");
    let dir = root.join("app");
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &dir,
        "src/index.rut",
        "\nimport * as imp from \"@/imp\";\nimport * as other from \"@/other\";\noffer function main() -> int64 { return other::yes(); }\n",
    );
    write(
        &dir,
        "src/imp.rut",
        "export function yes() -> int64 { return 1; }\n",
    );
    write(
        &dir,
        "src/other.rut",
        "export function other_fn() -> int64 { return 2; }\n",
    );
    names(
        &run("single-check", &dir),
        "`yes` is not declared in `other` — it lives in `imp.rut` — import it: `import { yes } from \"@/imp\"`",
        "imp/index.rut",
    );

    // the pack gate names the unreferenced single-file child by its record
    let root = scratch("single-mount");
    let dir = root.join("app");
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(&dir, "src/index.rut", "\noffer function main() {}\n");
    write(
        &dir,
        "src/imp.rut",
        "\nexport function f() -> int64 { return 1; }\n",
    );
    names(&pack("single-mount", &dir), "src/imp.rut", "imp/index.rut");
}

#[test]
fn a_nested_single_file_child_is_named_by_its_path() {
    // `src/m/a/b.rut` (a directory-form parent declares the
    // single-file child): all three messages name `m/a/b.rut`.

    let root = scratch("nested-vis");
    let dir = root.join("app");
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &dir,
        "src/index.rut",
        "import * as m from \"@/m\";\nimport { Task } from \"@/m/a/b\";\noffer function main() {}\n",
    );
    write(&dir, "src/m/index.rut", "export * as a from \"./a\";\n");
    write(&dir, "src/m/a/index.rut", "export * as b from \"./b\";\n");
    write(&dir, "src/m/a/b.rut", "struct Task { public id: int64; }\n");
    names(&run("nested-vis", &dir), "m/a/b.rut", "m/a/b/index.rut");

    let root = scratch("nested-check");
    let dir = root.join("app");
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &dir,
        "src/index.rut",
        "\nimport * as m from \"@/m\";\noffer function main() -> int64 { return m::a::yes(); }\n",
    );
    write(&dir, "src/m/index.rut", "export * as a from \"./a\";\n");
    write(&dir, "src/m/a/index.rut", "export * as b from \"./b\";\n");
    write(
        &dir,
        "src/m/a/b.rut",
        "export function yes() -> int64 { return 1; }\n",
    );
    names(
        &run("nested-check", &dir),
        "`yes` is not declared in `m/a` — it lives in `m/a/b.rut` — import it: `import { yes } from \"@/m/a/b\"`",
        "m/a/b/index.rut",
    );

    let root = scratch("nested-mount");
    let dir = root.join("app");
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &dir,
        "src/index.rut",
        "import * as m from \"@/m\";\noffer function main() {}\n",
    );
    write(&dir, "src/m/index.rut", "export * as a from \"./a\";\n");
    write(
        &dir,
        "src/m/a/index.rut",
        "export function f() -> int64 { return 1; }\n",
    );
    write(
        &dir,
        "src/m/a/b.rut",
        "\nexport function g() -> int64 { return 1; }\n",
    );
    names(
        &pack("nested-mount", &dir),
        "src/m/a/b.rut",
        "m/a/b/index.rut",
    );
}

#[test]
fn a_child_of_a_single_file_parent_is_named_by_its_path() {
    // `src/m/a.rut` (a single-file parent) declares `b`, mounted
    // beside its declaring file as `src/m/b.rut` — all three messages
    // name `m/b.rut`, never the mod-path-derived `m/a/b`.

    let root = scratch("child-vis");
    let dir = root.join("app");
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &dir,
        "src/index.rut",
        "import * as m from \"@/m\";\nimport { Task } from \"@/m/b\";\noffer function main() {}\n",
    );
    write(&dir, "src/m/index.rut", "export * as a from \"./a\";\n");
    write(&dir, "src/m/a.rut", "export * as b from \"./b\";\n");
    write(&dir, "src/m/b.rut", "struct Task { public id: int64; }\n");
    names(&run("child-vis", &dir), "m/b.rut", "m/a/b.rut");

    let root = scratch("child-check");
    let dir = root.join("app");
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &dir,
        "src/index.rut",
        "\nimport * as m from \"@/m\";\noffer function main() -> int64 { return m::a::yes(); }\n",
    );
    write(&dir, "src/m/index.rut", "export * as a from \"./a\";\n");
    write(&dir, "src/m/a.rut", "export * as b from \"./b\";\n");
    write(
        &dir,
        "src/m/b.rut",
        "export function yes() -> int64 { return 1; }\n",
    );
    names(
        &run("child-check", &dir),
        "`yes` is not declared in `m/a` — it lives in `m/b.rut` — import it: `import { yes } from \"@/m/b\"`",
        "m/a/b/index.rut",
    );

    let root = scratch("child-mount");
    let dir = root.join("app");
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &dir,
        "src/index.rut",
        "import * as m from \"@/m\";\noffer function main() {}\n",
    );
    write(&dir, "src/m/index.rut", "export * as a from \"./a\";\n");
    write(
        &dir,
        "src/m/a.rut",
        "export function f() -> int64 { return 1; }\n",
    );
    write(
        &dir,
        "src/m/b.rut",
        "\nexport function g() -> int64 { return 1; }\n",
    );
    names(&pack("child-mount", &dir), "src/m/b.rut", "m/a/b/index.rut");
}

#[test]
fn the_dep_lane_names_a_single_file_child_by_its_file() {
    // a path dependency's single-file child (`src/math.rut`, `pub mod
    // math;`) — the walked-module hint names `math.rut`.
    let root = scratch("dep-lane");
    let dir = root.join("app");
    let dep = root.join("widget");
    write(&dep, "rut.jsonc", r#"{"name": "widget"}"#);
    write(
        &dep,
        "src/index.rut",
        "export * as math from \"./math\";\noffer function main() {}\n",
    );
    write(
        &dep,
        "src/math.rut",
        "export function deg() -> int64 { return 1; }\n",
    );
    write(
        &dir,
        "rut.jsonc",
        &format!(
            r#"{{"name": "app", "deps": {{"widget": {{"path": "{}"}}}}}}"#,
            dep.display()
        ),
    );
    write(
        &dir,
        "src/index.rut",
        "import { math } from \"widget\";\noffer function main() -> int64 { return math::nope(); }\n",
    );
    names(
        &run("dep-lane", &dir),
        "`math.nope` — `nope` is not exported by `math.rut`",
        "math/index.rut",
    );
}

#[test]
fn a_compile_failure_is_the_run_lanes_diagnostic() {
    // F74's law moved with the compile door: the source pack no longer
    // compiles, so a type error surfaces at `rut run` — the grouped
    // diagnostic renderer, never a `pack: ` refusal (and never the
    // `pack: pack: ` double).
    let root = scratch("pack-prefix");
    let dir = root.join("poison");
    write(&dir, "rut.jsonc", r#"{"name": "poison"}"#);
    write(
        &dir,
        "src/index.rut",
        "offer function main() {\n    let n: Bogus = 10;\n}\n",
    );
    let stderr = run("pack-prefix", &dir);
    assert!(
        stderr.contains("unknown type `Bogus`"),
        "the compile door's diagnostic: {stderr}"
    );
    assert!(
        !stderr.contains("pack: "),
        "a type error is no longer a pack refusal: {stderr}"
    );
}

#[test]
fn a_nameless_manifest_refuses_with_exactly_one_prefix() {
    // review round 1: the PackError family is NOT wholesale
    // self-identifying — the no-`name` refusal (the cheapest bare
    // shape, refused before the walk) must still reach the user with
    // exactly one `pack: ` prefix.
    let root = scratch("pack-noname");
    let dir = root.join("noname");
    write(&dir, "rut.jsonc", "{}");
    let stderr = pack("pack-noname", &dir);
    assert!(
        stderr.contains("pack: ") && stderr.contains("has no `name`"),
        "the refusal carries one lane prefix: {stderr}"
    );
    assert!(
        !stderr.contains("pack: pack: "),
        "one prefix per message: {stderr}"
    );
}

#[test]
fn a_missing_manifest_refuses_with_exactly_one_prefix() {
    // the Io variant's Display is the one home for its prefix — a
    // directory with no `rut.jsonc` reads as `pack: cannot read …`,
    // never bare, never double. (The directory itself must exist — a
    // missing DIR is refused earlier by the cache lane's own prefixed
    // message.)
    let root = scratch("pack-nomanifest");
    let dir = root.join("empty");
    std::fs::create_dir_all(&dir).unwrap();
    let stderr = pack("pack-nomanifest", &dir);
    assert!(
        stderr.contains("pack: cannot read "),
        "the io refusal carries one lane prefix: {stderr}"
    );
    assert!(
        !stderr.contains("pack: pack: "),
        "one prefix per message: {stderr}"
    );
}
