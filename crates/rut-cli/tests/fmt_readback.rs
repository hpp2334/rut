use std::path::Path;
use std::process::Command;

use rut_cli::logic::fmt::readback;
use rut_fmt::{format, Style};

/// law 5 at the door: a printer output that does not parse clean
/// is refused — the caller exits non-zero before any write, so the
/// file stays untouched.
#[test]
fn the_write_door_refuses_what_does_not_read_back() {
    assert_eq!(
        readback("function f() {\n    let x = ;\n}\n"),
        Err("the formatted text does not parse clean")
    );
    assert_eq!(readback("function f() {}\n"), Ok(()));
}

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-fmt-{tag}"))
}

#[test]
fn format_refuses_an_unclosed_brace_never_guesses_the_closer() {
    let src = "offer function main() {\n    let x = 1;\n";
    let err = format(src, &Style::default()).unwrap_err();
    assert!(
        err.iter()
            .any(|d| d.message.contains("unclosed `{`") && d.message.contains("}")),
        "the refusal names the missing `}}`: {err:?}"
    );
    assert!(
        err.iter().any(|d| d.message.contains("end of file")),
        "the refusal names EOF: {err:?}"
    );
}

#[test]
fn cli_fmt_refuses_an_unclosed_brace_and_leaves_the_bytes_untouched() {
    let src = "offer function main() {\n    let x = 1;\n";
    let dir = scratch("refusal");
    let file = dir.join("main.rut");
    std::fs::write(&file, src).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_rut"))
        .args(["fmt", file.to_str().unwrap()])
        .output()
        .expect("spawn rut fmt");
    assert_eq!(out.status.code(), Some(1), "fmt refuses with exit 1");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("refuses — the source does not parse clean"),
        "{stderr}"
    );
    assert!(stderr.contains("unclosed `{`"), "{stderr}");
    assert!(stderr.contains("end of file"), "{stderr}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.is_empty(),
        "a refusal prints no formatted line: {stdout}"
    );
    assert!(
        !std::fs::read_dir(&*dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains(".rut-fmt-")),
        "no temp file is left behind"
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        src,
        "bytes unchanged — no auto-`}}`"
    );

    let out = Command::new(env!("CARGO_BIN_EXE_rut"))
        .args(["fmt", "--check", file.to_str().unwrap()])
        .output()
        .expect("spawn rut fmt --check");
    assert_eq!(out.status.code(), Some(1), "--check refuses nonzero");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("refuses — the source does not parse clean"),
        "{stderr}"
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        !stdout.contains("unformatted"),
        "--check refuses rather than reporting drift: {stdout}"
    );
    assert_eq!(
        std::fs::read_to_string(Path::new(&file)).unwrap(),
        src,
        "bytes unchanged"
    );
}
