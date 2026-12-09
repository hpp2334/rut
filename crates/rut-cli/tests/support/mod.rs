//! The crate's one test-fixture home: a scratch `RUT_HOME` guard, the
//! project writers, and the store's layout observers — no test module
//! defines its own copy.
//!
//! The layout twins below are observation only: the address law is
//! `FileDepot`'s private layout, so the prod lanes never spell it; the
//! fixtures spell it to OBSERVE what the depot laid.

use std::path::{Path, PathBuf};

use rut_driver::{Depot, EntryMeta};

use crate::logic::deps::store;

/// A test's scratch directory.
pub(crate) fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-cache-{tag}"))
}

/// A temp `$RUT_HOME` for the test's lifetime — the store lanes never
/// touch the real `~/.rut`. Mutating the process env here is safe
/// under nextest's one-process-per-test model (the suite's runner),
/// which is the only runner this repo uses.
pub(crate) struct Home(rut_testkit::Scratch);

impl Home {
    pub(crate) fn new(tag: &str) -> Home {
        let d = scratch(tag);
        std::env::set_var("RUT_HOME", &*d);
        Home(d)
    }

    /// The scratch home's directory.
    pub(crate) fn dir(&self) -> &Path {
        &self.0
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        std::env::remove_var("RUT_HOME");
    }
}

/// Write `text` at `dir/rel`, creating the parents.
pub(crate) fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

// ---- the layout twins (observation only) ----
//
// The address law is `FileDepot`'s private layout; the prod lanes
// never spell it (the depot owns the reads). These fixtures spell
// it only to OBSERVE what the depot laid — the same twins the
// url-deps suite keeps.

/// `<name>@<sha256[:16]>` — the pin IS the address, lowercase.
pub(crate) fn store_dir(name: &str, pin: &str) -> String {
    let pin = pin.to_ascii_lowercase();
    format!("{name}@{}", &pin[..pin.len().min(16)])
}

/// `<rut_home>/deps` — the store root.
pub(crate) fn store_root() -> PathBuf {
    PathBuf::from(rut_native::rut_home()).join("deps")
}

/// The store dir for one pinned row: `<deps>/<spec>@<pin16>/`.
pub(crate) fn store_dep_dir(spec: &str, pin: &str) -> PathBuf {
    store_root().join(store_dir(spec, pin))
}

/// A dep dir's meta, parsed — `None` on any absence or parse
/// refusal.
pub(crate) fn store_meta_of(dir: &Path) -> Option<EntryMeta> {
    let text = std::fs::read_to_string(dir.join("meta.json")).ok()?;
    EntryMeta::parse(&text).ok()
}

/// The depot's vouching read over the real home — the staged tree
/// (the read lane's twin of the store hit: the meta vouches, the
/// reader never re-hashes).
pub(crate) fn store_hit(spec: &str, url: &str, pin: &str) -> Option<Vec<(String, Vec<u8>)>> {
    let mut fs = rut_native::Disk::new();
    let depot = store::depot(&mut fs);
    depot.entry(spec, pin, url).map(|e| e.tree().to_vec())
}

/// A leaf package packed through the one packer — the served source
/// zip.
pub(crate) fn leaf_zip(tag: &str, name: &str, body: &str) -> Vec<u8> {
    let dir = scratch(tag);
    write(&dir, "rut.jsonc", &format!(r#"{{"name": "{name}"}}"#));
    write(&dir, "src/mod.rut", body);
    let fs = rut_native::Disk::new();
    let depot = rut_native::MemDepot::new();
    rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&dir.to_string_lossy())
        .expect("pack the leaf")
        .bytes()
        .to_vec()
}

/// A hello-world package directory.
#[allow(dead_code)] // the fixture home's shape, kept for the lanes that need a project
pub(crate) fn hello_world(tag: &str) -> rut_testkit::Scratch {
    let dir = scratch(tag);
    write(&dir, "rut.jsonc", r#"{"name": "hello"}"#);
    write(&dir, "src/mod.rut", "entry fn main() -> nil { return; }\n");
    dir
}

/// A project whose lock pins `rows` — the eviction law's input
/// (the poisoning entry is always lock-referenced).
pub(crate) fn locked_project(tag: &str, rows: &[(&str, &str, &str)]) -> rut_testkit::Scratch {
    let dir = scratch(tag);
    write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
    write(&dir, "src/mod.rut", "entry fn main() -> nil { return; }\n");
    let lock = rut_driver::LockFile::from_rows(
        rows.iter()
            .map(|(pkg, url, sha)| rut_driver::LockRow {
                pkg: (*pkg).into(),
                url: (*url).into(),
                sha256: (*sha).into(),
            })
            .collect(),
    );
    write(&dir, "rut.lock", &rut_driver::render_lock(&lock));
    dir
}

/// The publish lane as install spells it: the tree derived from the
/// artifact bytes, then the depot's `put` — one lane, the store's own
/// door.
#[allow(dead_code)] // the fixture's publish door; store's own tests call it directly
pub(crate) fn publish(
    depot: &mut rut_driver::FileDepot<'_>,
    spec: &str,
    url: &str,
    bytes: &[u8],
) -> Result<EntryMeta, String> {
    store::publish(depot, spec, url, bytes)
}
