//! The example's gate: drive the moderator through the typed `Plugin`
//! surface and assert the exact transcript — `cargo test --workspace`
//! runs it. The plugin loads from a module directory (`plugin/rut.jsonc`)
//! and from a packed `.rutbundle`; both forms must behave
//! identically.

use std::path::Path;

use plugin::Plugin;
use rut_driver::{Depot as _, FileDepot};

/// The pack lane with the url dep's bytes primed from the committed
/// artifacts — dist/std-v20 plays the depot: a scratch `FileDepot` is
/// primed (the stand-in for the GET), so the gate cannot network by
/// construction. The rode-along law carries the pouch group inside
/// the output.
fn pack_seeded() -> Result<Vec<u8>, String> {
    let d = dir();
    // the depot root is a `Scratch`: each call gets its own directory
    // (the tests run in parallel threads, so the prime never races a
    // sibling) and it dies when this function returns
    let cache = rut_testkit::Scratch::new("03-plugin-cache");
    let manifest_text =
        std::fs::read_to_string(d.join("rut.jsonc")).map_err(|e| format!("rut.jsonc: {e}"))?;
    let manifest = rut_driver::bundle::parse_manifest(&manifest_text).map_err(|e| e.to_string())?;
    let dist = d.join("../../../dist/std-v20");
    let fs = rut_native::Disk::new();
    let mut depot_fs = rut_native::Disk::new();
    let mut depot = FileDepot::at(&mut depot_fs, &cache.to_string_lossy());
    for desc in manifest.deps.values() {
        let Some(url) = desc.get("url") else { continue };
        let artifact = url.rsplit('/').next().unwrap_or_default();
        let bytes = std::fs::read(dist.join(artifact)).map_err(|e| {
            format!("the committed artifact is the depot — cannot read {artifact}: {e}")
        })?;
        let tree = match rut_native::cache_ext(url) {
            ".zip" => rut_driver::bundle::read_srczip(&bytes).map_err(|e| format!("{url}: {e}"))?,
            _ => rut_driver::bundle::Bundle::parse(&bytes)
                .map_err(|e| format!("{url}: {e}"))?
                .entries()
                .to_vec(),
        };
        let spec = artifact
            .rsplit_once('.')
            .map(|(stem, _)| stem.to_string())
            .unwrap_or_else(|| artifact.to_string());
        depot
            .put(&spec, url, &bytes, &tree)
            .map_err(|e| e.to_string())?;
    }
    // the packer over the primed depot: the url rows resolve through
    // `FileDepot::entry` — cache-only by construction
    rut_driver::Packer::builder(&fs, &depot)
        .mode(rut_driver::PackMode::Bin)
        .build()
        .pack(&d.to_string_lossy())
        .map(|packed| packed.bytes().to_vec())
        .map_err(|e| e.to_string())
}

fn dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/plugin"))
}

fn limits() -> rut_vm::interp::Limits {
    rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
        interrupt_every: 1024,
    }
}

fn load_dir() -> Plugin {
    prime_project_cache();
    Plugin::load(dir(), &limits()).unwrap()
}

/// Prime the plugin's HERMETIC SCRATCH depot (`<tmp>/rut-03-plugin-cache`,
/// the depot `Plugin::load` names — [`plugin::cache_root`]) from the
/// committed dist/std artifacts — the same doctrine `pack_seeded`
/// applies to the pack lane's interim flat cache: the pin's bytes are
/// the committed bytes, so the gate is hermetic by construction (the
/// CDN is only the human lane). ONCE per process: the tests run on
/// parallel threads; the depot's own publish is atomic (tmp sibling →
/// one rename), so concurrent primers are idempotent.
fn prime_project_cache() {
    static PRIMED: std::sync::Once = std::sync::Once::new();
    PRIMED.call_once(|| {
        use rut_driver::Depot as _;
        let d = dir();
        let manifest_text =
            std::fs::read_to_string(d.join("rut.jsonc")).expect("read the plugin manifest");
        let manifest = rut_driver::bundle::parse_manifest(&manifest_text).expect("parse manifest");
        let dist = d.join("../../../dist/std-v20");
        let mut depot_fs = rut_native::Disk::new();
        let mut depot =
            rut_driver::FileDepot::at(&mut depot_fs, &plugin::cache_root().to_string_lossy());
        for (spec, desc) in &manifest.deps {
            let Some(url) = desc.get("url") else { continue };
            let artifact = url.rsplit('/').next().unwrap_or_default();
            let bytes = std::fs::read(dist.join(artifact)).unwrap_or_else(|e| {
                panic!("the committed artifact is the depot — {artifact}: {e}")
            });
            let tree = match rut_native::cache_ext(url) {
                ".zip" => rut_driver::bundle::read_srczip(&bytes).expect("unzip the source zip"),
                _ => rut_driver::bundle::Bundle::parse(&bytes)
                    .expect("parse the bundle")
                    .entries()
                    .to_vec(),
            };
            depot
                .put(spec, url, &bytes, &tree)
                .expect("prime the depot");
        }
    });
}

/// The scripted session; returns `(transcript, total)`.
fn session(p: &mut Plugin) -> (Vec<String>, i64) {
    p.join("ada").unwrap();
    p.msg("ada", "hello world").unwrap();
    p.msg("ada", "!stats").unwrap();
    p.msg("bob", "hi").unwrap();
    p.msg("bob", "spam").unwrap();
    p.msg("bob", "spam").unwrap();
    p.msg("bob", "let me back in").unwrap();
    p.tick(1).unwrap();
    p.leave("ada").unwrap();
    let total = p.shutdown().unwrap();
    (p.transcript(), total)
}

fn want_transcript() -> Vec<String> {
    vec![
        "[system] *** ada joined (1 online)".to_string(),
        "[broadcast] <ada> hello world".to_string(),
        "[direct] ada: 1 online, 1 msgs, 0 mutes".to_string(),
        "[broadcast] <bob> hi".to_string(),
        "[broadcast] <bob> spam".to_string(),
        "[system] bob muted for flooding".to_string(),
        "[muted] bob".to_string(),
        "[system] [tick 1] 1 online, 3 msgs, 1 mutes".to_string(),
        "[system] ada left (0 online)".to_string(),
        "[system] shutdown: 0 online, 3 msgs, 1 mutes".to_string(),
    ]
}

#[test]
fn moderated_session_transcript() {
    let mut p = load_dir();
    let (lines, total) = session(&mut p);
    assert_eq!(lines, want_transcript());

    // every emitted line crossed the re-entrant vm.call inside `emit`
    assert_eq!(p.stats(), (10, 10));

    // the plugin counted the broadcast messages, not commands or mutes
    assert_eq!(total, 3);
}

#[test]
fn bundle_form_matches_the_directory() {
    // pack the same directory, load the bundle, run the same session
    let bytes = pack_seeded().unwrap();
    let dir = rut_testkit::Scratch::new("03-plugin-test");
    let path = dir.join("plugin.rutbundle");
    std::fs::write(&path, &bytes).unwrap();
    let mut p = Plugin::load(&path, &limits()).unwrap();
    let (lines, total) = session(&mut p);
    assert_eq!(lines, want_transcript());
    assert_eq!(total, 3);
    assert_eq!(p.stats(), (10, 10));
}

#[test]
fn packing_is_deterministic() {
    let a = pack_seeded().unwrap();
    let b = pack_seeded().unwrap();
    assert_eq!(a, b, "same directory => byte-identical bundle");
}

#[test]
fn bad_bundles_are_refused_at_load() {
    let base = rut_testkit::Scratch::new("03-plugin-ref");

    // unknown format_version — refused before anything else is read
    let manifest = r#"{"format": "rutbundle", "format_version": 99, "name": "plugin"}"#;
    let bytes = rut_driver::bundle::write_bundle(&[
        ("rut.jsonc".to_string(), manifest.as_bytes().to_vec()),
        ("mod.rut".to_string(), b"fn x() {} \n".to_vec()),
    ])
    .unwrap();
    let path = base.join("v99.rutbundle");
    std::fs::write(&path, &bytes).unwrap();
    let err = match Plugin::load(&path, &limits()) {
        Err(e) => e,
        Ok(_) => panic!("unknown format_version must refuse"),
    };
    assert!(err.msg.contains("format_version"), "{}", err.msg);

    // a corrupted payload byte fails the CRC check
    let mut bytes = pack_seeded().unwrap();
    let at = 30 + r#"{"format": "rutbundle","#.len();
    bytes[at] ^= 0x01;
    let path = base.join("corrupt.rutbundle");
    std::fs::write(&path, &bytes).unwrap();
    let err = match Plugin::load(&path, &limits()) {
        Err(e) => e,
        Ok(_) => panic!("a corrupted bundle must refuse"),
    };
    assert!(err.msg.contains("CRC"), "{}", err.msg);
}

#[test]
fn unknown_topic_is_dropped_not_trapped() {
    let mut p = load_dir();
    p.unknown().unwrap();
    assert!(p.transcript().is_empty());
    // the server keeps running after the drop
    p.join("ada").unwrap();
    assert_eq!(p.transcript().len(), 1);
}

#[test]
fn muted_user_cannot_rejoin() {
    let mut p = load_dir();
    p.join("ada").unwrap();
    p.msg("bob", "hi").unwrap();
    p.msg("bob", "x").unwrap();
    p.msg("bob", "x").unwrap(); // streak 3 -> muted
    let n = p.transcript().len();
    p.join("bob").unwrap();
    let lines = p.transcript();
    assert_eq!(lines.len(), n + 1);
    assert_eq!(
        lines.last().unwrap(),
        "[system] bob tried to rejoin while muted"
    );
}

#[test]
fn sessions_are_independent() {
    let mut a = load_dir();
    let b = load_dir();
    a.join("ada").unwrap();
    assert!(b.transcript().is_empty());
    assert_eq!(a.transcript().len(), 1);
}
