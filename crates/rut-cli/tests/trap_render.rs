//! Trap rendering through `rut run`: every trap prints the kind+message
//! line, the primary source site (`--> label:line:column`) with its loaded
//! source line and caret, and the `at label:line:column` frame lines.

use std::path::Path;
use std::process::Command;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-trap-render-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn run_trap(tag: &str, src: &str) -> String {
    let root = scratch(tag);
    let dir = root.join("pkg");
    write(&dir, "rut.jsonc", r#"{"name": "pkg"}"#);
    write(&dir, "src/index.rut", src);
    let home = root.join("home");
    let out = Command::new(env!("CARGO_BIN_EXE_rut"))
        .env("RUT_HOME", &home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <dir>");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(out.status.code(), Some(1), "a trap exits 1: {stderr}");
    stderr
}

#[test]
fn panic_renders_kind_message_site_source_caret_and_frame() {
    let src = "import { panic } from \"builtin\";\noffer function main() -> int32 {\n    panic(\"boom\");\n    return 0;\n}\n";
    let stderr = run_trap("panic", src);
    let want = concat!(
        "trap: Panic — boom\n",
        "  --> pkg:3:5\n",
        "   |\n",
        " 3 |     panic(\"boom\");\n",
        "   |     ^\n",
        "  at pkg:3:5\n",
    );
    assert_eq!(stderr, want);
}

#[test]
fn nil_deref_renders_kind_message_site_source_caret_and_frame() {
    let src = "offer function main() -> int32 {\n    let x: ?int32 = nil;\n    let y = x!;\n    return y;\n}\n";
    let stderr = run_trap("nil", src);
    let want = concat!(
        "trap: NilDeref — nil dereference\n",
        "  --> pkg:3:13\n",
        "   |\n",
        " 3 |     let y = x!;\n",
        "   |             ^\n",
        "  at pkg:3:13\n",
    );
    assert_eq!(stderr, want);
}

#[test]
fn oob_index_renders_kind_message_site_source_caret_and_frame() {
    let src =
        "offer function main() -> int32 {\n    let a: [int32] = [1, 2];\n    return a[5];\n}\n";
    let stderr = run_trap("oob", src);
    let want = concat!(
        "trap: IndexOutOfBounds — array.get: index 5 out of bounds (len 2)\n",
        "  --> pkg:3:12\n",
        "   |\n",
        " 3 |     return a[5];\n",
        "   |            ^\n",
        "  at pkg:3:12\n",
    );
    assert_eq!(stderr, want);
}

#[test]
fn div_by_zero_renders_kind_message_site_source_caret_and_frame() {
    let src = "offer function main() -> int64 {\n    let z: int64 = 0;\n    return 10 / z;\n}\n";
    let stderr = run_trap("divzero", src);
    let want = concat!(
        "trap: DivByZero — division by zero\n",
        "  --> pkg:3:12\n",
        "   |\n",
        " 3 |     return 10 / z;\n",
        "   |            ^\n",
        "  at pkg:3:12\n",
    );
    assert_eq!(stderr, want);
}
