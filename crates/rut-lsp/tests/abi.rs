//! The language core's ABI gate — the envelopes and the session state
//! the extension drives, asserted through the public `Lsp` handle the
//! same way the hosts call it — async bridges over the loop, driven on
//! a deterministic single-threaded `LocalPool` (`Lsp::spawn_native`,
//! the native half of the executor seam; the wasm face parks the same
//! loop on `spawn_local`). The queries underneath have their own
//! gates, and the wasm attribute layer itself (the exported struct, the
//! promise bridge) is covered by the extension's through-wasm e2e.

mod common;

use common::MemIo;
use rut_lsp::Lsp;

/// parse an export's JSON answer
fn take(json: String) -> serde_json::Value {
    serde_json::from_str(&json).expect("the envelope is valid JSON")
}

/// The plugin manifest's dep shape, INLINE and unpinned: the real
/// the extension test fixture manifest `integrations/vscode-extension/test/fixtures/dep-manifest/rut.jsonc` — the directory grammar's
/// spelling (the pin lives in rut.lock, never the manifest).
const PLUGIN_SHAPE: &str = r#"{
  "name": "plugin",
  "deps": {
    "server": { "path": "../server" },
    "flow": { "url": "https://fixtures.test/flow.zip" }
  }
}"#;

#[test]
fn manifest_envelope_spells_the_dep_table() {
    let (lsp, mut pool) = Lsp::spawn_native();
    // the BOOT ledger is empty: the url row answers `sha256: null` —
    // the unpinned refusal, never a guessed pin
    let out = take(pool.run_until(lsp.parse_manifest(PLUGIN_SHAPE.to_string())));
    assert_eq!(out["name"], "plugin");
    // the envelope is exactly `{ name, deps, dev_deps }` — the
    // entry keys are retired (the root module is `src/index.rut`, the
    // convention every lane reads)
    assert!(
        out.get("entries").is_none() && out.get("host").is_none(),
        "no entry rows on the wire: {out}"
    );
    let rows = out["deps"].as_array().unwrap();
    let server = rows.iter().find(|r| r["name"] == "server").unwrap();
    assert_eq!(
        server["source"],
        serde_json::json!({ "kind": "path", "dir": "../server" })
    );
    assert!(
        server.get("optional").is_none(),
        "the retired `optional` key never rides the row: {server}"
    );
    let flow = rows.iter().find(|r| r["name"] == "flow").unwrap();
    assert_eq!(flow["source"]["kind"], "url");
    assert!(
        flow["source"]["sha256"].is_null(),
        "no lock row ⇒ unpinned: {}",
        flow["source"]
    );
}

#[test]
fn the_retired_keys_and_the_error_envelope() {
    let (lsp, mut pool) = Lsp::spawn_native();
    let out =
        take(pool.run_until(lsp.parse_manifest(r#"{ "name": "h", "type": "host" }"#.to_string())));
    assert!(
        out["error"].as_str().unwrap().contains("type: retired"),
        "the package kind is gone — the key refuses loudly: {out}"
    );
    let out = take(pool.run_until(
        lsp.parse_manifest(r#"{ "name": "h", "entry": { "type": "./s.rut" } }"#.to_string()),
    ));
    assert!(
        out["error"].as_str().unwrap().contains("entry: retired"),
        "the entry override is gone — the key refuses loudly: {out}"
    );
    // a malformed manifest is the error envelope — the host's hint
    let bad = take(pool.run_until(lsp.parse_manifest("{\"name\": six}".to_string())));
    assert!(
        bad["error"].as_str().unwrap().starts_with("1:10: "),
        "{bad}"
    );
}

#[test]
fn complete_answers_locals_and_members_at_the_end_of_buffer() {
    let (lsp, mut pool) = Lsp::spawn_native();
    // plan3 phase 1 (A7): the doc ends EXACTLY at the incomplete
    // stmt — the parser ends the block's span at the EOF token, the
    // cursor sits ON `hi`, and before the scope extension the member
    // tier dropped the receiver (an empty list). The fn body's scope
    // extends through the source end, so the member tier answers
    // through the doc-sync entry — never the bare keyword dump.
    let doc = "struct List {\n    items: int32;\n\n    function count(self) -> int32 { return 0; }\n}\nfunction go() -> nil {\n    let list = List::new();\n    list.";
    let uri = "file:///ws/eof-member.rut";
    let last = doc.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line = doc[..last].matches('\n').count() as u32;
    let ch = (doc.len() - last) as u32;
    let items = take(pool.run_until(lsp.complete(uri.to_string(), doc.to_string(), line, ch)));
    let labels: Vec<&str> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap())
        .collect();
    for want in ["items", "count"] {
        assert!(
            labels.contains(&want),
            "member completion at EOF lacks '{want}': {labels:?}"
        );
    }
    assert!(
        !labels.contains(&"function"),
        "no keyword dump after a dot at EOF: {labels:?}"
    );

    // the locals tier (A1) at the same moment: `che⏐` after
    // `let mut checked …` — the binding rides the variable kind
    let doc = "function go() -> nil {\n    let checked: string = \" \";\n    che";
    let uri = "file:///ws/eof-locals.rut";
    let last = doc.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line = doc[..last].matches('\n').count() as u32;
    let ch = (doc.len() - last) as u32;
    let items = take(pool.run_until(lsp.complete(uri.to_string(), doc.to_string(), line, ch)));
    let arr = items.as_array().unwrap();
    let labels: Vec<&str> = arr.iter().map(|i| i["label"].as_str().unwrap()).collect();
    assert!(
        labels.contains(&"checked"),
        "the local completes at EOF: {labels:?}"
    );
    let checked = arr.iter().find(|i| i["label"] == "checked").unwrap();
    assert_eq!(checked["kind"], 6, "LSP VARIABLE kind: {}", checked["kind"]);
    // ahead of the keyword table
    let checked_at = arr.iter().position(|i| i["label"] == "checked").unwrap();
    let let_at = arr.iter().position(|i| i["label"] == "let").unwrap();
    assert!(checked_at < let_at, "locals ride ahead of the keywords");
}

#[test]
fn complete_answers_the_type_tier_at_an_annotation() {
    let (lsp, mut pool) = Lsp::spawn_native();
    // A3 through the bindgen face: `let v: u⏐` — the primitive table
    // rides the prefix, the keyword table / fns / locals stay off
    let doc = "function go() -> nil {\n    let v: u\n}\n";
    let uri = "file:///ws/type-tier.rut";
    let items = take(pool.run_until(lsp.complete(uri.to_string(), doc.to_string(), 1, 12)));
    let labels: Vec<&str> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap())
        .collect();
    for want in ["uint8", "uint16", "uint32", "uint64"] {
        assert!(
            labels.contains(&want),
            "primitive `{want}` completes at the annotation: {labels:?}"
        );
    }
    for absent in ["function", "let", "go"] {
        assert!(
            !labels.contains(&absent),
            "`{absent}` must stay off a type position: {labels:?}"
        );
    }
    // the bare colon boundary — the full tier, no keywords
    let doc = "function go() -> nil {\n    let v: \n}\n";
    let items = take(pool.run_until(lsp.complete(uri.to_string(), doc.to_string(), 1, 11)));
    let labels: Vec<&str> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap())
        .collect();
    assert!(
        labels.contains(&"int32") && labels.contains(&"string"),
        "the bare colon tier: {labels:?}"
    );
    assert!(
        !labels.contains(&"function"),
        "no keyword table at the boundary: {labels:?}"
    );
}

#[test]
fn code_actions_answers_the_quickfix_envelope() {
    // the lightbulb's envelope through the bindgen face: the dep world
    // mounts through the walk (the widget lib a DIRECT dep — the gate the
    // tier lives by), and the doc's unresolvable `Widget` offers its one
    // quick fix. The crate owns this envelope — the exact key set is the
    // law.
    let mut io = MemIo::default();
    io.put(
        "/ws/proj/rut.jsonc",
        "{\n  \"name\": \"proj\",\n  \"deps\": {\"widgets\": {\"path\": \"/ws/widgets\"}}\n}\n",
    );
    io.put(
        "/ws/proj/src/index.rut",
        "offer function main() -> nil {\n}\n",
    );
    io.put("/ws/widgets/rut.jsonc", "{\n  \"name\": \"widgets\"\n}\n");
    io.put(
        "/ws/widgets/src/index.rut",
        "export struct Widget {\n    n: int32;\n}\n",
    );
    let (lsp, mut pool) = Lsp::spawn_native();
    pool.run_until(lsp.set_env_io(std::rc::Rc::new(io)));
    let walk = take(pool.run_until(lsp.resolve_deps("[\"/ws/proj\"]".to_string())));
    assert!(
        walk["missing"].as_array().is_none_or(|m| m.is_empty()),
        "the world mounts clean: {walk}"
    );
    let uri = "file:///ws/proj/src/index.rut";
    let doc = "function f(r: Widget) -> nil {\n}\n";
    pool.run_until(lsp.analyze(uri.to_string(), doc.to_string()));
    let out = take(pool.run_until(lsp.code_actions(uri.to_string(), 0, 16)));
    let actions = out.as_array().expect("the codeActions answer is an array");
    assert_eq!(actions.len(), 1, "one quick fix: {actions:?}");
    let a = &actions[0];
    let mut keys: Vec<&str> = a
        .as_object()
        .expect("an action object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["edit", "kind", "title"], "the exact key set: {a}");
    assert_eq!(a["title"], "import { Widget } from \"widgets\";", "{}", a);
    assert_eq!(a["kind"], "quickfix", "{}", a);
    let changes = a["edit"]["changes"]
        .as_object()
        .expect("the edit's changes map");
    let edits = changes
        .get(uri)
        .expect("the edit keys at the asking uri")
        .as_array()
        .unwrap();
    assert_eq!(edits.len(), 1, "one text edit: {a}");
    assert_eq!(edits[0]["range"]["start"]["line"], 0, "{}", a);
    assert_eq!(edits[0]["range"]["start"]["character"], 0, "{}", a);
    assert_eq!(
        edits[0]["newText"], "import { Widget } from \"widgets\";\n",
        "{}",
        a
    );
}

#[test]
fn definition_on_the_mod_edge_names_the_child_file_top() {
    let (lsp, mut pool) = Lsp::spawn_native();
    // the lane through the bindgen face: the root file is BOTH a
    // stamped index (its uri carries the record the index lane laid
    // down, which opening adopts) and the analyzed doc; the namespace
    // row's `helpers` jumps to the mounted child at 0:0
    let root = "export * as helpers from \"./helpers\";\noffer function main() -> nil {\n}\n";
    let child = "export struct Slot {\n    public n: int32;\n}\n";
    let ru = "file:///ws/edgemod/index.rut";
    let cu = "file:///ws/edgemod/helpers/index.rut";
    pool.run_until(lsp.index_file(
        ru.to_string(),
        root.to_string(),
        Some("edgemod".to_string()),
        Some("index.rut".to_string()),
    ));
    pool.run_until(lsp.index_file(
        cu.to_string(),
        child.to_string(),
        Some("edgemod".to_string()),
        Some("helpers/index.rut".to_string()),
    ));
    take(pool.run_until(lsp.analyze(ru.to_string(), root.to_string())));
    // the namespace name in the root's namespace row (`* as helpers`)
    let locs = take(pool.run_until(lsp.definition(ru.to_string(), 0, "export * as ".len() as u32)));
    let arr = locs.as_array().unwrap();
    assert_eq!(arr.len(), 1, "exactly one target: {locs}");
    assert!(
        arr[0]["uri"]
            .as_str()
            .unwrap()
            .ends_with("/edgemod/helpers/index.rut"),
        "the child uri: {locs}"
    );
    assert_eq!(
        arr[0]["range"],
        serde_json::json!({"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}),
        "the child file top: {locs}"
    );

    // an UNSTAMPED doc with the same text misses (the doc context
    // keys the lane — the scratch uri carries no stamp)
    let scratch = "file:///ws/edgemod-scratch.rut";
    take(pool.run_until(lsp.analyze(scratch.to_string(), root.to_string())));
    let none =
        take(pool.run_until(lsp.definition(scratch.to_string(), 0, "export * as ".len() as u32)));
    assert!(
        none.as_array().unwrap().is_empty(),
        "unstamped miss: {none}"
    );
}

#[test]
fn complete_syncs_the_doc_and_the_dot_guard_holds() {
    let (lsp, mut pool) = Lsp::spawn_native();
    // ink rides the dep lane now (the embedded surface died): the
    // repo's own ink source indexes as a named dep through the
    // workspace-push ABI — the construction member call types `log`
    // off it (`Logger::new(..)` — v31: a braced struct's bare call
    // form is gone), so `log.` lists the impl methods. The stored doc
    // is STALE on purpose (the tail still short the dot — the analyze
    // debounce's window): the `_in` entry stores the CURRENT text
    // first, so the member tier still answers.
    pool.run_until(lsp.index_file(
        "file:///ws/ink/src/index.rut".to_string(),
        include_str!("../../../pkgs/ink/rut/src/index.rut").to_string(),
        Some("ink".to_string()),
        Some("index.rut".to_string()),
    ));
    let stale = "import { Logger } from \"ink\";\nfunction go() -> nil {\n    let log = Logger::new(\"h\");\n    log\n}\n";
    let fresh = "import { Logger } from \"ink\";\nfunction go() -> nil {\n    let log = Logger::new(\"h\");\n    log.\n}\n";
    let uri = "file:///ws/sync.rut";
    take(pool.run_until(lsp.analyze(uri.to_string(), stale.to_string())));
    let items = take(pool.run_until(lsp.complete(uri.to_string(), fresh.to_string(), 3, 8)));
    let labels: Vec<&str> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap())
        .collect();
    for want in ["new", "debug", "info", "warn", "error"] {
        assert!(
            labels.contains(&want),
            "`{want}` completes through the member-call binding: {labels:?}"
        );
    }
    // the bare tier's free fns never dump into a member position
    assert!(
        !labels.contains(&"abs"),
        "no free-fn dump after a dot: {labels:?}"
    );

    // the dot guard: a receiver that is not a name (`probe().` — the
    // token before the dot is a `)`) answers EMPTY, never the bare
    // keyword/host-fn dump
    let guarded =
        "import { Logger } from \"ink\";\nfunction go() -> nil {\n    let x = probe().\n}\n";
    let none = take(pool.run_until(lsp.complete(uri.to_string(), guarded.to_string(), 2, 20)));
    assert!(none.as_array().unwrap().is_empty(), "{none}");
}

/// plan3 phase 4 (B1+B2): the CHECK LANE through the bindgen face —
/// a doc whose package is STAMPED (`index_mod_at` named it) compiles
/// with its dep closure, and the checker's type errors surface with
/// the right file and range: the boolean→string assignment mismatch AND
/// the missing record field, the diagnosis pair. An UNSTAMPED doc
/// with the same text answers parse-only clean — today's behavior,
/// the corpus lock's foundation.
#[test]
fn analyze_runs_the_checker_over_a_stamped_chain() {
    let (lsp, mut pool) = Lsp::spawn_native();
    // the dep: one mod-tree file mounted under its module NAME
    let dep_src =
        "export struct Task {\n    public id: uint32;\n    public title: string;\n    public completed: boolean;\n}\n";
    let dep_uri = "file:///ws/chk/dep/index.rut";
    pool.run_until(lsp.index_file(
        dep_uri.to_string(),
        dep_src.to_string(),
        Some("chkdep".to_string()),
        Some("index.rut".to_string()),
    ));
    // the doc's own pkg root, stamped the same way the extension's
    // workspace indexer stamps it
    let doc = "import { Task } from \"chkdep\";\nfunction main() -> nil {\n    let checked: string = \" \";\n    checked = true;\n    let t = Task { title: \"x\", completed: false };\n}\n";
    let app_uri = "file:///ws/chk/app/index.rut";
    pool.run_until(lsp.index_file(
        app_uri.to_string(),
        doc.to_string(),
        Some("chkapp".to_string()),
        Some("index.rut".to_string()),
    ));

    // the analyze lane returns the MERGED diags: both checker sites,
    // `source: "rut"`, each on its own line
    let a = take(pool.run_until(lsp.analyze(app_uri.to_string(), doc.to_string())));
    let diags = a["diags"].as_array().unwrap();
    let mismatch = diags
        .iter()
        .find(|d| {
            d["message"]
                .as_str()
                .unwrap_or("")
                .contains("assignment type mismatch")
        })
        .unwrap_or_else(|| panic!("no assignment-mismatch diag: {a}"));
    let missing = diags
        .iter()
        .find(|d| {
            d["message"]
                .as_str()
                .unwrap_or("")
                .contains("`id` is missing")
        })
        .unwrap_or_else(|| panic!("no missing-field diag: {a}"));
    for d in [mismatch, missing] {
        assert_eq!(d["source"], "rut", "{d}");
    }
    assert_eq!(mismatch["range"]["start"]["line"], 3, "{mismatch}");
    assert_eq!(missing["range"]["start"]["line"], 4, "{missing}");

    // the parse-only fallback: the SAME text at an UNSTAMPED uri is
    // clean (no package graph assembles for it)
    let plain_uri = "file:///ws/chk/plain.rut";
    let plain = take(pool.run_until(lsp.analyze(plain_uri.to_string(), doc.to_string())));
    assert!(
        plain["diags"].as_array().unwrap().is_empty(),
        "an unstamped doc must stay parse-only: {plain}"
    );
}

#[test]
fn index_file_stamps_the_tree_and_feeds_the_import_walk() {
    let (lsp, mut pool) = Lsp::spawn_native();
    // the root: `export * as layout from "./layout";` rides back as
    // the barrel's namespace row
    let root_src =
        "export * as layout from \"./layout\";\nexport function tag() -> int32 { return 1; }\n";
    let uri_root = "file:///ws/gadgets/index.rut";
    pool.run_until(lsp.index_file(
        uri_root.to_string(),
        root_src.to_string(),
        Some("gadgets".to_string()),
        Some("index.rut".to_string()),
    ));
    // the child, stamped at its record
    let layout_src =
        "export struct Column {\n    public w: int32;\n}\nexport function mk() -> Column { return Column { w: 1 }; }\n";
    let uri_layout = "file:///ws/gadgets/layout/index.rut";
    pool.run_until(lsp.index_file(
        uri_layout.to_string(),
        layout_src.to_string(),
        Some("gadgets".to_string()),
        Some("layout/index.rut".to_string()),
    ));

    // `import * as gadgets from \"gadgets\"; gadgets::layout::⏐` — the
    // walked module's exports (the namespace member tier)
    let doc = "import * as gadgets from \"gadgets\";\nfunction main() -> nil {\n    gadgets::layout::\n}\n";
    let uri = "file:///ws/main.rut";
    take(pool.run_until(lsp.analyze(uri.to_string(), doc.to_string())));
    let end = doc.lines().nth(2).unwrap().len() as u32;
    let items = take(pool.run_until(lsp.complete(uri.to_string(), doc.to_string(), 2, end)));
    let labels: Vec<&str> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap())
        .collect();
    assert!(labels.contains(&"Column"), "{labels:?}");
    assert!(labels.contains(&"mk"), "{labels:?}");
    // the root tier offers the pub namespace child, never the private one
    let clause = "import {  } from \"gadgets\";";
    let items = take(pool.run_until(lsp.complete(uri.to_string(), clause.to_string(), 0, 9)));
    let labels: Vec<&str> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap())
        .collect();
    assert!(labels.contains(&"layout"), "{labels:?}");
    assert!(
        !labels.contains(&"secret"),
        "a private namespace edge never crosses: {labels:?}"
    );
    assert!(
        !labels.contains(&"Column"),
        "child members stay under their path: {labels:?}"
    );
}

/// the actor seam's dead-loop law: a dropped pool (the loop task gone
/// with it) answers the loop-gone ERROR envelope — never a hang, never
/// a panic, and the bridge resolves so a tearing-down page can move on
#[test]
fn a_dropped_loop_answers_the_error_envelope() {
    let (lsp, pool) = Lsp::spawn_native();
    drop(pool);
    let out = take(futures::executor::block_on(lsp.analyze(
        "file:///ws/gone.rut".into(),
        "function main() -> nil {}\n".into(),
    )));
    assert!(out["error"].as_str().unwrap().contains("loop"), "{out}");
}
