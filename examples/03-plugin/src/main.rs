//! 03-plugin — a chat-room server (Rust) with a rut moderator plugin.
//!
//! The host fires events (`join`/`msg`/`leave`/`tick`) into the exports
//! the plugin subscribed; the plugin's decisions come back through the
//! host's bus box — each `emit` re-entering rut to format the wire line
//! while the emitting handler is still parked mid-op.
//!
//! The plugin loads twice from the same source: as a module **directory**
//! (`plugin/rut.jsonc`) and as a packed **`.zip`** produced by
//! the driver's packer (`Packer::builder(&fs, &depot)`) — the two
//! forms of one contract. Both run the identical scripted session; the
//! transcript printed at the end is what `tests/session.rs` asserts.

use std::path::Path;

use rut_driver::FileDepot;
use rut_vm::interp::Limits;

fn limits() -> Limits {
    Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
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

/// The plugin closure is path-only (server is a sibling directory), so
/// its hermetic scratch depot needs no primed url artifacts — there is
/// no committed dist mirror. The LOAD and PACK lanes stay offline.
fn prime_cache() {
    let manifest_text = std::fs::read_to_string(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/plugin/rut.jsonc"
    )))
    .expect("read the plugin manifest");
    let manifest = rut_driver::bundle::parse_manifest(&manifest_text).expect("parse manifest");
    assert!(
        manifest.deps.values().all(|d| d.get("url").is_none()),
        "the plugin closure is path-only — no url artifacts to prime"
    );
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

    // form 2: the same directory, packed — deterministically. The
    // packer takes the SAME depot the load lane does (the path dep's
    // bytes ride the tree), and the rode-along law carries the
    // server group inside the output, so the packed form stays closed
    // (loading it never fetches).
    let bytes = {
        let fs = rut_native::Disk::new();
        let mut depot_fs = rut_native::Disk::new();
        let depot = FileDepot::at(&mut depot_fs, &plugin::cache_root().to_string_lossy());
        rut_driver::Packer::builder(&fs, &depot)
            .build()
            .pack(&dir.to_string_lossy())
            .expect("pack the plugin dir")
            .bytes()
            .to_vec()
    };
    let zip = std::env::temp_dir().join("rut-03-plugin-demo.zip");
    std::fs::write(&zip, &bytes).unwrap();
    let mut p = plugin::Plugin::load(&zip, &limits()).unwrap();
    let total = session(&mut p);
    println!();
    println!(
        "== packed form ({} -> {} bytes, written to {}) ==",
        dir.display(),
        bytes.len(),
        zip.display()
    );
    println!(
        "transcript identical to the directory form: {}",
        p.transcript() == dir_transcript
    );
    println!("-- {total} messages moderated --");
}
