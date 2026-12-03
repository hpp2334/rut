//! The `rut new` lane through the binary: the scaffold's three files
//! (manifest + lock + root module), the refusals (clobber, illegal
//! name), the born-formatted template, the pins against the committed
//! `dist/std-vNN` snapshot, and the offline end-to-end — the
//! full-deps manifest mounts clean and the ink-only hello runs.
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
const MOD_RUT: &str = include_str!("../template/src/mod.rut");
const MANIFEST_TEMPLATE: &str = include_str!("../template/rut.jsonc");
const LOCK_TEMPLATE: &str = include_str!("../template/rut.lock");

/// The ten dep keys the template declares — the swappable std set
/// (no `core`, no `*_host`, no `bench_cross`).
const STD_PKGS: [&str; 10] = [
    "ink", "pouch", "flow", "nmapset", "json", "strbuild", "calc", "futures", "http", "sse",
];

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
        10,
        "exactly the ten — no core, no *_host, no bench_cross"
    );
    for pkg in STD_PKGS {
        let dep = m
            .deps
            .get(pkg)
            .unwrap_or_else(|| panic!("the manifest declares `{pkg}`"));
        let url = &dep["url"];
        assert!(
            url.ends_with(&format!("/dist/std/{pkg}.zip")),
            "`{pkg}` rides the std tag: {url}"
        );
        assert!(
            dep.get("sha256").is_none(),
            "manifest rows are UNPINNED — the pin lives in rut.lock: {url}"
        );
    }

    assert_eq!(
        std::fs::read_to_string(dir.join("src/mod.rut")).unwrap(),
        MOD_RUT,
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
        std::fs::read_to_string(dir.join("src/mod.rut")).unwrap(),
        MOD_RUT,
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
    for seeded in ["rut.jsonc", "src/mod.rut", "rut.lock"] {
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
fn install_writes_the_core_mirror() {
    // the store writes every install performs: the two embedded trees
    // `$RUT_HOME/core/` and `$RUT_HOME/core_host/`, byte-equal to the
    // tree files — the copies the editor's jumps resolve against. A
    // no-deps project proves they ride EVERY install (offline, no
    // closure to resolve).
    let root = scratch("core-mirror");
    let home = root.join("home");
    let dir = root.join("hello");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("rut.jsonc"), r#"{"name": "hello", "deps": {}}"#).unwrap();
    std::fs::write(dir.join("src/mod.rut"), "entry fn main() {\n}\n").unwrap();

    let core = home.join(rut_driver::CORE_MIRROR);
    let host = home.join(rut_driver::CORE_HOST_MIRROR);
    assert!(
        !core.exists() && !host.exists(),
        "nothing writes the mirrors before install"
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
    assert_tree(rut_driver::CORE_MIRROR, rut_driver::CORE_FILES);
    assert_tree(rut_driver::CORE_HOST_MIRROR, rut_driver::CORE_HOST_FILES);

    // idempotent: every install REWRITES — a version-skewed copy heals
    // on the next install
    let (rel, src) = rut_driver::CORE_FILES[0];
    let skewed = home.join(rut_driver::CORE_MIRROR).join(rel);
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

#[test]
fn pins_match_the_frozen_std_snapshot() {
    let (_root, dir) = scaffold("pins", "hello");
    // the scaffolded lock is the carrier — parse ITS rows and hold
    // each pin against the committed artifact; no table duplication
    let lock_text = std::fs::read_to_string(dir.join("rut.lock")).unwrap();
    let lock = rut_driver::parse_lock(&lock_text).expect("the scaffolded rut.lock parses");
    assert_eq!(lock.deps().len(), 10, "the lock pins exactly the ten");
    // the live tag is DERIVED from the lock's own urls (the cut
    // advances it; nothing here spells a number)
    let tag = lock
        .deps()
        .iter()
        .filter_map(|r| {
            r.url
                .split_once('@')
                .and_then(|(_, r)| r.split_once('/').map(|(t, _)| t.to_string()))
        })
        .next()
        .expect("the lock's urls spell the std tag");
    assert!(tag.starts_with("std-v"), "the tag: {tag}");
    let frozen = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../dist")
        .join(&tag);
    for row in lock.deps() {
        assert!(
            row.url.ends_with(&format!("/dist/std/{}.zip", row.pkg)),
            "`{}` rides the std tag: {}",
            row.pkg,
            row.url
        );
        let bytes = std::fs::read(frozen.join(format!("{}.zip", row.pkg)))
            .unwrap_or_else(|e| panic!("the frozen dist/{tag}/{}.zip: {e}", row.pkg));
        assert_eq!(
            row.sha256,
            rut_driver::EntryMeta::of(&row.pkg, &row.url, &bytes).sha256(),
            "the `{}` pin is the sha256 of the frozen artifact",
            row.pkg
        );
    }
    // the manifest and the lock tell the same story: every manifest
    // url has its pin row, unpinned in the manifest itself
    let manifest = std::fs::read_to_string(dir.join("rut.jsonc")).unwrap();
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
            "the lock pins `{pkg}`'s url"
        );
    }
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
    // the wire: the whole FROZEN snapshot — the ten the manifest
    // names, plus the host surfaces they can pull (bundles are closed,
    // but the server answers whatever the graph asks). The tag is
    // DERIVED from the scaffold's own lock (the cut advances it).
    // This gate PROVES the pinned std world keeps working: the
    // envelope's zips are STRICT-CLEAN on the one grammar (the surface
    // `pub const` rows are the one constants spelling), so calc's `pub
    // use` re-exports resolve, current pins intact
    let (_probe_root, probe_dir) = scaffold("e2e-tag", "hello");
    let probe_lock = std::fs::read_to_string(probe_dir.join("rut.lock")).unwrap();
    let tag = rut_driver::parse_lock(&probe_lock)
        .expect("the scaffolded rut.lock parses")
        .deps()
        .iter()
        .filter_map(|r| {
            r.url
                .split_once('@')
                .and_then(|(_, r)| r.split_once('/').map(|(t, _)| t.to_string()))
        })
        .next()
        .expect("the lock's urls spell the std tag");
    let frozen = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../dist")
        .join(&tag);
    let mut payloads = BTreeMap::new();
    for e in std::fs::read_dir(&frozen).unwrap() {
        let e = e.unwrap();
        let n = e.file_name().to_string_lossy().into_owned();
        if n.ends_with(".rutbundle") || n.ends_with(".zip") {
            payloads.insert(
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap(),
            );
        }
    }
    let server = BundleServer::serve(payloads);

    // the scaffold with ONLY the dep urls rewritten to the local
    // server — manifest AND lock (the lock's rows carry the same urls;
    // the pins are the same bytes either way)
    let (root, dir) = scaffold("e2e", "hello");
    for file in ["rut.jsonc", "rut.lock"] {
        let path = dir.join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            &path,
            text.replace(
                &format!("https://cdn.jsdelivr.net/gh/hpp2334/rut@{tag}/dist/std/"),
                &format!("http://127.0.0.1:{}/", server.port),
            ),
        )
        .unwrap();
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

    // the reviewer's probe, STANDING: a consumer that USES calc over
    // the frozen pins. The v17 envelope's calc_host carries its
    // constants as surface consts (the one spelling), so `math.rut`'s
    // `pub use calc_host::{ PI, .. }` re-export resolves and the probe
    // prints PI and sqrt through the ordinary module path
    let probe = "use calc::{ math };\nuse ink::{ Logger };\n\nentry fn main() {\n    let log = \
                 Logger(\"probe\");\n    log.info(f\"sqrt={math::sqrt(4.0)} \
                 pi={math::PI}\");\n}\n";
    std::fs::write(dir.join("src/mod.rut"), probe).unwrap();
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
