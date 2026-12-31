//! The diagnostic-emission laws through the `rut run` door: every error
//! site prints EXACTLY ONCE (a failed inline splice used to leak a copy
//! of the callee's diagnostics — the same error printed twice), and
//! identical sibling sites all report (the first failure used to starve
//! every body behind it — one site stood in for three).

use std::path::Path;
use std::process::Command;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-diags-{tag}"))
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

fn run(dir: &Path) -> (i32, String) {
    let home = rut_testkit::Scratch::new("cli-diags-home");
    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn count(needle: &str, hay: &str) -> usize {
    hay.matches(needle).count()
}

/// The smallest runnable world: one manifest, one source, no deps.
fn pkg(tag: &str, src: &str) -> rut_testkit::Scratch {
    let dir = scratch(tag);
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(&dir, "src/index.rut", src);
    dir
}

#[test]
fn identical_sibling_sites_all_report_exactly_once() {
    let dir = pkg(
        "siblings",
        "offer function main() -> nil {\n    let a = nope1();\n    let b = nope1();\n    let c = nope1();\n    return;\n}\n",
    );
    let (code, stderr) = run(&dir);
    assert_eq!(code, 1, "stderr: {stderr}");
    // each sibling site flags, each exactly once. The run compiles in
    // the run lane, so the grouped rustc-style render carries one
    // message and one `-->` position line per site: three sites,
    // three messages — a fourth would be a duplicate.
    assert_eq!(
        count("unknown function `nope1`", &stderr),
        3,
        "all three sibling sites report; stderr:\n{stderr}"
    );
    assert_eq!(
        count("--> hello:", &stderr),
        3,
        "exactly three diagnostics (one position line per sibling site, none duplicated); stderr:\n{stderr}"
    );
}

#[test]
fn a_failed_inline_splice_prints_the_callee_error_once() {
    // main calls both helpers; each helper's body fails. The inline
    // splice of a helper's body used to leave its copy of the
    // diagnostics behind AND the real body compile printed them again.
    let dir = pkg(
        "splice",
        "function f1() -> nil { let a = nope1(); return; }\n\
         function f2() -> nil { let b = nope2(); return; }\n\
         \n\
         offer function main() -> nil {\n    f1();\n    f2();\n    return;\n}\n",
    );
    let (code, stderr) = run(&dir);
    assert_eq!(code, 1, "stderr: {stderr}");
    assert_eq!(
        count("unknown function `nope1`", &stderr),
        1,
        "nope1 reports exactly once; stderr:\n{stderr}"
    );
    assert_eq!(
        count("unknown function `nope2`", &stderr),
        1,
        "nope2 reports exactly once; stderr:\n{stderr}"
    );
}

#[test]
fn a_failure_in_one_body_never_stars_the_next() {
    // the drain used to stop at the FIRST failing body — f2's sites
    // (and every body queued behind it) never printed
    let dir = pkg(
        "starve",
        "function f1() -> nil { let a = nope1(); return; }\n\
         function f2() -> nil { let b = nope2(); return; }\n\
         function f3() -> nil { let c = nope3(); return; }\n\
         \n\
         offer function main() -> nil {\n    f1();\n    f2();\n    f3();\n    return;\n}\n",
    );
    let (code, stderr) = run(&dir);
    assert_eq!(code, 1, "stderr: {stderr}");
    for name in ["nope1", "nope2", "nope3"] {
        assert_eq!(
            count(&format!("unknown function `{name}`"), &stderr),
            1,
            "{name} reports exactly once; stderr:\n{stderr}"
        );
    }
}

#[test]
fn a_use_of_a_failed_binding_diagnoses_only_the_let() {
    // the let's own error is the site; later uses of the (unbound)
    // name stay silent — a second diagnostic would read as a false
    // error for a name the programmer plainly declared
    let dir = pkg(
        "poison",
        "struct P { public a: int32; }\n         offer function main() -> int32 {\n    let p = P { a: 1, a: 2 };\n    return p.a;\n}\n",
    );
    let (code, stderr) = run(&dir);
    assert_eq!(code, 1, "stderr: {stderr}");
    assert!(
        stderr.contains("duplicate field `a` in the `P` literal"),
        "the let's own law diagnoses; stderr:\n{stderr}"
    );
    // exactly one diagnostic — the failed let's use stays silent (a
    // second diagnostic would read as a false error for a name the
    // programmer plainly declared).
    assert_eq!(
        count("error: ", &stderr),
        1,
        "exactly one diagnostic — the failed let's use stays silent; stderr:\n{stderr}"
    );
}

fn assert_bounded_panel(stderr: &str) {
    let summary = rut_ast::lexer::diag::DIAG_SUMMARY;
    assert!(
        stderr.len() <= 64 * 1024,
        "rendered stderr is {} bytes, under 64 KiB",
        stderr.len()
    );
    assert_eq!(
        count(summary, stderr),
        1,
        "the cap prints exactly one summary row; stderr:\n{stderr}"
    );
    assert_eq!(
        count("error: ", stderr),
        33,
        "32 rows plus the summary, got {}; stderr:\n{stderr}",
        count("error: ", stderr)
    );
    assert_eq!(
        count("  --> ", stderr),
        32,
        "32 position lines, got {}; stderr:\n{stderr}",
        count("  --> ", stderr)
    );
    assert_eq!(
        stderr.lines().last(),
        Some(format!("error: {summary}").as_str()),
        "the summary row renders last; stderr:\n{stderr}"
    );
}

#[test]
fn a_huge_diagnostic_list_renders_bounded_output() {
    let mut src = String::from("offer function main() -> nil {\n");
    for _ in 0..5000 {
        src.push_str("    let = ;\n");
    }
    src.push_str("}\n");
    let dir = pkg("bounded", &src);
    let (code, stderr) = run(&dir);
    assert_eq!(code, 1, "stderr: {stderr}");
    assert_bounded_panel(&stderr);
}

#[test]
fn a_huge_lex_error_list_renders_bounded_output() {
    let src = "@@@\n".repeat(5000);
    let dir = pkg("bounded-lex", &src);
    let (code, stderr) = run(&dir);
    assert_eq!(code, 1, "stderr: {stderr}");
    assert_bounded_panel(&stderr);
}

#[test]
fn a_huge_compile_error_list_renders_bounded_output() {
    let mut src = String::from("offer function main() -> nil {\n");
    for i in 0..100 {
        src.push_str(&format!("    let x{i} = nope{i}();\n"));
    }
    src.push_str("    return;\n}\n");
    let dir = pkg("bounded-compile", &src);
    let (code, stderr) = run(&dir);
    assert_eq!(code, 1, "stderr: {stderr}");
    assert_bounded_panel(&stderr);
}

#[test]
fn a_duplicate_missing_paren_row_appears_once() {
    let dir = pkg(
        "missing-paren",
        "offer function main() -> nil {\n    let x = foo(1;\n    return;\n}\n",
    );
    let (code, stderr) = run(&dir);
    assert_eq!(code, 1, "stderr: {stderr}");
    assert_eq!(
        count("expected `)`", &stderr),
        1,
        "the missing-`)` row appears exactly once; stderr:\n{stderr}"
    );
}
