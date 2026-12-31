//! The deps face's gate — the manifest grammar and the pin ledger,
//! driven through the `parse_manifest` envelope and the dep walk: the
//! dep-table rows (path/url, the retired keys' loud refusals, the
//! source-zip url law, the host shapes), the lock's pin stamping (and
//! a missing row staying honest `null`), the dev-deps rows, and the
//! named-dep mounts the walk lays down (impl methods riding the dep
//! index, the host fns, the mod-path stamps).

mod common;

use common::*;
use serde_json::Value;
use std::rc::Rc;

/// the plugin manifest's dep shape, INLINE and unpinned: the real
/// the extension test fixture manifest `integrations/vscode-extension/test/fixtures/dep-manifest/rut.jsonc` — the directory grammar's
/// spelling (the pin lives in rut.lock, never the manifest).
const PLUGIN_SHAPE: &str = r#"{
  "name": "plugin",
  "deps": {
    "server": { "path": "../server" },
    "mylib": { "url": "https://fixtures.test/mylib.zip" }
  }
}"#;

const MYLIB_URL: &str = "https://fixtures.test/mylib.zip";
/// a self-consistent pin row — the ledger's stamping, never a fetched value
const MYLIB_PIN: &str = "ce5f554cdf6f6dbfe758281e598e18b46158db7be26277b662c9ed3c1a5c71a7";

#[test]
fn manifest_rows_path_and_url() {
    let mut s = S::boot();
    let t = s.parse_manifest(PLUGIN_SHAPE);
    assert_eq!(t["name"], "plugin");
    // the envelope is exactly `{ name, deps, dev_deps }` — no
    // `entries`, no per-entry mode (the entry keys are retired)
    assert!(
        t.get("entries").is_none() && t.get("host").is_none(),
        "no entry rows on the wire: {t}"
    );
    // deps: the path row …
    let rows = t["deps"].as_array().unwrap();
    let server = rows.iter().find(|r| r["name"] == "server").unwrap();
    assert_eq!(
        server["source"],
        serde_json::json!({ "kind": "path", "dir": "../server" })
    );
    // … and the url row: UNPINNED at parse (the pin is the lock's row)
    let mylib = rows.iter().find(|r| r["name"] == "mylib").unwrap();
    assert_eq!(mylib["source"]["kind"], "url");
    assert_eq!(mylib["source"]["url"], MYLIB_URL);
    assert!(
        mylib["source"]["sha256"].is_null(),
        "no lock row ⇒ unpinned: {}",
        mylib["source"]
    );
    assert!(t["dev_deps"].as_array().unwrap().is_empty());
}

#[test]
fn the_lock_pins_the_url_rows_and_a_missing_row_stays_none() {
    // the walk-root rut.lock's rows stamp the url rows (parse_manifest
    // reads the ledger the walk fed); a url the lock does not name
    // stays `null` — the walk's install-recipe refusal
    let mut io = MemIo::default();
    io.put(
        "/ws/proj/src/index.rut",
        "offer function main() -> nil {\n}\n",
    );
    io.put("/ws/proj/rut.jsonc", PLUGIN_SHAPE);
    io.put(
        "/ws/proj/rut.lock",
        &rut_driver::render_lock(&rut_driver::LockFile::from_rows(vec![
            rut_driver::LockRow {
                pkg: "mylib".into(),
                version: None,
                url: MYLIB_URL.into(),
                sha256: MYLIB_PIN.into(),
            },
        ])),
    );
    let io = Rc::new(io);
    let mut s = S::with_io(&io);
    let out = s.resolve(&["/ws/proj"]);
    assert_eq!(
        out["missing"].as_array().unwrap().len(),
        1,
        "the store is cold: {out}"
    );
    // the ledger stands: parse_manifest now stamps the pinned row
    let t = s.parse_manifest(PLUGIN_SHAPE);
    let mylib = t["deps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "mylib")
        .unwrap();
    assert_eq!(
        mylib["source"]["sha256"], MYLIB_PIN,
        "the pin is lock-sourced: {}",
        mylib
    );
    // a session that never walked: the same manifest answers unpinned
    let mut s = S::boot();
    let t = s.parse_manifest(PLUGIN_SHAPE);
    let mylib = t["deps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "mylib")
        .unwrap();
    assert!(
        mylib["source"]["sha256"].is_null(),
        "no lock row ⇒ unpinned: {}",
        mylib
    );
}

#[test]
fn a_malformed_lock_hints_the_error_not_silent_pins() {
    // the walk surfaces the lock's parse error as the hint — the
    // ledger CLEARS (the honest unpinned refusal, never half-parsed)
    let url_manifest = r#"{"name": "p", "deps": {"mylib": {"url": "https://x/p.zip"}}}"#;
    let mut io = MemIo::default();
    io.put(
        "/ws/proj/rut.lock",
        &rut_driver::render_lock(&rut_driver::LockFile::from_rows(vec![
            rut_driver::LockRow {
                pkg: "mylib".into(),
                version: None,
                url: MYLIB_URL.into(),
                sha256: MYLIB_PIN.into(),
            },
        ])),
    );
    io.put("/ws/proj/rut.jsonc", url_manifest);
    io.put(
        "/ws/proj/rut.lock",
        r#"{"format": "rutlock", "format_version": 2, "deps": [{"pkg": "p", "url": "https://x/p.zip", "sha256": "nothex"}]}"#,
    );
    let io = Rc::new(io);
    let mut s = S::with_io(&io);
    let _out = s.resolve(&["/ws/proj"]);
    let notes = io.notes.borrow();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(
        notes.iter().any(|n| n.contains("64 hex digits")),
        "the parse error rides the hint: {notes:?}"
    );
    assert!(
        notes.iter().any(|n| n.contains("no sha256 pin")),
        "the cleared ledger's unpinned refusal: {notes:?}"
    );
    // the cleared ledger stands: the url row answers unpinned
    let mut s = S::with_io(&io);
    let t = s.parse_manifest(url_manifest);
    let mylib = t["deps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "mylib")
        .unwrap();
    assert!(mylib["source"]["sha256"].is_null(), "{}", mylib);
}

#[test]
fn the_retired_keys_refuse_loudly() {
    // the RETIRED keys refuse loudly — `type`/`entry` with the
    // one-package-kind message, `consts`/`namespace` with theirs —
    // no lane grandfathered. An ordinary manifest — the merged
    // plugin shape, its host rows beside ordinary source — parses
    // clean.
    let mut s = S::boot();
    let t = s.parse_manifest(r#"{ "name": "plugin" }"#);
    assert_eq!(t["name"], "plugin");
    assert!(t.get("entries").is_none(), "no entry rows: {t}");
    // `type` — the package kind is gone; there is ONE kind
    let bad = s.parse_manifest(r#"{ "name": "sample", "type": "host" }"#);
    let err = bad["error"].as_str().unwrap();
    assert!(
        err.contains("type: retired") && err.contains("one package kind"),
        "the refusal names the law: {err}"
    );
    let bad = s.parse_manifest(r#"{ "name": "sample", "type": "lib" }"#);
    let err = bad["error"].as_str().unwrap();
    assert!(
        err.contains("type: retired"),
        "no kind grandfathered: {err}"
    );
    // `entry` — the root module is `src/index.rut`, declared by the law
    let bad = s.parse_manifest(r#"{ "name": "sample", "entry": { "type": "./surface.d.rut" } }"#);
    let err = bad["error"].as_str().unwrap();
    assert!(
        err.contains("entry: retired") && err.contains("src/index.rut"),
        "the refusal names the law: {err}"
    );
    // the consts RETIRED from the manifest: the ONE grammar refuses
    // the key loudly
    let bad = s.parse_manifest(r#"{"name": "sample", "consts": {"PI": 3.141592653589793}}"#);
    let err = bad["error"].as_str().unwrap();
    assert!(
        err.contains("consts: retired"),
        "the refusal names the law: {err}"
    );
    // the bundle wire pair RETIRED with the compiled artifact: the
    // strict-keys law refuses `format` / `format_version` like any
    // unknown key (no special retirement message)
    let bad = s.parse_manifest(r#"{"name": "x", "format": "rutbundle", "format_version": 23}"#);
    let err = bad["error"].as_str().unwrap();
    assert!(
        err.contains("unknown key") && err.contains("format"),
        "{err}"
    );
    // the url lane is source-only: the path (before any `?`/`#`) must
    // end `.zip`; anything else refuses at parse
    let bad = s.parse_manifest(
        r#"{"name": "x", "deps": {"mylib": {"url": "https://example.com/mylib.rutbundle"}}}"#,
    );
    let err = bad["error"].as_str().unwrap();
    assert!(err.contains("must name a source zip ending .zip"), "{err}");
    let t = s.parse_manifest(
        r#"{"name": "x", "deps": {"mylib": {"url": "https://example.com/mylib.zip"}}}"#,
    );
    assert_eq!(t["name"], "x", "{t}");
    // the retired `namespace` key refuses loudly, naming the spellings
    // that replaced it
    let bad = s.parse_manifest(r#"{ "name": "s", "namespace": "Math" }"#);
    let err = bad["error"].as_str().unwrap();
    assert!(
        err.contains("namespace: retired") && err.contains("delete the key"),
        "{err}"
    );
}

#[test]
fn dev_descriptor_rows_ride() {
    let mut s = S::boot();
    let t = s.parse_manifest(
        r#"{
  "name": "json",
  "dev-deps": { "flow": { "path": "../flow" } }
}"#,
    );
    let rows = t["dev_deps"].as_array().unwrap();
    let flow = rows.iter().find(|r| r["name"] == "flow").expect("dev row");
    assert_eq!(
        flow["source"],
        serde_json::json!({ "kind": "path", "dir": "../flow" })
    );
}

#[test]
fn a_bad_manifest_is_the_error() {
    let mut s = S::boot();
    let bad = s.parse_manifest("{\"name\": six}");
    let err = bad["error"].as_str().unwrap();
    assert!(err.starts_with("1:10: "), "{err}");
}

// ---- the named-dep mounts the walk lays down ----

#[test]
fn a_host_rows_pkg_mount_indexes_the_fns() {
    // the walk mounts a pkg whose `src/index.rut` declares `pub host fn`
    // rows beside ordinary source (the merged host-rows shape): the
    // flat fns ride the ordinary paths (the `use plugin::{
    // sb_new }` form indexes exactly as authored source)
    let mut io = MemIo::default();
    io.put("/ws/plugin/rut.jsonc", "{\n  \"name\": \"plugin\"\n}\n");
    io.put(
        "/ws/plugin/src/index.rut",
        "export host function sb_new(cap: int32) -> opaque;\nexport host function sb_len(b: opaque) -> int32;\n",
    );
    io.put(
        "/ws/proj/rut.jsonc",
        "{\n  \"name\": \"proj\",\n  \"deps\": {\"plugin\": {\"path\": \"/ws/plugin\"}}\n}\n",
    );
    io.put(
        "/ws/plugin/src/index.rut",
        "export host function sb_new(cap: int32) -> opaque;\nexport host function sb_len(b: opaque) -> int32;\n",
    );
    let io = Rc::new(io);
    let mut s = S::with_io(&io);
    let out = s.resolve(&["/ws/proj"]);
    assert_eq!(out["missing"].as_array().unwrap().len(), 0, "{out}");
    assert_eq!(io.notes.borrow().len(), 0, "{:?}", io.notes.borrow());

    // the brace tier offers the fns
    let uri = "file:///t/main.rut";
    let items = s.complete_at(uri, "import {  } from \"plugin\";", "import { ", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"sb_new"), "the host rows complete: {ls:?}");
    assert!(ls.contains(&"sb_len"), "every flat row completes: {ls:?}");
    assert!(
        !ls.contains(&"PI"),
        "no invented consts (the host rows are fns only): {ls:?}"
    );

    // the leaf resolves into the pkg's own root file (F12 lands in
    // the dep's real file)
    let hits = s.def_in(
        uri,
        "import { sb_new } from \"plugin\";\noffer function main() {\n}\n",
        "{ sb_new }",
        1,
        2,
    );
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///ws/plugin/src/index.rut");
}

#[test]
fn a_trees_single_file_child_mounts() {
    // a pkg's `pub mod tool;` declares the SINGLE-FILE child
    // `tool.rut` beside the root — the compiler probes both child
    // spellings (`rut-native`'s `dir_child_lookup`), so the walk must
    // too: the edge mounts, the leaf's hover answers, and the check
    // lane type-checks the consumer.
    let mut io = MemIo::default();
    io.put("/ws/hh/rut.jsonc", "{\n  \"name\": \"hh\"\n}\n");
    io.put(
        "/ws/hh/src/index.rut",
        "export * as tool from \"./tool\";\n",
    );
    io.put(
        "/ws/hh/src/tool.rut",
        "export host function helper() -> int32;\n",
    );
    io.put(
        "/ws/app/rut.jsonc",
        "{\n  \"name\": \"app\",\n  \"deps\": {\"hh\": {\"path\": \"../hh\"}}\n}\n",
    );
    let app = "import { helper } from \"hh\";\noffer function main() {\n    let n = helper();\n}\n";
    io.put("/ws/app/src/index.rut", app);
    let io = Rc::new(io);
    let mut s = S::with_io(&io);
    let out = s.resolve(&["/ws/app"]);
    assert_eq!(
        out["missing"].as_array().unwrap().len(),
        0,
        "a clean mount: {out}"
    );

    // the namespace name in the root's edge lands on the child file's
    // top — the single-file twin
    let root_uri = "file:///ws/hh/src/index.rut";
    let root = "export * as tool from \"./tool\";\n";
    s.index_file_at(root_uri, root, Some("hh"), "index.rut");
    let hits = s.def_in(root_uri, root, "tool", 1, 0);
    // the leaf's hover at its use site in the app
    let app_uri = "file:///ws/app/src/index.rut";
    s.index_file_at(
        app_uri,
        "import * as hh from \"hh\";\noffer function main() {\n    let n = hh::tool::helper();\n}\n",
        Some("app"),
        "index.rut",
    );
    let app = "import * as hh from \"hh\";\noffer function main() {\n    let n = hh::tool::helper();\n}\n";
    let hover = s.hover_in(app_uri, app, "helper", 1, 2);
    // the pin's ONE red names both answers — before the fix the edge was
    // `[]` and the hover `null`
    assert!(
        hits.len() == 1 && !no_hover(&hover),
        "the walk's two answers — edge: {hits:?}; hover: {hover}"
    );
    // the walk collapses `..` lexically — the origin spells the file's
    // true path, one spelling per file (dep_walk's path law)
    assert_eq!(
        hits[0]["uri"], "file:///ws/hh/src/tool.rut",
        "the child file: {hits:?}"
    );
    assert_eq!(
        hits[0]["range"],
        serde_json::json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}),
        "the child file top: {hits:?}"
    );

    // the leaf's hover answers the child's row
    let md = markdown(hover);
    assert!(
        md.contains("export host function helper() -> int32"),
        "the leaf's hover answers the child's row: {md}"
    );

    // the app's CHECK lane — the compile over the mounted tree:
    // `helper` binds and type-checks
    let a = s.analyze(app_uri, app);
    let diags = a["diags"].as_array().unwrap();
    assert!(
        diags.is_empty(),
        "the app's check lane mounts the tree: {a}"
    );
}

#[test]
fn a_trees_child_keeps_its_own_edges() {
    // the nested edge: a child with its own `pub mod inner;` mounts
    // its edge and the inner child walks — the app's use of the
    // nested leaf resolves.
    let mut io = MemIo::default();
    io.put("/ws/hh/rut.jsonc", "{\n  \"name\": \"hh\"\n}\n");
    io.put(
        "/ws/hh/src/index.rut",
        "export * as tool from \"./tool\";\n",
    );
    io.put(
        "/ws/hh/src/tool.rut",
        "export host function tag() -> int32;\nexport * as inner from \"./inner\";\n",
    );
    io.put(
        "/ws/hh/src/inner/index.rut",
        "export host function deep() -> int32;\n",
    );
    io.put(
        "/ws/app/rut.jsonc",
        "{\n  \"name\": \"app\",\n  \"deps\": {\"hh\": {\"path\": \"../hh\"}}\n}\n",
    );
    let app = "import * as hh from \"hh\";\noffer function main() {\n    let n = hh::tool::inner::deep();\n}\n";
    io.put("/ws/app/src/index.rut", app);
    let io = Rc::new(io);
    let mut s = S::with_io(&io);
    let out = s.resolve(&["/ws/app"]);
    assert_eq!(out["missing"].as_array().unwrap().len(), 0, "{out}");

    let app_uri = "file:///ws/app/src/index.rut";
    let hits = s.def_in(app_uri, app, "deep()", 1, 0);
    assert_eq!(
        hits.len(),
        1,
        "the child's own edge walks to the leaf: {hits:?}"
    );
    assert!(
        hits[0]["uri"]
            .as_str()
            .unwrap()
            .ends_with("/hh/src/inner/index.rut"),
        "the inner module: {hits:?}"
    );
}

#[test]
fn the_ambiguity_hint_names_the_trees_true_child_file() {
    // F50: a tree's both-spellings refusal names the file the
    // loader actually probed — `NAME/index.rut` beside `NAME.rut` —
    // never some other spelling.
    let mut io = MemIo::default();
    io.put("/ws/hh/rut.jsonc", "{\n  \"name\": \"hh\"\n}\n");
    io.put(
        "/ws/hh/src/index.rut",
        "export * as tool from \"./tool\";\n",
    );
    io.put(
        "/ws/hh/src/tool.rut",
        "export host function a() -> int32;\n",
    );
    io.put(
        "/ws/hh/src/tool/index.rut",
        "export host function a() -> int32;\n",
    );
    io.put("/ws/hh/rut.jsonc", "{\n  \"name\": \"hh\"\n}\n");
    let io = Rc::new(io);
    let mut s = S::with_io(&io);
    let _ = s.resolve(&["/ws/hh"]);
    let notes = io.notes.borrow();
    assert!(
        notes
            .iter()
            .any(|n| n.contains("tool/index.rut") && n.contains("tool.rut")),
        "the hint names the tree's true child file: {notes:?}"
    );
}

#[test]
fn dep_body_methods_ride_the_dep_index() {
    // THE member law: a dep source's body methods ride the dep index,
    // so a consumer's `log.info(…)` click resolves through the member
    // fallback to the dep index's fn — the ink shape that
    // stranded every scaffold's method jump. The binding types through
    // the construction member (`Logger::new(..)` — v31: the braced
    // struct's bare call form is gone)
    let mut s = S::boot();
    const INK: &str = concat!(
        "export host function create_logger(msg: string) -> opaque;\n",
        "export host function logger_log(logger: opaque, level: int32, msg: string);\n",
        "export struct Logger {\n",
        "    internal: opaque;\n",
        "\n",
        "    public function new(msg: string) -> Self { return Self { internal: create_logger(msg) }; }\n",
        "    public function info(self, msg: string) -> nil { logger_log(self.internal, 1, msg); }\n",
        "}\n",
    );
    s.index_file_at(
        "file:///deps/ink/src/index.rut",
        INK,
        Some("ink"),
        "index.rut",
    );
    let consumer =
        "import { Logger } from \"ink\";\noffer function main() {\n    let log = Logger::new(\"hello\");\n    log.info(\"hi\");\n}\n";
    let uri = "file:///t/main.rut";
    let hits = s.def_in(uri, consumer, "log.info", 1, 4);
    assert_eq!(hits.len(), 1, "the .info click resolves: {hits:?}");
    assert_eq!(hits[0]["uri"], "file:///deps/ink/src/index.rut");
    assert_target(INK, &hits[0], "info(self", 1, 4, "the dep's impl fn");
}

// ---- the check lane's degraded retry (the folder-only e2e pin's
// native twin): a doc whose dep closure is unresolved used to silence
// the WHOLE semantic set — the run's closure refusal carries no spans,
// and `Err` meant an empty collection. Silence is the bug: the doc's own name
// errors must survive. ----

/// the self-contained ink surface (the nested e2e fixture's shape — no
/// dangling heads of its own, so the full world assembles)
const CLEAN_INK: &str = "export struct Logger {\n    internal: opaque;\n\n    public function info(self, msg: string) -> nil {\n        return;\n    }\n}\n";

#[test]
fn an_unresolvable_closure_keeps_the_docs_own_errors() {
    // the headline pin: the doc names `ink`, nothing mounts it — the
    // run refuses — and the DEGRADED retry still answers the doc's own
    // unknowns: `y` at its site, the unnameable `Logger` at its call.
    // The use statement itself stays clean (the head is blanked
    // span-preserving in the degraded copy), and nothing lands outside
    // the doc's true misses.
    let mut s = S::boot();
    let doc = "import { Logger } from \"ink\";\noffer function main() {\n    let log = Logger(\"x\");\n    let x = y;\n}\n";
    let uri = "file:///ws/app/src/index.rut";
    s.index_file_at(uri, doc, Some("app"), "index.rut");
    let a = s.analyze(uri, doc);
    let diags = a["diags"].as_array().unwrap();
    assert_eq!(diags.len(), 2, "the two true misses, no more: {a}");

    // the headline: the doc's OWN unknown name squiggles at its line
    let (y_line, y_ch) = pos_of(doc, "= y;", 1);
    let (y_line, y_ch) = (i64::from(y_line), i64::from(y_ch) + 2); // the needle is `= y;` — the ident starts +2
    let hits: Vec<&Value> = diags
        .iter()
        .filter(|d| d["message"].as_str().unwrap().contains("`y`"))
        .collect();
    assert_eq!(hits.len(), 1, "one `y` squiggle: {a}");
    assert!(
        hits[0]["message"]
            .as_str()
            .unwrap()
            .contains("unknown name"),
        "the doc's own unknown name: {a}"
    );
    assert_eq!(pos_pair(&hits[0]["range"]["start"]), (y_line, y_ch), "{a}");
    assert_eq!(
        pos_pair(&hits[0]["range"]["end"]),
        (y_line, y_ch + 1),
        "{a}"
    );

    // the unmounted head's honest miss: `Logger` squiggles at its CALL
    // (a true squiggle — the head really is unnameable), never on the
    // use statement
    let (call_line, call_ch) = pos_of(doc, "Logger(\"x\")", 1);
    let (call_line, call_ch) = (i64::from(call_line), i64::from(call_ch));
    let hits: Vec<&Value> = diags
        .iter()
        .filter(|d| d["message"].as_str().unwrap().contains("Logger"))
        .collect();
    assert_eq!(hits.len(), 1, "one `Logger` squiggle: {a}");
    assert!(
        hits[0]["message"].as_str().unwrap().contains("unknown"),
        "the unnameable head's miss: {a}"
    );
    assert_eq!(
        pos_pair(&hits[0]["range"]["start"]),
        (call_line, call_ch),
        "{a}"
    );
    assert!(
        diags.iter().all(|d| d["range"]["start"]["line"] != 0),
        "the use line stays clean: {a}"
    );
}

#[test]
fn a_resolved_closure_rides_the_ok_branch() {
    // the Ok branch is untouched: the same doc against a RESOLVABLE
    // closure answers exactly today's set — the not-callable lint (a
    // braced struct called directly — v31: the call form is the
    // newtype's mint only) beside the doc's own unknown name, the
    // dep's surface binding clean around them
    let mut s = S::boot();
    s.index_file_at(
        "file:///deps/ink/src/index.rut",
        CLEAN_INK,
        Some("ink"),
        "index.rut",
    );
    let doc = "import { Logger } from \"ink\";\noffer function main() {\n    let log = Logger(\"x\");\n    log.info(\"hi\");\n    let x = y;\n}\n";
    let uri = "file:///ws/app/src/index.rut";
    s.index_file_at(uri, doc, Some("app"), "index.rut");
    let a = s.analyze(uri, doc);
    let diags = a["diags"].as_array().unwrap();
    assert_eq!(diags.len(), 2, "the Ok branch's answer, unchanged: {a}");
    let (y_line, y_ch) = pos_of(doc, "= y;", 1);
    let hits: Vec<&Value> = diags
        .iter()
        .filter(|d| d["message"].as_str().unwrap().contains("`y`"))
        .collect();
    assert_eq!(hits.len(), 1, "the doc's own unknown name: {a}");
    assert_eq!(
        pos_pair(&hits[0]["range"]["start"]),
        (i64::from(y_line), i64::from(y_ch) + 2),
        "the doc's own unknown name at its site: {a}"
    );
    assert!(
        diags
            .iter()
            .any(|d| d["message"].as_str().unwrap().contains("is not callable")),
        "the not-callable lint rides the resolved world, as today: {a}"
    );
}

#[test]
fn a_dirty_doc_degrades_without_duplication() {
    // a syntax-damaged doc beside a dangling use: the closure gate
    // skips the dirty file, the compile reports the syntax, and the
    // merge dedupes the TRUE duplicates (same range AND message) — the
    // degraded set only ever ADDS distinct sites
    let mut s = S::boot();
    let doc = "import { Logger } from \"ink\";\noffer function main() {\n    let x = ;\n    let z = q;\n}\n";
    let uri = "file:///ws/app/src/index.rut";
    s.index_file_at(uri, doc, Some("app"), "index.rut");
    let a = s.analyze(uri, doc);
    let diags = a["diags"].as_array().unwrap();
    assert_eq!(
        diags.len(),
        1,
        "the syntax set is one L1 row, exactly once: {a}"
    );
    assert_eq!(
        diags[0]["message"], "expected an expression, found `;`",
        "the one located syntax row: {a}"
    );
    assert_eq!(diags[0]["range"]["start"]["line"], 2, "{a}");
    assert_eq!(diags[0]["range"]["start"]["character"], 12, "{a}");
    assert_eq!(diags[0]["range"]["end"]["line"], 2, "{a}");
    assert_eq!(diags[0]["range"]["end"]["character"], 13, "{a}");
    assert!(
        diags
            .iter()
            .all(|d| d["message"].as_str().unwrap().contains("expected")),
        "the parse lane's own diags: {a}"
    );
}

#[test]
fn module_name_stamps_spell_the_tree() {
    // the mod-path stamps ride the scan lane's envelope: the root's
    // `pub mod layout;` edge answers the walk's next hop, the child's
    // rows complete under their path, and the completion detail spells
    // the mounted display
    let mut s = S::boot();
    // `use gadgets::` — the walkable child's row spells the mounted
    // display; the child's exports complete under their path
    s.index_file_at(
        "file:///deps/gadgets/index.rut",
        "export * as layout from \"./layout\";\nexport function tag() -> int32 { return 1; }\n",
        Some("gadgets"),
        "index.rut",
    );
    s.index_file_at(
        "file:///deps/gadgets/layout/index.rut",
        "export struct Column {\n    w: int32;\n}\n",
        Some("gadgets"),
        "layout/index.rut",
    );
    let uri = "file:///t/main.rut";
    let items = s.complete_at(uri, "import {  } from \"gadgets\";", "import { ", 1);
    let layout = item(&items, "layout");
    assert_eq!(layout["kind"], k::MODULE, "{}", layout);
    assert!(
        layout["detail"]
            .as_str()
            .unwrap()
            .contains("namespace layout"),
        "{}",
        layout
    );
    let src = "import * as gadgets from \"gadgets\";\nfunction f() -> nil { gadgets::layout:: }\n";
    let items = s.complete_at(uri, src, "gadgets::layout::", 1);
    assert!(
        offers(&items, "Column"),
        "the child's exports complete: {:?}",
        labels(&items)
    );
}

#[test]
fn a_dep_without_consts_indexes_none() {
    // a lib dep carries no surface consts — the brace tier offers its
    // structs and fns, never invented const rows
    let mut s = S::boot();
    s.index_file_at(
        "file:///deps/mylib.rut",
        "export struct Widget {\n}\n",
        Some("mylib"),
        "index.rut",
    );
    let items = s.complete_at(
        "file:///t/main.rut",
        "import {  } from \"mylib\";",
        "import { ",
        1,
    );
    let ls = labels(&items);
    assert!(ls.contains(&"Widget"), "{ls:?}");
    assert!(!ls.contains(&"PI"), "no invented consts: {ls:?}");
}

// ---- the manifest envelope's shape ----

#[test]
fn a_manifest_carries_no_entry_rows() {
    // the one package kind: the dep table is `{ name, deps,
    // dev_deps }` — no `entries` rows, no `host` flag, no per-entry
    // mode. The root module is `src/index.rut`, the convention every
    // lane reads.
    let mut s = S::boot();
    let t = s.parse_manifest(r#"{ "name": "h" }"#);
    assert_eq!(t["name"], "h");
    assert!(
        t.get("entries").is_none() && t.get("host").is_none(),
        "the envelope spells the law: {t}"
    );
    let t = s.parse_manifest(r#"{ "name": "myhost" }"#);
    assert_eq!(t["name"], "myhost", "{t}");
    assert!(t["deps"].as_array().unwrap().is_empty(), "{t}");
}

/// the byte-span assert the file-local targets share
fn assert_target(
    src: &str,
    loc: &serde_json::Value,
    needle: &str,
    occ: usize,
    len: usize,
    what: &str,
) {
    let want = byte_of(src, needle, occ) as usize;
    assert_eq!(span_of(src, loc), (want, want + len), "{what}: {loc}");
}
