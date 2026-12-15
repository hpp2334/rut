//! The closed-world depot's suite, moved verbatim from
//! `src/mem_depot.rs`'s inline `mod tests` (the test-home law): the
//! origins law's closed-world arm, through the public face.

use rut_driver::Depot;
use rut_native::MemDepot;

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
