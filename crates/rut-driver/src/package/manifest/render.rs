//! The manifest renderer — the structural [`Manifest`] back to canonical
//! text. A hand-built package rides its manifest as these bytes, so the
//! fingerprint covers the same riding set on every lane.

use std::collections::BTreeMap;

use rut_abi::provider::RUST_PROVIDER_ABI;

use super::{DepDescriptor, Manifest, ProviderKind};

/// The canonical text of a structural manifest — the bytes a hand-built
/// package rides its manifest as. Strict JSON, keys in the order `name`,
/// `version`, `registry`, `deps`, `dev-deps`, `style`, `builtin`; absent
/// keys omitted; every map in its (sorted) order; JSON string escaping.
pub fn render_manifest(m: &Manifest) -> String {
    let mut fields: Vec<(&str, String)> = Vec::new();
    if let Some(name) = &m.name {
        fields.push(("name", json_string(name)));
    }
    if let Some(version) = &m.version {
        fields.push(("version", json_string(&version.to_string())));
    }
    if let Some(registry) = &m.registry {
        fields.push(("registry", json_string(registry)));
    }
    if !m.deps.is_empty() {
        fields.push(("deps", render_dep_table(&m.deps)));
    }
    if !m.dev_deps.is_empty() {
        fields.push(("dev-deps", render_dep_table(&m.dev_deps)));
    }
    if !m.style.is_empty() {
        fields.push(("style", render_string_map(&m.style)));
    }
    let declared = m.builtin.declared_keys();
    if !declared.is_empty() {
        let mut out = String::from("{");
        for (i, key) in declared.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&json_string(key));
            out.push_str(":true");
        }
        out.push('}');
        fields.push(("builtin", out));
    }
    if !m.host.providers.is_empty() {
        let mut rows = String::from("[");
        for (i, p) in m.host.providers.iter().enumerate() {
            if i > 0 {
                rows.push(',');
            }
            if p.kind == ProviderKind::Rust {
                // the exact closed rust row shape — no target/artifact/imports
                rows.push_str(&format!(
                    "{{\"kind\":{},\"abi\":{}}}",
                    json_string(p.kind.name()),
                    RUST_PROVIDER_ABI
                ));
                continue;
            }
            rows.push_str(&format!(
                "{{\"kind\":{},\"target\":{},\"artifact\":{},\"abi\":{}",
                json_string(p.kind.name()),
                json_string(&p.target),
                json_string(&p.artifact),
                p.abi
            ));
            if !p.imports.is_empty() {
                rows.push_str(",\"imports\":[");
                for (j, imp) in p.imports.iter().enumerate() {
                    if j > 0 {
                        rows.push(',');
                    }
                    rows.push_str(&json_string(imp));
                }
                rows.push(']');
            }
            rows.push('}');
        }
        rows.push(']');
        fields.push(("host", format!("{{\"providers\":{rows}}}")));
    }
    let mut out = String::from("{");
    for (i, (key, value)) in fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&json_string(key));
        out.push(':');
        out.push_str(value);
    }
    out.push('}');
    out
}

/// A JSON string literal — serde_json's escaping, never a hand-rolled one.
fn json_string(s: &str) -> String {
    serde_json::to_string(s).expect("a JSON string serializes")
}

/// A `key → value` table in the map's (sorted) order.
fn render_string_map(map: &BTreeMap<String, String>) -> String {
    let mut out = String::from("{");
    for (i, (key, value)) in map.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&json_string(key));
        out.push(':');
        out.push_str(&json_string(value));
    }
    out.push('}');
    out
}

/// A dep table: `name → descriptor`, in sorted order. An empty
/// descriptor renders as `{}`; a version request renders its canonical
/// text.
fn render_dep_table(table: &BTreeMap<String, DepDescriptor>) -> String {
    let mut out = String::from("{");
    for (i, (key, desc)) in table.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&json_string(key));
        out.push(':');
        out.push_str(&render_descriptor(desc));
    }
    out.push('}');
    out
}

/// One descriptor in canonical field order (`path`, `url`, `version`).
fn render_descriptor(desc: &DepDescriptor) -> String {
    let mut fields: Vec<(&str, String)> = Vec::new();
    if let Some(path) = &desc.path {
        fields.push(("path", json_string(path)));
    }
    if let Some(url) = &desc.url {
        fields.push(("url", json_string(url)));
    }
    if let Some(version) = &desc.version {
        fields.push(("version", json_string(&version.to_string())));
    }
    let mut out = String::from("{");
    for (i, (key, value)) in fields.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&json_string(key));
        out.push(':');
        out.push_str(value);
    }
    out.push('}');
    out
}
