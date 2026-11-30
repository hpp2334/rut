//! The primed dep store — the face's half of the dep world.
//!
//! A browser playground cannot run `rut install` (no fs, no CLI): its
//! host acts — fetch, hash, unzip — end at [`RutLsp::prime_deps`]
//! (the ONE prime door: the host pushes resolved dep rows). This
//! module is the wasm-side consumer: the rows' store tree, served to
//! the core's dep walk THROUGH the injected env, so the walk's own
//! url lane opens exactly as it does over a real `$RUT_HOME` — the
//! same mount lanes, the same hints, the same wire answers. No host
//! re-derives the store layout anywhere: the demo's TS mirror (the
//! `<name>@<pin16>` dir math and the meta render) died behind this
//! door.
//!
//! Two facts make the served tree open:
//!
//! - the ADDRESS — `.rut/deps/<name>@<sha256[:16]>`, the walk's own
//!   spelling (`dep_walk`'s `store_dir`, anchored home `.rut`). The
//!   layer RECOGNIZES the paths the walk derives; it invents none —
//!   the address grammar's Rust producer stays the walk.
//! - the VOUCHING META — `<dir>/meta.json` carries the byte-stable
//!   record the walk's `EntryMeta::parse` verifies (fixed field
//!   order, 2-space indent, trailing newline). The driver's own
//!   renderer is `pub(crate)` and this face's only language dep is
//!   rut-lsp, so the CONSUMING half of the format lives here —
//!   re-proven on every run by the demo smoke and the extension e2e,
//!   which drive the door through the shipped artifact.
//!
//! The layer is pure read-side over the host env beneath it: rows
//! replace by identity (name + sha256 — a re-primed dep re-vouches,
//! nothing doubles), and everything the rows do not answer delegates
//! to the wrapped env — the workspace the walk also reads, the notify
//! lane, the clock.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::js_env::JsEnv;

/// the anchored home the walk spells its store paths under — the read
/// side of the same fact (`dep_walk`'s `ANCHORED_HOME`; the crate
/// never reads env, so its store paths arrive relative and THIS layer
/// answers them)
const ANCHORED_HOME: &str = ".rut";

/// inside a store dep dir: the verification surface the walk reads
/// (`dep_walk`'s `META_NAME`)
const META_NAME: &str = "meta.json";

/// inside a store dep dir: the extracted tree (`dep_walk`'s
/// `UNPACK_DIR`)
const UNPACK_DIR: &str = "unpack";

/// one resolved dep row the host pushed — a fetched, hashed, unzipped
/// url dep: the tree the walk mounts, keyed at the address its pin
/// cuts. Validated at the door ([`PrimeStore::admit`]); a row never
/// enters half-spelled.
#[derive(Debug)]
pub(crate) struct PrimedRow {
    /// the package name the zip's own manifest declares (the host
    /// parses it through the ABI's `parse_manifest` door) — the
    /// address's left half
    name: String,
    /// the url the bytes were fetched from
    url: String,
    /// the FULL sha256, lowercase hex — the pin the row vouches
    sha256: String,
    /// the zip's own entry paths → text (directory markers never
    /// enter; the walk reads utf8-lossy, so text is the honest shape)
    files: BTreeMap<String, String>,
}

/// the primed rows — the face-level store the composed env serves.
/// Face-level ON PURPOSE: dep state still reaches the core only
/// through the env the walk reads (the core's surface law holds —
/// the walk sees a store, never a message); priming mutates this
/// store between walks, never under one.
#[derive(Debug, Default)]
pub(crate) struct PrimeStore {
    rows: Vec<PrimedRow>,
}

impl PrimeStore {
    /// validate one pushed row — the door's whole law. A row whose
    /// sha is not 64 hex, whose name is empty, whose tree is empty or
    /// escapes (`..` segments, absolute or `\`-spelled entry paths)
    /// is REFUSED, so a bad host push dies loudly at the prime door,
    /// never as a confusing store hint down the walk.
    pub(crate) fn admit(
        name: &str,
        url: &str,
        sha256: &str,
        files: BTreeMap<String, String>,
    ) -> Result<PrimedRow, String> {
        if name.is_empty() {
            return Err("prime: a dep row needs a name (the store address keys on it)".into());
        }
        let sha256 = sha256.to_ascii_lowercase();
        if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!(
                "prime: dep `{name}` — sha256 must be 64 hex digits, got {sha256:?}"
            ));
        }
        if files.is_empty() {
            return Err(format!(
                "prime: dep `{name}` — a resolved row carries its tree; got none"
            ));
        }
        for key in files.keys() {
            if key.is_empty() || key.starts_with('/') || key.contains('\\') {
                return Err(format!(
                    "prime: dep `{name}` — entry path {key:?} is not a relative `/`-spelled tree path"
                ));
            }
            if key.split('/').any(|seg| seg == "..") {
                return Err(format!(
                    "prime: dep `{name}` — entry path {key:?} escapes the unpack tree"
                ));
            }
        }
        Ok(PrimedRow {
            name: name.to_string(),
            url: url.to_string(),
            sha256,
            files,
        })
    }

    /// insert one validated row — replace-by-identity (name + sha256)
    pub(crate) fn prime(&mut self, row: PrimedRow) {
        match self
            .rows
            .iter_mut()
            .find(|r| r.name == row.name && r.sha256 == row.sha256)
        {
            Some(slot) => *slot = row,
            None => self.rows.push(row),
        }
    }

    /// the store address one row mounts from — the walk's own
    /// spelling (`<anchored home>/deps/<name>@<sha256[:16]>`), the
    /// same address `rut install` publishes to
    fn dir_of(row: &PrimedRow) -> String {
        format!("{ANCHORED_HOME}/deps/{}@{}", row.name, &row.sha256[..16])
    }

    /// the bytes one path answers — the meta at the store dir, the
    /// tree under `unpack/`, nothing else (everything else delegates
    /// to the host env beneath)
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        for row in &self.rows {
            let dir = Self::dir_of(row);
            if path == format!("{dir}/{META_NAME}") {
                return Some(meta_json(&row.name, &row.url, &row.sha256).into_bytes());
            }
            if let Some(rest) = path.strip_prefix(&format!("{dir}/{UNPACK_DIR}/")) {
                return row.files.get(rest).map(|src| src.as_bytes().to_vec());
            }
        }
        None
    }

    /// does the path name a directory of the primed store? The store
    /// dir itself, its `unpack/` root, and any tree directory under
    /// it.
    fn is_dir(&self, path: &str) -> bool {
        self.rows.iter().any(|row| {
            let dir = Self::dir_of(row);
            if path == dir || path == format!("{dir}/{UNPACK_DIR}") {
                return true;
            }
            match path.strip_prefix(&format!("{dir}/{UNPACK_DIR}/")) {
                Some(rest) => row
                    .files
                    .keys()
                    .any(|k| k == rest || k.starts_with(&format!("{rest}/"))),
                None => false,
            }
        })
    }
}

/// the vouching meta's bytes — the CONSUMING half of the store's
/// verification contract (the module doc has the whole story).
/// Byte-stable: fixed field order (`name`/`url`/`sha256`/`format`/
/// `format_version`), 2-space indent, trailing newline — the shape
/// the walk's `EntryMeta::parse` reads and the driver's own render
/// lays on disk.
fn meta_json(name: &str, url: &str, sha256: &str) -> String {
    let field = |v: &str| json_string(v);
    format!(
        "{{\n  \"name\": {},\n  \"url\": {},\n  \"sha256\": {},\n  \"format\": \"zip\",\n  \
         \"format_version\": 1\n}}\n",
        field(name),
        field(url),
        field(sha256),
    )
}

/// one JSON string literal — the quote/backslash/control escapes, the
/// same spelling the driver's serde render produces (the values the
/// demo pushes are plain, but the law is the law)
fn json_string(v: &str) -> String {
    let mut out = String::with_capacity(v.len() + 2);
    out.push('"');
    for c in v.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// the composed env the core reads: the primed store answers the
/// store addresses, the host env beneath answers everything else
/// (the workspace reads, the notify lane, the clock).
pub(crate) struct PrimeIo {
    inner: JsEnv,
    store: Rc<RefCell<PrimeStore>>,
}

impl PrimeIo {
    /// wrap one host env over the shared primed store — the ONLY
    /// constructor, called by the `set_env` bridge
    pub(crate) fn new(inner: JsEnv, store: Rc<RefCell<PrimeStore>>) -> PrimeIo {
        PrimeIo { inner, store }
    }
}

impl rut_lsp::env::Io for PrimeIo {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.store
            .borrow()
            .read(path)
            .or_else(|| self.inner.read(path))
    }

    fn read_dir(&self, path: &str) -> Option<Vec<String>> {
        // the store lane reads by exact path (the walk never lists a
        // store dir) and the mod-name probe lists workspace
        // directories — the delegation is the whole answer today
        self.inner.read_dir(path)
    }

    fn is_dir(&self, path: &str) -> bool {
        self.store.borrow().is_dir(path) || self.inner.is_dir(path)
    }

    fn notify(&self, message: &str, is_error: bool) {
        self.inner.notify(message, is_error);
    }

    fn set_wake(&self, wake: rut_lsp::env::WakeFn) {
        self.inner.set_wake(wake);
    }

    fn arm_wake(&self, ms: u32) -> bool {
        self.inner.arm_wake(ms)
    }
}
