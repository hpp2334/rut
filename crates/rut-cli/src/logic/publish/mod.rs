//! The publish domain: release one exact package version to the
//! package registry.
//!
//! The manifest declares `name` + `version`; an optional `--tag` must
//! be exactly `<name>@v<version>`. The public exact-version metadata
//! probe runs FIRST: a `200` exits successfully without packing or
//! uploading (the Worker owns version immutability). Otherwise the one
//! packer produces the source zip and a bearer-authenticated PUT uploads
//! it with `Content-Type: application/zip`. The token comes only from
//! `RUT_OIDC_TOKEN` and is never printed.

use std::path::Path;

use crate::logic::deps::walk::read_manifest;
use crate::logic::pack::{self, PackError};
use crate::logic::Failure;

/// Why a publish refused. Usage covers bad inputs, manifest/version/tag
/// checks, and pack refusals; Runtime covers registry/server answers.
#[derive(Debug, thiserror::Error)]
pub enum PublishError {
    #[error("{0}")]
    Usage(String),
    #[error("{0}")]
    Runtime(String),
}

impl From<PublishError> for Failure {
    fn from(e: PublishError) -> Failure {
        match e {
            PublishError::Usage(text) => Failure::usage(text),
            PublishError::Runtime(text) => Failure::runtime(text),
        }
    }
}

/// One publish request: the package directory, the registry origin,
/// and the optional release tag to verify.
pub struct Request<'a> {
    pub dir: &'a str,
    pub registry: &'a str,
    pub tag: Option<&'a str>,
}

/// The publication outcome the Worker answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Published,
    Unchanged,
}

/// What one publish did.
pub struct Report {
    pub name: String,
    pub version: String,
    pub outcome: Outcome,
}

/// `rut publish <dir> --registry <origin> [--tag <name>@v<version>]`.
pub fn execute(req: &Request<'_>) -> Result<Report, PublishError> {
    let p = Path::new(req.dir);
    if !p.is_dir() {
        return Err(PublishError::Usage(format!(
            "publish: {} is not a module directory (give a package directory carrying a `rut.jsonc` manifest)",
            req.dir
        )));
    }
    let manifest = read_manifest(p).map_err(|e| PublishError::Usage(format!("publish: {e}")))?;
    let Some(name) = manifest.name else {
        return Err(PublishError::Usage(format!(
            "publish: {}/rut.jsonc has no `name`",
            req.dir
        )));
    };
    let Some(version) = manifest.version else {
        return Err(PublishError::Usage(format!(
            "publish: {}/rut.jsonc has no `version` — a publishable manifest declares `name` and `version`",
            req.dir
        )));
    };
    let version = version.to_string();
    if let Some(tag) = req.tag {
        let expected = format!("{name}@v{version}");
        if tag != expected {
            return Err(PublishError::Usage(format!(
                "publish: --tag `{tag}` does not match `{expected}` — the release tag is `<name>@v<version>`"
            )));
        }
    }
    let origin = validate_origin(req.registry).map_err(PublishError::Usage)?;
    let token = std::env::var("RUT_OIDC_TOKEN")
        .ok()
        .filter(|token| !token.trim().is_empty())
        .ok_or_else(|| {
            PublishError::Usage(
                "publish: RUT_OIDC_TOKEN is required — the release workflow mints the GitHub OIDC token into this environment variable".into(),
            )
        })?;
    let url = format!("{origin}/api/v1/packages/{name}/versions/{version}");
    let remote = rut_native::HttpRemote::online();

    let probe = remote
        .get_response(&url)
        .map_err(|e| PublishError::Runtime(format!("publish: {name}@{version}: {e}")))?;
    match probe.status {
        200 => {
            return Ok(Report {
                name,
                version,
                outcome: Outcome::Unchanged,
            });
        }
        404 => {}
        status => {
            return Err(PublishError::Runtime(format!(
                "publish: {name}@{version}: metadata check failed — {}",
                render_http_error(status, &probe.body)
            )));
        }
    }

    let bytes = pack::pack_bytes(p, "publish").map_err(map_pack_error)?;
    let reply = remote
        .put_zip(&url, &token, &bytes)
        .map_err(|e| PublishError::Runtime(format!("publish: {name}@{version}: {e}")))?;
    let outcome = match reply.status {
        201 => Outcome::Published,
        200 => Outcome::Unchanged,
        status => {
            return Err(PublishError::Runtime(format!(
                "publish: {name}@{version}: upload failed — {}",
                render_http_error(status, &reply.body)
            )));
        }
    };
    Ok(Report {
        name,
        version,
        outcome,
    })
}

/// The registry origin is canonical: `http(s)://host[:port]` with no
/// path, query, fragment, userinfo, or trailing slash.
fn validate_origin(origin: &str) -> Result<&str, String> {
    let authority = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
        .ok_or_else(|| {
            format!(
                "publish: --registry must be a canonical http(s) origin (scheme://host[:port], no path, query, fragment, or trailing slash), found '{origin}'"
            )
        })?;
    let bad = authority.is_empty()
        || authority.contains(['/', '?', '#', '@'])
        || authority
            .chars()
            .any(|c| c.is_whitespace() || c.is_control());
    let bad_port = match authority.rsplit_once(':') {
        Some((host, port)) => {
            host.is_empty()
                || port.is_empty()
                || !port.bytes().all(|b| b.is_ascii_digit())
                || port.parse::<u16>().is_err()
        }
        None => false,
    };
    if bad || bad_port {
        return Err(format!(
            "publish: --registry must be a canonical http(s) origin (scheme://host[:port], no path, query, fragment, or trailing slash), found '{origin}'"
        ));
    }
    Ok(origin)
}

fn map_pack_error(e: PackError) -> PublishError {
    let text = e.to_string();
    if text.starts_with("publish:") {
        PublishError::Usage(text)
    } else if let Some(rest) = text.strip_prefix("pack: ") {
        PublishError::Usage(format!("publish: {rest}"))
    } else {
        PublishError::Usage(format!("publish: {text}"))
    }
}

/// Render the registry's error envelope (`{error:{code,message}}`) or a
/// plain body with the HTTP status, never dropping the server's code.
pub(crate) fn render_http_error(status: u16, body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
        if let Some(err) = json.get("error") {
            let code = err.get("code").and_then(serde_json::Value::as_str);
            let message = err.get("message").and_then(serde_json::Value::as_str);
            if let (Some(code), Some(message)) = (code, message) {
                return format!("HTTP {status} {code}: {message}");
            }
        }
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        format!("HTTP {status}")
    } else {
        format!("HTTP {status}: {trimmed}")
    }
}
