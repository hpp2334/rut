//! The prelude's gate — the embedded `core` tree, driven through the
//! envelopes (the tree mounts at boot; the door never names it): the
//! ambient vocabulary (the primitives and their member names) completes
//! plain everywhere, core's `pub` surface rides the import gate, F12
//! lands on the vouched store copies (`.rut/builtin/src/…` — the tree
//! `rut install` writes), and a host mod-tree dep mounts through the dep
//! walk exactly as the store lays it.

mod common;

use common::*;
use std::rc::Rc;

const STACKTRACE: &str = include_str!("../../../crates/rut-driver/builtin/src/stacktrace.rut");
const PRIMITIVES: &str = include_str!("../../../crates/rut-driver/builtin/src/primitives.rut");

/// the store mirror, laid in the env exactly as `rut install` writes
/// it: the tree carrying the repo bytes — the shape the locate pins
/// here ride (a jump answers only through a vouched mirror)
fn mirrored() -> (S, Rc<MemIo>) {
    let mut io = MemIo::default();
    put_core_tree(&mut io);
    let io = Rc::new(io);
    (S::with_io(&io), io)
}

#[test]
fn the_prelude_rides_every_chain_as_core() {
    // the ONE ambient package: the specifier tier names it (the same
    // named set as any dep), and nothing else is special
    let mut s = S::boot();
    let spec = "import { x } from \"\"";
    let items = s.complete_at("file:///t/main.rut", spec, "from \"", 1);
    assert!(
        offers(&items, "builtin"),
        "the prelude names itself: {:?}",
        labels(&items)
    );
    // the clause tier lists the prelude's own exported names
    let clause = "import {  } from \"builtin\"";
    let items = s.complete_at("file:///t/main.rut", clause, "import { ", 1);
    assert!(offers(&items, "StackTrace"), "{:?}", labels(&items));
}

#[test]
fn the_ambient_primitives_complete_plain_and_core_pub_names_wait_for_use() {
    // StackTrace rides the gate now (the snapshot family is opt-in end
    // to end) — every core `pub` name (StackTrace, Weak, the fn family
    // panic) only rides once the document's `use` names them. The
    // editor mirrors the compiler's ambient split exactly: the primitive
    // vocabulary is ambient, the action is gated.
    let mut s = S::boot();
    let uri = "file:///t/main.rut";
    let bare = "offer function main() -> nil {\n    let b = StackTr\n}\n";
    let items = s.complete_at(uri, bare, "StackTr", 1);
    assert!(
        !offers(&items, "StackTrace"),
        "the gated struct stays off bare: {:?}",
        labels(&items)
    );
    // panic — gated like every core fn (the ambient-vocabulary law)
    let bare = "offer function main() -> nil {\n    pan\n}\n";
    let items = s.complete_at(uri, bare, "pan", 1);
    assert!(
        !offers(&items, "panic"),
        "the gated fn stays off bare: {:?}",
        labels(&items)
    );

    // the gated names: off bare, on after the use — exactly like Weak
    let used = "import { StackTrace, panic } from \"builtin\";\noffer function main() -> nil {\n    let b = StackTr\n    pan\n}\n";
    let items = s.complete_at(uri, used, "StackTr", 1);
    assert!(
        offers(&items, "StackTrace"),
        "the imported struct completes: {:?}",
        labels(&items)
    );
    let items = s.complete_at(uri, used, "pan", 1);
    assert!(
        offers(&items, "panic"),
        "the imported fn completes: {:?}",
        labels(&items)
    );

    // the other gated name: off bare, on after the use
    let bare = "offer function main() -> nil {\n    let w = Wea\n}\n";
    let items = s.complete_at(uri, bare, "Wea", 1);
    assert!(
        !offers(&items, "Weak"),
        "core's `pub` name stays gated: {:?}",
        labels(&items)
    );
    let used = "import { Weak } from \"builtin\";\nfunction main() -> nil {\n    let w = Wea\n}\n";
    let items = s.complete_at(uri, used, "Wea", 1);
    assert!(
        offers(&items, "Weak"),
        "the imported name completes: {:?}",
        labels(&items)
    );
}

#[test]
fn definition_on_a_builtin_name_jumps_to_the_vouched_store_mirror() {
    // the prelude's definition target is the file's own STORE MIRROR —
    // `.rut/builtin/src/stacktrace.rut`, the copy `rut install` writes
    // (every host anchors it at the real rut home) — and it answers only
    // when every copy byte-equals the embedded tree, never a label
    let (mut s, _io) = mirrored();
    let src =
        "import { StackTrace } from \"builtin\";\noffer function main() -> nil {\n    let b = StackTrace();\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "StackTrace()", 1, 0);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], ".rut/builtin/src/stacktrace.rut");
    // the range is the declaring row in the REAL source
    let real = STACKTRACE.replace("\r\n", "\n");
    let want = byte_of(&real, "export intrinsic struct StackTrace", 1)
        + "export intrinsic struct ".len() as u32;
    assert_eq!(
        span_of(&real, &hits[0]),
        (want as usize, want as usize + 10),
        "{hits:?}"
    );
}

#[test]
fn a_drifted_mirror_drops_the_jump() {
    // the vouch is the law: a store copy that does not byte-equal the
    // embedded tree never serves the jump — a wrong jump is worse than
    // none
    let mut io = MemIo::default();
    put_core_tree(&mut io);
    io.put(
        ".rut/builtin/src/stacktrace.rut",
        "// a version-skewed copy\n",
    );
    let io = Rc::new(io);
    let mut s = S::with_io(&io);
    let src =
        "import { StackTrace } from \"builtin\";\noffer function main() -> nil {\n    let b = StackTrace();\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "StackTrace()", 1, 0);
    assert!(
        hits.is_empty(),
        "a drifted mirror drops the target: {hits:?}"
    );
    // the drop rides the hint lane — once per document, naming the fix
    let notes = io.notes.borrow();
    assert!(
        notes.iter().any(|n| n.contains("rut install")),
        "the dropped answer names `rut install`: {notes:?}"
    );
}

#[test]
fn without_an_env_the_prelude_jump_drops() {
    // no env = no mirror to vouch — the target drops (the same honesty
    // as a drifted copy; the prelude's door never guesses)
    let mut s = S::boot();
    let src =
        "import { StackTrace } from \"builtin\";\noffer function main() -> nil {\n    let b = StackTrace();\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, "StackTrace()", 1, 0);
    assert!(hits.is_empty(), "no env, no vouch, no jump: {hits:?}");
}

#[test]
fn hover_over_a_core_name_renders_the_row() {
    let mut s = S::boot();
    let src =
        "import { StackTrace } from \"builtin\";\noffer function main() -> nil {\n    let b = StackTrace();\n}\n";
    let md = markdown(s.hover_in("file:///t/main.rut", src, "StackTrace()", 1, 0));
    assert!(md.contains("StackTrace"), "{md}");
    assert!(
        md.contains("builtin"),
        "the hover names the exporting pkg: {md}"
    );
}

#[test]
fn a_primitive_member_answers_every_door() {
    // the numerics re-spell's visibility win: the integer widths'
    // numeric methods declare on their OWN primitive bodies, so the
    // ordinary doors answer for `x.wrapping_add` — hover renders the
    // row (verbatim from primitives.rut), completion offers the
    // members, F12 jumps to the declaring row in the vouched mirror
    let (mut s, _io) = mirrored();

    // hover renders the row
    let src =
        "offer function main() -> nil {\n    const x: int32 = 1;\n    x.wrapping_add(2);\n}\n";
    let md = markdown(s.hover_in("file:///t/main.rut", src, ".wrapping_add", 1, 2));
    assert!(
        md.contains("function wrapping_add(self, y: int32) -> int32"),
        "the verbatim row: {md}"
    );
    assert!(md.contains("in `int32`"), "the owning primitive: {md}");

    // completion offers the members
    let src = "offer function main() -> nil {\n    const x: int32 = 1;\n    x.\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "x.", 1);
    assert!(
        offers(&items, "wrapping_add") && offers(&items, "checked_add"),
        "the primitive's members complete: {:?}",
        labels(&items)
    );

    // definition jumps to the declaring row in the prelude
    let src =
        "offer function main() -> nil {\n    const x: int32 = 1;\n    x.wrapping_add(2);\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, ".wrapping_add", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], ".rut/builtin/src/primitives.rut");
    // the range is the member's name in the REAL source (int32's block:
    // the third `wrapping_add` spelling)
    let real = PRIMITIVES.replace("\r\n", "\n");
    let want = byte_of(&real, "function wrapping_add", 3) + "function ".len() as u32;
    assert_eq!(
        span_of(&real, &hits[0]),
        (want as usize, want as usize + "wrapping_add".len()),
        "{hits:?}"
    );
}

/// THE HEALING-FLIP PIN: a core struct member (`StackTrace`'s `length`)
/// answers every door from a USER file — hover renders the verbatim row,
/// completion offers the member, definition and typeDefinition land. The
/// struct is an intrinsic declaration whose layout is the engine's (its
/// call form is gone — v31 — the binding rides the compiler's
/// `StackTrace::capture` lowering), so the member-vis law reads its
/// spelled `pub`, and the typeDefinition of `-> int32` lands on the
/// primitive's own body.
#[test]
fn a_core_struct_member_answers_every_door_from_a_user_file() {
    let (mut s, _io) = mirrored();

    // hover renders the member row
    let src = "import { StackTrace } from \"builtin\";\noffer function main() -> nil {\n    let t: StackTrace = StackTrace::capture();\n    t.length();\n}\n";
    let md = markdown(s.hover_in("file:///t/main.rut", src, ".length", 1, 2));
    assert!(
        md.contains("function length(self) -> int32"),
        "the verbatim row: {md}"
    );
    assert!(md.contains("in `StackTrace`"), "the owning struct: {md}");

    // completion offers the member
    let src = "import { StackTrace } from \"builtin\";\noffer function main() -> nil {\n    let t: StackTrace = StackTrace::capture();\n    t.\n}\n";
    let items = s.complete_at("file:///t/main.rut", src, "t.", 1);
    assert!(
        offers(&items, "length") && offers(&items, "column"),
        "the core struct's members complete: {:?}",
        labels(&items)
    );

    // definition jumps to the declaring row in the prelude
    let src = "import { StackTrace } from \"builtin\";\noffer function main() -> nil {\n    let t: StackTrace = StackTrace::capture();\n    t.length();\n}\n";
    let hits = s.def_in("file:///t/main.rut", src, ".length", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], ".rut/builtin/src/stacktrace.rut");
    let real = STACKTRACE.replace("\r\n", "\n");
    let want = byte_of(&real, "function length", 1) + "function ".len() as u32;
    assert_eq!(
        span_of(&real, &hits[0]),
        (want as usize, want as usize + "length".len()),
        "{hits:?}"
    );

    // typeDefinition on the member prices its declared type (`-> int32`
    // — the typeDefinition law: a member position resolves the
    // member's DECLARED type)
    let hits = s.typedef_in("file:///t/main.rut", src, ".length", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], ".rut/builtin/src/primitives.rut");
    let real = PRIMITIVES.replace("\r\n", "\n");
    let want = byte_of(&real, "primitive int32 {", 1) + "primitive ".len() as u32;
    assert_eq!(
        span_of(&real, &hits[0]),
        (want as usize, want as usize + "int32".len()),
        "{hits:?}"
    );

    // definition on the type slot answers the struct's own row (the
    // annotated binding's `StackTrace` — v31 cut the type-call form,
    // the construction rides the mint fn)
    let hits = s.def_in("file:///t/main.rut", src, "t: StackTrace", 1, 4);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], ".rut/builtin/src/stacktrace.rut");
    let text = STACKTRACE.replace("\r\n", "\n");
    let want = byte_of(&text, "export intrinsic struct StackTrace", 1)
        + "export intrinsic struct ".len() as u32;
    assert_eq!(
        span_of(&text, &hits[0]),
        (want as usize, want as usize + "StackTrace".len()),
        "{hits:?}"
    );
}

/// a host-row mod-tree dep laid as the store lays it (the unpacked
/// tree): an ordinary pkg whose rows organize as a MOD TREE — the root
/// `src/index.rut` carries `pub mod net;` beside its own `pub host fn`
/// row, the child rides `net/index.rut`. The walk mounts the tree; the
/// rows complete, the pkg type-checks, and F12 lands in the real
/// child files.
#[test]
fn a_host_mod_tree_dep_mounts_through_the_walk() {
    let mut io = MemIo::default();
    io.put("/ws/myhost/rut.jsonc", "{\n  \"name\": \"myhost\"\n}\n");
    io.put(
        "/ws/myhost/src/index.rut",
        "export * as net from \"./net\";\nexport host function legacy_ping() -> boolean;\n",
    );
    io.put(
        "/ws/myhost/src/net/index.rut",
        "export host function connect(url: string) -> opaque;\n",
    );
    io.put(
        "/ws/proj/rut.jsonc",
        "{\n  \"name\": \"proj\",\n  \"deps\": {\"myhost\": {\"path\": \"/ws/myhost\"}}\n}\n",
    );
    io.put(
        "/ws/proj/src/index.rut",
        "offer function main() -> nil {\n}\n",
    );
    let io = Rc::new(io);
    let mut s = S::with_io(&io);
    let out = s.resolve(&["/ws/proj"]);
    assert_eq!(
        out["missing"].as_array().unwrap().len(),
        0,
        "a clean mount: {out}"
    );

    // the rows complete through the mounted tree — the flat row and
    // the module child
    let uri = "file:///t/uses-myhost.rut";
    let doc = "import {  } from \"myhost\";\nfunction main() -> nil {\n}\n";
    let items = s.complete_at(uri, doc, "import { ", 1);
    let ls = labels(&items);
    assert!(ls.contains(&"legacy_ping"), "{ls:?}");
    assert!(ls.contains(&"net"), "{ls:?}");

    // the check lane fires at the PROJECT's own entry (the doc's pkg
    // context rides the walk's origin stamp): the host surface really
    // type-checks, and the lane demonstrably runs
    let entry = "/ws/proj/src/index.rut";
    let used = "import { legacy_ping } from \"myhost\";\nfunction main() -> nil {\n    let ok = legacy_ping();\n}\n";
    let a = s.analyze(entry, used);
    assert_eq!(
        a["diags"].as_array().unwrap().len(),
        0,
        "the host surface type-checks: {a}"
    );
    let bad = "function main() -> nil {\n    let x = 1 + \"nope\";\n}\n";
    let a = s.analyze(entry, bad);
    assert!(
        a["diags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["message"].as_str().unwrap().contains("needs numbers")),
        "the check lane demonstrably ran: {a}"
    );

    // F12 lands in the real files: the leaf in the child, the segment
    // on the declaring edge
    let netdoc = "import * as myhost from \"myhost\";\nfunction main() -> nil {\n    myhost::net::connect(\"u\");\n}\n";
    let hits = s.def_in(entry, netdoc, "connect", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///ws/myhost/src/net/index.rut");
    let hits = s.def_in(entry, netdoc, "\"myhost\"", 1, 1);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["uri"], "file:///ws/myhost/src/index.rut");

    // the hover rides the same chain: the leaf renders the row's
    // signature from the child file
    let md = markdown(s.hover_in(entry, netdoc, "connect", 1, 2));
    assert!(md.contains("connect"), "{md}");
    assert!(
        md.contains("myhost"),
        "the hover names the exporting pkg: {md}"
    );
}
