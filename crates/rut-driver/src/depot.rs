//! WALL 2 · the deps seam — the concept: where deps are PUT, and read
//! back with their metadata. CRUD, no keys on the trait face, and the
//! vocabulary is the LOCK's own: entries are addressed by
//! `(name, sha, url)` — the full sha the lock carries; the pin16
//! dir-name cut is [`FileDepot`]'s PRIVATE layout business, spelled
//! nowhere else. The layout it owns:
//!
//! ```text
//! <home>/deps/<name>@<sha256[:16]>/   # one pinned source dep
//!   artifact.zip                      #   the bytes as downloaded
//!   meta.json                         # the verification surface
//!   unpack/                           # the extracted source tree
//! ```
//!
//! ONE body: every dep is a source tree. There is no compiled dep and
//! no artifact kind to route on.
//!
//! PROVABLY PURE like the rest of the crate: the depot composes the
//! [`Fs`] seam's doors — no `std::fs`, no `std::path`, no env. Keys
//! are rooted [`Key`](crate::Key)s; the layout is private.

use crate::fs::{Fs, FsError};
use crate::key::Key;
use crate::package::identity::sha256_hex;

// ── the seam's layout vocabulary (PRIVATE — the one home) ────────────

/// The store root under the rut home: every pinned dep dir.
const DEPS_DIR: &str = "deps";

/// Inside a dep dir: the pinned bytes as downloaded — the source zip.
const ARTIFACT_NAME: &str = "artifact.zip";

/// Inside a dep dir: the verification surface ([`EntryMeta`]).
const META_NAME: &str = "meta.json";

/// Inside a dep dir: the extracted source tree (zip entries laid
/// verbatim — `rut.jsonc`, `src/…`, embedded dep groups).
const UNPACK_DIR: &str = "unpack";

/// The only meta grammar this depot spells — an exact match at parse,
/// the same forward-compat story as rut.lock's gates: a NEW version
/// refuses loudly until this grammar learns it.
const STORE_META_FORMAT_VERSION: u64 = 2;

/// `<name>@<sha256[:16]>` — the pin IS the address: derived from the
/// manifest row's name + the lock pin, lowercase (the lock stores
/// pins lowercase; an uppercase caller normalizes), truncated to 16
/// hex digits. Same inputs ⇒ same address, everywhere, forever.
fn store_dir(name: &str, pin: &str) -> String {
    let pin = pin.to_ascii_lowercase();
    let end = pin.len().min(16);
    format!("{name}@{}", &pin[..end])
}

// ── the metadata record — the vouching law's ONE home ────────────────

/// The dep's metadata record — the vouching law's ONE home (the
/// store's `meta.json`, renamed from its raw-helper days). The
/// meta.json WIRE is [`FileDepot`]'s PRIVATE file format: `to_json`
/// (the byte-stable render, e2e-pinned) is `pub(crate)` from birth —
/// the crate hand-rolls its load-bearing bytes (the source-zip wire, the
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
            format_version: STORE_META_FORMAT_VERSION,
        }
    }

    /// Render the meta: fixed field order (`name`/`url`/`sha256`/
    /// `format_version`), 2-space indent, trailing newline —
    /// byte-deterministic, the rut.lock renderer's law (the same
    /// closure renders the same bytes).
    pub(crate) fn to_json(&self) -> String {
        // serde_json spells each field as a JSON string literal (escaping
        // included) — the values are plain, but the law is the law
        let field = |v: &str| serde_json::to_string(v).unwrap_or_default();
        format!(
            "{{\n  \"name\": {},\n  \"url\": {},\n  \"sha256\": {},\n  \
             \"format_version\": {}\n}}\n",
            field(&self.name),
            field(&self.url),
            field(&self.sha256),
            self.format_version,
        )
    }

    /// Parse the meta: JSON (machine-written, but hand-edits load),
    /// then the value laws — the exact format_version gate, every
    /// field a string, the sha256 exactly 64 hex digits stored
    /// LOWERCASE (the lock's normalization law), the url/name taken as
    /// spelled.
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
            format_version: STORE_META_FORMAT_VERSION,
        })
    }
}

// ── the depot contract ───────────────────────────────────────────────

/// The depot seam — CRUD, no keys: the trait's whole face is
/// [`Depot::entry`] (the metadata + the tree, vouching the pin),
/// [`Depot::put`], [`Depot::remove`]. NO address door is public
/// anywhere — the layout is [`FileDepot`]'s private law. There is no
/// Update door: entries are content-addressed and immutable; a new
/// pin IS a new entry. THE RECEIVER LAW: reads take `&self`, mutators
/// take `&mut self` — no interior mutability in any prod impl
/// (`FileDepot` is stateless — its mutation rides the [`Fs`] seam,
/// and `&mut` here is the trait's truth-telling, which the impl
/// satisfies trivially).
pub trait Depot {
    /// Read: one pinned dep — its metadata and its source tree — if
    /// this depot holds it and the metadata vouches the sha. Any
    /// absence or refusal along the way is a MISS (`None`), never a
    /// failure. The entry answers its ORIGIN too
    /// ([`DepEntry::origin`]) — the store key the entry was read from,
    /// in the impl's own shape — so a consumer never re-derives the
    /// layout.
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

/// One held dep — the source tree the url delivered, with its
/// verification record.
pub struct DepEntry {
    meta: EntryMeta,
    tree: Vec<(String, Vec<u8>)>,
    /// the ARTIFACT's byte length — the bytes the url delivered (the
    /// tree is its unpacked derivative, never the reported unit)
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
    /// record it did not build). `artifact_bytes` is the artifact's
    /// own length (the url-delivered bytes), not the tree's sum.
    /// `origin` is the impl's OWN key for the entry (see the field's
    /// doc) — the `entry` that computes the dir computes it in the
    /// same breath.
    pub fn new(
        meta: EntryMeta,
        tree: Vec<(String, Vec<u8>)>,
        artifact_bytes: usize,
        origin: String,
    ) -> DepEntry {
        DepEntry {
            meta,
            tree,
            artifact_bytes,
            origin,
        }
    }

    /// the vouching record
    pub fn meta(&self) -> &EntryMeta {
        &self.meta
    }

    /// the source tree — `(archive-relative key, bytes)` pairs
    pub fn tree(&self) -> &[(String, Vec<u8>)] {
        &self.tree
    }

    /// the ORIGIN — the store key the entry was read from (the seam's
    /// answer; the field's doc spells the per-impl shapes)
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// the ARTIFACT's byte length — the bytes the url delivered, the
    /// unit every byte reporter speaks (the download line, the cache
    /// hit). The tree's unpacked total is the artifact's derivative,
    /// never the reported unit.
    pub fn artifact_bytes(&self) -> usize {
        self.artifact_bytes
    }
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
    /// a tree entry refusing its archive-relative key (the entry-key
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
    home: Key,
}

impl<'a> FileDepot<'a> {
    /// The depot at `home` over `fs` — there is no default home (a
    /// wrong depot cannot be spelled; a forgotten one does not
    /// compile). The native host half resolves the home from env
    /// (`rut_native::rut_home_key()` / `resolve_cwd`).
    pub fn at(fs: &'a mut dyn Fs, home: &Key) -> FileDepot<'a> {
        FileDepot {
            fs,
            home: home.clone(),
        }
    }

    /// The entry's address — `<home>/deps/<name>@<pin16>`.
    /// PRIVATE: the pin16 cut lives here and nowhere else.
    fn entry_dir(&self, name: &str, sha: &str) -> Key {
        self.home.resolve(DEPS_DIR).resolve(&store_dir(name, sha))
    }

    /// The vouching read — the dir's `meta.json` parsed AND vouching
    /// the given sha. `None` on any absence or refusal: a missing,
    /// unreadable, or corrupt meta is a miss, never a failure. A
    /// reader never re-hashes the artifact: install-time verification
    /// is the only hash pass, and this file is what it vouched.
    fn vouching_meta(&self, name: &str, sha: &str) -> Option<EntryMeta> {
        let text = self
            .fs
            .read(&self.entry_dir(name, sha).resolve(META_NAME))
            .ok()?;
        let text = String::from_utf8(text).ok()?;
        let meta = EntryMeta::parse(&text).ok()?;
        (meta.sha256 == sha).then_some(meta)
    }
}

impl Depot for FileDepot<'_> {
    fn entry(&self, name: &str, sha: &str, _url: &str) -> Option<DepEntry> {
        let meta = self.vouching_meta(name, sha)?;
        let dir = self.entry_dir(name, sha);
        // the ORIGIN — computed where the dir is: the home-relative
        // store key `deps/<name>@<pin16>` (the BARE pin16 cut, the
        // same key `rut install` publishes to). The cut stays INSIDE
        // this impl: the key rides the entry already cut, consumers
        // never re-derive the layout.
        let origin = format!("{DEPS_DIR}/{}", store_dir(name, sha));
        // the artifact rides EVERY entry (`put` lays it beside the
        // meta) — read ONCE here to answer the ARTIFACT count (the
        // unit every byte reporter speaks). An entry without its
        // artifact is gutted — a miss, never a half answer.
        let artifact = self.fs.read(&dir.resolve(ARTIFACT_NAME)).ok()?;
        let artifact_bytes = artifact.len();
        // the extracted source tree, laid flat under unpack/
        let mut tree = Vec::new();
        let unpack = dir.resolve(UNPACK_DIR);
        collect_tree(self.fs, &unpack, &unpack, &mut tree).ok()?;
        Some(DepEntry::new(meta, tree, artifact_bytes, origin))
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
        let dir = self.entry_dir(name, &meta.sha256);
        // idempotent: a present dir whose meta vouches the pin ⇒ skip
        // (a concurrent install published the same bytes)
        if self.vouching_meta(name, &meta.sha256).is_some() {
            return Ok(meta);
        }
        // absent, unreadable, corrupt, or vouching a different pin:
        // the rename needs the address clear — corrupt-by-definition
        // poisons out (the composed eviction, best-effort)
        let _ = evict_dir(self.fs, &dir);
        // the tmp sibling fills first — the whole dir lands by ONE rename
        let addr = store_dir(name, &meta.sha256);
        let tmp = self
            .home
            .resolve(DEPS_DIR)
            .resolve(&format!(".{addr}.tmp-{}", std::process::id()));
        let _ = evict_dir(self.fs, &tmp);
        self.fs.write(&tmp.resolve(ARTIFACT_NAME), artifact)?;
        self.fs
            .write(&tmp.resolve(META_NAME), meta.to_json().as_bytes())?;
        let unpack = tmp.resolve(UNPACK_DIR);
        for (entry_name, entry_bytes) in tree {
            // archive-relative keys only (no `..`, no absolute) — the
            // driver's entry-key law; every path resolves under unpack
            let key = crate::bundle::entry_key(entry_name)
                .map_err(|e| DepotError::Tree(format!("{url}: {e}")))?;
            self.fs.write(&unpack.resolve(&key), entry_bytes)?;
        }
        match self.fs.rename(&tmp, &dir) {
            Ok(()) => {}
            // a concurrent publish won the rename — it carried the same
            // pin ⇒ the same verified bytes ⇒ idempotently done
            Err(_) if self.vouching_meta(name, &meta.sha256).is_some() => {
                let _ = evict_dir(self.fs, &tmp);
            }
            Err(e) => {
                let _ = evict_dir(self.fs, &tmp);
                return Err(e.into());
            }
        }
        Ok(meta)
    }

    fn remove(&mut self, name: &str, sha: &str, _url: &str) -> Result<bool, DepotError> {
        // held = the dir's meta vouches the pin (the identity — a dir
        // without its vouch is not an entry; a corrupt meta matches
        // nothing, exactly as the old scan-and-match never matched it)
        if self.vouching_meta(name, sha).is_none() {
            return Ok(false);
        }
        let dir = self.entry_dir(name, sha);
        evict_dir(self.fs, &dir)?;
        Ok(true)
    }
}

/// The composed eviction — leaves first, then the empty dirs
/// bottom-up (the seam's `remove_dir` is EMPTY-only; whole-entry
/// deletion is this composition, not a seam door). Best-effort
/// callers ignore the result.
fn evict_dir(fs: &mut dyn Fs, dir: &Key) -> Result<(), FsError> {
    for stat in fs.list(dir)? {
        let key = dir.resolve(stat.name());
        if stat.is_dir() {
            evict_dir(fs, &key)?;
        } else {
            fs.remove_file(&key)?;
        }
    }
    fs.remove_dir(dir)
}

/// The tree read behind [`DepEntry::tree`] — the unpack tree's entries,
/// laid flat with archive-relative keys.
fn collect_tree(
    fs: &dyn Fs,
    root: &Key,
    dir: &Key,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), FsError> {
    for stat in fs.list(dir)? {
        let key = dir.resolve(stat.name());
        if stat.is_dir() {
            collect_tree(fs, root, &key, out)?;
        } else {
            let rel = key
                .as_str()
                .strip_prefix(root.as_str())
                .unwrap_or(key.as_str())
                .trim_start_matches('/')
                .to_string();
            out.push((rel, fs.read(&key)?));
        }
    }
    Ok(())
}
