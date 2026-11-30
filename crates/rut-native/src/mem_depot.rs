//! The closed-world depot — [`MemDepot`], data only: a `BTreeMap`
//! keyed by the lock's own `(name, sha, url)` triple. No law inside —
//! `put` composes the driver's hashing door and the map answers exact
//! keys (a different sha misses: the pin gate by construction). The
//! body a read answers follows the same kind law as
//! [`rut_driver::FileDepot`] (the url's artifact kind picks
//! [`rut_driver::DepBody`]): a `.zip` url carries its staged tree,
//! anything else the compiled artifact bytes.
//!
//! Call sites: the embedder worlds, the tests' primed fixtures, and
//! the interim pack lanes' closed worlds (install's validate lane
//! rides [`FileDepot`] over the real store — every resolved row is
//! already published when it validates). DIVERGENCE from [`FileDepot`]
//! (noted, by design): `put` is trivially idempotent (the map insert),
//! there is no eviction composition and no tmp/verify/rename — nothing
//! here persists, so there is nothing to make atomic; a hit is always
//! whole (the tree a `put` laid), where a disk entry's unpack tree can
//! be gutted by hand and still vouch.

use std::collections::BTreeMap;

use rut_driver::{DepBody, DepEntry, Depot, DepotError, EntryMeta};

/// One held row: the vouching record, the artifact bytes, and the
/// unpacked tree (a `.zip` url's body source).
type Row = (EntryMeta, Vec<u8>, Vec<(String, Vec<u8>)>);

/// The closed-world depot — a plain map, keyed `(name, sha, url)`.
#[derive(Debug, Default)]
pub struct MemDepot(BTreeMap<(String, String, String), Row>);

impl MemDepot {
    /// The empty world — prime it through [`Depot::put`].
    pub fn new() -> MemDepot {
        MemDepot::default()
    }

    /// Prime one row with the sha AS GIVEN (the lock's spelling — a
    /// different sha misses: the pin gate by construction). The
    /// priming door behind the closed-world fixtures and the validate
    /// lanes: `put` derives the sha from the artifact; priming NAMES
    /// it (the world answers exactly what the lock pins).
    #[allow(clippy::too_many_arguments)] // the row is exactly this shape
    pub fn prime(
        &mut self,
        name: &str,
        sha: &str,
        url: &str,
        artifact: &[u8],
        tree: &[(String, Vec<u8>)],
    ) {
        let meta = EntryMeta::with_sha(name, sha, url);
        self.0.insert(
            (name.to_string(), meta.sha256().to_string(), url.to_string()),
            (meta, artifact.to_vec(), tree.to_vec()),
        );
    }
}

impl Depot for MemDepot {
    /// The map's exact `(name, sha, url)` — a different sha misses (the
    /// pin gate by construction). The body follows the url's kind. The
    /// ORIGIN is the closed world's own key: the url IS the identity
    /// (the lock's map is keyed by it), so the seam answers the url.
    fn entry(&self, name: &str, sha: &str, url: &str) -> Option<DepEntry> {
        let (meta, artifact, tree) =
            self.0
                .get(&(name.to_string(), sha.to_string(), url.to_string()))?;
        let body = if meta.format() == "zip" {
            DepBody::Source(tree.clone())
        } else {
            DepBody::Compiled(artifact.clone())
        };
        Some(DepEntry::new(meta.clone(), body, url.to_string()))
    }

    /// The map insert — the sha derives here ([`EntryMeta::of`]) and
    /// rides back. Idempotent: the same triple inserts over itself.
    fn put(
        &mut self,
        name: &str,
        url: &str,
        artifact: &[u8],
        tree: &[(String, Vec<u8>)],
    ) -> Result<EntryMeta, DepotError> {
        let meta = EntryMeta::of(name, url, artifact);
        self.0.insert(
            (name.to_string(), meta.sha256().to_string(), url.to_string()),
            (meta.clone(), artifact.to_vec(), tree.to_vec()),
        );
        Ok(meta)
    }

    /// The map remove — `true` when the exact triple was held.
    fn remove(&mut self, name: &str, sha: &str, url: &str) -> Result<bool, DepotError> {
        Ok(self
            .0
            .remove(&(name.to_string(), sha.to_string(), url.to_string()))
            .is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// THE ORIGINS LAW, the closed world's arm: the seam ANSWERS the
    /// origin — this impl's own key, the url (the lock's map is keyed
    /// by it; the url IS the identity). Presence + shape, pinned.
    #[test]
    fn the_entry_answers_its_origin_key() {
        let mut depot = MemDepot::new();
        let url = "https://fixtures.test/ink.zip";
        let meta = depot
            .put("ink", url, b"the-bytes", &[])
            .expect("prime the world");
        let entry = depot
            .entry("ink", meta.sha256(), url)
            .expect("the vouched entry answers");
        assert_eq!(entry.origin(), url, "the origin is the impl's own key");

        // a miss answers no origin (no entry at all)
        assert!(depot
            .entry("ink", meta.sha256(), "https://other/ink.zip")
            .is_none());
    }
}
