//! The package path-dependency lane at std scale: the packages this
//! lane covers (`flow http ink json`) are source path
//! dependencies of a consumer that exercises each the way a user does,
//! and the loaded result runs. The builtin `[T]` sequence surface gets
//! its own consumer over the `ink` dep. The lane: `rut install`
//! resolves the dep tree into a scratch store, `rut run` packs the
//! consumer's source closure (deps embedded) and drives it — the
//! toolchain reads what it writes. The async row is this file's pin
//! (the book's `launch_future(async { .. })` shape), grown to the
//! builtin typed async surface — no package dep, no host row: the
//! launcher is the engine's capability-gated intrinsics behind rut
//! code.

use std::path::Path;
use std::process::Command;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("cli-stddep-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn rut() -> &'static str {
    env!("CARGO_BIN_EXE_rut")
}

/// `rut <args>` with a fresh scratch rut home — the dep store lives
/// under it; nothing ever touches `~/.rut`.
fn rut_run(home: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(rut())
        .env("RUT_HOME", home)
        .args(args)
        .output()
        .expect("run the rut binary");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// The repo's `pkgs/<pkg>/rut` sources, as seen from this test's crate.
fn repo_pkg(pkg: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../pkgs")
        .join(pkg)
        .join("rut")
        .to_string_lossy()
        .into_owned()
}

/// The dependency lane, end to end: a consumer app whose manifest
/// declares `deps` as path rows on the repo's `rut/<pkg>` sources,
/// `rut install`ed into a scratch store, then `rut run` (the source
/// closure packs with its deps embedded and drives).
fn dep_lane_run(tag: &str, deps: &[&str], src: &str) -> (i32, String, String) {
    let root = scratch(tag);
    let dir = root.join("app");
    let rows: Vec<String> = deps
        .iter()
        .map(|d| format!(r#""{d}": {{"path": "{}"}}"#, repo_pkg(d)))
        .collect();
    write(
        &dir,
        "rut.jsonc",
        &format!(r#"{{"name": "app", "deps": {{{}}}}}"#, rows.join(", ")),
    );
    write(&dir, "src/index.rut", src);
    let home = root.join("home");
    let (code, _out, err) = rut_run(&home, &["install", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "install: {err}");
    rut_run(&home, &["run", dir.to_str().unwrap()])
}

/// The consumer's stdout equals these lines, exit 0 — the logger
/// prints each `info` raw, so the answer rides stdout verbatim.
fn expect_lines(tag: &str, deps: &[&str], src: &str, want: &[&str]) {
    let (code, out, err) = dep_lane_run(tag, deps, src);
    assert_eq!(code, 0, "run: {err}");
    let got: Vec<&str> = out.lines().collect();
    assert_eq!(got, want, "the consumer's answer rides stdout");
}

// ---------------------------------------------------------------------
// the float members — ambient on the float primitives (no package,
// the width is the receiver's), riding beside the `ink` dep.
// The consumer spells the book's shape: the same member family at
// both widths — `(x*x + y*y).sqrt()` the f64 row, `2.0.sqrt()` the
// f32 row (unsuffixed literals default f32) — plus the binary and
// rounding members.
// ---------------------------------------------------------------------

const FLOAT_CONSUMER: &str = r#"
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let x = 3.0float64;
    let y = 4.0float64;
    let d = (x * x + y * y).sqrt();
    let a = x.abs();
    let hf = 2.0.sqrt();
    log.info(f"{d} {a} {hf}");
    let v = 1.0float64.min(2.0); let v2 = 1.0float64.max(2.0); let v3 = 2.0float64.pow(10.0); log.info(f"{v} {v2} {v3}");
    let v4 = 2.7float64.floor(); let v5 = 2.1float64.ceil(); let v6 = 2.5float64.round(); log.info(f"{v4} {v5} {v6}");
}
"#;

#[test]
fn a_float_member_consumer_runs_through_the_dependency_lane() {
    expect_lines(
        "float",
        &["ink"],
        FLOAT_CONSUMER,
        &["5 3 1.4142135", "1 2 1024", "2 3 3"],
    );
}

// ---------------------------------------------------------------------
// flow — the push pipeline (`docs/src/reference/packages.md`, the flow
// page): the `Flow::new` entries (the wrappers stay the declared
// IntoFlow rows; their construction is flow's own), `map` at two
// DISTINCT type arguments (R = i32 and R = str), `fold` likewise, the
// `ArrFlow::from_flow` + `collected()` sink, a chain feeding the
// `for_each` member drive (v31: for-of takes a sequence only), and
// stop through `take`.
// ---------------------------------------------------------------------

const FLOW_CONSUMER: &str = r#"
import { Flow, FromFlow, ArrFlow } from "flow";
import { Logger } from "ink";

function src<T>(xs: [T]) -> Flow<T> {
    return Flow::new(function (emit: function(T) -> boolean) -> nil {
        for (let x of xs) { if (!emit(x)) { return; } }
    });
}

offer function main() {
    let log = Logger::new("flow");
    let nums: [int32] = [];
    nums.push(1);
    nums.push(2);
    nums.push(3);
    nums.push(4);
    let picked: Flow<int32> = src(nums)
        .map(function(x: int32) -> int32 { return x * 10; })
        .filter(function(x: int32) -> boolean { return x > 15; });
    let v = picked.count(); log.info(f"picked={v}");
    let words: [string] = ["ab", "cde"];
    let lens: Flow<int32> = src(words)
        .map(function(s: string) -> int32 { return s.length(); });
    let total = lens.fold(0, function(acc: int32, n: int32) -> int32 { return acc + n; });
    log.info(f"total={total}");
    let out = ArrFlow::<int32>::from_flow(
        src::<int32>([5, 6, 7])
            .map(function(x: int32) -> int32 { return x + 1; })
            .take(2),
    );
    let got: [int32] = out.collected();
    let v2 = got[0]; let v3 = got[1]; let v4 = got.length(); log.info(f"got={v2} {v3} {v4}");
    let joined = Flow::new(function (emit: function(string) -> boolean) -> nil { for (let c of "hey") { if (!emit(c)) { return; } } }).fold("", function(acc: string, c: string) -> string { return f"{acc}{c}"; });
    log.info(f"joined={joined}");
    let names: Flow<string> = src(words).map(function(s: string) -> string { return f"<{s}>"; });
    names.for_each(function (w: string) -> nil {
        log.info(f"w={w}");
    });
    let bag = ArrFlow::<int32>::from_flow(picked);
    let items: [int32] = bag.collected();
    let v5 = items.length(); log.info(f"sinklen={v5}");
}
"#;

#[test]
fn a_flow_consumer_runs_through_the_dependency_lane() {
    expect_lines(
        "flow",
        &["flow", "ink"],
        FLOW_CONSUMER,
        &[
            "picked=3",
            "total=5",
            "got=6 7 2",
            "joined=hey",
            "w=<ab>",
            "w=<cde>",
            "sinklen=3",
        ],
    );
}

// ---------------------------------------------------------------------
// async — the builtin typed async surface (`docs/src/reference/
// launched-futures.md`). The row is the book's `launch_future(async
// { .. })` shape, grown to the completer tier and a `select2` race at
// two DISTINCT type arguments (T = nil from the sleep, U = str from
// the producer): the call mints, `launch_future` drives it, the fast
// side wins, the loser is cancelled. The async surface is `builtin`'s
// (no package dep, no host row): the launcher rows are
// `builtin::launcher`'s capability-gated intrinsics (the parked-stack
// law: the engine owns async), and the expected-host-fns check rides
// the run chain like every other row.
// ---------------------------------------------------------------------

const ASYNC_CONSUMER: &str = r#"
import { Future, launch_future, sleep, select2, completer, Completer } from "builtin";
import { Logger } from "ink";

struct P { a: int32 }

async function fut() -> P {
    return P { a: 7 };
}

// the completer tier: a PLAIN function returning a Future — the mint plus
// the resolution right, settled from a second frame
function fetch_like(tag: string) -> Future<string> {
    let (f, done) = completer::<string>();
    launch_future(settle_later(done, tag));
    return f;
}

async function settle_later(done: Completer<string>, tag: string) -> nil {
    await sleep(10);
    done.resolve(tag);
}

// the race's other side — a Future<string>, so select2 mints at
// T = nil, U = str (two distinct type arguments)
async function word() -> string {
    return "data";
}

offer function main() {
    let log = Logger::new("t");
    launch_future(async {
        let p = await fut();
        let x = p.a;
        log.info(f"{x}");
        let v = await fetch_like("tag!");
        log.info(v);
        launch_future(select2(sleep(1), word()));
        log.info("raced");
    });
}
"#;

#[test]
fn an_async_consumer_runs_through_the_dependency_lane() {
    expect_lines("async", &["ink"], ASYNC_CONSUMER, &["7", "tag!", "raced"]);
}

// ---------------------------------------------------------------------
// http — the http package's rut face. The package carries its portable
// WASI 0.3 component provider (default-granted wasi:http/cli/clocks/
// random): a local TCP server in the test, the client's async chain
// driven by the CLI's driving loop, `send` resolving at headers, the
// drain taking the body.
// ---------------------------------------------------------------------

const HTTP_CONSUMER_TEMPLATE: &str = r#"
import { decode_utf8_lossy, launch_future } from "builtin";
import { HttpClient } from "http";
import { Logger } from "ink";

async function probe(log: Logger, url: string) -> nil {
    let client = HttpClient::new();
    let (resp, err) = await client.get(url).build().send();
    if (err != nil) {
        let why: string = err!.reason;
        log.info(why);
        return;
    }
    let v = resp!.status(); log.info(f"status={v}");
    let b = await resp!.body();
    let v2 = b.length(); log.info(f"body={v2}");
    let v3 = decode_utf8_lossy(b); log.info(f"text={v3}");
}

offer function main() {
    let log = Logger::new("t");
    launch_future(probe(log, "http://127.0.0.1:@PORT@/hello"));
}
"#;

/// One request, one fixed response: the headers land with the whole
/// 9-octet body, then the connection closes — the drain reads the
/// buffered octets past the close.
fn serve_one_hello() -> (u16, std::thread::JoinHandle<()>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = std::thread::spawn(move || {
        let (mut sock, _) = listener.accept().expect("accept");
        let mut buf = [0u8; 4096];
        let _ = sock.read(&mut buf);
        let _ = sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nhello rut");
        let _ = sock.flush();
    });
    (port, handle)
}

#[test]
fn a_http_consumer_runs_through_the_dependency_lane() {
    let (port, server) = serve_one_hello();
    let src = HTTP_CONSUMER_TEMPLATE.replace("@PORT@", &port.to_string());
    expect_lines(
        "http",
        &["http", "ink"],
        &src,
        &["status=200", "body=9", "text=hello rut"],
    );
    server.join().expect("the server thread");
}

// ---------------------------------------------------------------------
// ink — the logger (`docs/src/reference/packages.md`, the ink page): the
// `Logger` struct over `ink`'s own host rows, every level. There is no global
// output builtin — the logger IS the package's whole surface; it has
// neither a generic nor an async member to spell.
// ---------------------------------------------------------------------

const INK_CONSUMER: &str = r#"
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("app");
    log.info("started");
    log.debug("detail");
    log.warn("watch");
    log.error("boom");
    log.log("via-log");
}
"#;

#[test]
fn a_ink_consumer_runs_through_the_dependency_lane() {
    expect_lines(
        "ink",
        &["ink"],
        INK_CONSUMER,
        &["started", "detail", "watch", "boom", "via-log"],
    );
}

// ---------------------------------------------------------------------
// json — the serde package (`docs/src/reference/packages.md`, the json
// page): the generic entries `encode_json` / `decode_json` at two
// DISTINCT type arguments each (a scalar and a str — bare types; the
// reflection walker needs no wrapper and no bound), plus the pair
// law's failure arms on a broken lexeme and an out-of-range integer.
// (The wrapper-era record beside this row — a consumer type refused
// through the pkg's templates for a member the owner unit could not
// see — retired with the wrappers: the walker calls no consumer
// member, so consumer-typed instantiations are the link's ordinary
// template work, pinned by the driver suite.)
// ---------------------------------------------------------------------

const JSON_CONSUMER: &str = r#"
import { encode_json, decode_json } from "json";
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let (num, en) = decode_json::<int64>("64");
    if (en == nil) {
        let v = num!; log.info(f"i={v}");
    }
    let (word, es) = decode_json::<string>("\"hi\"");
    if (es == nil) {
        let v2 = word!; log.info(f"s={v2}");
    }
    let (j, ej) = encode_json(7);
    if (ej == nil) {
        let t: string = j!;
        log.info(f"enc={t}");
    }
    let (j2, ej2) = encode_json("out");
    if (ej2 == nil) {
        let t2: string = j2!;
        log.info(f"enc2={t2}");
    }
    let (bad, eb) = decode_json::<int64>("{oops");
    if (eb != nil) {
        log.info("bad rejected");
    }
    let (over, eo) = decode_json::<int64>("99999999999999999999");
    if (eo != nil) {
        log.info("overflow rejected");
    }
}
"#;

#[test]
fn a_json_consumer_runs_through_the_dependency_lane() {
    expect_lines(
        "json",
        &["json", "ink"],
        JSON_CONSUMER,
        &[
            "i=64",
            "s=hi",
            "enc=7",
            "enc2=\"out\"",
            "bad rejected",
            "overflow rejected",
        ],
    );
}

// The custom lane through the real CLI wasm engine: a consumer struct
// implements `OverriddenJsonCodec` (the pair shape `[x, y]`), round-
// trips through `encode_json`/`decode_json`, refuses a short pair with
// its own `WrongType`, and a malformed short `\u` returns a
// `DecodeJsonError` instead of trapping the wasm guest.
const JSON_CUSTOM_CODEC_CONSUMER: &str = r#"
import { encode_json, decode_json } from "json";
import { DecodeErrorKind, DecodeJsonError } from "json";
import { EncodeJsonError } from "json";
import { JsonReader, JsonWriter, OverriddenJsonCodec } from "json";
import { Logger } from "ink";

function dk_name(k: DecodeErrorKind) -> string {
    return
        when (k) {
            DecodeErrorKind::Unexpected -> "Unexpected",
            DecodeErrorKind::Truncated -> "Truncated",
            DecodeErrorKind::InvalidUtf8 -> "InvalidUtf8",
            DecodeErrorKind::WrongType -> "WrongType",
            DecodeErrorKind::Depth -> "Depth",
            DecodeErrorKind::Trailing -> "Trailing",
        };
}

struct Point2 implement OverriddenJsonCodec {
    public x: int32;
    public y: int32;

    public function new(x: int32, y: int32) -> Point2 {
        return Point2 { x: x, y: y };
    }

    public function to_json(self, w: JsonWriter) -> ?EncodeJsonError {
        w.begin_array();
        let x2 = self.x; w.number(f"{x2}");
        let y2 = self.y; w.number(f"{y2}");
        w.end_array();
        return w.error();
    }

    public function of_json(r: JsonReader) -> (?Point2, ?DecodeJsonError) {
        r.begin_array();
        let more_x = r.more();
        let x = if (more_x) { r.int() } else { 0int64 };
        let more_y = r.more();
        let y = if (more_y) { r.int() } else { 0int64 };
        r.end_array();
        if (r.error() != nil) {
            return (nil, r.error()!);
        }
        if (!more_x || !more_y) {
            return
                (
                    nil,
                    DecodeJsonError {
                        kind: DecodeErrorKind::WrongType,
                        at: r.offset(),
                        got: "",
                        expected: "both coordinates",
                    }
                );
        }
        return (Point2::new(x as int32, y as int32), nil);
    }
}

offer function main() {
    let log = Logger::new("t");
    let (enc, ee) = encode_json(Point2::new(3, 4));
    if (ee == nil) {
        let doc: string = enc!;
        log.info(f"encoded={doc}");
        let (dec, ed) = decode_json::<Point2>(doc);
        if (ed == nil) {
            let p: Point2 = dec!;
            let x3 = p.x; let y3 = p.y; log.info(f"decoded={x3},{y3}");
        }
    }
    let (bp, eb) = decode_json::<Point2>("[1]");
    let _ = bp;
    if (eb != nil) {
        let err: DecodeJsonError = eb!;
        let v = dk_name(err.kind); log.info(f"bad=[1] err={v}");
    }
    let (su, eu) = decode_json::<string>("\"\\u12\"");
    let _ = su;
    if (eu != nil) {
        log.info("short-u rejected");
    } else {
        log.info("short-u bad");
    }
}
"#;

#[test]
fn a_json_custom_codec_consumer_runs_through_the_dependency_lane() {
    expect_lines(
        "json-codec",
        &["json", "ink"],
        JSON_CUSTOM_CODEC_CONSUMER,
        &[
            "encoded=[3,4]",
            "decoded=3,4",
            "bad=[1] err=WrongType",
            "short-u rejected",
        ],
    );
}

// ---------------------------------------------------------------------
// sequence — the builtin `[T]` surface through the lane (`docs/src/
// reference/builtin-generic-types.md`): push/pop/index/for-of on
// `[i32]`, repeat + for-of on `[str]`, and `bytes::from([u8])`. The
// consumer rides the `ink` dep; the sequence itself is the
// engine's, so this pin proves the CLI store/run lane keeps the builtin
// surface working beside the packaged deps.
// ---------------------------------------------------------------------

const SEQUENCE_CONSUMER: &str = r#"
import { decode_utf8_lossy } from "builtin";
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("t");
    let v: [int32] = [];
    v.push(1);
    v.push(2);
    v.push(3);
    let last = v.pop();
    let v2 = v.length(); let v3 = v[1]; log.info(f"{v2} {last} {v3}");
    let total: int32 = 0;
    for (let x of v) {
        total += x;
    }
    log.info(f"sum={total}");
    let names: [string] = ["a"; 3];
    names.push("c");
    let joined = "";
    for (let n of names) {
        joined = f"{joined}{n}";
    }
    let v4 = names.length(); log.info(f"{joined} {v4}");
    let bs: [uint8] = [65uint8; 3];
    bs.push(66uint8);
    let b = bytes::from(bs);
    let v5 = b.length(); let v6 = decode_utf8_lossy(b); log.info(f"{v5} {v6}");
}
"#;

#[test]
fn a_sequence_consumer_runs_through_the_dependency_lane() {
    expect_lines(
        "sequence",
        &["ink"],
        SEQUENCE_CONSUMER,
        &["2 3 2", "sum=3", "aaac 4", "4 AAAB"],
    );
}

#[test]
fn a_path_dep_cycle_refuses_with_the_shared_chain_message() {
    let root = scratch("path-cycle");
    let app = root.join("app");
    let b = root.join("b");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"b": {"path": "../b"}}}"#,
    );
    write(
        &app,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    write(
        &b,
        "rut.jsonc",
        r#"{"name": "b", "deps": {"app": {"path": "../app"}}}"#,
    );
    write(
        &b,
        "src/index.rut",
        "offer function main() -> nil { return; }\n",
    );
    let home = root.join("home");
    for cmd in ["install", "run", "pack"] {
        let (code, _out, err) = rut_run(&home, &[cmd, app.to_str().unwrap()]);
        assert_eq!(code, 2, "{cmd}: {err}");
        assert!(err.starts_with(&format!("{cmd}: ")), "{cmd}: {err}");
        assert!(
            err.contains("path dependency cycle: `app` -> `b` -> `app`"),
            "{cmd}: {err}"
        );
        assert!(!err.contains(&format!("{cmd}: pack:")), "{cmd}: {err}");
    }
}
