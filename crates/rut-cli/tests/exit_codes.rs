//! The CLI exit-code law pinned across every command: one two-class table
//! (usage/input/package refusal `2`, runtime/answer/diagnostic `1`, success
//! `0`), with `run` and `pack` agreeing on pack refusals.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-exitcodes-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn hello(root: &Path, name: &str) -> PathBuf {
    let dir = root.join(name);
    let manifest = format!(r#"{{"name": "{name}"}}"#);
    write(&dir, "rut.jsonc", &manifest);
    write(
        &dir,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    dir
}

fn rut_with(home: &Path, token: Option<&str>, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rut"));
    cmd.env("RUT_HOME", home).env_remove("XDG_CACHE_HOME");
    match token {
        Some(token) => {
            cmd.env("RUT_OIDC_TOKEN", token);
        }
        None => {
            cmd.env_remove("RUT_OIDC_TOKEN");
        }
    }
    cmd.args(args).output().expect("spawn the rut binary")
}

fn rut(home: &Path, args: &[&str]) -> Output {
    rut_with(home, None, args)
}

fn code(out: &Output) -> i32 {
    out.status.code().unwrap_or(-1)
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn success_is_exit_zero_for_every_command() {
    let root = scratch("success");
    let home = root.join("home");
    let dir = hello(&root, "hello");

    let out = rut(&home, &["run", dir.to_str().unwrap()]);
    assert_eq!(code(&out), 0, "run: {}", stderr(&out));

    let zip = root.join("hello.zip");
    let out = rut(
        &home,
        &["pack", dir.to_str().unwrap(), "-o", zip.to_str().unwrap()],
    );
    assert_eq!(code(&out), 0, "pack: {}", stderr(&out));

    write(
        &root,
        "fmt.rut",
        "offer function main() -> nil { let x = 1; return; }\n",
    );
    let source = root.join("fmt.rut");
    let out = rut(&home, &["fmt", source.to_str().unwrap()]);
    assert_eq!(code(&out), 0, "fmt: {}", stderr(&out));

    let out = rut(&home, &["dump", source.to_str().unwrap()]);
    assert_eq!(code(&out), 0, "dump: {}", stderr(&out));

    let fresh = root.join("fresh");
    let out = rut(&home, &["new", fresh.to_str().unwrap()]);
    assert_eq!(code(&out), 0, "new: {}", stderr(&out));

    let out = rut(&home, &["install", dir.to_str().unwrap()]);
    assert_eq!(code(&out), 0, "install: {}", stderr(&out));
}

#[test]
fn compile_diagnostics_and_run_traps_are_runtime_exit_one() {
    let root = scratch("runtime");
    let home = root.join("home");

    let bad = root.join("diag");
    write(&bad, "rut.jsonc", r#"{"name": "diag"}"#);
    write(
        &bad,
        "src/index.rut",
        "offer function main() {\n    let n: Bogus = 10;\n}\n",
    );
    let out = rut(&home, &["run", bad.to_str().unwrap()]);
    assert_eq!(code(&out), 1, "compile diag: {}", stderr(&out));
    assert!(
        stderr(&out).contains("unknown type `Bogus`"),
        "{}",
        stderr(&out)
    );

    let trap = root.join("trap");
    write(&trap, "rut.jsonc", r#"{"name": "trap"}"#);
    write(
        &trap,
        "src/index.rut",
        "offer function main() -> int32 {\n    let x: ?int32 = nil;\n    let y = x!;\n    return y;\n}\n",
    );
    let out = rut(&home, &["run", trap.to_str().unwrap()]);
    assert_eq!(code(&out), 1, "run trap: {}", stderr(&out));
    assert!(
        stderr(&out).starts_with("trap: NilDeref — nil dereference\n"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn run_and_pack_agree_on_pack_refusals_exit_two() {
    let root = scratch("pack-refusal");
    let home = root.join("home");

    let malformed = root.join("malformed");
    write(
        &malformed,
        "rut.jsonc",
        "{\n  \"name\": \"bad\",\n  \"deps\": {,}\n}\n",
    );
    write(
        &malformed,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );

    let missing = root.join("missing-entry");
    write(&missing, "rut.jsonc", r#"{"name": "missing"}"#);

    for (tag, dir, needle) in [
        ("manifest", &malformed, "rut.jsonc"),
        ("entry", &missing, "src/index.rut"),
    ] {
        let run = rut(&home, &["run", dir.to_str().unwrap()]);
        assert_eq!(code(&run), 2, "{tag} run: {}", stderr(&run));
        let run_err = stderr(&run);
        assert!(run_err.starts_with("run: "), "{tag} run: {run_err}");
        assert!(!run_err.contains("run: pack:"), "{tag} run: {run_err}");
        assert!(run_err.contains(needle), "{tag} run: {run_err}");

        let pack = rut(&home, &["pack", dir.to_str().unwrap()]);
        assert_eq!(code(&pack), 2, "{tag} pack: {}", stderr(&pack));
        let pack_err = stderr(&pack);
        assert!(pack_err.starts_with("pack: "), "{tag} pack: {pack_err}");
        assert!(!pack_err.contains("pack: pack:"), "{tag} pack: {pack_err}");
        assert!(pack_err.contains(needle), "{tag} pack: {pack_err}");

        // the same refusal class and the same body, one prefix each
        assert_eq!(
            run_err.strip_prefix("run: "),
            pack_err.strip_prefix("pack: "),
            "{tag}: run and pack must agree"
        );
    }
}

#[test]
fn fmt_exit_classes_follow_the_table() {
    let root = scratch("fmt");
    let home = root.join("home");

    let bad = root.join("bad.rut");
    write(&root, "bad.rut", "offer function main() { let x = ; }\n");
    let out = rut(&home, &["fmt", bad.to_str().unwrap()]);
    assert_eq!(code(&out), 1, "parse refusal: {}", stderr(&out));

    let drift = root.join("drift.rut");
    let unformatted = "offer function main() -> nil { let x = 1; return; }\n";
    write(&root, "drift.rut", unformatted);
    let out = rut(&home, &["fmt", "--check", drift.to_str().unwrap()]);
    assert_eq!(code(&out), 1, "check drift: {}", stderr(&out));
    assert_eq!(
        std::fs::read_to_string(&drift).unwrap(),
        unformatted,
        "--check never mutates"
    );

    let missing = root.join("nope.rut");
    let out = rut(&home, &["fmt", missing.to_str().unwrap()]);
    assert_eq!(code(&out), 2, "missing path: {}", stderr(&out));

    let empty = root.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let out = rut(&home, &["fmt", empty.to_str().unwrap()]);
    assert_eq!(code(&out), 2, "no .rut files: {}", stderr(&out));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let locked = root.join("locked");
        write(
            &locked,
            "main.rut",
            "offer function main() -> nil { let x = 1; return; }\n",
        );
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o555)).unwrap();
        let probe = locked.join(".write-probe");
        if std::fs::write(&probe, b"x").is_ok() {
            // root ignores directory permissions: nothing to assert here
            let _ = std::fs::remove_file(&probe);
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        let out = rut(&home, &["fmt", locked.to_str().unwrap()]);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(code(&out), 1, "write failure: {}", stderr(&out));
        assert!(
            stderr(&out).starts_with("fmt: cannot write "),
            "{}",
            stderr(&out)
        );
    }
}

#[test]
fn pack_output_write_failure_is_runtime_exit_one() {
    let root = scratch("pack-write");
    let home = root.join("home");
    let dir = hello(&root, "hello");

    let taken = root.join("taken.zip");
    std::fs::create_dir(&taken).unwrap();
    let out = rut(
        &home,
        &["pack", dir.to_str().unwrap(), "-o", taken.to_str().unwrap()],
    );
    assert_eq!(code(&out), 1, "{}", stderr(&out));
    assert!(
        stderr(&out).starts_with("pack: cannot write "),
        "{}",
        stderr(&out)
    );
}

#[test]
fn dump_read_is_usage_and_compile_diag_is_runtime() {
    let root = scratch("dump");
    let home = root.join("home");

    let missing = root.join("missing.rut");
    let out = rut(&home, &["dump", missing.to_str().unwrap()]);
    assert_eq!(code(&out), 2, "missing: {}", stderr(&out));

    let bad = root.join("bad.rut");
    write(
        &root,
        "bad.rut",
        "offer function main() -> int32 {\n    let n: Bogus = 10;\n    return n;\n}\n",
    );
    let out = rut(&home, &["dump", bad.to_str().unwrap()]);
    assert_eq!(code(&out), 1, "compile diag: {}", stderr(&out));
    assert!(
        stderr(&out).contains("unknown type `Bogus`"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn publish_input_refusals_are_usage_exit_two() {
    let root = scratch("publish-usage");
    let home = root.join("home");
    let dir = root.join("flow");
    write(&dir, "rut.jsonc", r#"{"name": "flow", "version": "1.2.3"}"#);
    write(
        &dir,
        "src/index.rut",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let origin = "http://127.0.0.1:9";

    let out = rut(
        &home,
        &["publish", dir.to_str().unwrap(), "--registry", origin],
    );
    assert_eq!(code(&out), 2, "no token: {}", stderr(&out));
    assert!(stderr(&out).contains("RUT_OIDC_TOKEN"), "{}", stderr(&out));

    let out = rut_with(
        &home,
        Some("token"),
        &[
            "publish",
            dir.to_str().unwrap(),
            "--registry",
            origin,
            "--tag",
            "flow@v9.9.9",
        ],
    );
    assert_eq!(code(&out), 2, "bad tag: {}", stderr(&out));
    assert!(stderr(&out).contains("--tag"), "{}", stderr(&out));

    let out = rut_with(
        &home,
        Some("token"),
        &[
            "publish",
            dir.to_str().unwrap(),
            "--registry",
            "ftp://registry.example",
        ],
    );
    assert_eq!(code(&out), 2, "bad origin: {}", stderr(&out));
    assert!(stderr(&out).contains("--registry"), "{}", stderr(&out));

    let absent = root.join("absent");
    let out = rut_with(
        &home,
        Some("token"),
        &["publish", absent.to_str().unwrap(), "--registry", origin],
    );
    assert_eq!(code(&out), 2, "not a dir: {}", stderr(&out));
    assert!(
        stderr(&out).contains("not a module directory"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn publish_network_error_is_runtime_exit_one() {
    let root = scratch("publish-network");
    let home = root.join("home");
    let dir = root.join("flow");
    write(&dir, "rut.jsonc", r#"{"name": "flow", "version": "1.2.3"}"#);
    write(
        &dir,
        "src/index.rut",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a free localhost port");
        listener.local_addr().unwrap().port()
    };
    let origin = format!("http://127.0.0.1:{port}");
    let out = rut_with(
        &home,
        Some("token"),
        &["publish", dir.to_str().unwrap(), "--registry", &origin],
    );
    assert_eq!(code(&out), 1, "{}", stderr(&out));
    assert!(
        stderr(&out).starts_with("publish: flow@1.2.3: "),
        "{}",
        stderr(&out)
    );
}

#[test]
fn new_refusals_are_usage_exit_two() {
    let root = scratch("new");
    let home = root.join("home");

    let illegal = root.join("my-app");
    let out = rut(&home, &["new", illegal.to_str().unwrap()]);
    assert_eq!(code(&out), 2, "illegal name: {}", stderr(&out));

    let clobber = root.join("hello");
    write(&clobber, "rut.jsonc", "// precious\n");
    let out = rut(&home, &["new", clobber.to_str().unwrap()]);
    assert_eq!(code(&out), 2, "clobber: {}", stderr(&out));
    assert_eq!(
        std::fs::read_to_string(clobber.join("rut.jsonc")).unwrap(),
        "// precious\n"
    );
}

#[test]
fn install_missing_manifest_is_usage_exit_two() {
    let root = scratch("install");
    let home = root.join("home");

    let empty = root.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let out = rut(&home, &["install", empty.to_str().unwrap()]);
    assert_eq!(code(&out), 2, "no manifest: {}", stderr(&out));

    let absent = root.join("absent");
    let out = rut(&home, &["install", absent.to_str().unwrap()]);
    assert_eq!(code(&out), 2, "missing dir: {}", stderr(&out));
}

#[test]
fn provider_is_not_a_command() {
    let root = scratch("provider");
    let home = root.join("home");
    let out = rut(&home, &["provider", "build"]);
    assert_eq!(code(&out), 2, "{}", stderr(&out));
    assert!(
        stderr(&out).contains("unrecognized subcommand 'provider'"),
        "{}",
        stderr(&out)
    );
}
