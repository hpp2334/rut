//! The `rut new` lane through the binary: the scaffold's three files
//! (manifest + lock + root module), the refusals (clobber, illegal
//! name), the born-formatted template, the manifest/lock pin agreement
//! under the registry-version contract, and the offline end-to-end — the
//! full-deps manifest mounts clean and the ink-only hello runs against a
//! local registry fixture serving the exact pinned package zips.
//!
//! The templates are real files (`../template/`), so every byte law
//! here reads the SAME files the binary embeds — no restatement, the
//! template dir is the single carrier.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The scaffold's three templates — the exact files `src/new.rs`
/// embeds; the scaffolded bytes must equal these (the manifest with
/// `__NAME__` substituted), so a template edit and its law move
/// together.
const INDEX_RUT: &str = include_str!("../template/src/index.rut");
const MANIFEST_TEMPLATE: &str = include_str!("../template/rut.jsonc");
const LOCK_TEMPLATE: &str = include_str!("../template/rut.lock");

/// The five dep keys the template declares (no `builtin`, no `*_host`).
const TEMPLATE_PKGS: [&str; 5] = ["ink", "flow", "json", "http", "sse"];

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-newlane-{tag}"))
}

fn rut() -> &'static str {
    env!("CARGO_BIN_EXE_rut")
}

/// `rut <args>` with this lane's rut home, env-cleaned (no XDG/HOME
/// surprises).
fn rut_cmd(home: &Path, args: &[&str]) -> Output {
    Command::new(rut())
        .env("RUT_HOME", home)
        .env_remove("XDG_CACHE_HOME")
        .args(args)
        .output()
        .expect("run the rut binary")
}

/// `rut <args>` in a chosen working directory (for `.`/`..` targets).
fn rut_cmd_in(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    Command::new(rut())
        .current_dir(cwd)
        .env("RUT_HOME", home)
        .env_remove("XDG_CACHE_HOME")
        .args(args)
        .output()
        .expect("run the rut binary")
}

/// Scaffold `<root>/<name>` and assert the creation succeeded; the
/// rut home rides under the scratch root.
fn scaffold(tag: &str, name: &str) -> (rut_testkit::Scratch, PathBuf) {
    let root = scratch(tag);
    let dir = root.join(name);
    let out = rut_cmd(&root.join("home"), &["new", dir.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "scaffold must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    (root, dir)
}

#[test]
fn scaffold_creates_the_manifest_and_root_module() {
    let (_root, dir) = scaffold("scaffold", "todolist");

    let manifest = std::fs::read_to_string(dir.join("rut.jsonc")).unwrap();
    let m = rut_driver::parse_manifest(&manifest).expect("the scaffolded manifest parses");
    assert_eq!(
        m.name.as_deref(),
        Some("todolist"),
        "the name is derived from the dir's basename"
    );
    assert_eq!(
        m.registry.as_deref(),
        Some("https://registry.example"),
        "the template carries the canonical placeholder registry origin"
    );
    assert_eq!(m.deps.len(), 5, "exactly the five — no builtin, no *_host");
    for pkg in TEMPLATE_PKGS {
        let dep = m
            .deps
            .get(pkg)
            .unwrap_or_else(|| panic!("the manifest declares `{pkg}`"));
        assert_eq!(
            dep.get("version").map(String::as_str),
            Some("0.2.0"),
            "`{pkg}` requests the per-package immutable version 0.2.0"
        );
        assert!(
            dep.get("url").is_none(),
            "manifest rows are registry requests: {dep:?}"
        );
        assert!(
            dep.get("path").is_none(),
            "manifest rows are registry requests: {dep:?}"
        );
        assert!(
            dep.get("sha256").is_none(),
            "manifest rows are UNPINNED — the pin lives in rut.lock: {dep:?}"
        );
    }

    assert_eq!(
        std::fs::read_to_string(dir.join("src/index.rut")).unwrap(),
        INDEX_RUT,
        "the root module is the book's hello, byte-for-byte"
    );
}

#[test]
fn the_template_files_are_the_carrier() {
    let (_root, dir) = scaffold("carrier", "hello");
    // the scaffold writes the template bytes verbatim — the manifest
    // with the name substituted, the lock and the root module as-is
    let manifest = std::fs::read_to_string(dir.join("rut.jsonc")).unwrap();
    assert_eq!(
        manifest,
        MANIFEST_TEMPLATE.replace("__NAME__", "hello"),
        "the scaffolded manifest is the template, name substituted"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("rut.lock")).unwrap(),
        LOCK_TEMPLATE,
        "the scaffolded lock is the template, byte-for-byte"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("src/index.rut")).unwrap(),
        INDEX_RUT,
        "the scaffolded root module is the template, byte-for-byte"
    );
    // the lock template is CANONICAL: parse ∘ render is the identity —
    // a hand edit that breaks the sorted, aligned render is caught here
    let lock = rut_driver::parse_lock(LOCK_TEMPLATE).expect("the template lock parses");
    assert_eq!(
        rut_driver::render_lock(&lock),
        LOCK_TEMPLATE,
        "the template lock is exactly what `rut install` would write"
    );
    // the two templates tell the same story: every registry manifest row
    // has its exact-version lock row pinned to the canonical URL
    let m = rut_driver::parse_manifest(&manifest).unwrap();
    assert_eq!(
        m.registry.as_deref(),
        Some("https://registry.example"),
        "the template registry origin is the canonical placeholder"
    );
    assert_eq!(
        m.deps.len(),
        lock.deps().len(),
        "one lock row per manifest version row"
    );
    for (pkg, dep) in &m.deps {
        let version = dep["version"].as_str();
        let want_url =
            format!("https://registry.example/api/v1/packages/{pkg}/versions/{version}/pkg.zip");
        let row = lock
            .deps()
            .iter()
            .find(|r| &r.pkg == pkg)
            .unwrap_or_else(|| panic!("the template lock pins `{pkg}`"));
        assert_eq!(row.version.as_deref(), Some(version), "lock row version");
        assert_eq!(row.url, want_url, "lock row canonical exact-version URL");
        assert_eq!(
            row.sha256,
            rut_driver::EntryMeta::sha256_of(&rut_testkit::package_zip(pkg)),
            "the template pin matches the committed package zip's bytes"
        );
    }
}

#[test]
fn scaffold_refuses_to_clobber() {
    for seeded in ["rut.jsonc", "src/index.rut", "rut.lock"] {
        let root = scratch(&format!("clobber-{seeded}"));
        let dir = root.join("hello");
        let seeded_path = dir.join(seeded);
        std::fs::create_dir_all(seeded_path.parent().unwrap()).unwrap();
        std::fs::write(&seeded_path, "// precious\n").unwrap();

        let out = rut_cmd(&root.join("home"), &["new", dir.to_str().unwrap()]);
        assert_eq!(
            out.status.code(),
            Some(2),
            "seeding {seeded} must refuse: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(seeded), "{stderr}");
        assert!(stderr.contains("refusing to overwrite"), "{stderr}");
        assert_eq!(
            std::fs::read_to_string(&seeded_path).unwrap(),
            "// precious\n",
            "the seeded file is untouched"
        );
    }
}

#[test]
fn scaffold_refuses_an_illegal_name() {
    let root = scratch("illegal");
    let dir = root.join("my-app");
    let out = rut_cmd(&root.join("home"), &["new", dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("my-app"), "{stderr}");
    assert!(stderr.contains("not a legal package name"), "{stderr}");
    assert!(stderr.contains("[a-zA-Z0-9_]+"), "{stderr}");
    assert!(!dir.exists(), "nothing is created on the refusal");
}

#[test]
fn scaffold_refuses_the_reserved_name_builtin() {
    let root = scratch("reserved");
    let dir = root.join("builtin");
    let out = rut_cmd(&root.join("home"), &["new", dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        stderr.trim_end(),
        "new: `builtin` is reserved — it names the language's engine package; choose another package name"
    );
    assert!(
        !dir.exists(),
        "nothing is created on the reserved-name refusal"
    );
}

#[test]
fn scaffold_dot_uses_the_current_directory_basename() {
    let root = scratch("dot");
    let home = root.join("home");
    let dir = root.join("hello");
    std::fs::create_dir_all(&dir).unwrap();
    let out = rut_cmd_in(&home, &dir, &["new", "."]);
    assert!(
        out.status.success(),
        "new . must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let manifest = std::fs::read_to_string(dir.join("rut.jsonc")).unwrap();
    let m = rut_driver::parse_manifest(&manifest).unwrap();
    assert_eq!(m.name.as_deref(), Some("hello"));
    assert_eq!(
        std::fs::read_to_string(dir.join("rut.lock")).unwrap(),
        LOCK_TEMPLATE
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("src/index.rut")).unwrap(),
        INDEX_RUT
    );
}

#[test]
fn scaffold_dotdot_uses_the_parent_directory_basename() {
    let root = scratch("dotdot");
    let home = root.join("home");
    let parent = root.join("parentpkg");
    let child = parent.join("child");
    std::fs::create_dir_all(&child).unwrap();
    let out = rut_cmd_in(&home, &child, &["new", ".."]);
    assert!(
        out.status.success(),
        "new .. must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let manifest = std::fs::read_to_string(parent.join("rut.jsonc")).unwrap();
    let m = rut_driver::parse_manifest(&manifest).unwrap();
    assert_eq!(m.name.as_deref(), Some("parentpkg"));
    assert!(parent.join("rut.lock").is_file());
    assert!(parent.join("src/index.rut").is_file());
    assert!(
        child.is_dir() && std::fs::read_dir(&child).unwrap().next().is_none(),
        "the child directory is left untouched"
    );
}

#[test]
fn scaffold_refuses_root_without_empty_backticks() {
    let root = scratch("root-target");
    let out = rut_cmd(&root.join("home"), &["new", "/"]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        stderr.trim_end(),
        "new: cannot derive a package name from `/` — pass a directory path with a final name"
    );
    assert!(
        !stderr.contains("``"),
        "never render empty backticks: {stderr}"
    );
}

#[test]
fn scaffold_strips_a_trailing_slash() {
    let root = scratch("trailing-slash");
    let dir = root.join("trailpkg");
    let spelled = format!("{}/", dir.display());
    let out = rut_cmd(&root.join("home"), &["new", &spelled]);
    assert!(
        out.status.success(),
        "new with a trailing slash must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let manifest = std::fs::read_to_string(dir.join("rut.jsonc")).unwrap();
    let m = rut_driver::parse_manifest(&manifest).unwrap();
    assert_eq!(m.name.as_deref(), Some("trailpkg"));
}

#[test]
fn scaffold_src_file_failure_is_transactional_and_retry_succeeds() {
    let root = scratch("src-file");
    let home = root.join("home");
    let dir = root.join("srcfile");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("src"), "blocker\n").unwrap();
    std::fs::write(dir.join("README.md"), "keep\n").unwrap();

    let out = rut_cmd(&home, &["new", dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.starts_with("new: cannot create "), "{stderr}");
    assert!(stderr.contains("File exists (os error 17)"), "{stderr}");
    assert!(!dir.join("rut.jsonc").exists(), "no manifest left behind");
    assert!(!dir.join("rut.lock").exists(), "no lock left behind");
    assert!(!dir.join("src/index.rut").exists());
    assert_eq!(
        std::fs::read_to_string(dir.join("src")).unwrap(),
        "blocker\n"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("README.md")).unwrap(),
        "keep\n"
    );
    let mut entries: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    entries.sort();
    assert_eq!(
        entries,
        vec!["README.md".to_string(), "src".to_string()],
        "only the pre-existing entries remain"
    );

    std::fs::remove_file(dir.join("src")).unwrap();
    let out = rut_cmd(&home, &["new", dir.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "retry after removing the blocker must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let manifest = std::fs::read_to_string(dir.join("rut.jsonc")).unwrap();
    let m = rut_driver::parse_manifest(&manifest).unwrap();
    assert_eq!(m.name.as_deref(), Some("srcfile"));
    assert_eq!(
        std::fs::read_to_string(dir.join("rut.lock")).unwrap(),
        LOCK_TEMPLATE
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("src/index.rut")).unwrap(),
        INDEX_RUT
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("README.md")).unwrap(),
        "keep\n"
    );
}

#[test]
fn scaffold_uses_an_existing_empty_or_nonempty_directory() {
    let root = scratch("existing");
    let home = root.join("home");

    let empty = root.join("emptypkg");
    std::fs::create_dir_all(&empty).unwrap();
    let out = rut_cmd(&home, &["new", empty.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "new in an existing empty dir must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let manifest = std::fs::read_to_string(empty.join("rut.jsonc")).unwrap();
    assert_eq!(
        rut_driver::parse_manifest(&manifest)
            .unwrap()
            .name
            .as_deref(),
        Some("emptypkg")
    );

    let nonempty = root.join("nonemptypkg");
    std::fs::create_dir_all(nonempty.join("src")).unwrap();
    std::fs::write(nonempty.join("README.md"), "keep\n").unwrap();
    std::fs::write(nonempty.join("src/keep.txt"), "keep\n").unwrap();
    let out = rut_cmd(&home, &["new", nonempty.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "new in an existing nonempty dir must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let manifest = std::fs::read_to_string(nonempty.join("rut.jsonc")).unwrap();
    assert_eq!(
        rut_driver::parse_manifest(&manifest)
            .unwrap()
            .name
            .as_deref(),
        Some("nonemptypkg")
    );
    assert_eq!(
        std::fs::read_to_string(nonempty.join("README.md")).unwrap(),
        "keep\n"
    );
    assert_eq!(
        std::fs::read_to_string(nonempty.join("src/keep.txt")).unwrap(),
        "keep\n"
    );
}

#[test]
fn template_is_fmt_clean() {
    let (root, dir) = scaffold("fmt-clean", "hello");
    let out = rut_cmd(
        &root.join("home"),
        &["fmt", dir.to_str().unwrap(), "--check"],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "the template is born formatted\nstderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn install_writes_the_builtin_mirror() {
    // the store writes every install performs: the one embedded tree
    // `$RUT_HOME/builtin/`, byte-equal to the tree files — the copies the
    // editor's jumps resolve against. A no-deps project proves it rides
    // EVERY install (offline, no closure to resolve).
    let root = scratch("builtin-mirror");
    let home = root.join("home");
    let dir = root.join("hello");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("rut.jsonc"), r#"{"name": "hello", "deps": {}}"#).unwrap();
    std::fs::write(dir.join("src/index.rut"), "offer function main() {\n}\n").unwrap();

    let builtin = home.join(rut_driver::BUILTIN_MIRROR);
    assert!(
        !builtin.exists(),
        "nothing writes the mirror before install"
    );

    let out = rut_cmd(&home, &["install", dir.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "install must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let assert_tree = |mirror: &str, files: &[(&str, &str)]| {
        for (rel, src) in files {
            let path = home.join(mirror).join(rel);
            let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
            assert_eq!(
                bytes,
                src.as_bytes(),
                "{path:?} byte-equals the embedded tree file"
            );
        }
    };
    assert_tree(rut_driver::BUILTIN_MIRROR, rut_driver::BUILTIN_FILES);

    // idempotent: every install REWRITES — a version-skewed copy heals
    // on the next install
    let (rel, src) = rut_driver::BUILTIN_FILES[0];
    let skewed = home.join(rut_driver::BUILTIN_MIRROR).join(rel);
    std::fs::write(&skewed, "// drifted by an older toolchain\n").unwrap();
    let out = rut_cmd(&home, &["install", dir.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "the second install must succeed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes = std::fs::read(&skewed).unwrap();
    assert_eq!(
        bytes,
        src.as_bytes(),
        "the skewed copy heals on the next install"
    );
}

/// A localhost registry fixture: the metadata endpoint for each package
/// version (canonical exact-version URL + digest) and the exact `pkg.zip`
/// download route, serving the committed bytes.
struct RegistryServer {
    port: u16,
}

impl RegistryServer {
    fn serve(payloads: BTreeMap<String, Vec<u8>>) -> RegistryServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind localhost");
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                let path = head
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .split(['?', '#'])
                    .next()
                    .unwrap_or("")
                    .to_string();
                let reply = route(&payloads, port, &path);
                let (status, content_type, body) = match reply {
                    Some((ct, body)) => (200, ct, body),
                    None => (
                        404,
                        "application/json",
                        br#"{"error":{"code":"version_not_found","message":"Version not found."}}"#
                            .to_vec(),
                    ),
                };
                let head = format!(
                    "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    if status == 200 { "OK" } else { "Not Found" },
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            }
        });
        RegistryServer { port }
    }
}

fn route(
    payloads: &BTreeMap<String, Vec<u8>>,
    port: u16,
    path: &str,
) -> Option<(&'static str, Vec<u8>)> {
    let rest = path.strip_prefix("/api/v1/packages/")?;
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() < 3 || parts[1] != "versions" || parts[2] != "0.2.0" {
        return None;
    }
    let package = parts[0];
    let zip = payloads.get(package)?;
    if parts.len() == 4 && parts[3] == "pkg.zip" {
        return Some(("application/zip", zip.clone()));
    }
    if parts.len() != 3 {
        return None;
    }
    let sha = rut_driver::EntryMeta::sha256_of(zip);
    let url = format!("http://127.0.0.1:{port}/api/v1/packages/{package}/versions/0.2.0/pkg.zip");
    let body = format!(
        "{{\"package\":\"{package}\",\"version\":\"0.2.0\",\"sha256\":\"{sha}\",\"size\":{},\"url\":\"{url}\",\"published_at\":\"2026-12-16T00:00:00.000Z\"}}",
        zip.len()
    );
    Some(("application/json", body.into_bytes()))
}

#[test]
fn scaffolded_project_runs_against_a_local_registry() {
    // the wire: the five packages' zips — the packer's own bytes
    // (the byte-identity law is `packages_gate`'s pin) served by a local
    // registry fixture; the scaffold's manifest and lock are rewritten
    // from the placeholder origin to the fixture's origin, proving the
    // registry-version contract end to end.
    let mut payloads = BTreeMap::new();
    for pkg in TEMPLATE_PKGS {
        payloads.insert(pkg.to_string(), rut_testkit::package_zip(pkg));
    }
    let server = RegistryServer::serve(payloads);
    let origin = format!("http://127.0.0.1:{}", server.port);

    let (root, dir) = scaffold("e2e", "hello");
    for file in ["rut.jsonc", "rut.lock"] {
        let path = dir.join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text.replace("https://registry.example", &origin)).unwrap();
    }

    // the install-first law: run never downloads — install warms the
    // cache from the local registry (plain install resolves via metadata
    // and writes the canonical lock)
    let out = rut_cmd(&root.join("home"), &["install", dir.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "the scaffold install must succeed: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );

    // the ink-only hello runs clean against the FULL manifest — unused
    // deps are legal, so no unused-dep diagnostics, and the output is
    // the book's
    let out = rut_cmd(&root.join("home"), &["run", dir.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "the scaffolded hello must run: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("hello, rut!"),
        "stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );

    // THE PROJECT LAW, full e2e: new → install → run leaves the
    // project dir exactly `rut.jsonc` + `rut.lock` + `src/` — the
    // walk mounts the store's unpack trees, nothing plants beside it
    let mut listed: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    listed.sort();
    assert_eq!(
        listed,
        vec![
            "rut.jsonc".to_string(),
            "rut.lock".to_string(),
            "src".to_string()
        ],
        "the project stays the three files the scaffold wrote: {listed:?}"
    );

    // the reviewer's probe, STANDING: a consumer that USES the float
    // members and the math consts over the pinned registry packages. The
    // members are ambient on the float primitives (builtin auto-rides —
    // no pin needed), and `PI` is builtin's own math module const
    // (import-gated `import { math } from "builtin"`); the probe prints
    // both
    let probe = "import { math } from \"builtin\";\nimport { Logger } from \"ink\";\n\noffer function main() {\n    let log = \
                 Logger::new(\"probe\");\n    log.info(f\"sqrt={4.0.sqrt()} \
                 pi={math::PI}\");\n}\n";
    std::fs::write(dir.join("src/index.rut"), probe).unwrap();
    let out = rut_cmd(&root.join("home"), &["run", dir.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "the pinned-registry math probe must run: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("sqrt=2 pi=3.141592653589793"),
        "the probe prints the exact shortest-round-trip float values: {stdout}"
    );
}
