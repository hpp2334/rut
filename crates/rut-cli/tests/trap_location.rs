//! `rut run` renders the full trap block: kind+message, the primary source
//! site with its loaded source line/caret, and one `at module:line:column` per
//! frame. Site and frames are never dropped.

use std::path::Path;
use std::process::Command;

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn run_trap(tag: &str, src: &str) -> String {
    run_trap_with_fuel(tag, src, None)
}

fn run_trap_with_fuel(tag: &str, src: &str, fuel: Option<&str>) -> String {
    let root = rut_testkit::Scratch::new(&format!("cli-trap-location-{tag}"));
    let dir = root.join("pkg");
    write(&dir, "rut.jsonc", r#"{"name": "pkg"}"#);
    write(&dir, "src/index.rut", src);
    let home = rut_testkit::Scratch::new(&format!("cli-trap-location-home-{tag}"));
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rut"));
    cmd.env("RUT_HOME", &*home)
        .args(["run", dir.to_str().unwrap()]);
    if let Some(fuel) = fuel {
        cmd.args(["--fuel", fuel]);
    }
    let out = cmd.output().expect("run rut run <dir>");
    assert!(!out.status.success(), "the program traps");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn nil_deref_renders_site_source_caret_and_frames() {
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
fn out_of_bounds_index_renders_site_details_and_frames() {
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
fn loop_fuel_tick_renders_site_and_frames() {
    let src = "offer function main() -> int32 {\n    let i = 0;\n    while (i < 1000000) {\n        i += 1;\n    }\n    return i;\n}\n";
    let stderr = run_trap_with_fuel("loop-fuel", src, Some("50"));
    let want = concat!(
        "trap: OutOfFuel — out of fuel\n",
        "  --> pkg:3:25\n",
        "   |\n",
        " 3 |     while (i < 1000000) {\n",
        "   |                         ^\n",
        "  at pkg:3:25\n",
    );
    assert_eq!(stderr, want);
}
