//! The `rut publish` lane through the binary against a local HTTP
//! registry fixture (offline: no external network):
//!
//! 1. exact manifest `name`/`version` + `--tag` validation;
//! 2. the public exact-version probe short-circuits before packing;
//! 3. 201 published / 200 unchanged / loud 409 and server errors;
//! 4. the auth bearer header and Content-Type application/zip forwarding;
//! 5. the uploaded bytes are the one deterministic packer's bytes.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};

struct Reply {
    status: u16,
    body: String,
}

#[derive(Clone, Debug)]
struct Recorded {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

struct Server {
    port: u16,
    requests: Arc<Mutex<Vec<Recorded>>>,
}

impl Server {
    fn start(metadata: Reply, upload: Reply) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind localhost");
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let captured = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                handle(stream, &metadata, &upload, &captured);
            }
        });
        Server { port, requests }
    }

    fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        403 => "Forbidden",
        404 => "Not Found",
        409 => "Conflict",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Status",
    }
}

fn handle(
    mut stream: TcpStream,
    metadata: &Reply,
    upload: &Reply,
    requests: &Mutex<Vec<Recorded>>,
) {
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut buf).unwrap_or(0);
        if n == 0 {
            return;
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(pos) = find_subslice(&raw, b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let head = String::from_utf8_lossy(&raw[..header_end]).into_owned();
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut headers = BTreeMap::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if let Some((key, value)) = line.split_once(':') {
            headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let content_length: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    while raw.len() < header_end + content_length {
        let n = stream.read(&mut buf).unwrap_or(0);
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    let body = raw[header_end..raw.len().min(header_end + content_length)].to_vec();
    requests.lock().unwrap().push(Recorded {
        method: method.clone(),
        path,
        headers,
        body,
    });
    let reply = if method == "GET" { metadata } else { upload };
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reply.status,
        reason(reply.status),
        reply.body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(reply.body.as_bytes());
    let _ = stream.flush();
}

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-publish-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn package(root: &Path, name: &str, version: &str) -> PathBuf {
    let dir = root.join(name);
    write(
        &dir,
        "rut.jsonc",
        &format!(r#"{{"name": "{name}", "version": "{version}"}}"#),
    );
    write(
        &dir,
        "src/index.rut",
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    dir
}

fn rut(home: &Path, token: Option<&str>, args: &[&str]) -> Output {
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
    cmd.args(args).output().expect("run the rut binary")
}

fn text(out: &Output) -> (i32, String, String) {
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn packed_bytes(dir: &Path) -> Vec<u8> {
    let fs = rut_native::Disk::new();
    let depot = rut_native::MemDepot::new();
    rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&rut_native::resolve_cwd(dir).expect("resolve dir"))
        .expect("pack the fixture with the one packer")
        .bytes()
        .to_vec()
}

fn not_found_version() -> Reply {
    Reply {
        status: 404,
        body: r#"{"error":{"code":"version_not_found","message":"Version not found."}}"#.into(),
    }
}

#[test]
fn publishes_the_one_packer_bytes_with_bearer_auth_and_exact_tag() {
    let root = scratch("happy");
    let dir = package(&root, "flow", "1.2.3");
    let server = Server::start(
        not_found_version(),
        Reply {
            status: 201,
            body: r#"{"package":"flow","version":"1.2.3"}"#.into(),
        },
    );
    let origin = server.origin();
    let token = "oidc-secret-token";
    let out = rut(
        &root.join("home"),
        Some(token),
        &[
            "publish",
            dir.to_str().unwrap(),
            "--registry",
            &origin,
            "--tag",
            "flow@v1.2.3",
        ],
    );
    let (code, stdout, stderr) = text(&out);
    assert_eq!(code, 0, "publish must succeed: {stderr}");
    assert!(stdout.contains("flow@1.2.3"), "{stdout}");
    assert!(stdout.contains("published"), "{stdout}");
    assert!(!stdout.contains(token) && !stderr.contains(token));

    let requests = server.requests();
    assert_eq!(requests.len(), 2, "probe then upload: {requests:?}");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/v1/packages/flow/versions/1.2.3");
    assert!(
        !requests[0].headers.contains_key("authorization"),
        "the public metadata probe is unauthenticated: {:?}",
        requests[0].headers
    );
    assert_eq!(requests[1].method, "PUT");
    assert_eq!(requests[1].path, "/api/v1/packages/flow/versions/1.2.3");
    assert_eq!(
        requests[1].headers.get("authorization").map(String::as_str),
        Some("Bearer oidc-secret-token")
    );
    assert_eq!(
        requests[1].headers.get("content-type").map(String::as_str),
        Some("application/zip")
    );
    assert_eq!(
        requests[1].body,
        packed_bytes(&dir),
        "the upload bytes are the one packer's deterministic artifact"
    );
}

#[test]
fn existing_version_short_circuits_before_packing_or_uploading() {
    let root = scratch("exists");
    let dir = root.join("flow");
    // The manifest declares a missing url dep, so packing would fail.
    // An existing exact version must exit successfully without packing.
    write(
        &dir,
        "rut.jsonc",
        r#"{"name": "flow", "version": "1.2.3", "deps": {"missing": {"url": "https://example.invalid/missing.zip"}}}"#,
    );
    write(
        &dir,
        "src/index.rut",
        "export function unused() -> nil { return; }\n",
    );
    let server = Server::start(
        Reply {
            status: 200,
            body: r#"{"package":"flow","version":"1.2.3"}"#.into(),
        },
        Reply {
            status: 201,
            body: r#"{"package":"flow","version":"1.2.3"}"#.into(),
        },
    );
    let origin = server.origin();
    let out = rut(
        &root.join("home"),
        Some("token"),
        &[
            "publish",
            dir.to_str().unwrap(),
            "--registry",
            &origin,
            "--tag",
            "flow@v1.2.3",
        ],
    );
    let (code, stdout, stderr) = text(&out);
    assert_eq!(
        code, 0,
        "an existing version is a successful no-op: {stderr}"
    );
    assert!(stdout.contains("unchanged"), "{stdout}");
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "only the metadata probe: {requests:?}");
    assert_eq!(requests[0].method, "GET");
}

#[test]
fn upload_200_unchanged_is_success() {
    let root = scratch("unchanged-upload");
    let dir = package(&root, "ink", "0.2.0");
    let server = Server::start(
        not_found_version(),
        Reply {
            status: 200,
            body: r#"{"status":"unchanged"}"#.into(),
        },
    );
    let origin = server.origin();
    let out = rut(
        &root.join("home"),
        Some("token"),
        &["publish", dir.to_str().unwrap(), "--registry", &origin],
    );
    let (code, stdout, stderr) = text(&out);
    assert_eq!(code, 0, "HTTP 200 unchanged is success: {stderr}");
    assert!(stdout.contains("unchanged"), "{stdout}");
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn upload_409_and_server_errors_render_loudly() {
    let root = scratch("errors");
    let dir = package(&root, "flow", "1.2.3");
    {
        let server = Server::start(
            not_found_version(),
            Reply {
                status: 409,
                body: r#"{"error":{"code":"version_exists","message":"Version already exists with different bytes."}}"#.into(),
            },
        );
        let origin = server.origin();
        let out = rut(
            &root.join("home"),
            Some("token"),
            &["publish", dir.to_str().unwrap(), "--registry", &origin],
        );
        let (code, stdout, stderr) = text(&out);
        assert_eq!(code, 1, "a conflict is a runtime refusal: {stderr}");
        assert!(stdout.is_empty(), "{stdout}");
        assert!(stderr.contains("409"), "{stderr}");
        assert!(stderr.contains("version_exists"), "{stderr}");
        assert!(
            stderr.contains("Version already exists with different bytes."),
            "{stderr}"
        );
        assert_eq!(server.requests().len(), 2);
    }

    // 403 from the upload route (no trusted publisher)
    let server = Server::start(
        not_found_version(),
        Reply {
            status: 403,
            body: r#"{"error":{"code":"no_trusted_publisher","message":"No matching trusted publisher."}}"#.into(),
        },
    );
    let origin = server.origin();
    let out = rut(
        &root.join("home"),
        Some("token"),
        &["publish", dir.to_str().unwrap(), "--registry", &origin],
    );
    let (code, stdout, stderr) = text(&out);
    assert_eq!(code, 1, "{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    assert!(
        stderr.contains("403") && stderr.contains("no_trusted_publisher"),
        "{stderr}"
    );
    assert!(
        stderr.contains("No matching trusted publisher."),
        "{stderr}"
    );

    // 429 from the metadata probe refuses before packing or uploading
    let server = Server::start(
        Reply {
            status: 429,
            body: r#"{"error":{"code":"rate_limited","message":"Hourly publish limit exceeded."}}"#
                .into(),
        },
        Reply {
            status: 201,
            body: "{}".into(),
        },
    );
    let origin = server.origin();
    let out = rut(
        &root.join("home"),
        Some("token"),
        &["publish", dir.to_str().unwrap(), "--registry", &origin],
    );
    let (code, stdout, stderr) = text(&out);
    assert_eq!(code, 1, "{stderr}");
    assert!(stdout.is_empty(), "{stdout}");
    assert!(
        stderr.contains("429") && stderr.contains("rate_limited"),
        "{stderr}"
    );
    assert_eq!(server.requests().len(), 1, "no upload after rate limit");

    // non-JSON error bodies still surface status + body
    let server = Server::start(
        not_found_version(),
        Reply {
            status: 500,
            body: "origin unavailable".into(),
        },
    );
    let origin = server.origin();
    let out = rut(
        &root.join("home"),
        Some("token"),
        &["publish", dir.to_str().unwrap(), "--registry", &origin],
    );
    let (code, _, stderr) = text(&out);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("500") && stderr.contains("origin unavailable"),
        "{stderr}"
    );
}

#[test]
fn validates_manifest_version_tag_registry_and_token_before_network() {
    let root = scratch("validation");
    let dir = package(&root, "flow", "1.2.3");
    let server = Server::start(
        not_found_version(),
        Reply {
            status: 201,
            body: "{}".into(),
        },
    );
    let origin = server.origin();

    for bad_tag in [
        "flow@v1.2.4",
        "json@v1.2.3",
        "flow@1.2.3",
        "flow@v1.2.3-rc",
        "flow@v1.2.3.4",
    ] {
        let out = rut(
            &root.join("home"),
            Some("token"),
            &[
                "publish",
                dir.to_str().unwrap(),
                "--registry",
                &origin,
                "--tag",
                bad_tag,
            ],
        );
        let (code, _, stderr) = text(&out);
        assert_eq!(code, 2, "{bad_tag}: {stderr}");
        assert!(stderr.contains("--tag"), "{bad_tag}: {stderr}");
        assert!(stderr.contains("flow@v1.2.3"), "{bad_tag}: {stderr}");
    }

    let no_version = root.join("unversioned");
    write(&no_version, "rut.jsonc", r#"{"name": "unversioned"}"#);
    let out = rut(
        &root.join("home"),
        Some("token"),
        &[
            "publish",
            no_version.to_str().unwrap(),
            "--registry",
            &origin,
        ],
    );
    let (code, _, stderr) = text(&out);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("no `version`"), "{stderr}");

    let bad_version = root.join("badversion");
    write(
        &bad_version,
        "rut.jsonc",
        r#"{"name": "badversion", "version": "1.2"}"#,
    );
    let out = rut(
        &root.join("home"),
        Some("token"),
        &[
            "publish",
            bad_version.to_str().unwrap(),
            "--registry",
            &origin,
        ],
    );
    let (code, _, stderr) = text(&out);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("version:"), "{stderr}");

    for bad_origin in [
        format!("{origin}/"),
        format!("{origin}/path"),
        "ftp://registry.example".to_string(),
        "https://registry.example?x=1".to_string(),
    ] {
        let out = rut(
            &root.join("home"),
            Some("token"),
            &["publish", dir.to_str().unwrap(), "--registry", &bad_origin],
        );
        let (code, _, stderr) = text(&out);
        assert_eq!(code, 2, "{bad_origin}: {stderr}");
        assert!(stderr.contains("--registry"), "{bad_origin}: {stderr}");
    }

    let out = rut(
        &root.join("home"),
        None,
        &["publish", dir.to_str().unwrap(), "--registry", &origin],
    );
    let (code, _, stderr) = text(&out);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("RUT_OIDC_TOKEN"), "{stderr}");

    assert!(
        server.requests().is_empty(),
        "all validation refuses before any request"
    );
}
