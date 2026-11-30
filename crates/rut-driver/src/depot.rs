//! WALL 2 · the deps seam — the concept: where deps are PUT, and read
//! back with their metadata. CRUD, no keys on the trait face, and the
//! vocabulary is the LOCK's own: entries are addressed by
//! `(name, sha, url)` — the full sha the lock carries; the pin16
//! dir-name cut is [`FileDepot`]'s PRIVATE layout business, spelled
//! nowhere else. The layout it owns:
//!
//! ```text
//! <home>/deps/<name>@<sha256[:16]>/   # a `.rutbundle` url's entry
//!   artifact.<ext>                    #   carries `.v<binary::VERSION>`
//!   meta.json                         # the verification surface
//!   unpack/                           # the extracted tree
//! ```
//!
//! PROVABLY PURE like the rest of the crate: the depot composes the
//! [`Fs`] seam's doors — no `std::fs`, no `std::path`, no env. Keys
//! are strings; the layout is private.

use crate::bundle::cache_ext;
use crate::bundle::sha256_hex;
use crate::fs::{join, Fs, FsError};

// ── the seam's layout vocabulary (PRIVATE — the one home) ────────────

/// The store root under the rut home: every pinned dep dir.
const DEPS_DIR: &str = "deps";

/// Inside a dep dir: the pinned bytes as downloaded — the extension
/// follows the url's own artifact kind ([`artifact_name`]).
const ARTIFACT_STEM: &str = "artifact";

/// Inside a dep dir: the verification surface ([`EntryMeta`]).
const META_NAME: &str = "meta.json";

/// Inside a dep dir: the extracted tree (zip entries laid verbatim,
/// bundle entries likewise — `rut.jsonc`, `src/…`, embedded dep
/// groups).
const UNPACK_DIR: &str = "unpack";

/// The only meta grammar this depot spells — an exact match at parse,
/// the same forward-compat story as rut.lock's gates: a NEW version
/// refuses loudly until this grammar learns it.
const STORE_META_FORMAT_VERSION: u64 = 1;

/// `artifact.<ext>` — the pinned bytes as downloaded; the extension
/// is the url's own artifact kind (`.zip` source transport,
/// `.rutbundle` compiled).
fn artifact_name(url: &str) -> String {
    format!("{ARTIFACT_STEM}{}", cache_ext(url))
}

/// The artifact kind the url declares — meta's `format` value: `zip`
/// (the source transport) or `rutbundle` (the compiled wire).
fn format_of(url: &str) -> &str {
    cache_ext(url).trim_start_matches('.')
}

/// `<name>@<sha256[:16]>` — the pin IS the address: derived from the
/// manifest row's name + the lock pin, lowercase (the lock stores
/// pins lowercase; an uppercase caller normalizes), truncated to 16
/// hex digits. Same inputs ⇒ same address, everywhere, forever.
fn store_dir(name: &str, pin: &str) -> String {
    let pin = pin.to_ascii_lowercase();
    let end = pin.len().min(16);
    format!("{name}@{}", &pin[..end])
}

/// The store dir for one pinned row, keyed by what determines the
/// artifact's bytes: the bare [`store_dir`] address for a SOURCE zip
/// (its bytes are toolchain-independent), the same address carrying
/// the module-binary wire VERSION for a COMPILED `.rutbundle` —
/// `futures@<pin16>.v{rut_core::binary::VERSION}`. The law: a
/// compiled dependency is served
/// only to the toolchain that wrote it — its bytes are the writing
/// compiler's output, and a reader that cannot load them must never
/// be served them, so the key names the writer the way the lock names
/// the bytes. An entry written by another toolchain lands at a
/// different address: a miss, never a load — and the next
/// `rut install` republishes under the tagged address (a store heals
/// on its next install).
fn store_dir_keyed(name: &str, pin: &str, url: &str) -> String {
    let dir = store_dir(name, pin);
    if format_of(url) == "rutbundle" {
        format!("{dir}.v{}", rut_core::binary::VERSION)
    } else {
        dir
    }
}

// ── the metadata record — the vouching law's ONE home ────────────────

/// The dep's metadata record — the vouching law's ONE home (the
/// store's `meta.json`, renamed from its raw-helper days). The
/// meta.json WIRE is [`FileDepot`]'s PRIVATE file format: `to_json`
/// (the byte-stable render, e2e-pinned) is `pub(crate)` from birth —
/// the crate hand-rolls its load-bearing bytes (the bundle wire, the
/// lock text, the manifest jsonc; the meta joins that family — NO
/// serde dep for one small private format whose bytes persist on disk
/// across toolchain versions).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryMeta {
    /// the manifest row's name — the address's left half
    name: String,
    /// the url the bytes were fetched from
    url: String,
    /// the FULL sha256, lowercase hex — the pin the bytes verify to
    sha256: String,
    /// the artifact kind: `zip` or `rutbundle`
    format: String,
    /// the meta grammar's own version — [`STORE_META_FORMAT_VERSION`]
    format_version: u64,
}

impl EntryMeta {
    /// The record of `artifact` — the ONE hashing door (the pin law's
    /// arithmetic lives behind it: a depot consumer never hashes).
    /// The door the depot impls compose.
    pub fn of(name: &str, url: &str, artifact: &[u8]) -> EntryMeta {
        EntryMeta {
            name: name.to_string(),
            url: url.to_string(),
            sha256: sha256_hex(artifact),
            format: format_of(url).to_string(),
            format_version: STORE_META_FORMAT_VERSION,
        }
    }

    /// The bare-hex read off the ONE hashing door: the sha256 of
    /// `bytes` alone, for a pin that names no entry yet (a fixture's
    /// cache key, a path derivation). The arithmetic stays
    /// `sha256_hex` (`pub(crate)`) — this read and [`EntryMeta::of`]
    /// are its whole public face.
    pub fn sha256_of(artifact: &[u8]) -> String {
        sha256_hex(artifact)
    }

    /// the manifest row's name — the address's left half
    pub fn name(&self) -> &str {
        &self.name
    }

    /// the url the bytes were fetched from
    pub fn url(&self) -> &str {
        &self.url
    }

    /// the FULL sha256, lowercase hex — the pin the bytes verify to
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// the artifact kind: `zip` or `rutbundle`
    pub fn format(&self) -> &str {
        &self.format
    }

    /// the meta grammar's own version
    pub fn format_version(&self) -> u64 {
        self.format_version
    }

    /// The impl-side constructor with the sha AS GIVEN — the
    /// fixtures' priming constructor (the closed-world depot's
    /// fixtures prime the lock's own spelling; [`EntryMeta::of`]
    /// derives). The vouching reads
    /// compare THIS field, so a primed row vouches exactly what its
    /// key names.
    pub fn with_sha(name: &str, sha: &str, url: &str) -> EntryMeta {
        EntryMeta {
            name: name.to_string(),
            url: url.to_string(),
            sha256: sha.to_ascii_lowercase(),
            format: format_of(url).to_string(),
            format_version: STORE_META_FORMAT_VERSION,
        }
    }

    /// Render the meta: fixed field order (`name`/`url`/`sha256`/
    /// `format`/`format_version`), 2-space indent, trailing newline —
    /// byte-deterministic, the rut.lock renderer's law (the same
    /// closure renders the same bytes).
    pub(crate) fn to_json(&self) -> String {
        // serde_json spells each field as a JSON string literal (escaping
        // included) — the values are plain, but the law is the law
        let field = |v: &str| serde_json::to_string(v).unwrap_or_default();
        format!(
            "{{\n  \"name\": {},\n  \"url\": {},\n  \"sha256\": {},\n  \"format\": {},\n  \
             \"format_version\": {}\n}}\n",
            field(&self.name),
            field(&self.url),
            field(&self.sha256),
            field(&self.format),
            self.format_version,
        )
    }

    /// Parse the meta: JSON (machine-written, but hand-edits load),
    /// then the value laws — the exact format_version gate, every
    /// field a string, the sha256 exactly 64 hex digits stored
    /// LOWERCASE (the lock's normalization law), the url/name/format
    /// taken as spelled.
    pub fn parse(text: &str) -> Result<EntryMeta, DepotError> {
        let root: serde_json::Value =
            serde_json::from_str(text).map_err(|e| DepotError::Meta(format!("meta.json: {e}")))?;
        let obj = root
            .as_object()
            .ok_or_else(|| DepotError::Meta("meta.json: expected a JSON object".into()))?;
        let string_field = |key: &str| -> Result<String, DepotError> {
            match obj.get(key) {
                Some(serde_json::Value::String(s)) => Ok(s.clone()),
                Some(other) => Err(DepotError::Meta(format!(
                    "meta.json: expected a string for '{key}', found {other}"
                ))),
                None => Err(DepotError::Meta(format!("meta.json: missing '{key}'"))),
            }
        };
        match obj
            .get("format_version")
            .and_then(serde_json::Value::as_u64)
        {
            Some(STORE_META_FORMAT_VERSION) => {}
            Some(other) => {
                return Err(DepotError::Meta(format!(
                    "meta.json: format_version: expected {STORE_META_FORMAT_VERSION}, found {other}"
                )));
            }
            None => {
                return Err(DepotError::Meta(
                    "meta.json: format_version: expected an integer, found nothing".into(),
                ));
            }
        }
        let name = string_field("name")?;
        let url = string_field("url")?;
        let format = string_field("format")?;
        let sha256 = string_field("sha256")?;
        if sha256.len() != 64 || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(DepotError::Meta(format!(
                "meta.json: sha256: must be 64 hex digits, found '{sha256}'"
            )));
        }
        Ok(EntryMeta {
            name,
            url,
            sha256: sha256.to_ascii_lowercase(),
            format,
            format_version: STORE_META_FORMAT_VERSION,
        })
    }
}

// ── the depot contract ───────────────────────────────────────────────

/// The depot seam — CRUD, no keys: the trait's whole face is
/// [`Depot::entry`] (the metadata + the body, vouching the pin),
/// [`Depot::put`], [`Depot::remove`]. NO address door is public
/// anywhere — the layout is [`FileDepot`]'s private law. There is no
/// Update door: entries are content-addressed and immutable; a new
/// pin IS a new entry. THE RECEIVER LAW: reads take `&self`, mutators
/// take `&mut self` — no interior mutability in any prod impl
/// (`FileDepot` is stateless — its mutation rides the [`Fs`] seam,
/// and `&mut` here is the trait's truth-telling, which the impl
/// satisfies trivially).
pub trait Depot {
    /// Read: one pinned dep — its metadata and its body — if this
    /// depot holds it and the metadata vouches the sha. Any absence
    /// or refusal along the way is a MISS (`None`), never a failure.
    /// The entry answers its ORIGIN too ([`DepEntry::origin`]) — the
    /// store key the entry was read from, in the impl's own shape —
    /// so a consumer never re-derives the layout.
    fn entry(&self, name: &str, sha: &str, url: &str) -> Option<DepEntry>;

    /// Create: publish one pinned dep — the artifact bytes + its
    /// unpacked tree. The sha is DERIVED here ([`EntryMeta::of`]) and
    /// rides back to the caller (the lock render, the verify).
    /// Idempotent; atomic per the impl's law. Read-only hosts never
    /// call it.
    fn put(
        &mut self,
        name: &str,
        url: &str,
        artifact: &[u8],
        tree: &[(String, Vec<u8>)],
    ) -> Result<EntryMeta, DepotError>;

    /// Delete: evict one pinned dep. `true` when it was held.
    fn remove(&mut self, name: &str, sha: &str, url: &str) -> Result<bool, DepotError>;
}

/// One held dep — the url's kind picks the body (the meta's `format`).
pub struct DepEntry {
    meta: EntryMeta,
    body: DepBody,
    /// the ARTIFACT's byte length — the bytes the url delivered (the
    /// body is its derivative: a compiled body IS the artifact, a
    /// source tree its unpack)
    artifact_bytes: usize,
    /// the ORIGIN — the store key the entry was read from, the seam's
    /// ANSWER (the origins law): a [`FileDepot`] spells the
    /// home-relative `deps/<name>@<pin16>` (the pin16 cut stays
    /// inside the impl — the key arrives already cut), the closed
    /// world its own key (the url). Consumers read it off the entry
    /// and its carriers; none re-derives the layout.
    origin: String,
}

impl DepEntry {
    /// the impl-side constructor — every [`Depot`] impl (native's
    /// `MemDepot` included) builds its `entry` yield through this
    /// door; the fields stay private (a call site can never poke a
    /// record it did not build). The artifact count derives from the
    /// body here — exact for a compiled body (it IS the artifact);
    /// an impl holding the artifact bytes states the true count
    /// through [`DepEntry::with_artifact_bytes`]. `origin` is the
    /// impl's OWN key for the entry (see the field's doc) — the
    /// `entry` that computes the dir computes it in the same breath.
    pub fn new(meta: EntryMeta, body: DepBody, origin: String) -> DepEntry {
        let artifact_bytes = match &body {
            DepBody::Compiled(bytes) => bytes.len(),
            DepBody::Source(tree) => tree.iter().map(|(_, b)| b.len()).sum(),
        };
        DepEntry {
            meta,
            body,
            artifact_bytes,
            origin,
        }
    }

    /// The impl-side constructor that STATES the artifact: for the
    /// impls holding the artifact bytes, the ARTIFACT's length rides
    /// beside the body — never re-derived from the body's shape.
    pub fn with_artifact_bytes(
        meta: EntryMeta,
        body: DepBody,
        artifact_bytes: usize,
        origin: String,
    ) -> DepEntry {
        DepEntry {
            meta,
            body,
            artifact_bytes,
            origin,
        }
    }

    /// the vouching record
    pub fn meta(&self) -> &EntryMeta {
        &self.meta
    }

    /// the held bytes — the url's kind picks the shape
    pub fn body(&self) -> &DepBody {
        &self.body
    }

    /// the ORIGIN — the store key the entry was read from (the seam's
    /// answer; the field's doc spells the per-impl shapes)
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// the ARTIFACT's byte length — the bytes the url delivered, the
    /// unit every byte reporter speaks (the download line, the cache
    /// hit). A source tree's unpacked total is the artifact's
    /// derivative, never the reported unit.
    pub fn artifact_bytes(&self) -> usize {
        self.artifact_bytes
    }
}

/// The body behind a [`DepEntry`]: a source zip's tree entries laid
/// flat (archive-relative keys), or a compiled bundle's artifact
/// bytes.
#[derive(Debug)]
pub enum DepBody {
    /// the extracted tree — `(archive-relative key, bytes)` pairs
    Source(Vec<(String, Vec<u8>)>),
    /// the compiled wire, as published
    Compiled(Vec<u8>),
}

/// The depot seam's error — thiserror, the workspace idiom.
#[derive(Debug, thiserror::Error)]
pub enum DepotError {
    /// the seam's own failure (a write, a rename, an eviction)
    #[error("{0}")]
    Io(#[from] FsError),
    /// a malformed `meta.json` — today's texts, verbatim
    #[error("{0}")]
    Meta(String),
    /// a tree entry refusing its archive-relative key (the bundle-key
    /// law: no `..`, no absolute — every laid path a safe join)
    #[error("{0}")]
    Tree(String),
}

/// The depot over an [`Fs`] — the ONE layout home, keys PRIVATE
/// (see the module doc). Holds the fs EXCLUSIVELY (`&'a mut dyn Fs`):
/// `entry` reborrows it read-only, `put`/`remove` ride the write
/// half — they work iff the backing fs writes (the editor's refuses;
/// the env's no-write contract is untouched). THE STATELESS-MEDIA
/// LAW: the disk impls are stateless, so a lane composing a reader
/// and a depot passes TWO instances (a second `Disk::new()` IS the
/// same medium); the stateful fake sequences its borrows
/// test-side.
pub struct FileDepot<'a> {
    fs: &'a mut dyn Fs,
    home: String,
}

impl<'a> FileDepot<'a> {
    /// The depot at `home` over `fs` — there is no default home (a
    /// wrong depot cannot be spelled; a forgotten one does not
    /// compile). The native host half derives the home from env
    /// (`rut_native::rut_home()`).
    pub fn at(fs: &'a mut dyn Fs, home: &str) -> FileDepot<'a> {
        FileDepot {
            fs,
            home: home.to_string(),
        }
    }

    /// The entry's address — `<home>/deps/<name>@<pin16>[.v<wire>]>`.
    /// PRIVATE: the pin16 cut lives here and nowhere else.
    fn entry_dir(&self, name: &str, sha: &str, url: &str) -> String {
        join(
            &join(&self.home, DEPS_DIR),
            &store_dir_keyed(name, sha, url),
        )
    }

    /// The vouching read — the dir's `meta.json` parsed AND vouching
    /// the given sha. `None` on any absence or refusal: a missing,
    /// unreadable, or corrupt meta is a miss, never a failure. A
    /// reader never re-hashes the artifact: install-time verification
    /// is the only hash pass, and this file is what it vouched.
    fn vouching_meta(&self, name: &str, sha: &str, url: &str) -> Option<EntryMeta> {
        let text = self
            .fs
            .read(&join(&self.entry_dir(name, sha, url), META_NAME))
            .ok()?;
        let text = String::from_utf8(text).ok()?;
        let meta = EntryMeta::parse(&text).ok()?;
        (meta.sha256 == sha).then_some(meta)
    }
}

impl Depot for FileDepot<'_> {
    fn entry(&self, name: &str, sha: &str, url: &str) -> Option<DepEntry> {
        let meta = self.vouching_meta(name, sha, url)?;
        let dir = self.entry_dir(name, sha, url);
        // the ORIGIN — computed where the dir is: the home-relative
        // store key `deps/<name>@<pin16>` (the BARE pin16 cut, the
        // same key `rut install` publishes to — the wire-tagged
        // physical dir is the layout's business, the origin names the
        // address). The cut stays INSIDE this impl: the key rides the
        // entry already cut, consumers never re-derive the layout.
        let origin = join(DEPS_DIR, &store_dir(name, sha));
        // the artifact rides EVERY entry (`put` lays it beside the
        // meta) — read ONCE here: the compiled arm's body IS these
        // bytes, and its length is the entry's ARTIFACT count (the
        // unit every byte reporter speaks). An entry without its
        // artifact is gutted — a miss, never a half answer.
        let artifact = self.fs.read(&join(&dir, &artifact_name(url))).ok()?;
        let artifact_bytes = artifact.len();
        let body = match meta.format.as_str() {
            "zip" => {
                // the extracted tree, laid flat under unpack/
                let mut entries = Vec::new();
                collect_tree(
                    self.fs,
                    &join(&dir, UNPACK_DIR),
                    &join(&dir, UNPACK_DIR),
                    &mut entries,
                )
                .ok()?;
                DepBody::Source(entries)
            }
            _ => DepBody::Compiled(artifact),
        };
        Some(DepEntry::with_artifact_bytes(
            meta,
            body,
            artifact_bytes,
            origin,
        ))
    }

    fn put(
        &mut self,
        name: &str,
        url: &str,
        artifact: &[u8],
        tree: &[(String, Vec<u8>)],
    ) -> Result<EntryMeta, DepotError> {
        // the sha derives HERE — the caller never hashes (the returned
        // meta rides back to the lock render and the verify)
        let meta = EntryMeta::of(name, url, artifact);
        let dir = self.entry_dir(name, &meta.sha256, url);
        // idempotent: a present dir whose meta vouches the pin ⇒ skip
        // (a concurrent install published the same bytes)
        if self.vouching_meta(name, &meta.sha256, url).is_some() {
            return Ok(meta);
        }
        // absent, unreadable, corrupt, or vouching a different pin:
        // the rename needs the address clear — corrupt-by-definition
        // poisons out (the composed eviction, best-effort)
        let _ = evict_dir(self.fs, &dir);
        // the tmp sibling fills first — the whole dir lands by ONE rename
        let addr = store_dir_keyed(name, &meta.sha256, url);
        let tmp = join(
            &join(&self.home, DEPS_DIR),
            &format!(".{addr}.tmp-{}", std::process::id()),
        );
        let _ = evict_dir(self.fs, &tmp);
        self.fs.write(&join(&tmp, &artifact_name(url)), artifact)?;
        self.fs
            .write(&join(&tmp, META_NAME), meta.to_json().as_bytes())?;
        for (entry_name, entry_bytes) in tree {
            // archive-relative keys only (no `..`, no absolute) — the
            // driver's bundle-key law; every path a safe join
            let key = crate::bundle::bundle_key(entry_name)
                .map_err(|e| DepotError::Tree(format!("{url}: {e}")))?;
            self.fs
                .write(&join(&join(&tmp, UNPACK_DIR), &key), entry_bytes)?;
        }
        match self.fs.rename(&tmp, &dir) {
            Ok(()) => {}
            // a concurrent publish won the rename — it carried the same
            // pin ⇒ the same verified bytes ⇒ idempotently done
            Err(_) if self.vouching_meta(name, &meta.sha256, url).is_some() => {
                let _ = evict_dir(self.fs, &tmp);
            }
            Err(e) => {
                let _ = evict_dir(self.fs, &tmp);
                return Err(e.into());
            }
        }
        Ok(meta)
    }

    fn remove(&mut self, name: &str, sha: &str, url: &str) -> Result<bool, DepotError> {
        // held = the dir's meta vouches the pin (the identity — a dir
        // without its vouch is not an entry; a corrupt meta matches
        // nothing, exactly as the old scan-and-match never matched it)
        if self.vouching_meta(name, sha, url).is_none() {
            return Ok(false);
        }
        let dir = self.entry_dir(name, sha, url);
        evict_dir(self.fs, &dir)?;
        Ok(true)
    }
}

/// The composed eviction — leaves first, then the empty dirs
/// bottom-up (the seam's `remove_dir` is EMPTY-only; whole-entry
/// deletion is this composition, not a seam door). Best-effort
/// callers ignore the result.
fn evict_dir(fs: &mut dyn Fs, dir: &str) -> Result<(), FsError> {
    for stat in fs.list(dir)? {
        let key = join(dir, stat.name());
        if stat.is_dir() {
            evict_dir(fs, &key)?;
        } else {
            fs.remove_file(&key)?;
        }
    }
    fs.remove_dir(dir)
}

/// The tree read behind [`DepEntry::body`]`::Source` — the unpack
/// tree's entries, laid flat with archive-relative keys.
fn collect_tree(
    fs: &dyn Fs,
    root: &str,
    dir: &str,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), FsError> {
    for stat in fs.list(dir)? {
        let key = join(dir, stat.name());
        if stat.is_dir() {
            collect_tree(fs, root, &key, out)?;
        } else {
            let rel = key
                .strip_prefix(root)
                .unwrap_or(&key)
                .trim_start_matches('/')
                .to_string();
            out.push((rel, fs.read(&key)?));
        }
    }
    Ok(())
}
