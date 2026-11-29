//! The sse pkg's gate (the bytes-pair batch; this suite is the
//! contract). The PARSER surface end to end — the WHATWG processing
//! model's grammar laws, one home in pure rut over the bytes pair:
//! terminators (CR-LF as one, lone CR, the undecided trailing CR),
//! the BOM gate, comments, the dispatch law, the fields, the sticky
//! facts, and the stream-end laws. DOM-free and pure — the json_pkg
//! precedent: every test drives the fixture entries on a plain VM and
//! asserts canonical strings, no clock, no host surface (the fixture
//! calls no host rows, so no bodies install).
//!
//! The fixture: `tests/data/ssepkg` (sse — the parser surface).
//!
//! Entry answer shape:
//!   a nil next() answer   ->  `N`
//!   a dispatched event    ->  `EV:<event>|<data>|<id or ->`
//!   facts ride the same string, `-` when nil

use std::path::Path;
use std::rc::Rc;

use rut_vm::interp::Vm;

const PKG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/ssepkg");

/// The pure-pkg harness: `json_pkg.rs`'s `vm_at` shape — `load_dir`
/// walks sse's dep closure (the http, http_host, futures, async_host,
/// strbuild trees mount transitively). The parser tests call no host
/// rows, but the closure's DECLARED set carries the http_host /
/// async_host / strbuild_host rows, so their bodies bind at Vm::new
/// (the json_pkg precedent: install exactly the rows the program
/// declares — here through the feature-free fixture lane, whose arm
/// never fires: a parser test that sends would answer a loud Err).
fn vm_at(dir: &str) -> Vm {
    let loaded = rut_native::load_dir(Path::new(dir)).expect("mount");
    let compiled = loaded
        .pkgs
        .iter()
        .fold(rut_driver::RutRun::new(), |r, p| r.mount(p.clone()))
        .entrypoint(&loaded.root)
        .compile()
        .expect("compile the walk");
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {}",
        compiled
            .graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let flat = rut_core::link::flatten(compiled.graph.program.expect("linked program"));
    rut_vm::verify::verify(&flat).expect("verify");
    let ctx = rut_driver::host_pkg_ctx(&loaded.pkgs);
    let mut hosts = rut_vm::interp::HostRegistry::new();
    // the closure's declared rows: the async set, strbuild (the http
    // face's StringBuilder), and the http rows over a never-fired
    // fixture (the parser tests send nothing)
    hosts.install_host_pkg(&ctx, rut_std::async_host::pkg());
    hosts.install_host_pkg(&ctx, rut_std::strbuild::pkg());
    let (http_pkg, _fx) = rut_std::http::pkg_with(|_m, _u, _h, _b| {
        Err("sse_pkg: the parser fixture never sends".to_string())
    });
    hosts.install_host_pkg(&ctx, http_pkg);
    hosts.verify_against(&ctx.flatten());
    let limits = rut_vm::interp::Limits {
        fuel: Some(400_000_000),
        heap_limit_bytes: Some(256 * 1024 * 1024),
        interrupt_every: 1024,
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(flat))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm")
}

fn expect(entry: &str, want: &str) {
    let mut vm = vm_at(PKG);
    let out: String = vm
        .call(entry, ())
        .unwrap_or_else(|e| panic!("{entry}: {e:?}"));
    assert_eq!(out, want, "{entry}");
}

// ---- the terminators ----

#[test]
fn events_split_across_feeds() {
    // "event: a\r" parks the scan cursor on its undecided CR (nil);
    // the next feed's "\n" folds ONE \r\n terminator — no spurious
    // blank line, no premature dispatch; the third feed completes.
    expect("split_feeds", "N;N;EV:a|hello|-");
}

#[test]
fn lone_cr_and_mixed_terminators() {
    // two lone-CR terminators: the first ends the data line, the
    // second stays undecided until one more octet arrives, then pairs
    // into the blank line; the "\r\n" run dispatches exactly once.
    expect("lone_cr", "N;EV:message|x|-;EV:t|y|-");
}

// ---- losslessness ----

#[test]
fn multibyte_reassembles_losslessly() {
    // THE soundness pin: a CJK codepoint split across feeds — a lossy
    // per-chunk decode corrupts exactly here; the complete-line decode
    // answers 中 verbatim.
    expect("multibyte", "N;N;EV:message|中|-;-");
}

// ---- the BOM gate ----

#[test]
fn leading_bom_stripped_once_midstream_kept() {
    // one leading BOM stripped at stream start (whole or split across
    // feeds — the undecidable prefix waits); a mid-stream BOM is data.
    expect(
        "bom",
        "EV:message|a|-;EV:message|\u{FEFF}x|-;N;N;EV:message|b|-",
    );
}

// ---- comments and the dispatch law ----

#[test]
fn comments_are_dropped() {
    // a comment-only stream dispatches nothing; comments between data
    // lines never join the payload.
    expect("comments", "N;EV:message|x|-");
}

#[test]
fn multi_data_joins_and_empty_data_dispatches() {
    // data lines join "\n" (no trailing newline); an empty `data:`
    // value and a colon-less `data` line each still dispatch.
    expect(
        "multi_data",
        "EV:message|a\nb|-;EV:message||-;EV:message||-",
    );
}

// ---- the fields and the sticky facts ----

#[test]
fn event_id_retry_fields_and_the_sticky_facts() {
    expect("fields", "EV:tick|1|7;7;250");
}

#[test]
fn id_only_and_retry_only_frames_do_not_dispatch_but_set_facts() {
    // the line-time facts survive frames that dispatch nothing; the
    // dispatched frame's own id was reset by the earlier blank line.
    expect("fact_only", "EV:message|x|-;9;100");
}

#[test]
fn id_with_nul_is_ignored() {
    expect("nul_id", "EV:message|x|-;-");
}

#[test]
fn empty_id_clears_last_event_id() {
    // the spec's reset: a bare `id:` clears — the event's id is nil
    // and the sticky fact reads nil after.
    expect("empty_id_clears", "EV:message|a|1;1;EV:message|b|-;-");
}

#[test]
fn invalid_retry_and_unknown_fields_ignored() {
    // a non-numeric retry and an unknown field are both dropped.
    expect("ignored_fields", "EV:message|1|-;-");
}

#[test]
fn retry_saturates() {
    // a hint past u32's max saturates — "never", and no trap.
    expect("retry_saturates", "EV:message|x|-;4294967295");
}

// ---- stream-end laws ----

#[test]
fn eof_discards_the_pending_frame() {
    // no dispatch without the blank line, on any number of calls.
    expect("eof_discards", "N;N");
}

#[test]
fn buffered_events_answer_one_per_call() {
    expect("buffered", "EV:message|1|-;EV:message|2|-;N");
}
