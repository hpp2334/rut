//! The sse follow door over the canned HTTP/SSE fixture provider: the
//! runtime composition gate (reconnect, retry, mid-read death, close,
//! carried facts) moved off the retired static host callbacks.

use rut_driver::{Bundle, Pkg, ProviderKind};
use rut_host::{HostEngine, Limits, ProviderPolicy, RutStrHandle, Wait};

const SRC: &str = r#"
import { HttpClient, fixture_calls } from "http_fixture";
import { EventSource, SseEvent } from "sse_fixture";
import { launch_future } from "builtin";
import { print } from "print";

async function events(url: str) -> nil {
    let src = EventSource::follow(HttpClient::new(), url)
        .header("Accept", "text/event-stream");
    while (true) {
        let ev = await src.next();
        if (ev == nil) {
            print("sse-ended");
            break;
        }
        let e: SseEvent = ev!;
        let id: str = "-";
        if (e.id != nil) { id = e.id!; }
        let event2 = e.event; let data2 = e.data; print(f"ev={event2} data={data2} id={id}");
    }
    let lid = src.last_event_id();
    if (lid == nil) { print("last-id=nil"); }
    else { let t: str = lid!; print(f"last-id={t}"); }
}

async function events_then_close(url: str) -> nil {
    let src = EventSource::follow(HttpClient::new(), url)
        .header("Accept", "text/event-stream");
    let ev = await src.next();
    if (ev == nil) {
        print("sse-ended");
        return;
    }
    let e: SseEvent = ev!;
    let event3 = e.event; let data3 = e.data; print(f"ev={event3} data={data3}");
    let stopped = src.close();
    print(f"closed={stopped}");
    let again = await src.next();
    if (again == nil) { print("sse-ended"); } else { print("ev-after-close"); }
}

async function facts_probe(url: str) -> nil {
    let src = EventSource::follow(HttpClient::new(), url)
        .header("Accept", "text/event-stream");
    let ev = await src.next();
    if (ev == nil) {
        print("sse-ended");
        return;
    }
    let e: SseEvent = ev!;
    let event4 = e.event; let data4 = e.data; let v = e.id!; print(f"ev={event4} data={data4} id={v}");
    let lid = src.last_event_id();
    if (lid == nil) { print("mid-id=nil"); }
    else { let t: str = lid!; print(f"mid-id={t}"); }
    let hint = src.retry_hint();
    if (hint == nil) { print("mid-retry=nil"); }
    else { let ms: u32 = hint!; print(f"mid-retry={ms}"); }
    while (true) {
        let nx = await src.next();
        if (nx == nil) { break; }
    }
    print("sse-ended");
}

offer function boot(url: str) -> nil { launch_future(events(url)); }
offer function boot_close(url: str) -> nil { launch_future(events_then_close(url)); }
offer function boot_facts(url: str) -> nil { launch_future(facts_probe(url)); }
offer function calls(url: str) -> i32 { return fixture_calls(url); }
"#;

fn mount(mut program: rut_driver::BundleBuilder, name: &str) -> rut_driver::BundleBuilder {
    let b = rut_testkit::fixture_package(name);
    for p in b.pkgs() {
        program = program.pkg(p.clone());
    }
    program
}

fn engine_for(src: &str) -> rut_wasmtime::Engine {
    let program = mount(mount(Bundle::builder(), "sse_fixture"), "print");
    let app = Pkg::builder("app", src)
        .manifest(rut_driver::Manifest::lib(
            "app",
            &["sse_fixture", "http_fixture", "print"],
        ))
        .build();
    let program = program.pkg(app).root("app").build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("compile");
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    let mut policy = ProviderPolicy::new();
    for t in compiled.provider_targets() {
        if t.kind == ProviderKind::Native {
            policy
                .allow_native(&t.package_name, t.package_hash, t.artifact_sha256)
                .expect("native allow");
        }
    }
    let limits = Limits {
        fuel: 80_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(64 << 20),
    };
    rut_wasmtime::Engine::builder(compiled.into_engine_input().expect("input"))
        .provider_policy(policy)
        .limits(limits)
        .build()
        .expect("engine")
}

fn drive(engine: &mut rut_wasmtime::Engine) -> Vec<String> {
    for _ in 0..2_000 {
        let _ = engine.drive(Wait::NonBlock).expect("drive");
        if engine.pending() == 0 {
            break;
        }
        if let Some(d) = engine.next_deadline() {
            engine.set_now(d);
        }
    }
    assert_eq!(engine.pending(), 0, "sse tasks did not drain");
    engine.take_output_lines()
}

fn run_sse(offer: &str, url: &str) -> (Vec<String>, i32, u64) {
    let mut engine = engine_for(SRC);
    engine
        .call_offer::<_, ()>(offer, (RutStrHandle::from(url),))
        .expect("call");
    let lines = drive(&mut engine);
    let calls: i32 = engine
        .call_offer("calls", (RutStrHandle::from(url),))
        .expect("calls");
    (lines, calls, engine.now_ms())
}

#[test]
fn chunks_split_frames_into_events() {
    let (lines, calls, _) = run_sse("boot", "fixture://sse/chunks");
    assert_eq!(
        lines,
        vec!["ev=message data=hello id=-", "sse-ended", "last-id=nil"],
        "chunks fold into one event; the 204 ends the source"
    );
    assert_eq!(calls, 2, "the reconnect's 204 was the stop");
}

#[test]
fn multibyte_across_chunks_end_to_end() {
    let (lines, _, _) = run_sse("boot", "fixture://sse/multibyte");
    assert_eq!(
        lines,
        vec!["ev=message data=中 id=-", "sse-ended", "last-id=nil"],
        "the split codepoint reassembles in the data payload"
    );
}

#[test]
fn reconnect_resumes_with_last_event_id() {
    let (lines, calls, _) = run_sse("boot", "fixture://sse/reconnect");
    assert_eq!(
        lines,
        vec![
            "ev=message data=first id=7",
            "ev=message data=after id=-",
            "sse-ended",
            "last-id=7",
        ],
        "the reconnect re-sent the carried buffer and the facts read back"
    );
    assert_eq!(calls, 3, "first connection, resumed connection, 204 stop");
}

#[test]
fn retry_field_sets_the_reconnect_delay() {
    let (lines, _, now) = run_sse("boot", "fixture://sse/retry");
    assert_eq!(
        lines,
        vec!["ev=message data=a id=9", "sse-ended", "last-id=9"],
        "the retry: frame drove the source's own facts"
    );
    assert!(
        (250..3000).contains(&now),
        "the reconnect waited the 250 ms hint, not the 3000 ms default: now={now}"
    );
}

#[test]
fn mid_read_death_reconnects_with_the_id() {
    let (lines, calls, _) = run_sse("boot", "fixture://sse/cut");
    assert_eq!(
        lines,
        vec![
            "ev=message data=cut id=5",
            "ev=message data=resumed id=-",
            "sse-ended",
            "last-id=5",
        ],
        "the mid-read death is data: the event answered, then the source reconnected with the id"
    );
    assert_eq!(calls, 3);
}

#[test]
fn transport_failure_waits_and_retries() {
    let (lines, calls, _) = run_sse("boot", "fixture://sse/transport");
    assert_eq!(
        lines,
        vec![
            "ev=message data=one id=-",
            "ev=message data=two id=-",
            "sse-ended",
            "last-id=nil",
        ],
        "the transport failure was absorbed: wait, retry, continue"
    );
    assert_eq!(calls, 4, "one, failed, two, 204 stop");
}

#[test]
fn non_200_ends_the_source() {
    let (lines, calls, _) = run_sse("boot", "fixture://sse/403");
    assert_eq!(
        lines,
        vec!["sse-ended", "last-id=nil"],
        "a non-200 first answer fails the connection — no events, no reconnect"
    );
    assert_eq!(calls, 1, "no reconnect followed the 403");
}

#[test]
fn close_is_the_one_knob() {
    let (lines, calls, _) = run_sse("boot_close", "fixture://sse/close");
    assert_eq!(
        lines,
        vec!["ev=message data=k1", "closed=true", "sse-ended"],
        "close is the stop: nil follows though the fixture kept answering"
    );
    assert_eq!(calls, 1, "no reconnect followed the close");
}

#[test]
fn the_facts_are_observable() {
    let (lines, _, _) = run_sse("boot_facts", "fixture://sse/facts");
    assert_eq!(
        lines,
        vec![
            "ev=message data=f id=3",
            "mid-id=3",
            "mid-retry=1200",
            "sse-ended",
        ],
        "the facts ride the source's readbacks mid-stream — looking, never threading"
    );
}
