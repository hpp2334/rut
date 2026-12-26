//! The packed-remount pins for the staged-shape laws (the review
//! round's F32 family, member-name half): a consumer whose OWN shapes
//! cross a pack → remount boundary must decode exactly as the
//! directory-compiled lane does.
//!
//! The lane under test is the tool's own temporary-run lane: the
//! directory packs (source zip), the zip remounts, a fresh
//! session links it, verify gates it, and the offer runs. At the
//! staged-copy rename's absence the packed enum's members spelled
//! their neighbors' words — the consumer's own shapes mis-attributed
//! across the boundary, and the custom codec's lanes round-trip through
//! the consumer's own `of_json` — the encode and the decode dispatch
//! the consumer's bodies both ways.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

mod common;

use common::empty;

/// The repo's package directories (the `path` rows a consumer
/// manifest spells — the user lane).
fn pkg_path(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../pkgs")
        .join(name)
        .join("rut");
    p.canonicalize().unwrap().to_string_lossy().to_string()
}

/// The world: a consumer whose enum and custom codec ride the json
/// pkg across a pack boundary. `extra` spells the offer body's tail.
fn write_world(dir: &Path, body: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let manifest = format!(
        r#"{{"name": "app", "deps": {{"ink": {{"path": "{ink}"}}, "json": {{"path": "{json}"}}}}}}"#,
        ink = pkg_path("ink"),
        json = pkg_path("json"),
    );
    std::fs::write(dir.join("rut.jsonc"), manifest).unwrap();
    std::fs::write(dir.join("src/index.rut"), body).unwrap();
}

/// The reflect-gated world: the same shape with the manifest's
/// `builtin: { reflect: true }` declared.
fn write_world_reflect(dir: &Path, body: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let manifest = format!(
        r#"{{"name": "app", "builtin": {{"reflect": true}}, "deps": {{"ink": {{"path": "{ink}"}}, "json": {{"path": "{json}"}}}}}}"#,
        ink = pkg_path("ink"),
        json = pkg_path("json"),
    );
    std::fs::write(dir.join("rut.jsonc"), manifest).unwrap();
    std::fs::write(dir.join("src/index.rut"), body).unwrap();
}

/// Pack the directory (source zip), remount the zip, link a fresh
/// session over it, verify, run `main`, and answer the logger sink.
fn packed_run(dir: &Path) -> Vec<String> {
    let bytes = common::pack_zip(dir, &empty()).expect("pack");
    let archive = rut_driver::Bundle::parse(&bytes).expect("remount");
    let lines: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = lines.clone();
    let mut chain = rut_driver::Session::builder().bundle(archive);
    for h in rut_ink::pkg(move |m| {
        sink.borrow_mut().push(m.to_string());
    })
    .hosts
    {
        chain = chain.host(h);
    }
    for h in rut_strbuild::pkg().hosts {
        chain = chain.host(h);
    }
    let compiled = chain
        .build()
        .compile()
        .expect("compile the remounted archive");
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
    let prog = compiled.graph.program.expect("linked program");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .hosts(compiled.hosts)
        .build()
        .expect("vm");
    vm.call::<_, ()>("main", ())
        .unwrap_or_else(|e| panic!("run: {} — {}", e.name(), e.msg));
    let out = lines.borrow().clone();
    assert!(!out.is_empty(), "the offer must log");
    out
}

/// The consumer's OWN custom codec crosses the pack boundary BOTH
/// ways: the encode emits the consumer's `[x, y]` array spelling
/// (never the standard record object), and the decode dispatches the
/// consumer's own `of_json` body through the identity law's runtime
/// fallbacks.
#[test]
fn packed_custom_codec_survives_remount() {
    let dir = rut_testkit::Scratch::new("packed-codec").join("app");
    write_world(
        &dir,
        r#"import { encode_json, decode_json, OverriddenJsonCodec, EncodeJsonError, DecodeJsonError, JsonReader, JsonWriter } from "json";
import { Logger } from "ink";

struct Point2 implement OverriddenJsonCodec {
    public x: i32;
    public y: i32;
    public function new(x: i32, y: i32) -> Point2 { return Point2 { x: x, y: y }; }
    public function to_json(self, w: JsonWriter) -> ?EncodeJsonError {
        w.begin_array();
        w.number(f"{self.x}");
        w.number(f"{self.y}");
        w.end_array();
        return w.error();
    }
    public function of_json(r: JsonReader) -> (?Point2, ?DecodeJsonError) {
        r.begin_array();
        let more_x = r.more();
        let x = if (more_x) { r.int() } else { 0i64 };
        let more_y = r.more();
        let y = if (more_y) { r.int() } else { 0i64 };
        r.end_array();
        if (r.error() != nil) { return (nil, r.error()!); }
        return (Point2::new(x as i32, y as i32), nil);
    }
}

offer function main() {
    let log = Logger::new("f32");
    let (p, e) = encode_json(Point2::new(3, 4));
    if (e != nil) { log.info("enc-failed"); return; }
    let (back, e2) = decode_json<Point2>(p!);
    if (e2 != nil) { log.info("dec-failed"); return; }
    log.info(f"{p!} back={back!.x},{back!.y}");
}
"#,
    );
    let out = packed_run(&dir);
    assert_eq!(out, vec![r#"[3,4] back=3,4"#]);
}

/// The reflect half (the F33 family): a consumer importing
/// `builtin::reflect` alongside json's generic entries crosses the pack
/// boundary without the bodyless-stub verify trap — the lane reaches
/// the offer's own decode outcome, exactly as the one-session
/// directory lane does.
#[test]
fn packed_reflect_import_survives_remount() {
    let dir = rut_testkit::Scratch::new("packed-reflect").join("app");
    write_world_reflect(
        &dir,
        r#"import { panic } from "builtin";
import { reflect } from "builtin";
import { Logger } from "ink";
import { encode_json, decode_json } from "json";

struct P { public x: i32; }

offer function main() {
    let log = Logger::new("f33");
    let t = reflect::type_of<P>();
    let v = reflect::Value::of_struct(t, [reflect::Value::of<i32>(7)]);
    let n = v!.field(0)!.get<i32>()!;
    let m: map<str, i32> = map<str, i32>{ "a": n };
    let (s, e) = encode_json(m);
    if (e != nil) { log.info("enc-failed"); return; }
    let (p, e2) = decode_json<P>(s!);
    if (e2 != nil) { log.info("dec-failed"); return; }
    log.info(f"got {p!.x}");
}
"#,
    );
    let out = packed_run(&dir);
    assert_eq!(out, vec![r#"dec-failed"#]);
}

/// The consumer's OWN enum crosses the pack boundary: the packed
/// members decode by their own names, never the neighbors'.
#[test]
fn packed_enum_members_survive_remount() {
    let dir = rut_testkit::Scratch::new("packed-enum").join("app");
    write_world(
        &dir,
        r#"import { encode_json } from "json";
import { Logger } from "ink";

enum Shade { Light, Dark }

offer function main() {
    let log = Logger::new("f32");
    let (s, e) = encode_json(Shade::Dark);
    if (e != nil) { log.info("enc-failed"); return; }
    log.info(f"enum={s!}");
}
"#,
    );
    let out = packed_run(&dir);
    assert_eq!(out, vec![r#"enum="Dark""#]);
}

/// The ancestral control: a plain record (no enum, no custom codec)
/// rode this lane correctly before the round — it still must.
#[test]
fn packed_plain_record_control() {
    let dir = rut_testkit::Scratch::new("packed-plain").join("app");
    write_world(
        &dir,
        r#"import { encode_json, decode_json } from "json";
import { Logger } from "ink";

struct P { public x: i32; }

offer function main() {
    let log = Logger::new("f32");
    let (s, e) = encode_json(P { x: 1 });
    if (e != nil) { log.info("enc-failed"); return; }
    let (back, e2) = decode_json<P>(s!);
    if (e2 != nil) { log.info("dec-failed"); return; }
    log.info(f"{s!} back={back!.x}");
}
"#,
    );
    let out = packed_run(&dir);
    assert_eq!(out, vec![r#"{"x":1} back=1"#]);
}
