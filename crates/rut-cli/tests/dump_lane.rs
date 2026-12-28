//! The dump lane through the binary: `rut dump` reads one file and
//! prints its AST + structured WASM summary (`== AST ==` / `== WASM ==`).
//! A pkg root carrying `host fn` rows dumps like any module (the one
//! grammar — `host` is a legal modifier everywhere), an ordinary `.rut`
//! still dumps, and a compile diag lands on its line/column — not the
//! bare `--> main` label the renderer emitted when the text was keyed
//! under `""`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-dump-{tag}"))
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, text).unwrap();
    p
}

fn dump(path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rut"))
        .arg("dump")
        .arg(path)
        .output()
        .expect("spawn rut")
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn a_host_row_root_dumps_its_ast_and_wasm_summary() {
    // a shipped pkg root: `ink`'s `index.rut` carries ordinary source
    // beside its two `pub host fn` rows
    let host = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../pkgs/ink/rut/src/index.rut");
    let out = dump(&host);
    let rendered = text(&out);
    assert!(
        out.status.success(),
        "host-row root dump must succeed: {rendered}"
    );
    assert!(rendered.contains("== AST =="), "{rendered}");
    assert!(rendered.contains("Fn create_logger"), "{rendered}");
    assert!(rendered.contains("== WASM =="), "{rendered}");
    assert!(
        rendered.contains("demand main::create_logger"),
        "{rendered}"
    );
    assert!(rendered.contains("demand main::logger_log"), "{rendered}");
}

#[test]
fn an_impl_module_still_dumps_ast_and_wasm_summary() {
    let dir = scratch("impl");
    let file = write(
        &dir,
        "good.rut",
        "offer function main() -> i32 {\n    return 0;\n}\n",
    );
    let out = dump(&file);
    let rendered = text(&out);
    assert!(out.status.success(), "impl dump must succeed: {rendered}");
    assert!(rendered.contains("== AST =="), "{rendered}");
    assert!(rendered.contains("Fn main"), "{rendered}");
    assert!(rendered.contains("== WASM =="), "{rendered}");
    // the structured summary names the artifact, the offer and the
    // guest metadata — never the retired Op bytecode listing
    assert!(rendered.contains("wasm:"), "{rendered}");
    assert!(
        rendered.lines().any(|l| l.starts_with("offer main -> ")),
        "{rendered}"
    );
    assert!(
        rendered.contains("static_end=0x") && rendered.contains("table_size="),
        "{rendered}"
    );
    assert!(!rendered.contains("function #"), "{rendered}");
}

#[test]
fn a_compile_diag_renders_its_line_and_column() {
    let dir = scratch("diag");
    let file = write(
        &dir,
        "bad.rut",
        "offer function main() {\n    let x = \"s\" + 1;\n}\n",
    );
    let out = dump(&file);
    let rendered = text(&out);
    assert!(
        !out.status.success(),
        "the bad module must refuse: {rendered}"
    );
    // the attributed label carries the position, and the caret line
    // proves the snippet rendered from the source map
    assert!(rendered.contains("--> main:2:"), "{rendered}");
    assert!(
        !rendered.contains("--> main\n"),
        "positionless arrow: {rendered}"
    );
    assert!(rendered.contains("let x = \"s\" + 1;"), "{rendered}");
}
