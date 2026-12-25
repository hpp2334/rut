//! The `rut new` lane through the binary: the scaffold's three files
//! (manifest + lock + root module), the refusals (clobber, illegal
//! name), the born-formatted template, the manifest/lock pin agreement,
//! and the offline end-to-end — the full-deps manifest mounts clean and
//! the ink-only hello runs.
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

/// The seven dep keys the template declares — the swappable std set
/// (no `builtin`, no `*_host`, no `bench_cross`).
const STD_PKGS: [&str; 7] = ["ink", "flow", "json", "strbuild", "futures", "http", "sse"];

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
        m.deps.len(),
        7,
        "exactly the seven — no builtin, no *_host, no bench_cross"
    );
    for pkg in STD_PKGS {
        let dep = m
            .deps
            .get(pkg)
            .unwrap_or_else(|| panic!("the manifest declares `{pkg}`"));
        let url = &dep["url"];
        assert!(
            url.starts_with("https://") && url.ends_with(".zip"),
            "`{pkg}` names a source zip url: {url}"
        );
        assert!(
            dep.get("sha256").is_none(),
            "manifest rows are UNPINNED — the pin lives in rut.lock: {url}"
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
    // the two templates tell the same story: every manifest url has
    // its lock row (the pins law's shape, held over the files themselves)
    let m = rut_driver::parse_manifest(&manifest).unwrap();
    assert_eq!(
        m.deps.len(),
        lock.deps().len(),
        "one lock row per manifest url row"
    );
    for (pkg, dep) in &m.deps {
        assert!(
            lock.deps()
                .iter()
                .any(|r| &r.pkg == pkg && r.url == dep["url"]),
            "the template lock pins `{pkg}`'s url"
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

/// A localhost HTTP server serving fixed payloads by path — the tail
/// after `host:port/` (a query string is tolerated and ignored);
/// 404 for anything the table does not name. Shaped after
/// tests/install_lane.rs's payload server, times N.
struct BundleServer {
    port: u16,
}

impl BundleServer {
    fn serve(payloads: BTreeMap<String, Vec<u8>>) -> BundleServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind localhost");
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                // read the request head (a GET has no body worth reading)
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                let path = head
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .trim_start_matches('/')
                    .split(['?', '#'])
                    .next()
                    .unwrap_or("")
                    .to_string();
                let Some(payload) = payloads.get(&path) else {
                    let not_found = "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found";
                    let _ = stream.write_all(not_found.as_bytes());
                    continue;
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(payload);
                let _ = stream.flush();
            }
        });
        BundleServer { port }
    }
}

#[test]
fn scaffolded_project_runs_against_a_local_server() {
    // the wire: the seven live std trees packed fresh and served by a
    // local fixture server (the template's committed pins are rollout
    // inputs), so this gate proves the scaffolded full-deps world
    // installs, runs, and leaves the project's three-file shape.
    let mut payloads = BTreeMap::new();
    for pkg in STD_PKGS {
        let tree = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../rut")
            .join(pkg);
        let fs = rut_native::Disk::new();
        let depot = rut_native::MemDepot::new();
        let bytes = rut_driver::Packer::builder(&fs, &depot)
            .build()
            .pack(&tree.to_string_lossy())
            .unwrap_or_else(|e| panic!("pack rut/{pkg}: {e}"))
            .bytes()
            .to_vec();
        payloads.insert(format!("{pkg}.zip"), bytes);
    }
    let server = BundleServer::serve(payloads);

    // the scaffold with ONLY the dep urls rewritten to the local
    // server — manifest AND lock (each manifest URL value mapped to
    // the server's `<pkg>.zip`)
    let (root, dir) = scaffold("e2e", "hello");
    let manifest_text = std::fs::read_to_string(dir.join("rut.jsonc")).unwrap();
    let manifest = rut_driver::parse_manifest(&manifest_text).unwrap();
    let mut replacements: Vec<(String, String)> = Vec::new();
    for (pkg, desc) in &manifest.deps {
        let url = desc.get("url").expect("template dep is a url row");
        replacements.push((
            url.clone(),
            format!("http://127.0.0.1:{}/{pkg}.zip", server.port),
        ));
    }
    for file in ["rut.jsonc", "rut.lock"] {
        let path = dir.join(file);
        let mut text = std::fs::read_to_string(&path).unwrap();
        for (from, to) in &replacements {
            text = text.replace(from, to);
        }
        std::fs::write(&path, text).unwrap();
    }

    // the install-first law: run never downloads — install warms the
    // cache from the local server (and confirms the lock is fresh)
    let out = rut_cmd(&root.join("home"), &["install", dir.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "the scaffold install must succeed: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );

    // the ink-only hello runs clean against the FULL manifest — unused
    // deps are legal (host pkgs merge inert unless the program mounts
    // their pkg), so no
    // unused-dep diagnostics, and the output is the book's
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
    // members and the math consts over the frozen pins. The members
    // are ambient on the float primitives (builtin auto-rides — no pin
    // needed), and `PI` is builtin's own math module const (import-gated
    // `use builtin::math::{ PI }`); the probe prints both
    let probe =
        "import { math } from \"builtin\";\nimport { Logger } from \"ink\";\n\noffer function main() {\n    let log = \
                 Logger::new(\"probe\");\n    log.info(f\"sqrt={4.0.sqrt()} \
                 pi={math::PI}\");\n}\n";
    std::fs::write(dir.join("src/index.rut"), probe).unwrap();
    let out = rut_cmd(&root.join("home"), &["run", dir.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "the frozen-pins math probe must run: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("pi=3.141592653589793"),
        "the probe prints PI: {stdout}"
    );
    assert!(
        stdout.contains("sqrt="),
        "the const-free sqrt rides the same pkg: {stdout}"
    );
}
