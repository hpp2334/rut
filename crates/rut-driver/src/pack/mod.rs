//! The packer — the driver's PURE half: the directory's ONE door.
//! [`Packer::pack`] owns the dir→program conversion: the manifest
//! gates, the closure walk (the DISCOVERY engine, `walk` — over the
//! [`Fs`] and [`Depot`] seams), the dev tables, and the SOURCE ZIP
//! emission — the FS half of the reads lives in `dir`. A program's
//! origins are the wire ([`crate::Bundle::parse`]) and hands
//! ([`crate::Bundle::builder`]); a DIRECTORY becomes a program by
//! packing it and parsing the bytes back. Same input directory ⇒
//! byte-identical artifact.
//!
//! The code is SOURCE ONLY: every package rides as its source tree
//! (`rut.jsonc` + `src/`), the closure embedded under `deps/` — there
//! is no compiled wire, no `.rutc`, no symbol sidecar. A `[deps]` row
//! may pin a **url**: the pinned source entry the [`Depot`] serves and
//! the pack stages verbatim; a miss is RECORDED at the mount door and
//! the walk continues (a partial but coherent program — the unbound
//! `use` fails at compile with the NoModule diagnostic), carrying the
//! rows on [`Packed::missing`] — no fetch lane exists here.
//!
//! Groups stage at `deps/<name>@<fp16>/` — the package's CONTENT
//! IDENTITY, fingerprinted over its own staged source set (the four
//! canonical names among the staged entries, fixed order, absent
//! skipped). Same source ⇒ same identity: a repack of the same group
//! lands at the same dirname, and two identities of one name coexist
//! side by side.
//!
//! Refusals (never guesses): cycles and name collisions — the graph's
//! own laws, surfaced as pack errors. Source sharing stays what it
//! always was outside bundles: a directory (`rut run <dir>`).

mod dir;
mod error;
mod walk;

pub(crate) use error::LoadError;
pub use error::PackError;

use std::collections::BTreeMap;

use crate::bundle::{parse_manifest, SrcZipError};
use crate::depot::Depot;
use crate::fs::Fs;
use crate::program::MissingDep;

/// What the packer emits: the artifact bytes and the walk's url-dep
/// miss ledger (the editor's per-dep hints), plus the origins the url
/// hits mounted from (the seam's answers — the editor's per-dep reads).
pub struct Packed {
    bytes: Vec<u8>,
    missing: Vec<MissingDep>,
    /// spec → the origin key the depot seam answered for the url hit
    /// that mounted it. IN-MEMORY ONLY — never wire data (the missing
    /// ledger's law: pre-parse, no `format_version` change, no
    /// archive bytes change).
    origins: BTreeMap<String, String>,
}

impl Packed {
    /// The artifact bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The walk's recorded misses — why a declared dep or child mod
    /// did not mount. A source pack continues past them (a partial but
    /// coherent program: the unbound `use` fails at compile with the
    /// NoModule diagnostic).
    pub fn missing(&self) -> &[MissingDep] {
        &self.missing
    }

    /// The origin key one url dep mounted from — the DEPOT SEAM's
    /// answer ([`crate::depot::DepEntry::origin`]: a
    /// [`crate::depot::FileDepot`] spells the home-relative
    /// `deps/<name>@<pin16>` — the same key `rut install` publishes
    /// to — the closed world its own key), recorded by the walk on
    /// the hit and carried here. The editor reads origins from this
    /// door and never re-derives the store layout. NOT wire data —
    /// the packer's in-memory yield (the missing ledger's law).
    /// `None` for a dep that mounted from no depot entry (a path dep,
    /// a recorded miss, the root itself).
    pub fn origin_of(&self, spec: &str) -> Option<&str> {
        self.origins.get(spec).map(String::as_str)
    }

    /// The one constructor — the pack lane's yield.
    pub(crate) fn new(
        bytes: Vec<u8>,
        missing: Vec<MissingDep>,
        origins: BTreeMap<String, String>,
    ) -> Packed {
        Packed {
            bytes,
            missing,
            origins,
        }
    }
}

/// The pack — FROZEN: the seams, ready for its one act.
/// (The same capsule law: composed only through [`Packer::builder()`].)
pub struct Packer<'a> {
    fs: &'a dyn Fs,
    depot: &'a dyn Depot,
}

impl<'a> Packer<'a> {
    /// The compose lane's entry — the standard builder door; the
    /// seams ride the entry (the requireds, like `Pkg::builder`'s
    /// name/src/mode).
    pub fn builder(fs: &'a dyn Fs, depot: &'a dyn Depot) -> PackerBuilder<'a> {
        PackerBuilder { fs, depot }
    }

    /// Pack the directory at `dir` into a deterministic SOURCE ZIP:
    /// `rut.jsonc` (rewritten: every dep row points inside at
    /// `deps/<name>@<fp16>`) + `src/**` + every dep embedded under
    /// `deps/`. Url deps ride the depot lane — a miss is RECORDED and
    /// the walk continues (a partial but coherent program); the rows
    /// ride [`Packed::missing`]. The root's `rut.lock` pins are law at
    /// the mount door, read through the seam.
    pub fn pack(self, dir: &str) -> Result<Packed, PackError> {
        dir::pack_source(self.fs, self.depot, dir)
    }
}

/// The pack's compose lane — freeze.
pub struct PackerBuilder<'a> {
    fs: &'a dyn Fs,
    depot: &'a dyn Depot,
}

impl<'a> PackerBuilder<'a> {
    /// Freeze — the fixed pack.
    pub fn build(self) -> Packer<'a> {
        Packer {
            fs: self.fs,
            depot: self.depot,
        }
    }
}

// ---- the source-zip manifest surgery -----------------------------------
// (moved home from `bundle::srczip`: ONE home per wire format — the
// publication rewrites live beside the packer that emits them)

/// Rewrite a manifest for publication inside a source zip: each
/// `dev-deps` row's descriptor becomes the one canonical path spelling
/// (`deps/<ident>/` — the group the archive carries). A manifest
/// whose dev-deps object is missing refuses when rows exist (the
/// root's dev closure IS the archive's), and rides as-is when none
/// do. The dev-deps twin of
/// [`crate::bundle::srczip::rewrite_for_zip`] — the same textual,
/// comment-aware surgery, the same re-parse gate (everything the
/// rewrite does not touch must survive).
pub(crate) fn rewrite_dev_deps_for_zip(
    text: &str,
    dev_paths: &BTreeMap<String, String>,
) -> Result<String, SrcZipError> {
    // the input parses (the ONE grammar) — the re-parse gate below
    // covers the output
    parse_manifest(text).map_err(|e| SrcZipError(format!("rut.jsonc: {e}")))?;
    let mut out = text.to_string();
    if dev_paths.is_empty() {
        return Ok(out);
    }
    let deps_span = crate::bundle::srczip::find_object_row(&out, "dev-deps").ok_or_else(|| {
        SrcZipError(format!(
            "rut.jsonc has no `dev-deps` object but the dev closure carries {} dep(s)",
            dev_paths.len()
        ))
    })?;
    let deps_text = &out[deps_span.clone()];
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for (spec, rel) in dev_paths {
        let desc = crate::bundle::srczip::find_object_row(deps_text, spec).ok_or_else(|| {
            SrcZipError(format!(
                "rut.jsonc lost its `{spec}` dev-dep row — the manifest and the closure disagree"
            ))
        })?;
        let abs = deps_span.start + desc.start..deps_span.start + desc.end;
        edits.push((abs, format!("{{ \"path\": \"{rel}\" }}")));
    }
    edits.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    for (span, replacement) in edits {
        out.replace_range(span, &replacement);
    }
    // the re-parse gate: everything the rewrite does not touch must
    // survive
    parse_manifest(&out).map_err(|e| SrcZipError(format!("rut.jsonc: {e}")))?;
    Ok(out)
}
