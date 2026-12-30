//! The directory formatter's lane through the binary: all files are
//! validated before any write, symlinks are refused, manifest/style
//! errors name `rut.jsonc`, and the check/default summary wording and
//! exit codes are exact.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-fmt-lane-{tag}"))
}

fn write(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

fn fmt_cmd(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rut"))
        .arg("fmt")
        .args(args)
        .output()
        .expect("spawn rut fmt")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

const UNFORMATTED: &str = "offer function main() { let x = 1; }\n";
const FORMATTED: &str = "offer function main() {\n    let x = 1;\n}\n";
const BAD: &str = "offer function main() { let x = ; }\n";

#[test]
fn directory_refusal_leaves_every_file_byte_identical() {
    let dir = scratch("atomic");
    let good = dir.join("a_good.rut");
    let bad = dir.join("z_bad.rut");
    write(&good, UNFORMATTED);
    write(&bad, BAD);

    let out = fmt_cmd(&[dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("z_bad.rut") && stderr(&out).contains("does not parse clean"),
        "{}",
        stderr(&out)
    );
    assert!(
        !stdout(&out).contains("formatted:"),
        "no formatted summary on refusal: {}",
        stdout(&out)
    );
    assert_eq!(
        std::fs::read_to_string(&good).unwrap(),
        UNFORMATTED,
        "a_good.rut must not be rewritten when z_bad.rut refuses"
    );
    assert_eq!(
        std::fs::read_to_string(&bad).unwrap(),
        BAD,
        "z_bad.rut stays untouched"
    );
    assert!(
        !std::fs::read_dir(&*dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains(".rut-fmt-")),
        "no temp files remain"
    );
}

#[test]
fn check_wording_and_exit_codes() {
    let dir = scratch("check");
    let file = dir.join("main.rut");
    write(&file, UNFORMATTED);
    let p = file.to_str().unwrap();

    // drift: unformatted path, exit 1, no mutation
    let out = fmt_cmd(&["--check", p]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert_eq!(stdout(&out), format!("unformatted: {p}\n"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), UNFORMATTED);

    // default changed: formatted line, exit 0
    let out = fmt_cmd(&[p]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(stdout(&out), format!("formatted: {p}\n"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), FORMATTED);

    // clean: already-formatted summary in both modes, exit 0
    let out = fmt_cmd(&["--check", p]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(stdout(&out), "fmt: 1 file(s) already formatted\n");

    let out = fmt_cmd(&[p]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(stdout(&out), "fmt: 1 file(s) already formatted\n");
}

#[cfg(unix)]
#[test]
fn symlinks_are_refused_with_the_exact_message() {
    use std::os::unix::fs::symlink;

    // a symlinked directory inside the walked tree
    let root = scratch("symlink-dir");
    let tree = root.join("tree");
    let outside = root.join("outside");
    write(&outside.join("outside.rut"), UNFORMATTED);
    write(&tree.join("ok.rut"), UNFORMATTED);
    symlink(&outside, tree.join("ext")).unwrap();
    let out = fmt_cmd(&[tree.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let link = tree.join("ext").display().to_string();
    assert_eq!(
        stderr(&out),
        format!(
            "fmt: {link}: a symbolic link never enters the formatted tree — replace it with a real file or directory\n"
        )
    );
    assert_eq!(
        std::fs::read_to_string(outside.join("outside.rut")).unwrap(),
        UNFORMATTED,
        "the symlink target outside the tree is never written"
    );
    assert!(!stdout(&out).contains("formatted:"), "{}", stdout(&out));

    // a symlinked `.rut` file inside the walked tree
    let root = scratch("symlink-file");
    let tree = root.join("tree");
    let outside = root.join("outside");
    write(&outside.join("target.rut"), UNFORMATTED);
    write(&tree.join("ok.rut"), UNFORMATTED);
    symlink(outside.join("target.rut"), tree.join("fresh.rut")).unwrap();
    let out = fmt_cmd(&[tree.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let link = tree.join("fresh.rut").display().to_string();
    assert_eq!(
        stderr(&out),
        format!(
            "fmt: {link}: a symbolic link never enters the formatted tree — replace it with a real file or directory\n"
        )
    );
    assert_eq!(
        std::fs::read_to_string(outside.join("target.rut")).unwrap(),
        UNFORMATTED,
        "no write through the symlinked file"
    );

    // an explicit symlink argument
    let root = scratch("symlink-arg");
    let target = root.join("real");
    write(&target.join("main.rut"), UNFORMATTED);
    let link = root.join("link");
    symlink(&target, &link).unwrap();
    let out = fmt_cmd(&[link.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert_eq!(
        stderr(&out),
        format!(
            "fmt: {}: a symbolic link never enters the formatted tree — replace it with a real file or directory\n",
            link.display()
        )
    );
    assert_eq!(
        std::fs::read_to_string(target.join("main.rut")).unwrap(),
        UNFORMATTED
    );
}

#[cfg(unix)]
#[test]
fn a_symlink_loop_is_refused_without_traversal() {
    use std::os::unix::fs::symlink;

    let root = scratch("symlink-loop");
    let tree = root.join("loopcase");
    write(&tree.join("src/index.rut"), FORMATTED);
    symlink(&tree, tree.join("src/up")).unwrap();
    let out = fmt_cmd(&["--check", tree.join("src").to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let up = tree.join("src/up").display().to_string();
    assert_eq!(
        stderr(&out),
        format!(
            "fmt: {up}: a symbolic link never enters the formatted tree — replace it with a real file or directory\n"
        )
    );
    assert!(
        !stdout(&out).contains("unformatted"),
        "no traversal output: {}",
        stdout(&out)
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_directory_names_the_permission_error() {
    use std::os::unix::fs::PermissionsExt;

    let root = scratch("unreadable-dir");
    let tree = root.join("pkg");
    write(&tree.join("src/locked/index.rut"), FORMATTED);
    let locked = tree.join("src/locked");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    // root ignores directory permissions; skip the assertion there.
    if std::fs::read_dir(&locked).is_ok() {
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let out = fmt_cmd(&[tree.to_str().unwrap()]);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(
        err.contains("Permission denied") && err.contains("locked"),
        "unreadable directory reports permission naming the directory: {err}"
    );
    assert!(
        !err.contains("no .rut files"),
        "the permission error is not swallowed: {err}"
    );
}

fn project(root: &Path, manifest: &str) {
    write(&root.join("rut.jsonc"), manifest);
    write(&root.join("src/index.rut"), UNFORMATTED);
}

#[test]
fn manifest_read_and_parse_errors_are_input_errors_naming_rut_jsonc() {
    let root = scratch("manifest-empty");
    project(&root, "");
    let file = root.join("src/index.rut");
    let out = fmt_cmd(&["--check", root.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("rut.jsonc"),
        "empty manifest names rut.jsonc: {}",
        stderr(&out)
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), UNFORMATTED);

    let root = scratch("manifest-bad");
    project(&root, "{\"name\":\"bad\"");
    let out = fmt_cmd(&["--check", root.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    assert!(
        stderr(&out).contains("rut.jsonc"),
        "malformed manifest names rut.jsonc: {}",
        stderr(&out)
    );
    assert!(
        !stderr(&out).contains("index.rut"),
        "manifest error is not blamed on the source file: {}",
        stderr(&out)
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("manifest-perm");
        project(&root, "{\"name\":\"perm\"}");
        let manifest = root.join("rut.jsonc");
        std::fs::set_permissions(&manifest, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read_to_string(&manifest).is_err() {
            let out = fmt_cmd(&["--check", root.to_str().unwrap()]);
            std::fs::set_permissions(&manifest, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
            let err = stderr(&out);
            assert!(
                err.contains("rut.jsonc") && err.contains("Permission denied"),
                "unreadable manifest names rut.jsonc: {err}"
            );
            assert!(!err.contains("index.rut"), "{err}");
        } else {
            std::fs::set_permissions(&manifest, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
    }
}

#[test]
fn style_numbers_must_be_quoted_strings_and_bad_values_are_formatter_errors() {
    let root = scratch("style-numeric");
    project(
        &root,
        "{ \"name\": \"stylednum\", \"style\": { \"indent_width\": 2, \"max_width\": 40 } }",
    );
    let file: PathBuf = root.join("src/index.rut");
    let out = fmt_cmd(&[root.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(
        err.contains("rut.jsonc") && err.contains("indent_width"),
        "numeric style names rut.jsonc and the key: {err}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), UNFORMATTED);

    let root = scratch("style-range");
    project(
        &root,
        "{ \"name\": \"badstyle\", \"style\": { \"indent_width\": \"9\" } }",
    );
    let file = root.join("src/index.rut");
    let out = fmt_cmd(&[root.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(
        err.contains("rut.jsonc") && err.contains("indent_width"),
        "style value error names rut.jsonc and the key: {err}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), UNFORMATTED);
}

#[test]
fn quoted_style_strings_drive_indent_and_width() {
    let root = scratch("style-quoted");
    let manifest =
        "{ \"name\": \"styled\", \"style\": { \"indent_width\": \"2\", \"max_width\": \"40\" } }";
    write(&root.join("rut.jsonc"), manifest);
    write(
        &root.join("src/index.rut"),
        "offer function main() { let x = f(aaaaaaaaaa, bbbbbbbbbb, cccccccccc, dddddddddd); }\n",
    );
    let out = fmt_cmd(&[root.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    let text = std::fs::read_to_string(root.join("src/index.rut")).unwrap();
    assert!(text.contains("\n  let x"), "two-space indent:\n{text}");
    assert!(
        text.contains("(\n"),
        "forty columns force the call to break:\n{text}"
    );
    assert!(
        text.lines().all(|l| l.chars().count() <= 40),
        "no line exceeds 40 columns:\n{text}"
    );
}

#[test]
fn a_huge_error_list_refuses_with_one_summary_last() {
    let dir = scratch("bounded");
    let file = dir.join("many.rut");
    let src = "@\n".repeat(100);
    write(&file, &src);
    let p = file.to_str().unwrap();
    let out = fmt_cmd(&[p]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(err.contains("does not parse clean"), "{err}");
    let summary = rut_ast::lexer::diag::DIAG_SUMMARY;
    assert_eq!(
        err.matches(summary).count(),
        1,
        "exactly one summary row: {err}"
    );
    assert_eq!(
        err.matches("error: ").count(),
        33,
        "32 real rows plus the summary: {err}"
    );
    let label = file.display().to_string();
    assert_eq!(
        err.matches(&format!("--> {label}:")).count(),
        32,
        "32 real positions, none for the summary: {err}"
    );
    let expected = format!("error: {summary}");
    assert_eq!(err.lines().last(), Some(expected.as_str()));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), src);
}
