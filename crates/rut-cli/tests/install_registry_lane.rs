//! The registry-aware install lane through the binary against a local
//! HTTP registry fixture (offline: no external network):
//!
//! 1. plain install resolves an alias (`1.2` -> `1.2.3`) via metadata,
//!    pins the exact version/canonical url/bytes hash in lock v2, and
//!    publishes the depot entry;
//! 2. re-running after a newer patch resolves the new exact version and
//!    changes the pin;
//! 3. `--locked` verifies the pinned satisfying version and NEVER
//!    requests metadata;
//! 4. a manifest bump outside the pin refuses and leaves rut.lock
//!    untouched;
//! 5. tampered metadata digest / alias / canonical url refuse loudly
//!    and publish nothing;
//! 6. direct url deps keep their behavior;
//! 7. `run` / `pack` make no registry requests and packed source zips
//!    carry no registry reachability.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct VersionFixture {
    zip: Vec<u8>,
    sha_override: Option<String>,
    version_override: Option<String>,
    package_override: Option<String>,
    url_override: Option<String>,
}

impl VersionFixture {
    fn new(zip: Vec<u8>) -> Self {
        VersionFixture {
            zip,
            sha_override: None,
            version_override: None,
            package_override: None,
            url_override: None,
        }
    }
}

#[derive(Default)]
struct RegistryState {
    packages: BTreeMap<String, BTreeMap<String, VersionFixture>>,
    requests: Vec<String>,
    online: bool,
}

struct RegistryHandle {
    port: u16,
    state: Arc<Mutex<RegistryState>>,
}

fn numeric_version(version: &str) -> (u64, u64, u64) {
    let mut parts = version.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn matches_request(request: &str, version: &str) -> bool {
    if request == "latest" {
        return true;
    }
    let req: Vec<&str> = request.split('.').collect();
    let have: Vec<&str> = version.split('.').collect();
    req.iter().zip(have.iter()).all(|(r, h)| r == h)
}

// The real fixture carries the port in its state so metadata urls are
// canonical; this wrapper keeps the public surface above simple.
fn start_registry() -> RegistryHandle {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind localhost");
    let port = listener.local_addr().unwrap().port();
    let state = Arc::new(Mutex::new(RegistryState {
        online: true,
        ..Default::default()
    }));
    let shared = state.clone();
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
            let reply = {
                let mut s = shared.lock().unwrap();
                if !s.online {
                    continue;
                }
                s.requests.push(path.clone());
                route_with_port(&mut s, port, &path)
            };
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
    RegistryHandle { port, state }
}

fn route_with_port(
    state: &mut RegistryState,
    port: u16,
    path: &str,
) -> Option<(&'static str, Vec<u8>)> {
    let rest = path.strip_prefix("/api/v1/packages/")?;
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() < 3 || parts[1] != "versions" {
        return None;
    }
    let package = parts[0];
    let reference = parts[2];
    if parts.len() > 3 && (parts.len() != 4 || parts[3] != "pkg.zip") {
        return None;
    }
    let packages = state.packages.get(package)?;
    let (version, fixture) = packages
        .iter()
        .filter(|(v, _)| matches_request(reference, v))
        .max_by_key(|(v, _)| numeric_version(v))?;
    if parts.len() == 4 {
        if reference != version {
            return None;
        }
        return Some(("application/zip", fixture.zip.clone()));
    }
    let sha = fixture
        .sha_override
        .clone()
        .unwrap_or_else(|| rut_driver::EntryMeta::sha256_of(&fixture.zip));
    let returned_version = fixture
        .version_override
        .clone()
        .unwrap_or_else(|| version.clone());
    let returned_package = fixture
        .package_override
        .clone()
        .unwrap_or_else(|| package.to_string());
    let url = fixture.url_override.clone().unwrap_or_else(|| {
        format!("http://127.0.0.1:{port}/api/v1/packages/{package}/versions/{version}/pkg.zip")
    });
    let body = format!(
        "{{\"package\":\"{returned_package}\",\"version\":\"{returned_version}\",\"sha256\":\"{sha}\",\"size\":{},\"url\":\"{url}\",\"published_at\":\"2026-12-16T00:00:00.000Z\"}}",
        fixture.zip.len()
    );
    Some(("application/json", body.into_bytes()))
}

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-registry-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn rut(home: &Path, args: &[&str]) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_rut"))
        .env("RUT_HOME", home)
        .env_remove("XDG_CACHE_HOME")
        .args(args)
        .output()
        .expect("run the rut binary")
}

fn text(out: &Output) -> (i32, String, String) {
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn leaf_zip(name: &str, body: &str) -> Vec<u8> {
    let root = scratch(&format!("leaf-{name}"));
    let dir = root.join(name);
    write(&dir, "rut.jsonc", &format!(r#"{{"name": "{name}"}}"#));
    write(&dir, "src/index.rut", body);
    let fs = rut_native::Disk::new();
    let depot = rut_native::MemDepot::new();
    rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&rut_native::resolve_cwd(&dir).expect("resolve dir"))
        .expect("pack leaf")
        .bytes()
        .to_vec()
}

const UTIL_BODY: &str = "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n";

fn app_world(tag: &str, registry: &str, dep_request: &str) -> (rut_testkit::Scratch, PathBuf) {
    let root = scratch(tag);
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(
            r#"{{"name": "app", "version": "1.0.0", "registry": "{registry}", "deps": {{"util": {{"version": "{dep_request}"}}}}}}"#
        ),
    );
    write(
        &app,
        "src/index.rut",
        "import { twice } from \"util\";\n\noffer function main() {\n    let x = twice(21);\n}\n",
    );
    (root, app)
}

fn lock_path_of(app: &Path) -> PathBuf {
    app.join("rut.lock")
}

fn store_dir_for(home: &Path, spec: &str, pin: &str) -> PathBuf {
    home.join("deps")
        .join(format!("{spec}@{}", &pin[..pin.len().min(16)]))
}

#[test]
fn plain_install_resolves_alias_and_pins_exact_version_url_hash() {
    let registry = start_registry();
    let origin = format!("http://127.0.0.1:{}", registry.port);
    let zip = leaf_zip("util", UTIL_BODY);
    let sha = rut_driver::EntryMeta::sha256_of(&zip);
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([("1.2.3".to_string(), VersionFixture::new(zip.clone()))]),
    );
    let (root, app) = app_world("plain", &origin, "1.2");
    let home = root.join("home");

    let (code, out, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 0, "plain install succeeds: {err}");
    assert!(err.contains("downloading http://127.0.0.1:"), "{err}");
    assert!(out.contains("rut.lock written: 1 rows"), "{out}");

    let lock_text = std::fs::read_to_string(lock_path_of(&app)).unwrap();
    let lock = rut_driver::parse_lock(&lock_text).expect("lock v2 parses");
    assert_eq!(lock.deps().len(), 1);
    let row = &lock.deps()[0];
    assert_eq!(row.pkg, "util");
    assert_eq!(row.version.as_deref(), Some("1.2.3"));
    assert_eq!(
        row.url,
        format!("{origin}/api/v1/packages/util/versions/1.2.3/pkg.zip")
    );
    assert_eq!(row.sha256, sha);
    assert!(lock_text.contains("format_version\": 2"), "{lock_text}");
    assert!(store_dir_for(&home, "util", &sha)
        .join("artifact.zip")
        .is_file());

    let requests = registry.state.lock().unwrap().requests.clone();
    assert_eq!(
        requests,
        vec![
            "/api/v1/packages/util/versions/1.2".to_string(),
            "/api/v1/packages/util/versions/1.2.3/pkg.zip".to_string(),
        ]
    );

    // offline run answers from the warmed store with no registry calls
    registry.state.lock().unwrap().online = false;
    let before = registry.state.lock().unwrap().requests.len();
    let (code, _out, err) = text(&rut(&home, &["run", app.to_str().unwrap()]));
    assert_eq!(code, 0, "offline run: {err}");
    assert_eq!(
        registry.state.lock().unwrap().requests.len(),
        before,
        "run never contacts the registry"
    );
}

#[test]
fn duplicate_registry_aliases_pin_one_url_row() {
    let registry = start_registry();
    let origin = format!("http://127.0.0.1:{}", registry.port);
    let zip = leaf_zip("util", UTIL_BODY);
    let sha = rut_driver::EntryMeta::sha256_of(&zip);
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([("1.2.3".to_string(), VersionFixture::new(zip))]),
    );
    let root = scratch("dedupe");
    let sub = root.join("sub");
    write(
        &sub,
        "rut.jsonc",
        &format!(
            r#"{{"name": "sub", "registry": "{origin}", "deps": {{"util": {{"version": "1.2"}}}}}}"#
        ),
    );
    write(
        &sub,
        "src/index.rut",
        "export function sub_tag() -> int64 {\n    return 7;\n}\n",
    );
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(
            r#"{{"name": "app", "registry": "{origin}", "deps": {{"sub": {{"path": "../sub"}}, "util": {{"version": "1.2.3"}}}}}}"#
        ),
    );
    write(
        &app,
        "src/index.rut",
        "import { sub_tag } from \"sub\";\nimport { twice } from \"util\";\n\noffer function main() {\n    let x = twice(2) + sub_tag();\n}\n",
    );
    let home = root.join("home");
    let (code, _out, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(
        code, 0,
        "two aliases of one exact version install cleanly: {err}"
    );
    let lock = rut_driver::parse_lock(&std::fs::read_to_string(lock_path_of(&app)).unwrap())
        .expect("lock parses");
    assert_eq!(
        lock.deps().len(),
        1,
        "one url identity row: {:?}",
        lock.deps()
    );
    let row = &lock.deps()[0];
    assert_eq!(row.pkg, "util", "first-spec-wins");
    assert_eq!(row.version.as_deref(), Some("1.2.3"));
    assert_eq!(
        row.url,
        format!("{origin}/api/v1/packages/util/versions/1.2.3/pkg.zip")
    );
    assert_eq!(row.sha256, sha);
    let zip_requests = registry
        .state
        .lock()
        .unwrap()
        .requests
        .iter()
        .filter(|path| path.ends_with("/pkg.zip"))
        .count();
    assert_eq!(
        zip_requests, 1,
        "the duplicate canonical url downloads once"
    );
    let (code, _out, err) = text(&rut(&home, &["run", app.to_str().unwrap()]));
    assert_eq!(code, 0, "the deduped closure runs offline: {err}");
}

#[test]
fn lock_diff_tracks_direct_url_and_registry_row_kind_transitions() {
    let registry = start_registry();
    let origin = format!("http://127.0.0.1:{}", registry.port);
    let zip = leaf_zip("util", UTIL_BODY);
    let sha = rut_driver::EntryMeta::sha256_of(&zip);
    let canonical_url = format!("{origin}/api/v1/packages/util/versions/1.2.3/pkg.zip");
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([("1.2.3".to_string(), VersionFixture::new(zip))]),
    );
    let root = scratch("row-kind");
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(r#"{{"name": "app", "deps": {{"util": {{"url": "{canonical_url}"}}}}}}"#),
    );
    write(
        &app,
        "src/index.rut",
        "import { twice } from \"util\";\n\noffer function main() {\n    let x = twice(21);\n}\n",
    );
    let home = root.join("home");

    // direct URL row first: lock carries no version
    let (code, _out, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 0, "direct-url install: {err}");
    let direct = rut_driver::parse_lock(&std::fs::read_to_string(lock_path_of(&app)).unwrap())
        .expect("lock parses");
    assert_eq!(direct.deps()[0].version, None);
    assert_eq!(direct.deps()[0].url, canonical_url);
    assert_eq!(direct.deps()[0].sha256, sha);

    // direct URL -> registry row at the SAME canonical URL and sha:
    // version must be written into the lock (not reported unchanged)
    write(
        &app,
        "rut.jsonc",
        &format!(
            r#"{{"name": "app", "registry": "{origin}", "deps": {{"util": {{"version": "1.2.3"}}}}}}"#
        ),
    );
    let (code, out, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 0, "direct -> registry install: {err}");
    assert!(out.contains("rut.lock written: 1 rows"), "{out}");
    let as_registry = rut_driver::parse_lock(&std::fs::read_to_string(lock_path_of(&app)).unwrap())
        .expect("lock parses");
    assert_eq!(as_registry.deps().len(), 1);
    assert_eq!(
        as_registry.deps()[0].version.as_deref(),
        Some("1.2.3"),
        "registry row version lands despite identical url/sha"
    );
    assert_eq!(as_registry.deps()[0].url, canonical_url);
    assert_eq!(as_registry.deps()[0].sha256, sha);
    let (code, _out, err) = text(&rut(&home, &["install", app.to_str().unwrap(), "--locked"]));
    assert_eq!(code, 0, "--locked accepts converted registry row: {err}");
    let (code, _out, err) = text(&rut(&home, &["run", app.to_str().unwrap()]));
    assert_eq!(code, 0, "run accepts converted registry row: {err}");

    // registry row -> direct URL row at the SAME canonical URL and sha:
    // the stray version must be removed
    write(
        &app,
        "rut.jsonc",
        &format!(r#"{{"name": "app", "deps": {{"util": {{"url": "{canonical_url}"}}}}}}"#),
    );
    let (code, out, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 0, "registry -> direct install: {err}");
    assert!(out.contains("rut.lock written: 1 rows"), "{out}");
    let as_direct = rut_driver::parse_lock(&std::fs::read_to_string(lock_path_of(&app)).unwrap())
        .expect("lock parses");
    assert_eq!(as_direct.deps().len(), 1);
    assert_eq!(
        as_direct.deps()[0].version,
        None,
        "direct row drops the stray version despite identical url/sha"
    );
    assert_eq!(as_direct.deps()[0].url, canonical_url);
    assert_eq!(as_direct.deps()[0].sha256, sha);
    let (code, _out, err) = text(&rut(&home, &["install", app.to_str().unwrap(), "--locked"]));
    assert_eq!(code, 0, "--locked accepts converted direct row: {err}");
    let (code, _out, err) = text(&rut(&home, &["run", app.to_str().unwrap()]));
    assert_eq!(code, 0, "run accepts converted direct row: {err}");
}

#[test]
fn rerun_after_a_newer_patch_resolves_and_changes_the_pin() {
    let registry = start_registry();
    let origin = format!("http://127.0.0.1:{}", registry.port);
    let old_zip = leaf_zip("util", UTIL_BODY);
    let new_zip = leaf_zip(
        "util",
        "export function twice(v: int64) -> int64 {\n    return v + v;\n}\n",
    );
    let old_sha = rut_driver::EntryMeta::sha256_of(&old_zip);
    let new_sha = rut_driver::EntryMeta::sha256_of(&new_zip);
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([("1.2.3".to_string(), VersionFixture::new(old_zip))]),
    );
    let (root, app) = app_world("rerun", &origin, "1.2");
    let home = root.join("home");
    let (code, _, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 0, "{err}");
    let first_lock = std::fs::read_to_string(lock_path_of(&app)).unwrap();

    // a newer patch lands in the registry; the same 1.2 alias resolves it
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([
            (
                "1.2.3".to_string(),
                VersionFixture::new(leaf_zip("util", UTIL_BODY)),
            ),
            ("1.2.4".to_string(), VersionFixture::new(new_zip.clone())),
        ]),
    );
    registry.state.lock().unwrap().requests.clear();
    let (code, _out, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 0, "re-install must resolve the newer patch: {err}");
    let second = rut_driver::parse_lock(&std::fs::read_to_string(lock_path_of(&app)).unwrap())
        .expect("lock parses");
    let row = &second.deps()[0];
    assert_eq!(row.version.as_deref(), Some("1.2.4"));
    assert_eq!(row.sha256, new_sha);
    assert_ne!(row.sha256, old_sha);
    assert_eq!(
        row.url,
        format!("{origin}/api/v1/packages/util/versions/1.2.4/pkg.zip")
    );
    assert_ne!(
        first_lock,
        std::fs::read_to_string(lock_path_of(&app)).unwrap()
    );
    assert!(
        registry
            .state
            .lock()
            .unwrap()
            .requests
            .contains(&"/api/v1/packages/util/versions/1.2".to_string()),
        "plain rerun resolves the alias through metadata again"
    );
}

#[test]
fn locked_succeeds_with_pinned_satisfying_version_and_never_requests_metadata() {
    let registry = start_registry();
    let origin = format!("http://127.0.0.1:{}", registry.port);
    let zip = leaf_zip("util", UTIL_BODY);
    let sha = rut_driver::EntryMeta::sha256_of(&zip);
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([("1.2.3".to_string(), VersionFixture::new(zip.clone()))]),
    );
    let (root, app) = app_world("locked", &origin, "1.2");
    let home = root.join("home");
    let (code, _, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 0, "{err}");
    let lock_before = std::fs::read_to_string(lock_path_of(&app)).unwrap();
    let lock = rut_driver::parse_lock(&lock_before).unwrap();
    assert_eq!(lock.deps()[0].version.as_deref(), Some("1.2.3"));
    // a newer patch appears later; --locked keeps the pinned satisfying row
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([
            ("1.2.3".to_string(), VersionFixture::new(zip.clone())),
            (
                "1.2.4".to_string(),
                VersionFixture::new(leaf_zip(
                    "util",
                    "export function twice(v: int64) -> int64 {\n    return v + v;\n}\n",
                )),
            ),
        ]),
    );

    // cold the store so --locked downloads the PINNED canonical url —
    // still no metadata call (no alias resolution)
    std::fs::remove_dir_all(store_dir_for(&home, "util", &sha)).unwrap();
    registry.state.lock().unwrap().requests.clear();
    let (code, out, err) = text(&rut(&home, &["install", app.to_str().unwrap(), "--locked"]));
    assert_eq!(
        code, 0,
        "--locked verifies pinned satisfying version: {err}"
    );
    assert!(out.contains("verified against rut.lock"), "{out}");
    let requests = registry.state.lock().unwrap().requests.clone();
    assert_eq!(
        requests,
        vec!["/api/v1/packages/util/versions/1.2.3/pkg.zip".to_string()],
        "locked fetched the pinned url and never requested metadata"
    );
    assert_eq!(
        std::fs::read_to_string(lock_path_of(&app)).unwrap(),
        lock_before,
        "--locked never writes the lock"
    );
    assert!(store_dir_for(&home, "util", &sha)
        .join("artifact.zip")
        .is_file());
}

#[test]
fn locked_refuses_a_manifest_bump_outside_the_pin_and_writes_nothing() {
    let registry = start_registry();
    let origin = format!("http://127.0.0.1:{}", registry.port);
    let zip = leaf_zip("util", UTIL_BODY);
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([("1.2.3".to_string(), VersionFixture::new(zip))]),
    );
    let (root, app) = app_world("bump", &origin, "1.2");
    let home = root.join("home");
    let (code, _, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 0, "{err}");
    let lock_before = std::fs::read_to_string(lock_path_of(&app)).unwrap();

    // bump the requested alias outside the pinned 1.2.3
    write(
        &app,
        "rut.jsonc",
        &format!(
            r#"{{"name": "app", "registry": "{origin}", "deps": {{"util": {{"version": "1.3"}}}}}}"#
        ),
    );
    registry.state.lock().unwrap().requests.clear();
    let (code, _out, err) = text(&rut(&home, &["install", app.to_str().unwrap(), "--locked"]));
    assert_eq!(code, 2, "a bump outside the pin refuses: {err}");
    assert!(err.contains("rut.lock untouched"), "{err}");
    assert!(err.contains("util"), "{err}");
    assert!(
        registry.state.lock().unwrap().requests.is_empty(),
        "--locked must not query metadata on a pin mismatch"
    );
    assert_eq!(
        std::fs::read_to_string(lock_path_of(&app)).unwrap(),
        lock_before,
        "lock untouched"
    );

    // exact request outside the pin refuses too
    write(
        &app,
        "rut.jsonc",
        &format!(
            r#"{{"name": "app", "registry": "{origin}", "deps": {{"util": {{"version": "1.2.4"}}}}}}"#
        ),
    );
    let (code, _, err) = text(&rut(&home, &["install", app.to_str().unwrap(), "--locked"]));
    assert_eq!(code, 2, "{err}");
    assert!(registry.state.lock().unwrap().requests.is_empty());
}

#[test]
fn tampered_metadata_digest_or_url_or_alias_refuses_and_publishes_nothing() {
    let registry = start_registry();
    let origin = format!("http://127.0.0.1:{}", registry.port);
    let zip = leaf_zip("util", UTIL_BODY);

    // (a) digest disagreement: metadata names a wrong (valid-hex) digest
    let wrong = "00".repeat(32);
    let mut digest = VersionFixture::new(zip.clone());
    digest.sha_override = Some(wrong);
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([("1.2.3".to_string(), digest)]),
    );
    let (root, app) = app_world("bad-digest", &origin, "1.2");
    let home = root.join("home");
    let (code, _, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 2, "digest mismatch refuses: {err}");
    assert!(
        err.contains("metadata sha256") && err.contains("disagrees"),
        "{err}"
    );
    assert!(!lock_path_of(&app).exists(), "no lock written");
    assert!(
        !home.join("deps").exists()
            || std::fs::read_dir(home.join("deps"))
                .unwrap()
                .next()
                .is_none(),
        "nothing published to the depot"
    );

    // (b) returned canonical url belongs to another origin
    let mut bad_url = VersionFixture::new(zip.clone());
    bad_url.url_override =
        Some("https://evil.example/api/v1/packages/util/versions/1.2.3/pkg.zip".into());
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([("1.2.3".to_string(), bad_url)]),
    );
    let (root, app) = app_world("bad-url", &origin, "1.2");
    let home = root.join("home");
    let (code, _, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 2, "foreign url refuses: {err}");
    assert!(err.contains("canonical exact-version url"), "{err}");
    assert!(!lock_path_of(&app).exists());
    assert!(
        !home.join("deps").exists()
            || std::fs::read_dir(home.join("deps"))
                .unwrap()
                .next()
                .is_none()
    );

    // (c) returned exact version does not satisfy the requested alias
    let mut bad_alias = VersionFixture::new(zip.clone());
    bad_alias.version_override = Some("1.3.0".into());
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([("1.2.3".to_string(), bad_alias)]),
    );
    let (root, app) = app_world("bad-alias", &origin, "1.2");
    let home = root.join("home");
    let (code, _, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 2, "unsatisfying version refuses: {err}");
    assert!(err.contains("does not satisfy request"), "{err}");
    assert!(!lock_path_of(&app).exists());
}

#[test]
fn direct_url_dep_keeps_its_row_and_mixed_closure_pins_both_kinds() {
    let registry = start_registry();
    let origin = format!("http://127.0.0.1:{}", registry.port);
    let util_zip = leaf_zip("util", UTIL_BODY);
    let extra_zip = leaf_zip(
        "extra",
        "export function quad(v: int64) -> int64 {\n    return v * 4;\n}\n",
    );
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([("1.2.3".to_string(), VersionFixture::new(util_zip))]),
    );
    let root = scratch("mixed");
    let server_extra = root.join("extra.zip");
    std::fs::write(&server_extra, &extra_zip).unwrap();
    // a tiny localhost server for the direct url row's bytes
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let bytes = extra_zip.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/zip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&bytes);
            let _ = stream.flush();
        }
    });
    let extra_url = format!("http://127.0.0.1:{port}/extra.zip");
    let app = root.join("app");
    write(
        &app,
        "rut.jsonc",
        &format!(
            r#"{{"name": "app", "registry": "{origin}", "deps": {{"util": {{"version": "1.2"}}, "extra": {{"url": "{extra_url}"}}}}}}"#
        ),
    );
    write(
        &app,
        "src/index.rut",
        "import { twice } from \"util\";\nimport { quad } from \"extra\";\n\noffer function main() {\n    let x = twice(2) + quad(2);\n}\n",
    );
    let home = root.join("home");
    let (code, _, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 0, "mixed install: {err}");
    let lock =
        rut_driver::parse_lock(&std::fs::read_to_string(lock_path_of(&app)).unwrap()).unwrap();
    let util = lock
        .deps()
        .iter()
        .find(|r| r.pkg == "util")
        .expect("util row");
    assert_eq!(util.version.as_deref(), Some("1.2.3"));
    assert_eq!(
        util.url,
        format!("{origin}/api/v1/packages/util/versions/1.2.3/pkg.zip")
    );
    let extra = lock
        .deps()
        .iter()
        .find(|r| r.pkg == "extra")
        .expect("extra row");
    assert_eq!(extra.version, None, "direct url row keeps no version field");
    assert_eq!(extra.url, extra_url);
    assert_eq!(extra.sha256, rut_driver::EntryMeta::sha256_of(&extra_zip));
    let (code, _, err) = text(&rut(&home, &["run", app.to_str().unwrap()]));
    assert_eq!(code, 0, "mixed run offline: {err}");
}

#[test]
fn run_and_pack_make_no_registry_requests_and_packed_zip_strips_registry_rows() {
    let registry = start_registry();
    let origin = format!("http://127.0.0.1:{}", registry.port);
    let zip = leaf_zip("util", UTIL_BODY);
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([("1.2.3".to_string(), VersionFixture::new(zip.clone()))]),
    );
    let (root, app) = app_world("pack", &origin, "1.2");
    let home = root.join("home");
    let (code, _, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 0, "{err}");
    registry.state.lock().unwrap().requests.clear();

    let (code, _out, err) = text(&rut(&home, &["run", app.to_str().unwrap()]));
    assert_eq!(code, 0, "registry run from store: {err}");
    let out_zip = root.join("app.zip");
    let (code, _out, err) = text(&rut(
        &home,
        &[
            "pack",
            app.to_str().unwrap(),
            "-o",
            out_zip.to_str().unwrap(),
        ],
    ));
    assert_eq!(code, 0, "registry pack from store: {err}");
    assert!(
        registry.state.lock().unwrap().requests.is_empty(),
        "run and pack never hit the registry: {:?}",
        registry.state.lock().unwrap().requests
    );

    let bytes = std::fs::read(&out_zip).unwrap();
    let entries = rut_driver::bundle::read_srczip(&bytes).expect("packed source zip reads");
    let manifest_text = entries
        .iter()
        .find(|(n, _)| n == "rut.jsonc")
        .map(|(_, b)| String::from_utf8(b.clone()).unwrap())
        .expect("root manifest");
    let manifest = rut_driver::parse_manifest(&manifest_text).expect("rewritten manifest parses");
    assert_eq!(manifest.registry, None, "registry origin is stripped");
    assert_eq!(
        manifest.version.map(|v| v.to_string()).as_deref(),
        Some("1.0.0"),
        "release package version metadata stays"
    );
    let dep = manifest.deps.get("util").expect("util row");
    assert!(dep.path().is_some(), "dep row rewritten to path: {dep:?}");
    assert!(dep.version().is_none(), "version descriptor is gone");
    assert!(!manifest_text.contains("\"registry\""), "{manifest_text}");
    assert!(!manifest_text.contains(&origin), "{manifest_text}");
    for (name, body) in &entries {
        let body_text = String::from_utf8_lossy(body);
        assert!(
            !body_text.contains(&origin),
            "entry {name} carries no registry url: {body_text}"
        );
    }
    assert!(
        entries
            .iter()
            .any(|(n, _)| n.starts_with("deps/util@") && n.ends_with("/src/index.rut")),
        "dep embedded under deps/: {:?}",
        entries.iter().map(|(n, _)| n).collect::<Vec<_>>()
    );
    // the packed zip is self-contained: loads with no external state
    let program = rut_driver::Bundle::parse(&bytes).expect("packed zip loads");
    assert!(program.pkgs().iter().any(|p| p.name() == "util"));
    let (code, _out, err) = text(&rut(&home, &["run", out_zip.to_str().unwrap()]));
    assert_eq!(code, 0, "packed registry zip runs offline: {err}");
    assert!(
        registry.state.lock().unwrap().requests.is_empty(),
        "running the packed zip never contacts the registry"
    );
}

#[test]
fn locked_registry_lock_pkg_mismatch_is_drift_and_run_refuses_the_same_identity() {
    let registry = start_registry();
    let origin = format!("http://127.0.0.1:{}", registry.port);
    let zip = leaf_zip("util", UTIL_BODY);
    registry.state.lock().unwrap().packages.insert(
        "util".into(),
        BTreeMap::from([("1.2.3".to_string(), VersionFixture::new(zip))]),
    );
    let (root, app) = app_world("pkg-mismatch", &origin, "1.2");
    let home = root.join("home");
    let (code, _, err) = text(&rut(&home, &["install", app.to_str().unwrap()]));
    assert_eq!(code, 0, "{err}");
    let lock_path = lock_path_of(&app);
    let mut rows = rut_driver::parse_lock(&std::fs::read_to_string(&lock_path).unwrap())
        .unwrap()
        .deps()
        .to_vec();
    let url = rows[0].url.clone();
    rows[0].pkg = "evil".to_string();
    let bad_lock = rut_driver::render_lock(&rut_driver::LockFile::from_rows(rows));
    std::fs::write(&lock_path, &bad_lock).unwrap();

    registry.state.lock().unwrap().requests.clear();
    let (code, _, err) = text(&rut(&home, &["install", app.to_str().unwrap(), "--locked"]));
    assert_eq!(code, 2, "--locked refuses a lock pkg mismatch: {err}");
    assert!(err.contains(&url), "{err}");
    assert!(err.contains("evil") && err.contains("util"), "{err}");
    assert!(err.contains("rut.lock untouched"), "{err}");
    assert!(
        registry.state.lock().unwrap().requests.is_empty(),
        "mismatch refuses before any wire access: {:?}",
        registry.state.lock().unwrap().requests
    );
    assert_eq!(std::fs::read_to_string(&lock_path).unwrap(), bad_lock);

    let (code, _, err) = text(&rut(&home, &["run", app.to_str().unwrap()]));
    assert_eq!(code, 2, "run refuses the same identity mismatch: {err}");
    assert!(
        err.contains(&url) && err.contains("evil") && err.contains("util"),
        "{err}"
    );
}
