//! The map primitive end to end through the CLI: a real project builds,
//! verifies, and runs the literal/index/compound/pair-iteration lane —
//! no host package, no dependency row.

use std::path::Path;
use std::process::Command;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-map-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn rut_cmd(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rut"));
    cmd.env("RUT_HOME", home);
    cmd
}

#[test]
fn a_real_program_runs_the_map_lane() {
    let home = rut_testkit::Scratch::new("cli-map-home");
    let root = scratch("run");
    let dir = root.join("app");
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &dir,
        "src/index.rut",
        "// a false check traps at a missing map key (no host import)\n\
         function check(ok: boolean) -> nil {\n\
         \x20   if (ok) { return; }\n\
         \x20   let e: map<string, int32> = map::<string, int32>{};\n\
         \x20   let _ = e[\"missing\"]!;\n\
         \x20   return;\n\
         }\n\
         offer function main() -> nil {\n\
         \x20   let m: map<string, int32> = map::<string, int32>{ \"a\": 1, \"b\": 2 };\n\
         \x20   m[\"a\"] += 4;\n\
         \x20   check(m[\"a\"]! == 5);\n\
         \x20   let t = 0;\n\
         \x20   for (const (k, v) of m) { t += v; }\n\
         \x20   check(t == 7);\n\
         \x20   let unit = map::<string, nil>{ \"x\": nil };\n\
         \x20   unit[\"y\"] = nil;\n\
         \x20   check(unit.has(\"y\") && unit.length() == 2);\n\
         \x20   return;\n\
         }\n",
    );

    let out = rut_cmd(&home)
        .args(["run", dir.to_str().unwrap()])
        .output()
        .expect("run rut run <dir>");
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
