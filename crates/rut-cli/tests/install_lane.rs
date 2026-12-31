//! The `rut install` lane end to end, through the `rut` binary — ONE
//! localhost server (offline: no external network), scratch worlds,
//! `RUT_HOME`-env'd runs against the global dep store. The laws:
//!
//! 1. install writes a DETERMINISTIC lock (byte-identical on re-run);
//! 2. `--locked` passes when the lock is fresh;
//! 3. `--locked` refuses (exit 2) with no lock, naming the fix;
//! 4. `--locked` refuses manifest SET drift (an added and a removed
//!    dep — the `+`/`-` diff rows);
//! 5. `--locked` refuses CONTENT drift (the server re-serves different
//!    bytes — the `~` row names the url and BOTH hashes; the lock file
//!    stays untouched on disk);
//! 6. install refuses a non-directory input (a package is a directory);
//! 7. the progress chatter rides stderr (`downloading` / `downloaded`
//!    / `cache hit`), the summaries ride stdout — asserted strictly,
//!    stderr loosely (wording-tweak-proof);
//! 8. `--locked` WARMS a cold store: a miss is downloaded (verified
//!    against the lock, published) with the lock never written — the
//!    CI warm lane, and the later offline run hits only the store;
//! 9. the heal loop: a store entry whose meta no longer vouches its pin
//!    refuses at the run's install-first gate, and `install --locked`
//!    re-downloads (the heal); the offline run passes again;
//! 10. install validates SOURCE, not codegen: a package that parses and
//!     mounts but fails to compile installs, and the first `rut run`
//!     reports the diagnostic.
//!
//! The drift/diff LAW itself is install.rs's (phase 3); what this file
//! proves is the wire-side behavior an editor or CI would see.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// One localhost HTTP server serving fixed payloads by path — the tail
/// after `host:port/` (a query string is tolerated and ignored); 404
/// for anything the table does not name. `re_serve` swaps a payload —
/// the content-drift simulation (the "CDN re-served the file") — and
/// `set_up(false)` closes connections at once — the offline
/// simulation — without unbinding the port.
struct TestServer {
    port: u16,
    payloads: Arc<Mutex<BTreeMap<String, Vec<u8>>>>,
    up: Arc<AtomicBool>,
}

impl TestServer {
    fn serve(payloads: BTreeMap<String, Vec<u8>>) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind localhost");
        let port = listener.local_addr().unwrap().port();
        let payloads = Arc::new(Mutex::new(payloads));
        let served = payloads.clone();
        let up = Arc::new(AtomicBool::new(true));
        let up_thread = up.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                if !up_thread.load(Ordering::SeqCst) {
                    continue; // "offline": accept nothing, close at once
                }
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
                let payload = served.lock().unwrap().get(&path).cloned();
                let Some(payload) = payload else {
                    let not_found = "HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found";
                    let _ = stream.write_all(not_found.as_bytes());
                    continue;
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&payload);
                let _ = stream.flush();
            }
        });
        TestServer { port, payloads, up }
    }

    fn url(&self, name: &str) -> String {
        format!("http://127.0.0.1:{}/{}", self.port, name)
    }

    /// the CDN moved: `name` now serves different bytes
    fn re_serve(&self, name: &str, bytes: Vec<u8>) {
        self.payloads
            .lock()
            .unwrap()
            .insert(name.to_string(), bytes);
    }

    /// the wire's kill switch — `false` and no connection is served
    fn set_up(&self, up: bool) {
        self.up.store(up, Ordering::SeqCst);
    }
}

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-install-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn manifest(name: &str, deps: &str) -> String {
    format!(r#"{{"name": "{name}", "deps": {{{deps}}}}}"#)
}

/// `rut <args>` with this lane's rut home, env-cleaned (no XDG/HOME
/// surprises): returns (exit code, stdout, stderr) — the summaries are
/// stdout's, the progress chatter stderr's, so the lane reads both.
fn rut(home: &Path, args: &[&str]) -> (i32, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_rut"))
        .env("RUT_HOME", home)
        .env_remove("XDG_CACHE_HOME")
        .args(args)
        .output()
        .expect("run the rut binary");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The same binary lane, spawned IN a working directory — `rut
/// install` with no `<dir>` acts on the cwd.
fn rut_in(home: &Path, cwd: &Path, args: &[&str]) -> (i32, String, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_rut"))
        .env("RUT_HOME", home)
        .env_remove("XDG_CACHE_HOME")
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("run the rut binary");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Pack one leaf pkg (`name`, `body`) into source-zip bytes — the
/// served payload.
fn leaf_zip(tag: &str, name: &str, body: &str) -> Vec<u8> {
    let root = scratch(tag);
    let dir = root.join(name);
    write(&dir, "rut.jsonc", &manifest(name, ""));
    write(&dir, "src/index.rut", body);
    let fs = rut_native::Disk::new();
    let depot = rut_native::MemDepot::new();
    rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&rut_native::resolve_cwd(&dir).expect("resolve dir"))
        .expect("pack the leaf")
        .bytes()
        .to_vec()
}

/// The consumer world: `app` with UNPINNED url rows (the manifest
/// grammar carries no pins — the lock is install's output) and a root
/// module using `util`. `deps` is the manifest's raw deps fragment.
fn consumer_world(tag: &str, deps: &str) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let app = root.join("app");
    write(&app, "rut.jsonc", &manifest("app", deps));
    write(
        &app,
        "src/index.rut",
        "import { twice } from \"util\";\n\noffer function main() {\n    let x = twice(21);\n}\n",
    );
    root
}

fn one_dep(url: &str) -> String {
    format!(r#""util": {{"url": "{url}"}}"#)
}

/// The store dir a pinned dep lands in
/// (`<RUT_HOME>/deps/<spec>@<sha[:16]>/`) — the content-drift test
/// must clear it, the fetcher is store-first.
fn store_dir_for(home: &Path, spec: &str, pin: &str) -> PathBuf {
    let pin = pin.to_ascii_lowercase();
    home.join("deps")
        .join(format!("{spec}@{}", &pin[..pin.len().min(16)]))
}

// -- 1 ----------------------------------------------------------------

#[test]
fn install_writes_a_deterministic_lock() {
    let bytes = leaf_zip(
        "det leaf",
        "util",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let mut payloads = BTreeMap::new();
    payloads.insert("util.zip".to_string(), bytes.clone());
    let server = TestServer::serve(payloads);
    let url = server.url("util.zip");
    let root = consumer_world("det consumer", &one_dep(&url));
    let app = root.join("app");
    let lock = app.join("rut.lock");
    let home = root.join("home");

    let (code, out, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "first install must succeed: {err}");
    assert!(lock.is_file(), "install writes rut.lock");
    assert!(
        out.contains("rut.lock written: 1 rows (1 added, 0 changed, 0 dropped)"),
        "{out}"
    );
    let first = std::fs::read_to_string(&lock).unwrap();

    // re-run: the lock is BYTE-IDENTICAL (render_lock's determinism
    // law, through the wire) and the summary says so
    let (code, out, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "re-install must succeed: {err}");
    assert!(
        out.contains("rut.lock unchanged (1 rows, no drift)"),
        "{out}"
    );
    let second = std::fs::read_to_string(&lock).unwrap();
    assert_eq!(first, second, "the lock is byte-deterministic on re-run");

    // and the lock pins the SERVED bytes under the driver's lock law
    let parsed = rut_driver::parse_lock(&first).expect("install's lock parses");
    assert_eq!(parsed.deps().len(), 1, "one row: {:?}", parsed.deps());
    assert_eq!(parsed.deps()[0].pkg, "util");
    assert_eq!(parsed.deps()[0].url, url);
    assert_eq!(
        parsed.deps()[0].sha256,
        rut_driver::EntryMeta::of("util", &url, &bytes).sha256()
    );
}

// -- 2 ----------------------------------------------------------------

/// `rut install` with no `<dir>`: the working directory is the walk
/// root — same lane, same lock, `.` is the only spelling difference.
#[test]
fn install_defaults_to_the_working_directory() {
    let bytes = leaf_zip(
        "cwd leaf",
        "util",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let mut payloads = BTreeMap::new();
    payloads.insert("util.zip".to_string(), bytes);
    let server = TestServer::serve(payloads);
    let url = server.url("util.zip");
    let root = consumer_world("cwd consumer", &one_dep(&url));
    let app = root.join("app");
    let home = root.join("home");

    let (code, out, err) = rut_in(&home, &app, &["install"]);
    assert_eq!(code, 0, "dirless install must succeed: {err}");
    assert!(app.join("rut.lock").is_file(), "the lock lands in the cwd");
    assert!(
        out.contains("rut.lock written: 1 rows (1 added, 0 changed, 0 dropped)"),
        "{out}"
    );

    // --locked rides the same default
    let (code, out, err) = rut_in(&home, &app, &["install", "--locked"]);
    assert_eq!(code, 0, "dirless --locked must verify: {err}");
    assert!(out.contains("verified against rut.lock"), "{out}");
}

#[test]
fn locked_passes_when_fresh() {
    let bytes = leaf_zip(
        "fresh leaf",
        "util",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let mut payloads = BTreeMap::new();
    payloads.insert("util.zip".to_string(), bytes);
    let server = TestServer::serve(payloads);
    let url = server.url("util.zip");
    let root = consumer_world("fresh consumer", &one_dep(&url));
    let app = root.join("app");
    let home = root.join("home");

    let (code, _, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "install first: {err}");
    let (code, out, err) = rut(&home, &["install", app.to_str().unwrap(), "--locked"]);
    assert_eq!(code, 0, "--locked must pass on a fresh lock: {err}");
    assert!(
        out.contains(
            "install: 1 url deps verified against rut.lock — 0 downloaded, 1 cache hits, 0 drift"
        ),
        "the verified summary, strictly: {out}"
    );
}

// -- 3 ----------------------------------------------------------------

#[test]
fn locked_without_a_lock_names_the_fix() {
    let bytes = leaf_zip(
        "nolock leaf",
        "util",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let mut payloads = BTreeMap::new();
    payloads.insert("util.zip".to_string(), bytes);
    let server = TestServer::serve(payloads);
    let url = server.url("util.zip");
    let root = consumer_world("nolock consumer", &one_dep(&url));
    let app = root.join("app");
    let home = root.join("home");

    // no install ran — no rut.lock exists, and --locked never writes one
    let (code, _, err) = rut(&home, &["install", app.to_str().unwrap(), "--locked"]);
    assert_eq!(code, 2, "--locked with no lock refuses: {err}");
    assert!(
        err.contains("no rut.lock"),
        "the refusal names the missing file: {err}"
    );
    assert!(
        err.contains("run `rut install` first"),
        "the refusal names the fix: {err}"
    );
    assert!(!app.join("rut.lock").exists(), "--locked never writes");
}

// -- 4 ----------------------------------------------------------------

#[test]
fn locked_refuses_manifest_set_drift() {
    let util_bytes = leaf_zip(
        "set leaf util",
        "util",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let extra_bytes = leaf_zip(
        "set leaf extra",
        "extra",
        "export function thrice(v: int64) -> int64 {\n    return v * 3;\n}\n",
    );
    let more_bytes = leaf_zip(
        "set leaf more",
        "more",
        "export function quad(v: int64) -> int64 {\n    return v * 4;\n}\n",
    );
    let mut payloads = BTreeMap::new();
    payloads.insert("util.zip".to_string(), util_bytes);
    payloads.insert("extra.zip".to_string(), extra_bytes);
    payloads.insert("more.zip".to_string(), more_bytes);
    let server = TestServer::serve(payloads);
    let util_url = server.url("util.zip");
    let extra_url = server.url("extra.zip");
    let more_url = server.url("more.zip");

    let root = consumer_world(
        "set consumer",
        &format!(
            "{}, \"extra\": {{\"url\": \"{extra_url}\"}}",
            one_dep(&util_url)
        ),
    );
    let app = root.join("app");
    let home = root.join("home");
    // the app uses BOTH deps — the setup install walks the closure and
    // validates its source zips (codegen is the first run's job)
    write(
        &app,
        "src/index.rut",
        "import { twice } from \"util\";\nimport { thrice } from \"extra\";\n\noffer function main() {\n    let x = twice(21) + thrice(3);\n}\n",
    );

    let (code, _, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "install the two-dep world: {err}");
    let lock = std::fs::read_to_string(app.join("rut.lock")).unwrap();

    // ADDED dep: the manifest names a url the lock has no row for —
    // the `+` diff row, exit 2, lock untouched
    write(
        &app,
        "rut.jsonc",
        &manifest(
            "app",
            &format!(
                "{}, \"extra\": {{\"url\": \"{extra_url}\"}}, \"more\": {{\"url\": \"{more_url}\"}}",
                one_dep(&util_url)
            ),
        ),
    );
    let (code, _, err) = rut(&home, &["install", app.to_str().unwrap(), "--locked"]);
    assert_eq!(code, 2, "an added dep is set drift: {err}");
    assert!(err.contains(&format!("+ {more_url}")), "{err}");
    assert!(err.contains("has no rut.lock row"), "{err}");
    assert!(err.contains("rut.lock untouched"), "{err}");
    assert_eq!(
        std::fs::read_to_string(app.join("rut.lock")).unwrap(),
        lock,
        "--locked never writes"
    );

    // REMOVED dep: the manifest drops `util` — the `-` diff row names
    // the url no dep spells anymore
    write(
        &app,
        "rut.jsonc",
        &manifest("app", &format!(r#""extra": {{"url": "{extra_url}"}}"#)),
    );
    let (code, _, err) = rut(&home, &["install", app.to_str().unwrap(), "--locked"]);
    assert_eq!(code, 2, "a removed dep is set drift: {err}");
    assert!(err.contains(&format!("- {util_url}")), "{err}");
    assert!(err.contains("no dep names this url anymore"), "{err}");
    assert_eq!(
        std::fs::read_to_string(app.join("rut.lock")).unwrap(),
        lock,
        "--locked never writes"
    );
}

// -- 5 ----------------------------------------------------------------

#[test]
fn locked_refuses_content_drift_and_never_touches_the_lock() {
    let bytes = leaf_zip(
        "drift leaf a",
        "util",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let mut payloads = BTreeMap::new();
    payloads.insert("util.zip".to_string(), bytes.clone());
    let server = TestServer::serve(payloads);
    let url = server.url("util.zip");
    let root = consumer_world("drift consumer", &one_dep(&url));
    let app = root.join("app");
    let home = root.join("home");

    let (code, _, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "install first: {err}");
    let lock = std::fs::read_to_string(app.join("rut.lock")).unwrap();
    // the lock holds the pin install computed from the FIRST bytes
    let stale_pin = rut_driver::parse_lock(&lock).unwrap().deps()[0]
        .sha256
        .clone();
    assert_eq!(
        stale_pin,
        rut_driver::EntryMeta::of("util", &url, &bytes).sha256()
    );

    // the CDN re-serves different bytes: swap the payload AND clear the
    // store dir (the fetcher is store-first — a warm entry would
    // never see the new bytes)
    let fresh = leaf_zip(
        "drift leaf b",
        "util",
        "export function twice(v: int64) -> int64 {\n    return v * 3;\n}\n",
    );
    let fresh_pin = rut_driver::EntryMeta::of("util", &url, &fresh)
        .sha256()
        .to_string();
    assert_ne!(stale_pin, fresh_pin);
    server.re_serve("util.zip", fresh);
    let entry = store_dir_for(&home, "util", &stale_pin);
    assert!(entry.is_dir(), "the install warmed the store");
    std::fs::remove_dir_all(&entry).unwrap();

    let (code, _, err) = rut(&home, &["install", app.to_str().unwrap(), "--locked"]);
    assert_eq!(code, 2, "content drift refuses: {err}");
    // the `~` row names the url and BOTH hashes: the lock's pin, then
    // what the re-served bytes hash to
    assert!(err.contains(&format!("~ {url}")), "{err}");
    assert!(
        err.contains(&format!("pins {stale_pin}")),
        "the lock's pin: {err}"
    );
    assert!(
        err.contains(&format!("the fetched bytes hash to {fresh_pin}")),
        "the served bytes' hash: {err}"
    );
    assert!(err.contains("rut.lock untouched"), "{err}");
    // and the lock file on disk is byte-for-byte what install wrote
    assert_eq!(
        std::fs::read_to_string(app.join("rut.lock")).unwrap(),
        lock,
        "--locked never rewrites, never evicts"
    );
    // verify-then-publish atomicity: the drifted bytes entered the
    // store NOWHERE — no dir at the fresh address, no tmp siblings
    assert!(
        !store_dir_for(&home, "util", &fresh_pin).exists(),
        "drifted bytes publish nothing"
    );
    let deps = home.join("deps");
    let leftovers: Vec<String> = match std::fs::read_dir(&deps) {
        Ok(rd) => rd
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with('.'))
            .collect(),
        Err(_) => Vec::new(),
    };
    assert!(
        leftovers.is_empty(),
        "no tmp siblings survive: {leftovers:?}"
    );
}

// -- 6 ----------------------------------------------------------------

#[test]
fn install_refuses_a_non_directory_input() {
    // a package is a directory carrying its manifest — a loose file
    // (a source zip included) is not install's input
    let root = scratch("refuse");
    let zip = root.join("x.zip");
    std::fs::write(&zip, b"not really a source zip").unwrap();
    let (code, _, err) = rut(&root.join("home"), &["install", zip.to_str().unwrap()]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("not a module directory"), "{err}");
}

// -- 7 ----------------------------------------------------------------

#[test]
fn progress_on_stderr_summaries_on_stdout() {
    let bytes = leaf_zip(
        "chatter leaf",
        "util",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let total = bytes.len();
    let mut payloads = BTreeMap::new();
    payloads.insert("util.zip".to_string(), bytes);
    let server = TestServer::serve(payloads);
    let url = server.url("util.zip");
    let root = consumer_world("chatter consumer", &one_dep(&url));
    let app = root.join("app");
    let home = root.join("home");

    // cold cache: the downloading chatter rides STDERR; the summaries
    // ride STDOUT (asserted strictly — the stdout lane is the stable one)
    let (code, out, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    assert!(
        err.contains(&format!("install: util — downloading {url}")),
        "{err}"
    );
    assert!(err.contains("install: util — downloaded ("), "{err}");
    assert!(
        out.contains(&format!(
            "install: 1 url deps resolved — 1 downloaded, 0 cache hits ({total} bytes total)"
        )),
        "the resolved summary, strictly: {out}"
    );
    assert!(
        out.contains("rut.lock written: 1 rows (1 added, 0 changed, 0 dropped)"),
        "the written summary, strictly: {out}"
    );

    // warm cache: one cache-hit line, no fake re-download flash, and
    // the unchanged lock is never rewritten
    let (code, out, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("install: util — cache hit ("), "{err}");
    assert!(
        !err.contains("downloading"),
        "a hit never touches the wire: {err}"
    );
    assert!(
        out.contains(&format!(
            "install: 1 url deps resolved — 0 downloaded, 1 cache hits ({total} bytes total)"
        )),
        "{out}"
    );
    assert!(
        out.contains("rut.lock unchanged (1 rows, no drift)"),
        "{out}"
    );
}

// -- 8 ----------------------------------------------------------------

#[test]
fn locked_warms_a_cold_store_for_the_offline_run() {
    // the CI warm lane `--locked` owns: a cold store entry is
    // DOWNLOADed (verified against the lock, published) while the
    // lock itself is never written — then the offline run hits only
    // the store
    let bytes = leaf_zip(
        "warm leaf",
        "util",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let mut payloads = BTreeMap::new();
    payloads.insert("util.zip".to_string(), bytes);
    let server = TestServer::serve(payloads);
    let url = server.url("util.zip");
    let root = consumer_world("warm consumer", &one_dep(&url));
    let app = root.join("app");
    let home = root.join("home");

    let (code, _, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "install first: {err}");
    let lock = std::fs::read_to_string(app.join("rut.lock")).unwrap();
    let pin = rut_driver::parse_lock(&lock).unwrap().deps()[0]
        .sha256
        .clone();

    // the cold store: the entry vanishes (the CI machine's first
    // `--locked`), and the verify pass re-downloads it
    std::fs::remove_dir_all(store_dir_for(&home, "util", &pin)).unwrap();
    let (code, out, err) = rut(&home, &["install", app.to_str().unwrap(), "--locked"]);
    assert_eq!(code, 0, "--locked warms a cold store: {err}");
    assert!(
        out.contains(
            "install: 1 url deps verified against rut.lock — 1 downloaded, 0 cache hits, 0 drift"
        ),
        "the warm summary, strictly: {out}"
    );
    assert!(
        store_dir_for(&home, "util", &pin)
            .join("artifact.zip")
            .is_file(),
        "the download published into the store"
    );
    assert_eq!(
        std::fs::read_to_string(app.join("rut.lock")).unwrap(),
        lock,
        "warming never writes the lock"
    );

    // the offline run — the server never serves a byte
    server.set_up(false);
    let (code, _, err) = rut(&home, &["run", app.to_str().unwrap()]);
    assert_eq!(code, 0, "the warmed store answers offline: {err}");
}

// -- 9 ----------------------------------------------------------------

#[test]
fn a_store_entry_that_no_longer_vouches_refuses_and_locked_install_heals() {
    // the healing loop around the downloading lane: a store entry whose
    // meta no longer vouches its pin is a MISS at the run's
    // install-first gate (one aggregated refusal naming the fix), and
    // `install --locked` re-downloads the entry (the heal), after which
    // the offline run passes
    let bytes = leaf_zip(
        "poison leaf",
        "util",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let mut payloads = BTreeMap::new();
    payloads.insert("util.zip".to_string(), bytes);
    let server = TestServer::serve(payloads);
    let url = server.url("util.zip");
    let root = consumer_world("poison consumer", &one_dep(&url));
    let app = root.join("app");
    let home = root.join("home");

    let (code, _, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "install first: {err}");
    let lock = std::fs::read_to_string(app.join("rut.lock")).unwrap();
    let pin = rut_driver::parse_lock(&lock).unwrap().deps()[0]
        .sha256
        .clone();
    let entry = store_dir_for(&home, "util", &pin);

    // the offline run answers from the warm store
    server.set_up(false);
    let (code, _, err) = rut(&home, &["run", app.to_str().unwrap()]);
    assert_eq!(code, 0, "the warm store answers offline: {err}");

    // the meta is the VOUCH: a corrupt one vouches nothing, so the
    // entry is a store miss — the run's install-first gate refuses
    let meta = entry.join("meta.json");
    assert!(meta.is_file(), "the store meta must exist");
    std::fs::write(&meta, b"not json at all").unwrap();
    let (code, _, err) = rut(&home, &["run", app.to_str().unwrap()]);
    assert_eq!(code, 2, "the gutted entry refuses at the gate: {err}");
    assert!(err.contains("not in the global dep store"), "{err}");
    assert!(err.contains("run `rut install` first"), "{err}");

    // healed: serve again — `install --locked` re-downloads (run
    // never does), and the run passes with the server silent
    server.set_up(true);
    let (code, out, err) = rut(&home, &["install", app.to_str().unwrap(), "--locked"]);
    assert_eq!(code, 0, "--locked heals the store: {err}");
    assert!(
        out.contains(
            "install: 1 url deps verified against rut.lock — 1 downloaded, 0 cache hits, 0 drift"
        ),
        "the heal is a download, strictly: {out}"
    );
    assert!(
        rut_driver::EntryMeta::parse(&std::fs::read_to_string(&meta).unwrap()).is_ok(),
        "the meta is whole again"
    );
    server.set_up(false);
    let (code, _, err) = rut(&home, &["run", app.to_str().unwrap()]);
    assert_eq!(code, 0, "the healed store answers offline: {err}");
}

#[test]
fn install_refuses_an_old_lock_version_without_rewriting_it() {
    // the only lock format is version 2: an older version is refused,
    // never migrated — the lock bytes stay untouched and install exits
    let root = scratch("old-lock");
    let app = root.join("app");
    write(&app, "rut.jsonc", r#"{"name": "app"}"#);
    write(&app, "src/index.rut", "offer function main() -> nil {\n}\n");
    let lock_text = "{\"format\": \"rutlock\", \"format_version\": 1, \"deps\": []}\n";
    write(&app, "rut.lock", lock_text);
    let home = root.join("home");

    let (code, out, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 2, "an old lock version is refused: {err}");
    assert!(
        err.contains("format_version: expected 2, found 1"),
        "the refusal names the version: {err}"
    );
    assert_eq!(
        std::fs::read_to_string(app.join("rut.lock")).unwrap(),
        lock_text,
        "install never rewrites an old lock"
    );
    assert!(!out.contains("rut.lock written"), "{out}");
}

// -- 10 ---------------------------------------------------------------

#[test]
fn install_accepts_a_package_that_fails_codegen_and_the_run_reports_it() {
    // the deliberate relaxation: install validates the manifest, the
    // closure walk, the pin door, and the source-zip grammar — codegen
    // is the first run's job, so a package that parses and mounts but
    // fails compilation installs, and `rut run` reports the diagnostic
    let root = scratch("codegen");
    let app = root.join("app");
    write(&app, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &app,
        "src/index.rut",
        "offer function main() {\n    let n: Bogus = 10;\n}\n",
    );
    let home = root.join("home");

    let (code, _out, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(
        code, 0,
        "install no longer refuses a compile-broken package: {err}"
    );
    assert!(
        app.join("rut.lock").is_file(),
        "the (empty) pin ledger still lands"
    );

    let (code, _out, err) = rut(&home, &["run", app.to_str().unwrap()]);
    assert_eq!(code, 1, "the first run reports the diagnostic: {err}");
    assert!(
        err.contains("unknown type `Bogus`"),
        "the codegen diagnostic rides the run: {err}"
    );
}

// -- 11: the one lock law ---------------------------------------------

#[test]
fn locked_unpinned_direct_url_is_plus_drift_without_fetching() {
    let bytes = leaf_zip(
        "unpinned locked leaf",
        "util",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let mut payloads = BTreeMap::new();
    payloads.insert("util.zip".to_string(), bytes);
    let server = TestServer::serve(payloads);
    let url = server.url("util.zip");
    let root = consumer_world("unpinned locked", &one_dep(&url));
    let app = root.join("app");
    let home = root.join("home");
    // a present lock with no row for the manifest's direct-url dep
    let empty_lock = rut_driver::render_lock(&rut_driver::LockFile::from_rows(Vec::new()));
    write(&app, "rut.lock", &empty_lock);
    server.set_up(false);

    let (code, _out, err) = rut(&home, &["install", app.to_str().unwrap(), "--locked"]);
    assert_eq!(code, 2, "--locked unpinned is drift: {err}");
    assert!(err.contains(&format!("+ {url}")), "{err}");
    assert!(err.contains("has no rut.lock row"), "{err}");
    assert!(err.contains("rut.lock untouched"), "{err}");
    assert!(!err.contains("downloading"), "no fetch on unpinned: {err}");
    assert_eq!(
        std::fs::read_to_string(app.join("rut.lock")).unwrap(),
        empty_lock,
        "--locked never writes"
    );
}

#[test]
fn empty_lock_is_unchanged_on_repeat_and_not_rewritten() {
    let root = scratch("empty-lock-unchanged");
    let app = root.join("app");
    write(&app, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &app,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    let home = root.join("home");
    let lock = app.join("rut.lock");

    let (code, out, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    assert!(
        out.contains("rut.lock written: 0 rows (0 added, 0 changed, 0 dropped)"),
        "{out}"
    );
    let first = std::fs::read(&lock).unwrap();
    #[cfg(unix)]
    let (ino_first, mtime_first) = {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(&lock).unwrap();
        (m.ino(), (m.mtime(), m.mtime_nsec()))
    };
    std::thread::sleep(std::time::Duration::from_millis(30));

    let (code, out, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    assert!(
        out.contains("rut.lock unchanged (0 rows, no drift)"),
        "{out}"
    );
    assert_eq!(std::fs::read(&lock).unwrap(), first, "bytes unchanged");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(&lock).unwrap();
        assert_eq!(m.ino(), ino_first, "inode unchanged — no rewrite");
        assert_eq!((m.mtime(), m.mtime_nsec()), mtime_first, "mtime unchanged");
    }
}

#[test]
fn a_present_unreadable_or_non_file_lock_is_loud_even_with_no_deps() {
    let root = scratch("bad-lock-empty");
    let app = root.join("app");
    write(&app, "rut.jsonc", r#"{"name": "app"}"#);
    write(
        &app,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    let home = root.join("home");
    let lock = app.join("rut.lock");

    // a directory lock is not "no lock"
    std::fs::create_dir(&lock).unwrap();
    for args in [
        vec!["install", app.to_str().unwrap()],
        vec!["install", app.to_str().unwrap(), "--locked"],
    ] {
        let (code, _out, err) = rut(&home, &args);
        assert_eq!(code, 2, "{args:?}: {err}");
        assert!(err.contains("install: cannot read "), "{err}");
        assert!(err.contains("rut.lock"), "{err}");
        assert!(
            err.contains("Is a directory") || err.contains("directory"),
            "{err}"
        );
        assert!(!err.contains("nothing to verify"), "{err}");
    }
    std::fs::remove_dir(&lock).unwrap();

    // a dangling lock symlink is present-but-unreadable, not absent
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(app.join("missing.lock"), &lock).unwrap();
        for args in [
            vec!["install", app.to_str().unwrap()],
            vec!["install", app.to_str().unwrap(), "--locked"],
        ] {
            let (code, _out, err) = rut(&home, &args);
            assert_eq!(code, 2, "{args:?}: {err}");
            assert!(err.contains("install: cannot read "), "{err}");
            assert!(err.contains("rut.lock"), "{err}");
        }
        std::fs::remove_file(&lock).unwrap();
    }

    // an unreadable lock file is loud too
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(&lock, "{}").unwrap();
        std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o000)).unwrap();
        for args in [
            vec!["install", app.to_str().unwrap()],
            vec!["install", app.to_str().unwrap(), "--locked"],
        ] {
            let (code, _out, err) = rut(&home, &args);
            assert_eq!(code, 2, "{args:?}: {err}");
            assert!(err.contains("install: cannot read "), "{err}");
            assert!(err.contains("Permission denied"), "{err}");
        }
        std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::remove_file(&lock).unwrap();
    }
}

#[test]
fn lock_pkg_mismatch_refuses_in_run_and_locked_install_with_both_names() {
    let bytes = leaf_zip(
        "pkg mismatch leaf",
        "util",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let mut payloads = BTreeMap::new();
    payloads.insert("util.zip".to_string(), bytes);
    let server = TestServer::serve(payloads);
    let url = server.url("util.zip");
    let root = consumer_world("pkg mismatch", &one_dep(&url));
    let app = root.join("app");
    let home = root.join("home");
    let (code, _out, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "install first: {err}");
    let lock_path = app.join("rut.lock");
    let mut lock = rut_driver::parse_lock(&std::fs::read_to_string(&lock_path).unwrap()).unwrap();
    let mut rows = lock.deps().to_vec();
    rows[0].pkg = "evil".to_string();
    lock = rut_driver::LockFile::from_rows(rows);
    let bad_lock = rut_driver::render_lock(&lock);
    std::fs::write(&lock_path, &bad_lock).unwrap();

    let (code, _out, err) = rut(&home, &["run", app.to_str().unwrap()]);
    assert_eq!(code, 2, "run refuses the lock identity mismatch: {err}");
    assert!(err.contains("run: "), "{err}");
    assert!(err.contains(&url), "{err}");
    assert!(err.contains("evil"), "{err}");
    assert!(err.contains("util"), "{err}");
    assert!(err.contains("names package"), "{err}");

    server.set_up(false);
    let (code, _out, err) = rut(&home, &["install", app.to_str().unwrap(), "--locked"]);
    assert_eq!(
        code, 2,
        "--locked refuses the lock identity mismatch: {err}"
    );
    assert!(err.contains("rut.lock untouched"), "{err}");
    assert!(err.contains(&url), "{err}");
    assert!(err.contains("evil"), "{err}");
    assert!(err.contains("util"), "{err}");
    assert!(
        !err.contains("downloading"),
        "mismatch never fetches: {err}"
    );
    assert_eq!(std::fs::read_to_string(&lock_path).unwrap(), bad_lock);
}

#[test]
fn two_dep_keys_naming_one_url_refuse_in_install_and_run() {
    let root = scratch("two-names-one-url");
    let app = root.join("app");
    let url = "http://127.0.0.1:9/shared.zip";
    write(
        &app,
        "rut.jsonc",
        &format!(
            r#"{{"name": "app", "deps": {{"one": {{"url": "{url}"}}, "two": {{"url": "{url}"}}}}}}"#
        ),
    );
    write(
        &app,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    let home = root.join("home");

    let (code, _out, err) = rut(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 2, "install refuses two names one url: {err}");
    assert!(err.contains("one url has one package name"), "{err}");
    assert!(err.contains("`one`") && err.contains("`two`"), "{err}");
    assert!(err.contains(url), "{err}");

    let (code, _out, err) = rut(&home, &["run", app.to_str().unwrap()]);
    assert_eq!(code, 2, "run refuses two names one url: {err}");
    assert!(err.starts_with("run: "), "{err}");
    assert!(err.contains("one url has one package name"), "{err}");
}
