//! The cache-first `rut run <dir>`: ONE execution lane — the driven
//! artifact is always the packed archive (the miss packs fresh and
//! runs those exact bytes, the hit mounts the cached bundle) — so a
//! run may emit its archive into `$RUT_HOME/run/` keyed by the
//! closure's content, and every later run of the SAME closure mounts
//! the cached bundle. The debug door (`--no-cache`, alias `--repack`)
//! forces the miss path; the entry still refreshes. A corrupt entry
//! self-heals: the hit falls through to the miss and rewrites it.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-runcache-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn rut() -> &'static str {
    env!("CARGO_BIN_EXE_rut")
}

/// `rut run <args>` with a fresh scratch rut home — the run cache and
/// the dep store both live under it; nothing ever touches `~/.rut`.
fn rut_run(home: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(rut())
        .env("RUT_HOME", home)
        .args(args)
        .output()
        .expect("run the rut binary");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The smallest runnable world: one manifest, one source, no deps.
fn hello_world(tag: &str) -> rut_testkit::Scratch {
    let root = scratch(tag);
    let dir = root.join("hello");
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(&dir, "src/mod.rut", "entry fn main() -> nil { return; }\n");
    root
}

fn cache_entries(home: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(home.join("run"))
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default();
    out.sort();
    out
}

/// The store dir a pinned dep lands in
/// (`<RUT_HOME>/deps/<spec>@<sha[:16]>/`) — the pin IS the address.
fn store_dir_for(home: &Path, spec: &str, url: &str, pin: &str) -> PathBuf {
    let pin = pin.to_ascii_lowercase();
    let dir = format!("{spec}@{}", &pin[..pin.len().min(16)]);
    // a COMPILED artifact's address carries the module-binary wire
    // VERSION — served only to the toolchain that wrote it
    let dir = if rut_native::cache_ext(url).trim_start_matches('.') == "rutbundle" {
        format!("{dir}.v{}", rut_core::binary::VERSION)
    } else {
        dir
    };
    home.join("deps").join(dir)
}

#[test]
fn run_dir_writes_the_cache_and_the_second_run_hits_it() {
    let root = hello_world("hit");
    let dir = root.join("hello");
    let home = root.join("home");

    // miss: the reference compile runs and emits the archive
    let (code, err) = rut_run(&home, &["run", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "first run: {err}");
    let entries = cache_entries(&home);
    assert_eq!(entries.len(), 1, "one cache entry after the miss");
    assert!(entries[0].extension().is_some_and(|e| e == "rutbundle"));
    // the entry lives under $RUT_HOME/run — the shared run cache
    assert_eq!(
        entries[0]
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str()),
        Some("run")
    );

    // hit: the same closure mounts the cached archive — the entry is
    // untouched (a miss would rewrite it through the pack lane)
    let before = std::fs::read(&entries[0]).unwrap();
    let stamp = std::fs::metadata(&entries[0]).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let (code, err) = rut_run(&home, &["run", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "second run: {err}");
    assert_eq!(
        std::fs::metadata(&entries[0]).unwrap().modified().unwrap(),
        stamp,
        "a hit never rewrites the entry"
    );
    assert_eq!(std::fs::read(&entries[0]).unwrap(), before);
}

#[test]
fn an_edited_closure_keys_a_fresh_entry() {
    let root = hello_world("keyed");
    let dir = root.join("hello");
    let home = root.join("home");

    let (code, err) = rut_run(&home, &["run", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "first run: {err}");
    assert_eq!(cache_entries(&home).len(), 1);

    // the source is part of the key: the edit lands a SECOND entry and
    // the run still succeeds (the new closure compiles fresh)
    write(
        &dir,
        "src/mod.rut",
        "entry fn main() -> nil {\n    let n = 6 * 7;\n    return;\n}\n",
    );
    let (code, err) = rut_run(&home, &["run", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "edited run: {err}");
    assert_eq!(cache_entries(&home).len(), 2, "one entry per closure");
}

#[test]
fn no_cache_forces_the_miss_but_refreshes_the_entry() {
    let root = hello_world("nocache");
    let dir = root.join("hello");
    let home = root.join("home");

    let (code, err) = rut_run(&home, &["run", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "first run: {err}");
    let entry = cache_entries(&home).remove(0);

    // corrupt the entry: a plain run self-heals — the hit falls
    // through to the miss and the fresh archive rewrites the entry
    std::fs::write(&entry, b"garbage").unwrap();
    let (code, err) = rut_run(&home, &["run", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "the corrupt entry never fails a run: {err}");
    assert_ne!(
        std::fs::read(&entry).unwrap(),
        b"garbage",
        "the entry rewrote"
    );

    // --no-cache: the miss path runs even on a valid entry, and the
    // entry STILL refreshes (one rule: the entry mirrors what the
    // reference engine just produced)
    let stamp = std::fs::metadata(&entry).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let (code, err) = rut_run(&home, &["run", dir.to_str().unwrap(), "--no-cache"]);
    assert_eq!(code, 0, "--no-cache run: {err}");
    assert!(
        std::fs::metadata(&entry).unwrap().modified().unwrap() != stamp,
        "--no-cache rewrites the entry"
    );
    // the visible alias spells the same door
    let (code, err) = rut_run(&home, &["run", dir.to_str().unwrap(), "--repack"]);
    assert_eq!(code, 0, "--repack run: {err}");
}

#[test]
fn a_stale_version_entry_repacks_instead_of_failing() {
    let root = hello_world("stalever");
    let dir = root.join("hello");
    let home = root.join("home");

    let (code, err) = rut_run(&home, &["run", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "first run: {err}");
    let entry = cache_entries(&home).remove(0);

    // age the entry to the PREVIOUS wire: the archive's `mod.rutc`
    // begins MAGIC (4 bytes) then the version as a little-endian u32.
    // The PARSE refuses this entry — the VERSION gate inside
    // `Bundle::parse`, routed by the hit lane's parse arm (the
    // walk-refused pin below is the other gate's pin)
    let bytes = std::fs::read(&entry).unwrap();
    let mut entries = rut_driver::bundle::parse_bundle(&bytes).unwrap();
    for (name, body) in entries.iter_mut() {
        if name == "mod.rutc" {
            // MAGIC (4 bytes) then the version u32
            let old = rut_core::binary::VERSION - 1;
            body[4..8].copy_from_slice(&old.to_le_bytes());
        }
    }
    std::fs::write(&entry, rut_driver::bundle::write_bundle(&entries).unwrap()).unwrap();
    let aged = std::fs::read(&entry).unwrap();

    // the stale entry is a miss, never a failed run: the hit falls
    // through to the miss path and the fresh archive rewrites the entry
    let (code, err) = rut_run(&home, &["run", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "the stale entry never fails a run: {err}");
    assert_ne!(
        std::fs::read(&entry).unwrap(),
        aged,
        "the stale entry repacked"
    );
}

#[test]
fn a_walk_refused_entry_repacks_instead_of_failing() {
    let root = hello_world("walkrefused");
    let dir = root.join("hello");
    let home = root.join("home");

    let (code, err) = rut_run(&home, &["run", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "first run: {err}");
    let entry = cache_entries(&home).remove(0);

    // doctored so the WALK refuses it (the stale-version pin's gate is
    // the parse): every ledger row's scope number moves to 5000 — the
    // row's shape still parses (`5000` is a u16, the identity is
    // untouched), the numbering fit does not (every row must fit above
    // the program's own; the space ends at 4095)
    let bytes = std::fs::read(&entry).unwrap();
    let mut entries = rut_driver::bundle::parse_bundle(&bytes).unwrap();
    for (name, body) in entries.iter_mut() {
        if name == "rut.scopes" {
            let mut out = String::new();
            for line in std::str::from_utf8(body).unwrap().lines() {
                match line.split_once(" = ") {
                    Some((num, rest))
                        if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) =>
                    {
                        out.push_str(&format!("5000 = {rest}\n"));
                    }
                    _ => {
                        out.push_str(line);
                        out.push('\n');
                    }
                }
            }
            *body = out.into_bytes();
        }
    }
    let doctored = rut_driver::bundle::write_bundle(&entries).unwrap();
    std::fs::write(&entry, &doctored).unwrap();

    // the walk refusal is a miss, never a failed run: the hit notes the
    // re-pack on stderr, falls through to the miss path, and the fresh
    // archive rewrites the entry
    let (code, err) = rut_run(&home, &["run", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "the walk-refused entry never fails a run: {err}");
    assert!(
        err.contains("; re-packing"),
        "the hit notes the re-pack: {err}"
    );
    assert_ne!(
        std::fs::read(&entry).unwrap(),
        doctored,
        "the walk-refused entry repacked"
    );
}

#[test]
fn a_dir_with_a_path_dep_caches_one_closed_entry() {
    let root = scratch("dep");
    let hello = root.join("hello");
    write(
        &hello,
        "rut.jsonc",
        r#"{"name": "hello", "deps": {"calc": {"path": "../calc"}}}"#,
    );
    write(
        &hello,
        "src/mod.rut",
        "use calc::{ seven };\nentry fn main() -> nil {\n    let n = seven();\n    return;\n}\n",
    );
    let calc = root.join("calc");
    write(&calc, "rut.jsonc", r#"{"name": "calc"}"#);
    write(
        &calc,
        "src/mod.rut",
        "pub fn seven() -> i64 { return 7; }\n",
    );
    let home = root.join("home");

    let (code, err) = rut_run(&home, &["run", hello.to_str().unwrap()]);
    assert_eq!(code, 0, "first run: {err}");
    // the whole closure packs into ONE closed entry, and the second
    // run mounts it (untouched — a miss would rewrite it)
    let entries = cache_entries(&home);
    assert_eq!(entries.len(), 1, "the whole closure packs into ONE entry");
    let stamp = std::fs::metadata(&entries[0]).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let (code, err) = rut_run(&home, &["run", hello.to_str().unwrap()]);
    assert_eq!(code, 0, "second run: {err}");
    assert_eq!(
        std::fs::metadata(&entries[0]).unwrap().modified().unwrap(),
        stamp,
        "a hit never rewrites the entry"
    );
}

#[test]
fn the_run_help_names_the_cache_law_and_the_debug_door() {
    let out = Command::new(rut())
        .args(["run", "--help"])
        .output()
        .expect("rut run --help");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("--no-cache"), "{text}");
    assert!(text.contains("--repack"), "{text}");
    assert!(text.contains("cache"), "{text}");
    // glossary vocabulary: a packed archive, not house words
    assert!(
        text.contains("archive") || text.contains(".rutbundle"),
        "{text}"
    );
}

// ── the generic-dep closure: the instantiation rides the archive ─────
//
// A cross-package generic instantiation packs into the root's binary
// as a BODYLESS mirror stub keyed by its ledger row; the owner group
// serves the body at load (the mirror-seed law). The miss and the hit
// must behave identically — run 1 replays the very bytes run 2 will.

/// A generic dep world: `gen` owns a generic class, `app` instantiates
/// it across the package line. The manifests ride multi-line — the
/// source-zip rewrite drops wire rows line-wise.
fn generic_dep_world(tag: &str, gen_manifest: &str) -> (PathBuf, rut_testkit::Scratch) {
    let root = scratch(tag);
    let gen = root.join("gen");
    write(&gen, "rut.jsonc", gen_manifest);
    write(
        &gen,
        "src/mod.rut",
        r#"pub class Box<T> {
    v: T,
}

impl<T> Box<T> {
    [constructor] pub fn new(v: T) -> Self {
        return Self { v };
    }

    pub fn get(self) -> T {
        return self.v;
    }
}
"#,
    );
    let app = root.join("app");
    write(&app, "rut.jsonc", &gen_app_manifest("../gen", None));
    write(
        &app,
        "src/mod.rut",
        r#"use gen::Box;

entry fn main() -> nil {
    let b: Box<i64> = Box::new(42);
    let n = b.get();
    return;
}
"#,
    );
    (app, root)
}

fn gen_app_manifest(dep: &str, url: Option<&str>) -> String {
    let row = match url {
        Some(u) => format!(r#"{{ "url": "{u}" }}"#),
        None => format!(r#"{{ "path": "{dep}" }}"#),
    };
    format!(
        r#"{{
  "name": "app",
  "deps": {{
    "gen": {row}
  }}
}}"#
    )
}

fn assert_miss_then_hit(home: &Path, app: &Path) {
    // miss: the fresh archive IS the run — the mirror stub materializes
    // at load and the program exits clean
    let (code, err) = rut_run(home, &["run", app.to_str().unwrap()]);
    assert_eq!(code, 0, "first run: {err}");
    let bundles: Vec<PathBuf> = cache_entries(home)
        .into_iter()
        .filter(|e| e.extension().is_some_and(|e| e == "rutbundle"))
        .collect();
    assert_eq!(bundles.len(), 1, "one run-cache entry after the miss");

    // hit: the cached archive replays through the same lane — the
    // second run must behave exactly like the first, the entry untouched
    let before = std::fs::read(&bundles[0]).unwrap();
    let (code, err) = rut_run(home, &["run", app.to_str().unwrap()]);
    assert_eq!(code, 0, "second run: {err}");
    assert_eq!(
        std::fs::read(&bundles[0]).unwrap(),
        before,
        "a hit never rewrites the entry"
    );
}

#[test]
fn a_generic_path_dep_runs_identically_on_the_miss_and_the_hit() {
    let (app, root) = generic_dep_world(
        "generic-path",
        r#"{
  "name": "gen"
}"#,
    );
    let home = root.join("home");
    assert_miss_then_hit(&home, &app);
}

#[test]
fn a_generic_url_dep_runs_identically_on_the_miss_and_the_hit() {
    let (app, root) = generic_dep_world(
        "generic-url",
        r#"{
  "name": "gen"
}"#,
    );
    let home = root.join("home");
    // the dep rides the url lane as a SOURCE ZIP (std's lane since v14),
    // whose group mounts as source at load
    let zip = {
        let fs = rut_native::Disk::new();
        let depot = rut_native::MemDepot::new();
        rut_driver::Packer::builder(&fs, &depot)
            .build()
            .pack(&root.join("gen").to_string_lossy())
            .expect("pack gen source zip")
            .bytes()
            .to_vec()
    };
    let port = serve(zip.clone());
    let url = format!("http://127.0.0.1:{port}/gen.zip");
    let pin = rut_driver::EntryMeta::of("gen", &url, &zip)
        .sha256()
        .to_string();
    write(&app, "rut.jsonc", &gen_app_manifest("", Some(&url)));
    write(
        &app,
        "rut.lock",
        &rut_driver::render_lock(&rut_driver::LockFile::from_rows(vec![
            rut_driver::LockRow {
                pkg: "gen".into(),
                url: url.clone(),
                sha256: pin.clone(),
            },
        ])),
    );

    // install first: run never downloads — the store warms instead
    let (code, err) = rut_run(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "install: {err}");

    let artifact = store_dir_for(&home, "gen", &url, &pin).join("artifact.zip");
    assert!(artifact.is_file(), "the url dep's store artifact lands");
    assert_miss_then_hit(&home, &app);
    assert_eq!(
        std::fs::read(&artifact).unwrap(),
        zip,
        "a hit never rewrites the store artifact"
    );
}

// ── the url-dep closure: the key rides the RESOLVED bytes ─────────────
//
// A url dep's cache entry is part of the run key, so the entry written
// after a run must key the POST-fetch state — a key hashed while a url
// row is still `<uncached>` is dead by construction (the fetch lands
// during the run and moves the key), and none is ever written beside
// the resolved one.

/// One-shot HTTP server on 127.0.0.1:0 serving ONE fixed payload at
/// any path (the install_lane harness, trimmed to the serving half). The
/// listener rides the detached accept loop — it lives as long as the
/// test process.
fn serve(payload: Vec<u8>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind localhost");
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&payload);
            let _ = stream.flush();
        }
    });
    port
}

#[test]
fn a_url_dep_closure_writes_only_the_resolved_key_and_the_second_run_hits_it() {
    let util_root = scratch("url-leaf");
    let util = util_root.join("util");
    write(&util, "rut.jsonc", r#"{"name": "util"}"#);
    write(
        &util,
        "src/mod.rut",
        "pub fn twice(v: i64) -> i64 {\n    return v * 2;\n}\n",
    );
    let bytes = {
        let fs = rut_native::Disk::new();
        let depot = rut_native::MemDepot::new();
        rut_driver::Packer::builder(&fs, &depot)
            .mode(rut_driver::PackMode::Bin)
            .build()
            .pack(&util.to_string_lossy())
            .expect("pack util")
            .bytes()
            .to_vec()
    };
    let port = serve(bytes.clone());
    let url = format!("http://127.0.0.1:{port}/util.rutbundle");
    let pin = rut_driver::EntryMeta::of("util", &url, &bytes)
        .sha256()
        .to_string();

    let root = scratch("url-dep");
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(r#"{{"name": "app", "deps": {{"util": {{"url": "{url}"}}}}}}"#),
    );
    // the pin ledger: the manifest row is unpinned — the lock pins it
    write(
        &app,
        "rut.lock",
        &rut_driver::render_lock(&rut_driver::LockFile::from_rows(vec![
            rut_driver::LockRow {
                pkg: "util".into(),
                url: url.clone(),
                sha256: pin.clone(),
            },
        ])),
    );
    write(
        &app,
        "src/mod.rut",
        "use util::{twice};\nentry fn main() {\n    let x = twice(21);\n    return;\n}\n",
    );

    // install first: run never downloads — the install warms the
    // store (and leaves the identical lock as-is)
    let home = root.join("home");
    let (code, err) = rut_run(&home, &["install", app.to_str().unwrap()]);
    assert_eq!(code, 0, "install: {err}");

    // run 1 (warm): the store holds the dep artifact, the run cache
    // exactly ONE entry keyed on the resolved bytes. No dead
    // `<uncached>` entry beside it.
    let (code, err) = rut_run(&home, &["run", app.to_str().unwrap()]);
    assert_eq!(code, 0, "first run: {err}");
    let artifact = store_dir_for(&home, "util", &url, &pin).join("artifact.rutbundle");
    assert!(artifact.is_file(), "the url dep's store artifact lands");
    assert_eq!(
        cache_entries(&home).len(),
        1,
        "one run-cache entry, keyed on the resolved bytes — no dead pre-fetch entry"
    );
    let run_entry = cache_entries(&home).remove(0);

    // run 2: the same closure keys the same resolved bytes — the hit
    // mounts the cached archive and neither entry is rewritten (a miss
    // would rewrite through the pack lane)
    let stamp = std::fs::metadata(&run_entry).unwrap().modified().unwrap();
    let url_stamp = std::fs::metadata(&artifact).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let (code, err) = rut_run(&home, &["run", app.to_str().unwrap()]);
    assert_eq!(code, 0, "second run: {err}");
    assert_eq!(
        std::fs::metadata(&run_entry).unwrap().modified().unwrap(),
        stamp,
        "a hit never rewrites the run-cache entry"
    );
    assert_eq!(
        std::fs::metadata(&artifact).unwrap().modified().unwrap(),
        url_stamp,
        "a hit never rewrites the store artifact"
    );
}
