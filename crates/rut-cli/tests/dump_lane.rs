//! The dump lane through the binary: `rut dump` reads one file and
//! prints its AST + structured WASM summary (`== AST ==` / `== WASM ==`).
//! A pkg root carrying `host fn` rows dumps like any module (the one
//! grammar — `host` is a legal modifier everywhere), an ordinary `.rut`
//! still dumps, and both parse and compile diags land on the input
//! path's line/column (`--> <path>:line:column`) — never the bare mounted
//! module label or a file-less arrow.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-dump-{tag}"))
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let p = dir.join(name);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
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

fn dump_with_home(home: &Path, path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rut"))
        .env("RUT_HOME", home)
        .arg("dump")
        .arg(path)
        .output()
        .expect("spawn rut")
}

fn repo_pkg(pkg: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../pkgs")
        .join(pkg)
        .join("rut")
        .to_string_lossy()
        .into_owned()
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
    assert!(rendered.contains("demand ink::create_logger"), "{rendered}");
    assert!(rendered.contains("demand ink::logger_log"), "{rendered}");
}

#[test]
fn an_impl_module_still_dumps_ast_and_wasm_summary() {
    let dir = scratch("impl");
    let file = write(
        &dir,
        "good.rut",
        "offer function main() -> int32 {\n    return 0;\n}\n",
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
    // the attributed label is the input path with its position, and the
    // caret line proves the snippet rendered from the source map
    let label = file.display().to_string();
    assert!(rendered.contains(&format!("--> {label}:2:")), "{rendered}");
    assert!(
        !rendered.contains("--> main"),
        "the mounted module label never leaks: {rendered}"
    );
    assert!(rendered.contains("let x = \"s\" + 1;"), "{rendered}");
}

#[test]
fn an_unclosed_brace_refuses_dump_with_the_missing_closer_diagnostic() {
    let dir = scratch("unclosed");
    let file = write(
        &dir,
        "unclosed.rut",
        "offer function main() {\n    let x = 1;\n",
    );
    let out = dump(&file);
    let rendered = text(&out);
    assert_eq!(out.status.code(), Some(1), "dump refuses: {rendered}");
    let label = file.display().to_string();
    assert!(
        rendered.contains(&format!("--> {label}:")),
        "the parse diag labels the input path: {rendered}"
    );
    assert!(
        rendered.contains("unclosed `{` — expected `}` before end of file"),
        "the missing-closer diagnostic: {rendered}"
    );
    assert!(
        !rendered.contains("== AST =="),
        "no clean AST is printed: {rendered}"
    );
}

#[test]
fn a_deep_malformed_file_exits_one_without_an_ast_or_a_crash() {
    let dir = scratch("deep-malformed");
    let src = format!(
        "offer function main() {{\n    let x = {};\n",
        "1 + ".repeat(3000)
    );
    let file = write(&dir, "deep-bad.rut", &src);
    let out = dump(&file);
    let rendered = text(&out);
    assert_eq!(out.status.code(), Some(1), "dump refuses: {rendered}");
    let label = file.display().to_string();
    assert!(
        rendered.contains(&format!("--> {label}:")),
        "the parse diag labels the input path: {rendered}"
    );
    assert!(
        !rendered.contains("== AST =="),
        "no clean AST is printed: {rendered}"
    );
}

#[test]
fn a_deep_field_chain_does_not_abort_dump() {
    let dir = scratch("deep-field");
    let chain = ".field".repeat(3000);
    let src = format!(
        "offer function main() -> int64 {{\n    let x: int64 = 0;\n    return x{chain};\n}}\n"
    );
    let file = write(&dir, "deep-field.rut", &src);
    let out = dump(&file);
    let rendered = text(&out);
    assert!(
        out.status.code().is_some(),
        "dump must exit rather than die by signal: {rendered}"
    );
    assert!(
        !rendered.contains("== AST =="),
        "the deep chain is not a clean compile: {rendered}"
    );
}

#[test]
fn a_huge_error_list_dumps_bounded_with_one_summary_last() {
    let dir = scratch("bounded");
    let src = "@\n".repeat(100);
    let file = write(&dir, "bounded.rut", &src);
    let out = dump(&file);
    let rendered = text(&out);
    assert_eq!(out.status.code(), Some(1), "dump refuses: {rendered}");
    assert!(
        !rendered.contains("== AST =="),
        "no clean AST is printed: {rendered}"
    );
    let summary = rut_ast::lexer::diag::DIAG_SUMMARY;
    assert_eq!(
        rendered.matches(summary).count(),
        1,
        "exactly one summary row: {rendered}"
    );
    assert_eq!(
        rendered.matches("error: ").count(),
        33,
        "32 real rows plus the summary: {rendered}"
    );
    let label = file.display().to_string();
    assert_eq!(
        rendered.matches(&format!("--> {label}:")).count(),
        32,
        "32 real positions, none for the summary: {rendered}"
    );
    let expected = format!("error: {summary}");
    assert_eq!(rendered.lines().last(), Some(expected.as_str()));
}

#[test]
fn a_package_with_a_path_dep_compiles_through_the_package_world() {
    let root = scratch("pkg-path-dep");
    let dep = root.join("dep");
    write(&dep, "rut.jsonc", r#"{"name": "dep"}"#);
    write(
        &dep,
        "src/index.rut",
        "export function answer() -> int32 {\n    return 42;\n}\n",
    );
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"dep": {"path": "../dep"}}}"#,
    );
    write(
        &app,
        "src/index.rut",
        "import { answer } from \"dep\";\n\nfunction helper() -> int32 {\n    return answer();\n}\n\noffer function main() -> int32 {\n    return helper();\n}\n",
    );
    let out = dump(&app.join("src/index.rut"));
    let rendered = text(&out);
    assert!(
        out.status.success(),
        "path-dep package dump must succeed: {rendered}"
    );
    assert!(rendered.contains("== AST =="), "{rendered}");
    assert!(rendered.contains("Fn main"), "{rendered}");
    assert!(rendered.contains("== WASM =="), "{rendered}");
    assert!(rendered.contains("offer main -> "), "{rendered}");
}

#[test]
fn the_quickstart_hello_package_file_resolves_its_manifest_dep() {
    let root = scratch("quickstart");
    let hello = root.join("hello");
    let manifest = format!(
        r#"{{"name": "hello", "deps": {{"ink": {{"path": "{}"}}}}}}"#,
        repo_pkg("ink")
    );
    write(&hello, "rut.jsonc", &manifest);
    write(
        &hello,
        "src/index.rut",
        "import { Logger } from \"ink\";\n\noffer function main() {\n    let log = Logger::new(\"hello\");\n    log.info(f\"hello, rut!\");\n}\n",
    );
    let out = dump(&hello.join("src/index.rut"));
    let rendered = text(&out);
    assert!(
        out.status.success(),
        "the quick-start hello dump must succeed: {rendered}"
    );
    assert!(rendered.contains("== AST =="), "{rendered}");
    assert!(rendered.contains("Fn main"), "{rendered}");
    assert!(rendered.contains("== WASM =="), "{rendered}");
    assert!(rendered.contains("demand ink::create_logger"), "{rendered}");
}

#[test]
fn a_bom_syntax_error_keeps_path_line_col_and_caret() {
    let dir = scratch("bom-syntax");
    let file = write(
        &dir,
        "bom.rut",
        "\u{feff}offer function main() {\n    let x = ;\n}\n",
    );
    let out = dump(&file);
    let rendered = text(&out);
    assert_eq!(out.status.code(), Some(1), "dump refuses: {rendered}");
    let label = file.display().to_string();
    assert!(
        rendered.contains(&format!("--> {label}:2:")),
        "the diag labels the path with BOM-free columns: {rendered}"
    );
    assert!(
        !rendered.contains("line 2, column"),
        "the bare line/column format never appears: {rendered}"
    );
    assert!(
        !rendered.contains('\u{feff}'),
        "the BOM never echoes in the snippet: {rendered}"
    );
    assert!(rendered.contains("let x = ;"), "{rendered}");
    assert!(rendered.contains('^'), "{rendered}");
}

#[test]
fn a_package_syntax_error_labels_the_target_path_and_line_col() {
    let root = scratch("pkg-syntax");
    let app = root.join("app");
    write(&app, "rut.jsonc", r#"{"name": "app"}"#);
    let file = write(
        &app,
        "src/index.rut",
        "\u{feff}offer function main() {\n    let x = ;\n}\n",
    );
    let out = dump(&file);
    let rendered = text(&out);
    assert_eq!(out.status.code(), Some(1), "dump refuses: {rendered}");
    let label = file.display().to_string();
    assert!(
        rendered.contains(&format!("--> {label}:2:")),
        "the package diag labels the target path: {rendered}"
    );
    assert!(
        !rendered.contains("line 2, column"),
        "the bare line/column format never appears: {rendered}"
    );
    assert!(!rendered.contains('\u{feff}'), "{rendered}");
    assert!(!rendered.contains("== AST =="), "{rendered}");
}

#[test]
fn a_missing_url_dep_reports_the_install_first_gate() {
    let root = scratch("missing-url");
    let home = scratch("missing-url-home");
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"remote": {"url": "https://example.invalid/remote.zip"}}}"#,
    );
    write(
        &app,
        "src/index.rut",
        "offer function main() -> nil {\n    return;\n}\n",
    );
    let out = dump_with_home(&home, &app.join("src/index.rut"));
    let rendered = text(&out);
    assert_eq!(out.status.code(), Some(2), "gate is usage: {rendered}");
    assert!(
        rendered.contains("dump: 1 url dep not in the global dep store — run `rut install` first:"),
        "{rendered}"
    );
    assert!(
        rendered.contains("remote — https://example.invalid/remote.zip"),
        "{rendered}"
    );
}

#[test]
fn read_errors_exit_two_with_the_dump_prefix() {
    let dir = scratch("read-errors");
    let out = dump(&dir);
    let rendered = text(&out);
    assert_eq!(out.status.code(), Some(2), "directory is usage: {rendered}");
    assert!(rendered.starts_with("dump: cannot read "), "{rendered}");
    assert!(rendered.contains(&dir.display().to_string()), "{rendered}");

    let bad = dir.join("bad.rut");
    std::fs::write(&bad, [0xff, 0xfe]).unwrap();
    let out = dump(&bad);
    let rendered = text(&out);
    assert_eq!(out.status.code(), Some(2), "utf8 is usage: {rendered}");
    assert!(rendered.starts_with("dump: cannot read "), "{rendered}");
    assert!(rendered.contains(&bad.display().to_string()), "{rendered}");
}
