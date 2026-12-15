//! install's per-row visitor over the ONE closure walk.
//!
//! The walk owns the enumeration (the root manifest + every path-dep
//! manifest's `[deps]`/`[dev-deps]` rows, manifest order, cycle-guarded,
//! url rows on first sight — the dedup law: the url is the identity,
//! the first spec in collect order names it). This module owns the
//! per-row policy and the store: per-dep events through the caller's
//! [`Sink`] (`{spec} — downloading {url}` / `— downloaded (N bytes)`
//! for a miss, one `— cache hit (N bytes)` line when the depot answers),
//! sizes in plain bytes (`pack`'s style, no KiB machinery).
//! Fetches are SEQUENTIAL (the existing law) so the line-per-dep output
//! stays sane.
//!
//! The protocol per url row: the depot's dir present under the law
//! pin's address with a meta that vouches it (full sha256 == pin) ⇒
//! HIT — the body rides, no wire, no re-hash (install-time
//! verification is the only hash pass). Else MISS: GET through the
//! remote's bare door, hash the bytes (`EntryMeta::of` — the depot's
//! one hashing door; no caller hashes), and — `locked` mode — verify
//! against the law pin: a mismatch is a `~` drift row and publishes
//! NOTHING (drift never enters the store); a url the lock has no row
//! for is a `+` drift row whose bytes publish under their own hash
//! (the address is content-derived, so the entry stays internally
//! truthful — it is simply never what the lock pins). Everything else
//! publishes into the store through the depot's `put` (tmp sibling →
//! one atomic rename — the depot's own law).
//!
//! Note on the rows: in practice they carry only `[deps]` url rows —
//! `[dev-deps]` descriptors are path-only by grammar (a url there is
//! refused at parse; the design text mentioning dev-deps url rows is
//! aspirational; do not fight it).

use std::collections::BTreeMap;
use std::path::Path;

use rut_driver::{Depot, EntryMeta};

use crate::logic::deps::{
    pins, store,
    walk::{self, UrlRows},
};
use crate::logic::{Event, Sink};

/// One pass of the progress loop: the closure's url rows plus the
/// payloads and counters the validation and the summaries report.
pub(crate) struct Progress {
    /// the closure's (spec, url) rows — deduped by url, the FIRST spec
    /// in collect order names it (the lock's `pkg` column, the store
    /// address's left half, the same identity law as the rows)
    pub(crate) rows: Vec<(String, String)>,
    /// url → the pins the bytes verify to (the depot's vouch on a hit,
    /// the computed hash on a miss) — the lock install is about to
    /// write, or the law `--locked` verifies against
    pub(crate) pins: BTreeMap<String, String>,
    pub(crate) downloaded: usize,
    pub(crate) hits: usize,
    pub(crate) bytes: usize,
    /// `--locked`'s drift rows (`+` unpinned, `~` pin mismatch) — the
    /// plain lane never drifts (it IS the repair lane)
    pub(crate) drift: Vec<String>,
}

/// The progress loop `install` runs. The project's law pins come from
/// the root `rut.lock` as url → sha256; a missing or malformed lock is
/// an empty map — the plain lane repairs by rewriting (the diff sees no
/// old rows), and `--locked` never reaches here with a bad lock (it
/// parses and refuses first).
pub(crate) fn progress_loop(
    dir: &Path,
    remote: &rut_native::HttpRemote,
    locked: bool,
    events: &mut dyn Sink,
) -> Result<Progress, String> {
    let law: BTreeMap<String, String> = pins::read(dir)
        .map(|pins| {
            pins.into_iter()
                .map(|(url, pin)| (url, pin.sha256))
                .collect()
        })
        .unwrap_or_default();
    let mut out = Progress {
        rows: Vec::new(),
        pins: BTreeMap::new(),
        downloaded: 0,
        hits: 0,
        bytes: 0,
        drift: Vec::new(),
    };
    let mut fs = rut_native::Disk::new();
    let mut depot = store::depot(&mut fs);
    let mut resolve = Resolve {
        remote,
        locked,
        law: &law,
        depot: &mut depot,
        out: &mut out,
        events,
    };
    walk::walk(dir, &mut resolve)?;
    Ok(out)
}

/// The install lane's visitor over the ONE closure walk — one url row
/// resolved at its first sight. It keeps no traversal of its own.
struct Resolve<'a, 'b> {
    remote: &'a rut_native::HttpRemote,
    locked: bool,
    law: &'a BTreeMap<String, String>,
    depot: &'a mut rut_driver::FileDepot<'b>,
    out: &'a mut Progress,
    events: &'a mut dyn Sink,
}

impl UrlRows for Resolve<'_, '_> {
    fn url_row(&mut self, spec: &str, url: &str) -> Result<(), String> {
        self.resolve_row(spec, url)
    }
}

impl Resolve<'_, '_> {
    /// Resolve ONE url row: the depot hit (the law pin vouches) or the
    /// wire, then — `locked` — the drift law, then the publish.
    fn resolve_row(&mut self, spec: &str, url: &str) -> Result<(), String> {
        let law_pin = self.law.get(url);
        // the depot hit: the entry present, the meta vouching the pin
        if let Some(pin) = law_pin {
            if let Some(entry) = self.depot.entry(spec, pin, url) {
                // the hit reports the ARTIFACT's bytes — the unit the
                // download line speaks (the wire moved these bytes; the
                // staged tree is its unpacked derivative, never the count)
                let count = entry.artifact_bytes();
                self.events.event(Event::DepHit {
                    spec: spec.to_string(),
                    bytes: count,
                });
                self.out.hits += 1;
                self.out.bytes += count;
                self.out.pins.insert(url.to_string(), pin.clone());
                self.out.rows.push((spec.to_string(), url.to_string()));
                return Ok(());
            }
        }
        // the miss: the GET through the bare door, the hash, the law
        self.events.event(Event::DepDownloading {
            spec: spec.to_string(),
            url: url.to_string(),
        });
        let bytes = self.remote.get_bytes(url).map_err(|e| e.to_string())?;
        self.events.event(Event::DepDownloaded {
            spec: spec.to_string(),
            bytes: bytes.len(),
        });
        self.out.downloaded += 1;
        self.out.bytes += bytes.len();
        let hashed = EntryMeta::of(spec, url, &bytes).sha256().to_string();
        let mut publish = true;
        if self.locked {
            match law_pin {
                None => self
                    .out
                    .drift
                    .push(format!("  + {url} (dep `{spec}` has no rut.lock row)")),
                Some(pin) if *pin != hashed => {
                    self.out.drift.push(format!(
                        "  ~ {url} (dep `{spec}` pins {pin}, the fetched bytes hash to {hashed})"
                    ));
                    publish = false; // drift publishes nothing
                }
                Some(_) => {}
            }
        }
        if publish {
            store::publish(self.depot, spec, url, &bytes)?;
        }
        self.out.pins.insert(url.to_string(), hashed);
        self.out.rows.push((spec.to_string(), url.to_string()));
        Ok(())
    }
}

/// The `--locked` pre-check's rows: a collecting visitor over the ONE
/// closure walk (the same rows the resolve pass sees).
pub(crate) fn collect_rows(dir: &Path) -> Result<Vec<(String, String)>, String> {
    struct Collect(Vec<(String, String)>);
    impl UrlRows for Collect {
        fn url_row(&mut self, spec: &str, url: &str) -> Result<(), String> {
            self.0.push((spec.to_string(), url.to_string()));
            Ok(())
        }
    }
    let mut collect = Collect(Vec::new());
    walk::walk(dir, &mut collect)?;
    Ok(collect.0)
}
