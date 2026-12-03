//! The quick-fix lane's gate — the `codeActions` envelope through the
//! public `Lsp` door (the house law: no unit-test tree). An unbound
//! name under the caret — lone, or the HEAD of a `::` path — offers
//! the use line that binds it — one
//! `quickfix` action per exact-label auto-import row, the edit keyed
//! at the asking document, the same rows the completion offer rides
//! (the direct-dep gate, the pub-gated ambient split, the one insert
//! position). A path's tail or middle, every other cursor shape, a
//! bound name, a transitive-only
//! dep, and a name nothing imports answer nothing.

mod common;

use common::*;
use serde_json::Value;
use std::rc::Rc;

/// the std chain AS the io world: the repo's real sources laid under
/// `/ws/<name>/` with name-only manifests, the root declaring all
/// five — the walk mounts each named AND seeds the direct-dep set in
/// one move. `completion.rs`'s world, copied: the quick fix rides the
/// same rows the bare tier does.
fn std_io_world() -> (Rc<MemIo>, String) {
    let mut io = MemIo::default();
    let five = ["pouch", "nmapset", "calc", "json", "ink"];
    let deps = format!(
        "{{{}}}",
        five.iter()
            .map(|n| format!("\"{n}\": {{\"path\": \"/ws/{n}\"}}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    io.put(
        "/ws/proj/rut.jsonc",
        &format!("{{\n  \"name\": \"proj\",\n  \"deps\": {deps}\n}}\n"),
    );
    io.put("/ws/proj/src/mod.rut", "fn main() -> nil {\n}\n");
    let srcs: &[(&str, &str)] = &[
        ("pouch", include_str!("../../../rut/pouch/src/mod.rut")),
        ("nmapset", include_str!("../../../rut/nmapset/src/mod.rut")),
        ("calc", include_str!("../../../rut/calc/src/mod.rut")),
        ("json", include_str!("../../../rut/json/src/mod.rut")),
        ("ink", include_str!("../../../rut/ink/src/mod.rut")),
    ];
    for (n, src) in srcs {
        io.put(
            &format!("/ws/{n}/rut.jsonc"),
            &format!("{{\n  \"name\": \"{n}\"\n}}\n"),
        );
        io.put(&format!("/ws/{n}/src/mod.rut"), src);
    }
    (Rc::new(io), "/ws/proj".to_string())
}

/// one action's edit — the single text edit keyed at the asking uri
fn the_edit(a: &Value) -> &Value {
    let changes = a["edit"]["changes"]
        .as_object()
        .expect("the edit's changes map");
    assert_eq!(
        changes.len(),
        1,
        "the edit targets the asking document only: {a}"
    );
    let edits = changes.values().next().expect("the keyed edits");
    assert_eq!(edits.as_array().unwrap().len(), 1, "one text edit: {a}");
    &edits[0]
}

#[test]
fn the_quick_fix_offers_the_use_line() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "fn f(r: JsonReader) -> nil {\n}\n";
    let actions = s.actions_at(uri, src, "JsonReader", 1);
    assert_eq!(actions.len(), 1, "one action: {actions:?}");
    let a = &actions[0];
    // the title IS the use line the action writes, verbatim
    assert_eq!(a["title"], "use json::JsonReader;", "{}", a);
    assert_eq!(a["kind"], "quickfix", "{}", a);
    // the changes map keys at the asking uri — the request's own spelling
    let changes = a["edit"]["changes"]
        .as_object()
        .expect("the edit's changes map");
    assert_eq!(changes.keys().next().unwrap(), uri, "{}", a);
    let edit = the_edit(a);
    // no leading uses, no leading comments → top of the body, a fresh line
    assert_eq!(pos_pair(&edit["range"]["start"]), (0, 0), "{}", a);
    assert_eq!(edit["newText"], "use json::JsonReader;\n", "{}", a);
}

#[test]
fn the_quick_fix_lands_after_the_leading_uses() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "use core::{ NAN };\nfn f(r: JsonReader) -> nil {\n}\n";
    let actions = s.actions_at(uri, src, "JsonReader", 1);
    assert_eq!(actions.len(), 1, "one action: {actions:?}");
    let edit = the_edit(&actions[0]);
    // right after the leading use's `;` — column 18 of line 0 — with
    // the fresh use on the next line (`auto_import_lands_after_the_
    // last_leading_use`'s precedent)
    assert_eq!(pos_pair(&edit["range"]["start"]), (0, 18), "{}", actions[0]);
    assert_eq!(edit["newText"], "\nuse json::JsonReader;", "{}", actions[0]);
    // the title trims that fresh-line newline — still the use line
    assert_eq!(
        actions[0]["title"], "use json::JsonReader;",
        "{}",
        actions[0]
    );
}

#[test]
fn a_bound_name_answers_no_action() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "use json::{ decode_json };\nentry fn main() -> nil {\n    decode_json(\"x\");\n}\n";
    let actions = s.actions_at(uri, src, "decode_json", 2);
    assert!(
        actions.is_empty(),
        "a bound name has nothing to fix: {actions:?}"
    );
}

#[test]
fn a_value_position_offers_the_fn_and_ctor_imports() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    // the fn row: an unbound call
    let call = "entry fn main() -> nil {\n    decode_json(\"x\");\n}\n";
    let actions = s.actions_at(uri, call, "decode_json", 1);
    assert_eq!(actions.len(), 1, "the fn row's action: {actions:?}");
    assert_eq!(
        actions[0]["title"], "use json::decode_json;",
        "{}",
        actions[0]
    );
    assert_eq!(actions[0]["kind"], "quickfix", "{}", actions[0]);
    // the class row: an unbound ctor call
    let ctor = "entry fn main() -> nil {\n    Vec();\n}\n";
    let actions = s.actions_at(uri, ctor, "Vec", 1);
    assert_eq!(actions.len(), 1, "the class row's action: {actions:?}");
    assert_eq!(actions[0]["title"], "use pouch::Vec;", "{}", actions[0]);
}

#[test]
fn a_type_position_never_offers_a_value() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "entry fn main() -> nil {\n    let e: decode_json\n}\n";
    let actions = s.actions_at(uri, src, "decode_json", 1);
    assert!(
        actions.is_empty(),
        "a value never rides a type position: {actions:?}"
    );
}

#[test]
fn a_transitive_only_dep_answers_no_action() {
    // the D5 gate: the compiler's closure check refuses `use` of a
    // mounted-but-undeclared package — the quick fix mirrors it
    let mut io = MemIo::default();
    io.put("/ws/proj/rut.jsonc", "{\n  \"name\": \"proj\"\n}\n");
    io.put("/ws/proj/src/mod.rut", "fn main() -> nil {\n}\n");
    let (io, root) = (Rc::new(io), "/ws/proj".to_string());
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    s.index_mod_at(
        "file:///deps/gadgets/lib.rut",
        "gadgets",
        "",
        "pub struct Widget {\nid: i32;\n}\npub fn tag() -> i32 { return 1; }\n",
    );
    let uri = "file:///t/main.rut";
    let src = "entry fn main() -> nil {\n    let w: Widget\n}\n";
    let actions = s.actions_at(uri, src, "Widget", 1);
    assert!(
        actions.is_empty(),
        "a transitive-only dep never offers: {actions:?}"
    );
}

#[test]
fn no_action_off_the_name_shapes() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    // the declaring name — its own site binds nothing new
    let decl = "entry fn main() -> nil {\n}\n";
    assert!(
        s.actions_at(uri, decl, "main", 1).is_empty(),
        "a declaration offers no fix"
    );
    // a member position — the receiver's surface, not an unbound name
    let member = "struct S {\n    n: i32;\n}\nfn go(s: S) -> i32 {\n    return s.n;\n}\n";
    assert!(
        s.actions_at(uri, member, "s.n", 1).is_empty(),
        "a member position offers no fix"
    );
    // a multi-seg path — the head names the module
    let path = "fn f(r: json::JsonReader) -> nil {\n}\n";
    assert!(
        s.actions_at(uri, path, "JsonReader", 1).is_empty(),
        "a multi-seg path offers no fix"
    );
    // whitespace — nothing under the caret at all
    let blank = "fn f() -> nil {\n\n}\n";
    s.analyze(uri, blank);
    assert!(
        s.actions_pos(uri, 1, 0).is_empty(),
        "whitespace offers no fix"
    );
}

#[test]
fn an_unresolvable_name_answers_no_action() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "fn f(r: Zilch) -> nil {\n}\n";
    let actions = s.actions_at(uri, src, "Zilch", 1);
    assert!(
        actions.is_empty(),
        "no dep imports `Zilch` — no action: {actions:?}"
    );
}

// ---- the qualified head asks (b15's head law rides the lightbulb) ----

/// THE user's keystroke: the unbound head of a `::` call path — the
/// checker answers its miss as the type tier's own, the lightbulb the
/// same use line the annotation slot answers
#[test]
fn the_call_head_offers_the_use_line() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "fn f() -> nil {\n    let r = JsonReader::of(\"x\");\n}\n";
    let actions = s.actions_at(uri, src, "JsonReader", 1);
    assert_eq!(actions.len(), 1, "one action: {actions:?}");
    let a = &actions[0];
    assert_eq!(a["title"], "use json::JsonReader;", "{}", a);
    assert_eq!(a["kind"], "quickfix", "{}", a);
    // no leading uses → top of the document, a fresh line
    let edit = the_edit(a);
    assert_eq!(pos_pair(&edit["range"]["start"]), (0, 0), "{}", a);
    assert_eq!(edit["newText"], "use json::JsonReader;\n", "{}", a);
}

/// the is_ty symmetry: a TYPE-position path head asks too — the head's
/// family is position-independent, the slot Type either way
#[test]
fn the_type_position_path_head_asks_too() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "fn f(c: JsonReader::Pair) -> nil {\n}\n";
    let actions = s.actions_at(uri, src, "JsonReader", 1);
    assert_eq!(actions.len(), 1, "one action: {actions:?}");
    assert_eq!(
        actions[0]["title"], "use json::JsonReader;",
        "{}",
        actions[0]
    );
}

/// the tail is a member miss — an import fixes it never
#[test]
fn the_path_tail_answers_no_action() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "fn f() -> nil {\n    let r = JsonReader::of(\"x\");\n}\n";
    let actions = s.actions_at(uri, src, "of", 1);
    assert!(
        actions.is_empty(),
        "the tail's miss is a member miss: {actions:?}"
    );
}

/// the head the document already imports binds — nothing to fix (the
/// resolve gate AND the imported-set gate both hold)
#[test]
fn an_imported_head_answers_no_action() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "use json::{ JsonReader };\nfn f() -> nil {\n    let r = JsonReader::of(\"x\");\n}\n";
    // occ 2 — the BODY's head occurrence, past the use's own leaf
    let actions = s.actions_at(uri, src, "JsonReader", 2);
    assert!(
        actions.is_empty(),
        "an imported head binds already: {actions:?}"
    );
}

/// the head's slot is Type, never Value — a fn leaf heads no `::`
/// path, so the fn row that could never fix a head stays off
#[test]
fn a_fn_head_never_offers_a_value() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "fn f() -> nil {\n    encode_json::of(\"x\");\n}\n";
    let actions = s.actions_at(uri, src, "encode_json", 1);
    assert!(
        actions.is_empty(),
        "a Value slot here would offer the fn row that fixes nothing: {actions:?}"
    );
}

/// a head nothing imports — the tier has no module rows: the honest
/// empty
#[test]
fn an_unbound_module_head_answers_no_action() {
    let (io, root) = std_io_world();
    let mut s = S::with_io(&io);
    s.resolve(&[&root]);
    let uri = "file:///t/main.rut";
    let src = "fn f() -> nil {\n    nope::thing(\"x\");\n}\n";
    let actions = s.actions_at(uri, src, "nope", 1);
    assert!(
        actions.is_empty(),
        "nothing imports `nope` — no action: {actions:?}"
    );
}
