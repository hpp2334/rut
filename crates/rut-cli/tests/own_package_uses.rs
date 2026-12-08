//! The todolist shape through the binary: `use imp::{ .. };` beside
//! `mod imp;` in the root — the own-package import lane — runs end to
//! end and packs (the source-zip build lane). Both child spellings ride:
//! the directory form (`imp/mod.rut`) and the single-file form
//! (`imp.rut`); `pub` members only (import is no visibility bypass).

use std::path::Path;
use std::process::Command;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-own-uses-{tag}"))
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

/// The todolist shape: a root module importing its own `imp` child's
/// pub struct + record struct through `use imp::{ .. };`.
fn todolist(tag: &str) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let dir = root.join("todolist");
    write(&dir, "rut.jsonc", r#"{"name": "todolist"}"#);
    write(
        &dir,
        "src/mod.rut",
        r#"use imp::{ TodoList, Task };

mod imp;

fn boot() -> TodoList {
    let list = TodoList { count: 0, last: Task { id: 0, title: "none", done: false } };
    list.add("first");
    list.add("second");
    return list;
}

entry fn main() {
    let list = boot();
    let t: Task = list.last;
    let _ = t.id;
}
"#,
    );
    write(
        &dir,
        "src/imp/mod.rut",
        r#"pub struct Task {
    pub id: i64;
    pub title: str;
    pub done: bool;
}

pub struct TodoList {
    pub count: i64;
    pub last: Task;

    pub fn add(self, title: str) {
        self.count += 1;
        self.last = Task { id: self.count, title: title, done: false };
    }
}
"#,
    );
    root
}

#[test]
fn the_todolist_shape_runs_and_packs() {
    let home = rut_testkit::Scratch::new("cli-own-uses-home");
    let root = todolist("positive");
    let dir = root.join("todolist");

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
    let zip = root.join("todolist.zip");
    assert!(zip.is_file(), "the source zip lands beside the dir");

    // and the packed source zip runs too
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
fn a_private_own_member_refuses_at_the_use_line() {
    // import is no visibility bypass: a bare member of imp is refused
    // where the import is written
    let home = rut_testkit::Scratch::new("cli-own-uses-home");
    let root = todolist("private");
    let dir = root.join("todolist");
    write(
        &dir,
        "src/mod.rut",
        "use imp::{ Task };\n\
         mod imp;\n\
         entry fn main() {}\n",
    );
    write(&dir, "src/imp/mod.rut", "struct Task { pub id: i64; }\n");
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <dir>");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "`Task` is not visible from `mod.rut` — mark it `pub` (or `pub(pkg)`) in `imp/mod.rut`"
        ),
        "{stderr}"
    );
    // the refusal message carries the whole law (the declaring file
    // spelled inside it); the `-->` position line rode the
    // walked-source gate, which the packer's homecoming sealed — law
    // item 10's re-pin
}

/// The same refusal, single-file flavor: the declaring file is spelled
/// `imp.rut` — the physical name the loader mounted, never the
/// directory-form guess.
#[test]
fn the_single_file_private_refusal_spells_the_file() {
    let home = rut_testkit::Scratch::new("cli-own-uses-home");
    let root = scratch("file-form-private");
    let dir = root.join("todolist");
    write(&dir, "rut.jsonc", r#"{"name": "todolist"}"#);
    write(
        &dir,
        "src/mod.rut",
        "use imp::{ Task };\n\
         mod imp;\n\
         entry fn main() {}\n",
    );
    write(&dir, "src/imp.rut", "struct Task { pub id: i64; }\n");
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <dir>");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(
            "`Task` is not visible from `mod.rut` — mark it `pub` (or `pub(pkg)`) in `imp.rut`"
        ),
        "{stderr}"
    );
}

/// The same shape, single-file flavor: `imp.rut` beside the declaring
/// file mounts at the logical mod path `imp` — the loader's mounting
/// law's second spelling, end to end through the binary.
#[test]
fn the_single_file_module_shape_runs() {
    let home = rut_testkit::Scratch::new("cli-own-uses-home");
    let root = scratch("file-form");
    let dir = root.join("todolist");
    write(&dir, "rut.jsonc", r#"{"name": "todolist"}"#);
    write(
        &dir,
        "src/mod.rut",
        r#"use imp::{ Task };

mod imp;

entry fn main() {
    let t = Task { id: 1, title: "first", done: false };
    let _ = t.id;
}
"#,
    );
    write(
        &dir,
        "src/imp.rut",
        r#"pub struct Task {
    pub id: i64;
    pub title: str;
    pub done: bool;
}
"#,
    );
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <dir>");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn both_child_spellings_are_the_loud_stray_file() {
    // `imp/mod.rut` AND `imp.rut` — the mount records the doubled
    // spelling (the mid-edit ambiguity row) and the pack's stray-file
    // gate refuses the undeclared `imp.rut`, naming it
    let home = rut_testkit::Scratch::new("cli-own-uses-home");
    let root = scratch("ambiguous");
    let dir = root.join("todolist");
    write(&dir, "rut.jsonc", r#"{"name": "todolist"}"#);
    write(&dir, "src/mod.rut", "mod imp;\nentry fn main() {}\n");
    write(
        &dir,
        "src/imp/mod.rut",
        "pub fn one() -> i64 { return 1; }\n",
    );
    write(&dir, "src/imp.rut", "pub fn two() -> i64 { return 2; }\n");
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <dir>");
    assert!(!out.status.success(), "the doubled mount refuses");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("nothing declares this module"), "{stderr}");
    assert!(stderr.contains("src/imp.rut"), "{stderr}");
}
