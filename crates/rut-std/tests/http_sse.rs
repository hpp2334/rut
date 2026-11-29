//! The sse follow door over the real http stream — the COMPOSITION
//! gate (the bytes-pair batch, phase 2). The harness is `tests/
//! http.rs`'s fixture lane with `rut/sse` added to the mounts; every
//! probe drives `EventSource` — the pkg OWNS the reconnect (no loop
//! machinery at any call site: no id carry, no header re-send, no
//! sleep), so the fixtures key on the request's header block and
//! TERMINATE the source with a non-200 answer on the final connection
//! (a 204 is the server's stop — else the follow loop runs forever
//! and the driving loop's cap panics). NO feature gate, unlike
//! `http.rs` — the fixture lane is feature-free (the http_seam
//! precedent).

use rut_std::http::{pkg_with, FixtureReply, HttpFixture};
use rut_std::{async_host, logger, strbuild};
use rut_vm::interp::Vm;
use std::cell::RefCell;
use std::rc::Rc;

/// this test's host pkgs — the mounted decl surface the bodies must
/// match
const PKG_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../rut");

/// the probes: the follow door, the loop the book will show. `events`
/// is the plan's consumer verbatim — one loop, `close()`-free; the
/// close and mid-stream-facts probes ride their own entries.
const SRC: &str = r#"
use http::{ HttpClient };
use sse::{ EventSource, SseEvent };
use futures::launch_future;
use ink_host::{ create_logger, logger_log };

async fn events(log: opaque, url: str) -> nil {
    let src = EventSource::follow(HttpClient::new(), url)
        .header("Accept", "text/event-stream");
    while (true) {
        let ev = await src.next();
        if (ev == nil) {
            logger_log(log, 2, "sse-ended");
            break;
        }
        let e: SseEvent = ev!;
        let id: str = "-";
        if (e.id != nil) { id = e.id!; }
        logger_log(log, 2, f"ev={e.event} data={e.data} id={id}");
    }
    let lid = src.last_event_id();
    if (lid == nil) { logger_log(log, 2, "last-id=nil"); }
    else { let t: str = lid!; logger_log(log, 2, f"last-id={t}"); }
}

// close is the one knob: the next next() answers nil though the
// fixture would keep answering events.
async fn events_then_close(log: opaque, url: str) -> nil {
    let src = EventSource::follow(HttpClient::new(), url)
        .header("Accept", "text/event-stream");
    let ev = await src.next();
    if (ev == nil) {
        logger_log(log, 2, "sse-ended");
        return;
    }
    let e: SseEvent = ev!;
    logger_log(log, 2, f"ev={e.event} data={e.data}");
    let stopped = src.close();
    logger_log(log, 2, f"closed={stopped}");
    let again = await src.next();
    if (again == nil) {
        logger_log(log, 2, "sse-ended");
    } else {
        logger_log(log, 2, "ev-after-close");
    }
}

// the facts are observable mid-stream: after the first event, the
// carried buffer and the sticky reconnection time read back.
async fn facts_probe(log: opaque, url: str) -> nil {
    let src = EventSource::follow(HttpClient::new(), url)
        .header("Accept", "text/event-stream");
    let ev = await src.next();
    if (ev == nil) {
        logger_log(log, 2, "sse-ended");
        return;
    }
    let e: SseEvent = ev!;
    logger_log(log, 2, f"ev={e.event} data={e.data} id={e.id!}");
    let lid = src.last_event_id();
    if (lid == nil) { logger_log(log, 2, "mid-id=nil"); }
    else { let t: str = lid!; logger_log(log, 2, f"mid-id={t}"); }
    let hint = src.retry_hint();
    if (hint == nil) { logger_log(log, 2, "mid-retry=nil"); }
    else { let ms: u32 = hint!; logger_log(log, 2, f"mid-retry={ms}"); }
    while (true) {
        let nx = await src.next();
        if (nx == nil) { break; }
    }
    logger_log(log, 2, "sse-ended");
}

entry fn boot(url: str) -> nil {
    let log = create_logger("t");
    launch_future(events(log, url));
}

entry fn boot_close(url: str) -> nil {
    let log = create_logger("t");
    launch_future(events_then_close(log, url));
}

entry fn boot_facts(url: str) -> nil {
    let log = create_logger("t");
    launch_future(facts_probe(log, url));
}
"#;

fn boot(
    fixture: impl Fn(&str, &str, &str, &[u8]) -> Result<FixtureReply, String> + 'static,
) -> (Vm, Rc<RefCell<Vec<String>>>, HttpFixture) {
    let mut world = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
    )
    .expect("the async pair walks")
    .pkgs;
    for d in ["ink_host", "http_host", "http", "sse"] {
        world.extend(
            rut_native::dir_pkgs(&std::path::Path::new(PKG_DIR).join(d))
                .unwrap_or_else(|e| panic!("mount {d}: {e}"))
                .pkgs,
        );
    }
    world.push(
        rut_driver::Mounted::source("app", SRC)
            // the app declares the heads it names (the nameability
            // law — mounted-but-undeclared is D5)
            .manifest(rut_driver::Manifest::lib(
                "app",
                &[
                    "http",
                    "http_host",
                    "futures",
                    "async_host",
                    "ink_host",
                    "sse",
                ],
            )),
    );
    let compiled = rut_driver::Walk {
        pkgs: world.clone(),
        root: String::new(),
    }
    .pkgs
    .iter()
    .fold(rut_driver::RutRun::new(), |r, p| r.mount(p.clone()))
    .entrypoint("app")
    .compile()
    .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "{}",
        compiled
            .graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let prog = compiled.graph.program.expect("compile");
    rut_vm::verify::verify(&prog).unwrap();
    let limits = rut_vm::interp::Limits {
        fuel: Some(4_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let sink = Rc::new(RefCell::new(Vec::<String>::new()));
    let ctx = rut_driver::host_pkg_ctx(&world);
    let mut hosts = rut_vm::interp::HostRegistry::new();
    let sink2 = sink.clone();
    hosts.install_host_pkg(
        &ctx,
        logger::pkg(move |m| sink2.borrow_mut().push(m.to_string())),
    );
    hosts.install_host_pkg(&ctx, async_host::pkg());
    // the http face's responses build through the strbuild pkg's
    // StringBuilder — its `strbuild_host` rows are declared here, so
    // the bodies install alongside the async set
    hosts.install_host_pkg(&ctx, strbuild::pkg());
    let (http_pkg, fx) = pkg_with(fixture);
    hosts.install_host_pkg(&ctx, http_pkg);
    hosts.verify_against(&ctx.flatten()); // the decl ↔ the bodies
    let vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .unwrap();
    (vm, sink, fx)
}

/// the driving loop over the virtual clock: drain the ready queue,
/// settle the fixture's dues, advance to the next due/deadline
fn run_loop(vm: &mut Vm, fx: &HttpFixture, cap: usize) {
    for _ in 0..cap {
        vm.run_ready().expect("run_ready");
        if vm.pending_tasks() == 0 && !fx.has_pending() {
            return;
        }
        if fx.settle(vm.now_ms()) {
            continue;
        }
        let next = [fx.next_due(), vm.next_deadline()]
            .into_iter()
            .flatten()
            .filter(|&d| d > vm.now_ms())
            .min();
        match next {
            Some(d) => vm.set_now(d),
            None => vm.set_now(vm.now_ms() + 1),
        }
    }
    panic!(
        "the driving loop stalled: {} task(s) pending",
        vm.pending_tasks()
    );
}

/// the counted fixture's per-call number (1-based)
fn next_call(calls: &RefCell<usize>) -> usize {
    let mut c = calls.borrow_mut();
    *c += 1;
    *c
}

#[test]
fn chunks_split_frames_into_events() {
    // one connection splits the frame across wire chunks; the
    // reconnect's 204 is the server's stop. The whole consumer is one
    // loop — no machinery at the call site.
    let calls = RefCell::new(0usize);
    let (mut vm, sink, fx) = boot(move |_m, _u, _h, _b| {
        if next_call(&calls) == 1 {
            Ok(FixtureReply::chunked(
                200,
                vec![b"data: he".to_vec(), b"llo\n\n".to_vec()],
            ))
        } else {
            Ok(FixtureReply::ok(204, b""))
        }
    });
    vm.call::<_, ()>("boot", ("fixture://sse",)).unwrap();
    run_loop(&mut vm, &fx, 300);
    assert_eq!(
        *sink.borrow(),
        vec!["ev=message data=hello id=-", "sse-ended", "last-id=nil"],
        "chunks fold into one event; the 204 ends the source"
    );
}

#[test]
fn multibyte_across_chunks_end_to_end() {
    // the codepoint splits across wire chunks — the lossless pin end
    // to end through the real stream.
    let calls = RefCell::new(0usize);
    let (mut vm, sink, fx) = boot(move |_m, _u, _h, _b| {
        if next_call(&calls) == 1 {
            Ok(FixtureReply::chunked(
                200,
                vec![b"data: \xe4\xb8".to_vec(), b"\xad\n\n".to_vec()],
            ))
        } else {
            Ok(FixtureReply::ok(204, b""))
        }
    });
    vm.call::<_, ()>("boot", ("fixture://sse",)).unwrap();
    run_loop(&mut vm, &fx, 300);
    assert_eq!(
        *sink.borrow(),
        vec!["ev=message data=中 id=-", "sse-ended", "last-id=nil"],
        "the split codepoint reassembles in the data payload"
    );
}

#[test]
fn reconnect_resumes_with_last_event_id() {
    // THE pin: connection 1 answers the id-carrying frame then EOF;
    // the source waits, re-sends with `Last-Event-ID: 7` (the virtual
    // clock advances the sleep), connection 2 answers the resumed
    // frame; the NEXT id-carrying request gets the server's 204 stop.
    // The call site did none of it — no id carry, no header, no sleep.
    let served = Rc::new(RefCell::new(false));
    let served2 = served.clone();
    let (mut vm, sink, fx) = boot(move |_m, _u, headers, _b| {
        if headers.contains("Last-Event-ID: 7") {
            if *served2.borrow() {
                return Ok(FixtureReply::ok(204, b""));
            }
            *served2.borrow_mut() = true;
            return Ok(FixtureReply::chunked(
                200,
                vec![b"data: after\n\n".to_vec()],
            ));
        }
        Ok(FixtureReply::chunked(
            200,
            vec![b"id: 7\ndata: first\n\n".to_vec()],
        ))
    });
    vm.call::<_, ()>("boot", ("fixture://sse",)).unwrap();
    run_loop(&mut vm, &fx, 400);
    assert_eq!(
        *sink.borrow(),
        vec![
            "ev=message data=first id=7",
            "ev=message data=after id=-",
            "sse-ended",
            "last-id=7",
        ],
        "the reconnect re-sent the carried buffer and the facts read \
         back — the pkg owned the whole loop"
    );
    assert!(*served.borrow(), "the resumed connection was served once");
}

#[test]
fn retry_field_sets_the_reconnect_delay() {
    // connection 1 sends `retry: 250` then EOF — the reconnect lands
    // at the hint on the virtual clock, not the 3000 ms default.
    let (mut vm, sink, fx) = boot(move |_m, _u, headers, _b| {
        if headers.contains("Last-Event-ID: 9") {
            Ok(FixtureReply::ok(204, b""))
        } else {
            Ok(FixtureReply::chunked(
                200,
                vec![b"retry: 250\nid: 9\ndata: a\n\n".to_vec()],
            ))
        }
    });
    vm.call::<_, ()>("boot", ("fixture://retry",)).unwrap();
    run_loop(&mut vm, &fx, 400);
    assert_eq!(
        *sink.borrow(),
        vec!["ev=message data=a id=9", "sse-ended", "last-id=9"],
        "the retry: frame drove the source's own facts"
    );
    let now = vm.now_ms();
    assert!(
        (250..3000).contains(&now),
        "the reconnect waited the 250 ms hint, not the 3000 ms default: \
         now={now}"
    );
}

#[test]
fn mid_read_death_reconnects_with_the_id() {
    // the wire dies mid-read after one complete event — EOF-or-failed
    // both reconnect, carrying the id (the browser's network-failure
    // retry, the spec's law).
    let served = Rc::new(RefCell::new(false));
    let served2 = served.clone();
    let (mut vm, sink, fx) = boot(move |_m, _u, headers, _b| {
        if headers.contains("Last-Event-ID: 5") {
            if *served2.borrow() {
                return Ok(FixtureReply::ok(204, b""));
            }
            *served2.borrow_mut() = true;
            return Ok(FixtureReply::chunked(
                200,
                vec![b"data: resumed\n\n".to_vec()],
            ));
        }
        Ok(FixtureReply::failing(
            200,
            vec![b"id: 5\ndata: cut\n\n".to_vec()],
            1,
            "connection reset by peer",
        ))
    });
    vm.call::<_, ()>("boot", ("fixture://sse",)).unwrap();
    run_loop(&mut vm, &fx, 400);
    assert_eq!(
        *sink.borrow(),
        vec![
            "ev=message data=cut id=5",
            "ev=message data=resumed id=-",
            "sse-ended",
            "last-id=5",
        ],
        "the mid-read death is data: the event answered, then the source \
         reconnected with the id"
    );
}

#[test]
fn transport_failure_waits_and_retries() {
    // call 2 answers a transport failure — the source waits and
    // retries; events continue, no trap, no premature nil.
    let calls = RefCell::new(0usize);
    let (mut vm, sink, fx) = boot(move |_m, _u, _h, _b| match next_call(&calls) {
        1 => Ok(FixtureReply::chunked(200, vec![b"data: one\n\n".to_vec()])),
        2 => Err("fixture: network unreachable".to_string()),
        3 => Ok(FixtureReply::chunked(200, vec![b"data: two\n\n".to_vec()])),
        _ => Ok(FixtureReply::ok(204, b"")),
    });
    vm.call::<_, ()>("boot", ("fixture://sse",)).unwrap();
    run_loop(&mut vm, &fx, 400);
    assert_eq!(
        *sink.borrow(),
        vec![
            "ev=message data=one id=-",
            "ev=message data=two id=-",
            "sse-ended",
            "last-id=nil",
        ],
        "the transport failure was absorbed: wait, retry, continue"
    );
}

#[test]
fn non_200_ends_the_source() {
    // the FIRST answer is a 403 — the browser's
    // fail-the-connection: ended immediately, no events, no reconnect.
    let calls = Rc::new(RefCell::new(0usize));
    let calls2 = calls.clone();
    let (mut vm, sink, fx) = boot(move |_m, _u, _h, _b| {
        let _ = next_call(&calls2);
        Ok(FixtureReply::ok(403, b""))
    });
    vm.call::<_, ()>("boot", ("fixture://sse",)).unwrap();
    run_loop(&mut vm, &fx, 300);
    assert_eq!(
        *sink.borrow(),
        vec!["sse-ended", "last-id=nil"],
        "a non-200 first answer fails the connection — no events, no \
         reconnect"
    );
    assert_eq!(*calls.borrow(), 1, "no reconnect followed the 403");
}

#[test]
fn close_is_the_one_knob() {
    // the probe closes after the first event; the next next() answers
    // nil though the fixture would keep answering events — and no
    // reconnect follows.
    let calls = Rc::new(RefCell::new(0usize));
    let calls2 = calls.clone();
    let (mut vm, sink, fx) = boot(move |_m, _u, _h, _b| {
        let n = next_call(&calls2);
        Ok(FixtureReply::chunked(
            200,
            vec![format!("data: k{n}\n\n").into_bytes()],
        ))
    });
    vm.call::<_, ()>("boot_close", ("fixture://sse",)).unwrap();
    run_loop(&mut vm, &fx, 300);
    assert_eq!(
        *sink.borrow(),
        vec!["ev=message data=k1", "closed=true", "sse-ended"],
        "close is the stop: nil follows though the fixture kept answering"
    );
    assert_eq!(*calls.borrow(), 1, "no reconnect followed the close");
}

#[test]
fn the_facts_are_observable() {
    // after the first event, the carried buffer and the sticky
    // reconnection time read back mid-stream.
    let (mut vm, sink, fx) = boot(move |_m, _u, headers, _b| {
        if headers.contains("Last-Event-ID: 3") {
            Ok(FixtureReply::ok(204, b""))
        } else {
            Ok(FixtureReply::chunked(
                200,
                vec![b"id: 3\nretry: 1200\ndata: f\n\n".to_vec()],
            ))
        }
    });
    vm.call::<_, ()>("boot_facts", ("fixture://sse",)).unwrap();
    run_loop(&mut vm, &fx, 400);
    assert_eq!(
        *sink.borrow(),
        vec![
            "ev=message data=f id=3",
            "mid-id=3",
            "mid-retry=1200",
            "sse-ended",
        ],
        "the facts ride the source's readbacks mid-stream — looking, \
         never threading"
    );
}
