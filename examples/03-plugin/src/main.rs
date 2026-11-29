//! 03-plugin — a chat-room server (Rust) with a rut moderator plugin.
//!
//! The host fires events (`join`/`msg`/`leave`/`tick`) into the exports
//! the plugin subscribed; the plugin's decisions come back through the
//! host's bus box — each `emit` re-entering rut to format the wire line
//! while the emitting handler is still parked mid-op.
//!
//! The plugin loads twice from the same source: as a module **directory**
//! (`plugin/rut.jsonc`) and as a packed **`.rutbundle`** produced by
//! `rut_native::pack_dir` — the two forms of one contract.
//! Both run the identical scripted session; the transcript printed at
//! the end is what `tests/session.rs` asserts.

use std::future::Future;
use std::path::Path;

use rut_vm::interp::Limits;

fn limits() -> Limits {
    Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
        interrupt_every: 1024,
    }
}

/// The scripted session, driven entirely through `Plugin`'s typed methods.
fn session(p: &mut plugin::Plugin) -> i64 {
    p.join("ada").unwrap();
    p.msg("ada", "hello world").unwrap();
    p.msg("ada", "!stats").unwrap(); // a command — answered on `direct`
    p.msg("bob", "hi").unwrap();
    p.msg("bob", "spam").unwrap(); // streak 2
    p.msg("bob", "spam").unwrap(); // streak 3 -> muted
    p.msg("bob", "let me back in").unwrap(); // -> the muted sink
    p.tick(1).unwrap();
    p.leave("ada").unwrap();
    p.unknown().unwrap(); // no handler: logged, no trap
    p.shutdown().unwrap()
}

/// Prime the plugin's HERMETIC SCRATCH depot from the committed
/// dist/std artifacts — the pin's bytes are the committed bytes, so
/// the demo is hermetic by construction (the CDN is never a lane
/// here; the rootless `online` wire belongs to the store lanes, and
/// this demo owns its depot wholesale). The LOAD lane reads it through
/// `FileDepot::entry`; the pack lane's interim flat cache
/// (`HttpRemote::at` + `DepRemote::write` — the bytes seam, dies in
/// Phase 4 with the pack lanes) primes from the same bytes beside it.
fn prime_cache() {
    let manifest_text = std::fs::read_to_string(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/plugin/rut.jsonc"
    )))
    .expect("read the plugin manifest");
    let manifest = rut_driver::bundle::parse_manifest(&manifest_text).expect("parse manifest");
    let dist = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../dist/std-v20"
    ));
    let mut depot_fs = rut_native::Disk::new();
    let mut depot =
        rut_driver::FileDepot::at(&mut depot_fs, &plugin::cache_root().to_string_lossy());
    let flat = rut_native::HttpRemote::at(plugin::cache_root());
    for (spec, desc) in &manifest.deps {
        let Some(url) = desc.get("url") else { continue };
        let artifact = url.rsplit('/').next().unwrap_or_default();
        let bytes = std::fs::read(dist.join(artifact))
            .unwrap_or_else(|e| panic!("the committed artifact is the depot — {artifact}: {e}"));
        let tree = match rut_native::cache_ext(url) {
            ".zip" => rut_driver::bundle::read_srczip(&bytes).expect("unzip the source zip"),
            _ => rut_driver::bundle::Bundle::parse(&bytes)
                .expect("parse the bundle")
                .entries()
                .to_vec(),
        };
        use rut_driver::Depot as _;
        depot
            .put(spec, url, &bytes, &tree)
            .expect("prime the depot");
        rut_native::DepRemote::write(&flat, url, &bytes).expect("prime the interim flat cache");
    }
}

fn main() {
    let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/plugin"));
    prime_cache();

    // form 1: the module directory
    let mut p = plugin::Plugin::load(dir, &limits()).unwrap();
    let dir_transcript = {
        let total = session(&mut p);
        println!("== transcript (module directory) ==");
        for line in p.transcript() {
            println!("{line}");
        }
        println!("-- {total} messages moderated --");
        p.transcript()
    };

    // form 2: the same directory, packed — deterministically. The pack
    // lane takes the SAME cache-first remote the load lane does (the
    // url dep's bytes come from the hermetic scratch cache, primed
    // above from the committed artifacts), and the rode-along law
    // carries the pouch group inside the output, so the packed form
    // stays closed (loading it never fetches).
    let bytes = {
        let remote = rut_native::HttpRemote::at(plugin::cache_root());
        let opts = rut_driver::PackOpts::default();
        // the remote's fetch futures come back READY: one noop-waker
        // poll settles the pack lane's prefetch
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let mut pinned = std::pin::pin!(rut_native::pack_dir_opts_with(dir, &opts, &remote));
        let (bytes, _) = loop {
            match pinned.as_mut().poll(&mut cx) {
                std::task::Poll::Ready(v) => break v.unwrap(),
                std::task::Poll::Pending => std::thread::yield_now(),
            }
        };
        bytes
    };
    let bundle = std::env::temp_dir().join("rut-03-plugin-demo.rutbundle");
    std::fs::write(&bundle, &bytes).unwrap();
    let mut p = plugin::Plugin::load(&bundle, &limits()).unwrap();
    let total = session(&mut p);
    println!();
    println!(
        "== packed form ({} -> {} bytes, written to {}) ==",
        dir.display(),
        bytes.len(),
        bundle.display()
    );
    println!(
        "transcript identical to the directory form: {}",
        p.transcript() == dir_transcript
    );
    println!("-- {total} messages moderated --");
}
