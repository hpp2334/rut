//! The `.zip` source transport — the directory grammar over the zip.
//! A source zip is a package directory packed for travel: `rut.jsonc`
//! at the source-zip root, the module tree under `src/`, and every dep
//! riding embedded under `deps/<name>@<fp16>/` as its own source tree
//! (`rut.jsonc` + `src/`). There is ONE artifact — the source tree.
//! The published manifest's `[deps]` rows all spell `path` into that
//! `deps/` area ([`rewrite_for_zip`]); the consumer unpacks once and
//! mounts an ordinary directory package.
//!
//! The laws this module owns:
//!
//! - **Placement** (`validate_grammar`): `.rut` code lives ONLY
//!   under a `src/` shell; `rut.jsonc` only at a package root
//!   (the source-zip root or `deps/<identity>/`); a compiled IR artifact
//!   is never a source-zip payload. Everything else rides inert
//!   (README, LICENSE, tooling droppings — nothing reads them).
//! - **Slip + hygiene**: no absolute paths, no `..`, no backslashes,
//!   no empty components, no dot entries; explicit directory entries
//!   (trailing `/`) are skipped.
//! - **Determinism** ([`write_srczip`]): STORE entries, fixed order as
//!   given, the DOS epoch — the source-zip writer's knobs. Same
//!   input ⇒ byte-identical zip, so published zips are cacheable and
//!   pin-stable.
//! - **Reader subset**: the zip essentials (CRC verified in-read,
//!   zip64 refused) plus DEFLATE — user-made zips
//!   compress; ours don't have to.
//!
//! The zip64 refusal and the CRC law ride the mechanical layer (`zip`);
//! this module is that layer's consumer, with its own grammar.

use std::collections::BTreeMap;

use super::zip::{self, ZipLayerError};
use crate::package::files::MANIFEST_NAME;
use crate::{is_identity, DEPS_DIR};

/// The source shell every package carries — the only place `.rut`
/// code may live.
pub const SRC_DIR: &str = "src";

/// A malformed source zip — a load error, never a runtime trap.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SrcZipError(pub String);

/// Unpack a source zip: every entry CRC-verified in-read, DEFLATE
/// accepted, zip64 refused, the placement grammar enforced. Explicit
/// directory entries (trailing `/`) are skipped; what remains is the
/// file set the unpacker lays down verbatim.
pub fn read_srczip(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>, SrcZipError> {
    // the zip64 gate is OURS — the sentinel scan: the crate reads zip64
    // transparently, this reader refuses
    if !has_eocd(data) {
        return Err(SrcZipError(
            "not a zip archive (no end-of-central-directory)".into(),
        ));
    }
    let mut eocd = None;
    let min = 22usize;
    let start = data.len().saturating_sub(min + 0xFFFF);
    for i in (start..=data.len() - min).rev() {
        if data[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            eocd = Some(i);
            break;
        }
    }
    if let Some(at) = eocd {
        let n = get16(data, at + 10).unwrap_or(0) as usize;
        let cd_size = get32(data, at + 12).unwrap_or(0);
        let cd_offset = get32(data, at + 16).unwrap_or(0);
        if n == 0xFFFF || cd_size == u32::MAX || cd_offset == u32::MAX {
            return Err(SrcZipError("zip64 source zips are not supported".into()));
        }
    }
    // the method gate runs BEFORE any payload decodes: this reader
    // carries STORE (0) and DEFLATE (8) — anything else names its
    // entry, never a corruption report
    for (name, method) in zip::entry_methods(data).map_err(policy)? {
        if method != 0 && method != 8 {
            return Err(SrcZipError(format!(
                "source-zip entry `{name}` uses compression method {method} — this reader \
                 carries STORE and DEFLATE only"
            )));
        }
    }
    let entries = zip::read_archive(data).map_err(policy)?;
    let files: Vec<(String, Vec<u8>)> = entries
        .into_iter()
        .filter(|e| !e.name.ends_with('/'))
        .map(|e| (e.name, e.bytes))
        .collect();
    validate_grammar(&files)?;
    Ok(files)
}
/// Pack `(name, bytes)` entries into a source zip — deterministically
/// (STORE, the DOS epoch, no extra fields, order as given). The
/// placement grammar is enforced here too: the writer never emits what
/// the reader would refuse.
pub fn write_srczip(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, SrcZipError> {
    for (name, _) in entries {
        if name.is_empty() || name.len() > 0xFFFF || name.starts_with('/') || name.contains('\\') {
            return Err(SrcZipError(format!("bad source-zip entry name `{name}`")));
        }
    }
    validate_grammar(entries)?;
    zip::write_archive(entries).map_err(policy)
}

/// The placement grammar: exactly one `rut.jsonc` at the source-zip root;
/// every entry either rides a package root's three legal shapes
/// (`rut.jsonc`, `src/…`, `deps/<identity>/…`) or is inert. A `.rut`
/// outside any `src/` shell is THE refusal (the whole point of the
/// law: rut code lives under `src/`, never beside a manifest).
pub fn validate_grammar(entries: &[(String, Vec<u8>)]) -> Result<(), SrcZipError> {
    let roots = entries.iter().filter(|(n, _)| n == MANIFEST_NAME).count();
    if roots != 1 {
        return Err(SrcZipError(format!(
            "a source zip carries exactly one `{MANIFEST_NAME}` at the source-zip root (found {roots})"
        )));
    }
    for (name, _) in entries {
        check_entry(name)?;
    }
    Ok(())
}

/// One entry's placement, walked component by component: a package
/// root (the source-zip root, or inside some `deps/<identity>/`) may
/// carry `rut.jsonc`, descend into `src/` (anything legal under it),
/// descend into `deps/<identity>/` (recursively a package root), or an
/// inert file. A compiled IR artifact is never a source-zip payload:
/// deps ride as source trees.
fn check_entry(name: &str) -> Result<(), SrcZipError> {
    let comps: Vec<&str> = name.split('/').collect();
    for c in &comps {
        if c.is_empty() || c.starts_with('.') || *c == ".." {
            return Err(SrcZipError(format!(
                "source-zip entry `{name}` — component `{c}` is not a legal path part \
                 (no empty, dot, or `..` components)"
            )));
        }
    }
    // the retired compiled payload: an IR artifact never rides a
    // source zip, at any depth
    if name.ends_with(".rutbundle") {
        return Err(SrcZipError(format!(
            "source-zip entry `{name}` — not a source-zip payload; a dep rides as a source tree"
        )));
    }
    let mut at_pkg_root = true;
    let mut i = 0usize;
    while i < comps.len() {
        let c = comps[i];
        let last = i + 1 == comps.len();
        if c == MANIFEST_NAME {
            if !at_pkg_root {
                return Err(SrcZipError(format!(
                    "source-zip entry `{name}` — `{MANIFEST_NAME}` rides only at a package root"
                )));
            }
            if !last {
                return Err(SrcZipError(format!(
                    "source-zip entry `{name}` — `{MANIFEST_NAME}` is a file, not a directory"
                )));
            }
            return Ok(());
        }
        if c == SRC_DIR && !last {
            // the source shell: everything under it rides — rut
            // code's ONE home
            return Ok(());
        }
        if c == "host" && !last && at_pkg_root {
            // package-local provider artifact channel tree: the manifest
            // grammar and the bundle/pack validators enforce the exact
            // declared placement; the transport only admits the subtree.
            return Ok(());
        }
        if c == DEPS_DIR && !last && at_pkg_root {
            let ident = comps[i + 1];
            if ident.is_empty() || !is_identity(ident) {
                return Err(SrcZipError(format!(
                    "source-zip entry `{name}` — dep directories ride at \
                     `{DEPS_DIR}/<name>@<16 hex>/`"
                )));
            }
            at_pkg_root = true;
            i += 2;
            continue;
        }
        // an inert file at a package root — or a violation: a `.rut`
        // beside a manifest, a directory shaped where a file was due
        if c.ends_with(".rut") {
            return Err(SrcZipError(format!(
                "source-zip entry `{name}` — rut code rides only under a `{SRC_DIR}/` shell"
            )));
        }
        if !last {
            return Err(SrcZipError(format!(
                "source-zip entry `{name}` — inert files ride only at a package root \
                 (unexpected directory `{c}/`)"
            )));
        }
        return Ok(());
    }
    Ok(())
}

/// Rewrite a manifest for publication inside a source zip: every
/// `[deps]` row's descriptor becomes `{ "path": "<rel>" }` — the
/// `url` and external `path` values drop (the dep rides embedded at
/// that relative spot), the row keys stay, and every comment outside
/// the replaced descriptor blocks rides. The surgery is textual and
/// comment-aware; the result is RE-PARSED and compared against the
/// original (fields the rewrite does not touch must survive
/// byte-for-byte in meaning) — any drift refuses loudly: normalize the
/// manifest's dep rows and re-pack.
/// The dev-deps twin is [`rewrite_dev_deps_for_zip`] below.
pub fn rewrite_for_zip(
    text: &str,
    dep_paths: &BTreeMap<String, String>,
    missed: &[String],
) -> Result<String, SrcZipError> {
    let (original, tree) = crate::package::manifest::parse_manifest_tree_named("rut.jsonc", text)
        .map_err(|e| SrcZipError(e.to_string()))?;
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    // the deps block: each row's located value span becomes the one
    // canonical path spelling. A manifest with no `deps` object and no
    // rows to rewrite rides as-is — a leaf dep's manifest has none.
    if !dep_paths.is_empty() {
        let deps_member = tree.member("deps").ok_or_else(|| {
            SrcZipError(format!(
                "rut.jsonc has no `deps` object but the closure carries {} dep(s)",
                dep_paths.len()
            ))
        })?;
        for (spec, rel) in dep_paths {
            let member = deps_member.value.member(spec).ok_or_else(|| {
                SrcZipError(format!(
                    "rut.jsonc lost its `{spec}` dep row — the manifest and the closure disagree"
                ))
            })?;
            edits.push((
                member.value.span.clone(),
                format!("{{ \"path\": \"{rel}\" }}"),
            ));
        }
    }
    // rows the closure did not collect: a descriptor that would keep
    // pointing outside the archive — EXCEPT a RECORDED MISS (the
    // walk's url-dep ledger): its row keeps its url spelling (the zip
    // is partial but coherent — the reader mounts no group for it and
    // an unbound `use` fails at compile, the doors' signal)
    for spec in original.deps.keys() {
        if dep_paths.contains_key(spec) {
            continue;
        }
        let is_missed = original.deps[spec]
            .get("url")
            .is_some_and(|url| missed.iter().any(|m| m == url));
        if !is_missed {
            return Err(SrcZipError(format!(
                "rut.jsonc's `{spec}` dep row has no embedded tree — the closure and the \
                 manifest disagree"
            )));
        }
    }
    // the published manifest carries no registry reachability: the
    // top-level `registry` member is removed by its located span plus
    // its separator comma (`version` release metadata stays)
    if let Some(member) = tree.member("registry") {
        edits.push((member_removal(text, &member.span), String::new()));
    }
    edits.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut out = text.to_string();
    for (span, replacement) in edits {
        out.replace_range(span, &replacement);
    }
    // the re-parse gate: everything the rewrite does not touch must
    // survive (the deps rows are checked separately below — they are
    // the rewrite's own product)
    let result = crate::package::manifest::parse_manifest(&out).map_err(|e| {
        SrcZipError(format!(
            "the rewritten rut.jsonc does not parse: {e} — \
             normalize the manifest's dep rows and re-pack"
        ))
    })?;
    if result.registry.is_some() {
        return Err(SrcZipError(
            "the rewritten rut.jsonc kept its `registry` origin".into(),
        ));
    }
    let mut check = original.clone();
    check.deps = Default::default();
    check.registry = None;
    let mut expect = result.clone();
    expect.deps = Default::default();
    if check != expect {
        return Err(SrcZipError(
            "the rewritten rut.jsonc drifted from the original — normalize the manifest's \
             dep rows and re-pack"
                .into(),
        ));
    }
    // the count check: collected rows + the rows this manifest itself
    // keeps as recorded misses (url-spelled)
    let missed_here = original
        .deps
        .values()
        .filter(|d| d.get("url").is_some_and(|u| missed.iter().any(|m| m == u)))
        .count();
    if result.deps.len() != dep_paths.len() + missed_here {
        return Err(SrcZipError(
            "the rewritten rut.jsonc's dep rows and the closure disagree".into(),
        ));
    }
    for (spec, rel) in dep_paths {
        let row = result.deps.get(spec).ok_or_else(|| {
            SrcZipError(format!("the rewritten rut.jsonc lost its `{spec}` dep row"))
        })?;
        if row.get("path").map(String::as_str) != Some(rel.as_str()) || row.len() != 1 {
            return Err(SrcZipError(format!(
                "the rewritten `{spec}` row does not spell `{{ \"path\": \"{rel}\" }}`"
            )));
        }
    }
    Ok(out)
}

/// Rewrite a manifest for publication inside a source zip: each
/// `dev-deps` row's descriptor becomes the one canonical path spelling
/// (`deps/<ident>/` — the group the archive carries). A manifest
/// whose dev-deps object is missing refuses when rows exist (the
/// root's dev closure IS the archive's), and rides as-is when none
/// do. The dev-deps twin of [`rewrite_for_zip`] — the same textual,
/// comment-aware surgery, the same re-parse gate (everything the
/// rewrite does not touch must survive).
pub fn rewrite_dev_deps_for_zip(
    text: &str,
    dev_paths: &BTreeMap<String, String>,
) -> Result<String, SrcZipError> {
    // the input parses (the ONE located grammar) — the re-parse gate
    // below covers the output
    let (_original, tree) = crate::package::manifest::parse_manifest_tree_named("rut.jsonc", text)
        .map_err(|e| SrcZipError(e.to_string()))?;
    let mut out = text.to_string();
    if dev_paths.is_empty() {
        return Ok(out);
    }
    let dev_member = tree.member("dev-deps").ok_or_else(|| {
        SrcZipError(format!(
            "rut.jsonc has no `dev-deps` object but the dev closure carries {} dep(s)",
            dev_paths.len()
        ))
    })?;
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for (spec, rel) in dev_paths {
        let member = dev_member.value.member(spec).ok_or_else(|| {
            SrcZipError(format!(
                "rut.jsonc lost its `{spec}` dev-dep row — the manifest and the closure disagree"
            ))
        })?;
        edits.push((
            member.value.span.clone(),
            format!("{{ \"path\": \"{rel}\" }}"),
        ));
    }
    edits.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    for (span, replacement) in edits {
        out.replace_range(span, &replacement);
    }
    // the re-parse gate: everything the rewrite does not touch must
    // survive
    crate::package::manifest::parse_manifest_named("rut.jsonc", &out)
        .map_err(|e| SrcZipError(e.to_string()))?;
    Ok(out)
}

/// The removal range for one located member: its own span plus its
/// separator comma (the preceding comma when one exists, else the
/// following one) so the surrounding comments and members stay valid.
fn member_removal(text: &str, span: &std::ops::Range<usize>) -> std::ops::Range<usize> {
    let b = text.as_bytes();
    let mut prev = span.start;
    while prev > 0 && (b[prev - 1] as char).is_ascii_whitespace() {
        prev -= 1;
    }
    if prev > 0 && b[prev - 1] == b',' {
        return prev - 1..span.end;
    }
    let mut next = span.end;
    while next < b.len() && (b[next] as char).is_ascii_whitespace() {
        next += 1;
    }
    if next < b.len() && b[next] == b',' {
        next += 1;
    }
    span.start..next
}

fn get16(d: &[u8], at: usize) -> Option<u16> {
    d.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}
fn get32(d: &[u8], at: usize) -> Option<u32> {
    d.get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Does the tail of the data carry an end-of-central-directory
/// signature? (Scans back over a possible zip comment, ≤ 64 KiB.)
fn has_eocd(data: &[u8]) -> bool {
    const EOCD: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
    if data.len() < 22 {
        return false;
    }
    let start = data.len().saturating_sub(22 + 0xFFFF);
    (start..=data.len() - 22)
        .rev()
        .any(|i| data[i..i + 4] == EOCD)
}

/// The mechanical layer's failures become the format's diagnostics.
fn policy(e: ZipLayerError) -> SrcZipError {
    match e {
        ZipLayerError::NotAZip => {
            SrcZipError("not a zip archive (no end-of-central-directory)".into())
        }
        ZipLayerError::Checksum { name } => SrcZipError(format!(
            "corrupt source zip: entry `{name}` fails its CRC-32 check"
        )),
        ZipLayerError::UnsupportedMethod { name, method } => SrcZipError(format!(
            "source-zip entry `{name}` uses compression method {method} — this reader \
             carries STORE and DEFLATE only"
        )),
        ZipLayerError::Corrupt(what) => SrcZipError(format!("corrupt source zip: {what}")),
    }
}
