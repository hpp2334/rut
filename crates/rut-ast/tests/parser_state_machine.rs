//! The parser/recovery state-machine law: one driver over the frame
//! stack with driver-owned `FrameEntry` transactions, one explicit
//! `Step::Recover`/`Frame::Recover(RecoverFrame)` transaction and one
//! delimiter-aware skipper, typed `Done::Fenced`, no frame-local
//! `sync_*` callers, no token-stream swaps or per-state side channels.

mod common;

use common::parse;

use rut_ast::{ExprRef, ItemRef, StmtRef};

fn parser_source(name: &str) -> String {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/parser")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

#[test]
fn driver_owns_frame_entries_and_the_recovery_transaction() {
    let frame = parser_source("frame/mod.rs");
    let module = parser_source("mod.rs");
    let module_frame = parser_source("frame/module.rs");
    let head = parser_source("head.rs");
    let recover = parser_source("recover.rs");
    let stats = parser_source("frame/stmt.rs");
    let expr = parser_source("frame/expr.rs");
    let ty = parser_source("frame/type_.rs");
    let all = [&frame, &module, &head, &recover, &stats, &expr, &ty]
        .into_iter()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");

    assert!(frame.contains("pub(crate) struct FrameEntry {"));
    for field in ["pub(crate) diag_len: usize", "pub(crate) opener: Span"] {
        assert!(frame.contains(field), "FrameEntry missing `{field}`");
    }
    {
        // the driver dropped the write-only cursor read (`let _
        // = slot.entry.pos`): the entry carries no `pos` field —
        // the cursor is the parser's own, never a slot's copy
        let entry_start = frame.find("pub(crate) struct FrameEntry {").unwrap();
        let entry_end = frame[entry_start..].find("\n}").unwrap() + entry_start;
        let entry = &frame[entry_start..entry_end];
        assert!(
            !entry.contains("pos:"),
            "FrameEntry keeps no cursor field: {entry}"
        );
    }
    assert!(frame.contains("pub(crate) struct RecoverReq {"));
    for field in [
        "pub(crate) kind: FenceKind",
        "pub(crate) region_lo: u32",
        "pub(crate) offender: Span",
        "pub(crate) boundary: Boundary",
    ] {
        assert!(frame.contains(field), "RecoverReq missing `{field}`");
    }
    assert!(frame.contains("pub(crate) enum Boundary {"));
    for variant in [
        "Semicolon",
        "BalancedBrace",
        "BalancedParen",
        "Comma",
        "NextBoundary",
    ] {
        assert!(
            frame.contains(&format!("    {variant},")),
            "Boundary missing `{variant}`"
        );
    }
    assert!(frame.contains("pub(crate) struct Fenced {"));
    assert!(frame.contains("pub(crate) error: ErrorNode"));
    assert!(frame.contains("pub(crate) kind: FenceKind"));
    assert!(frame.contains("pub(crate) depth: Depth"));
    assert!(frame.contains("Recover(RecoverReq)"));
    assert!(frame.contains("Frame::Recover(RecoverFrame)"));
    assert!(recover.contains("pub(crate) fn new(req: RecoverReq"));
    assert!(module.contains("RecoverFrame::new(req"));
    assert!(module_frame.contains("FrameEntry::capture(p)"));
    // the one driver loop owns the stack and the depth account — no
    // result rides a parser field or a driver local
    assert!(module.contains("fn drive(&mut self, pre_items: Vec<ItemRef>) -> Handle<ModuleNode>"));
    let drive = &module[module
        .find("fn drive(&mut self, pre_items: Vec<ItemRef>) -> Handle<ModuleNode>")
        .expect("drive")..];
    assert!(
        drive.contains("let step = slot.frame.step(self);"),
        "the driver steps each frame from the frame's own inbox"
    );
    assert!(
        drive.contains("slot.frame.deliver(Done::Fenced(fenced));"),
        "a depth refusal is delivered into the same frame's inbox"
    );
    assert!(
        drive.contains(".deliver(d)"),
        "a popped result is delivered into the parent frame's inbox"
    );
    assert!(
        !drive.contains("let mut inbox") && !drive.contains("done.take()"),
        "the driver carries no result across a turn"
    );
    assert!(module.contains("Step::Recover(req)"));
    assert!(module.contains("Frame::Recover(RecoverFrame::new"));
    // the parser globals carry no per-state side-channel fields
    let parser_start = module.find("pub(crate) struct Parser<'a> {").unwrap();
    let parser_end = module[parser_start..].find("\n}").unwrap() + parser_start;
    let parser_struct = &module[parser_start..parser_end];
    for gone in [
        "fence_kind:",
        "inbox:",
        "switch_to_hole",
        "restore_from_hole",
    ] {
        assert!(
            !parser_struct.contains(gone),
            "Parser still carries `{gone}`"
        );
    }
    for gone in ["switch_to_hole", "restore_from_hole", ".saved"] {
        assert!(!all.contains(gone), "retired side channel `{gone}` remains");
    }
    // sync_stmt / sync_item live only in the one recovery owner
    assert_eq!(
        all.matches("fn sync_stmt(").count(),
        1,
        "one sync_stmt definition"
    );
    assert_eq!(
        all.matches("fn sync_item(").count(),
        1,
        "one sync_item definition"
    );
    for (name, src) in [
        ("head.rs", &head),
        ("frame/stmt.rs", &stats),
        ("frame/expr.rs", &expr),
        ("frame/type_.rs", &ty),
    ] {
        assert!(
            !src.contains("sync_stmt(") && !src.contains("sync_item("),
            "{name} must not call a recovery-owner sync helper"
        );
    }
    assert!(
        !all.contains("starts_module_item") && !all.contains("item_start_word"),
        "duplicate item-head tables are gone"
    );
}

#[test]
fn typed_fenced_spans_cover_the_recovered_region() {
    // module let: the ErrorNode span is exactly the recovered line and
    // the one diagnostic rides it
    let src = "let token = 1;\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one diagnostic: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Error(h) = ast.root().items(ast)[0] else {
        panic!("the refused head fences");
    };
    let e = h.get(ast);
    assert_eq!(e.span.text(doc.text(doc.span())), "let token = 1;");
    assert_eq!(e.span.lo, 0);
    assert_eq!(e.span.hi, src.trim_end().len() as u32);
    assert_eq!(e.diags.len(), 1, "the fence carries the one row");
    assert_eq!(e.diags[0].message, diags[0].message);

    // a balanced class body: the span covers the whole balanced region
    let src = "class Foo { public x: int32; }\nfunction after() -> int32 { return 1; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one diagnostic: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Error(h) = ast.root().items(ast)[0] else {
        panic!("class fences");
    };
    let e = h.get(ast);
    assert_eq!(
        e.span.text(doc.text(doc.span())),
        "class Foo { public x: int32; }"
    );
    assert_eq!(e.diags.len(), 1, "one diag in the fence");
    assert!(matches!(ast.root().items(ast)[1], ItemRef::Fn(_)));
}

#[test]
fn one_delimiter_aware_skipper_balances_nested_delimiters() {
    // inner `;` inside braces/parens never truncates recovery
    let src = "class Foo { function m(self) { let a = 1; let b = bar(1;2); } }\nfunction after() -> int32 { return 1; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one class row: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "fence + item: {items:?}");
    let ItemRef::Error(h) = items[0] else {
        panic!("class fences");
    };
    let text = h.get(ast).span.text(doc.text(doc.span()));
    assert!(text.starts_with("class Foo {"), "{text:?}");
    assert!(text.ends_with('}'), "{text:?}");
    assert!(matches!(items[1], ItemRef::Fn(_)));

    // a malformed declaration head fences its balanced body and leaves
    // the next declaration clean
    let src = "struct W(int64);\nfunction after() -> int32 { return 7; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one positional-struct row: {diags:?}");
    assert!(diags[0]
        .message
        .contains("declares its fields in a braced body"));
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "fence + item: {items:?}");
    let ItemRef::Error(h) = items[0] else {
        panic!("the malformed struct fences");
    };
    assert_eq!(
        h.get(ast).span.text(doc.text(doc.span())),
        "struct W(int64);"
    );
    assert!(matches!(items[1], ItemRef::Fn(_)));
}

#[test]
fn specific_diagnostic_suppresses_the_generic_row() {
    // a specific row on a refused head gets no generic duplicate
    let (_, diags) = parse("let token = 1;\n");
    assert_eq!(diags.len(), 1, "one module-let row: {diags:?}");
    assert!(!diags.iter().any(|d| d.message == "expected a declaration"));

    let (_, diags) = parse("class Foo { x: int32 }\n");
    assert_eq!(diags.len(), 1, "one class row: {diags:?}");
    assert!(!diags.iter().any(|d| d.message == "expected a declaration"));

    let (_, diags) = parse("use Foo from \"x\";\n");
    assert_eq!(diags.len(), 1, "one use row: {diags:?}");
    assert!(!diags.iter().any(|d| d.message == "expected a declaration"));

    // only a silent failure gets the generic row (an unknown head)
    let (_, diags) = parse("whatever\n");
    assert_eq!(diags.len(), 1, "one generic row: {diags:?}");
    assert_eq!(diags[0].message, "expected a declaration, found `whatever`");
}

#[test]
fn consumed_boundary_prevents_parent_re_expect() {
    // the recovered statement keeps its binding: a real `LetStmt` with
    // an Error init slot (the let rung); its `;` is consumed once so
    // the next statement is clean with no `expected ';'` cascade
    let src = "function f() -> nil {\n    let x = ;\n    let y = 2;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one statement row: {diags:?}");
    assert!(
        !diags.iter().any(|d| d.message.contains("expected `;`")),
        "no parent re-expect: {diags:?}"
    );
    let ast = doc.ast();
    let ItemRef::Fn(fh) = ast.root().items(ast)[0] else {
        panic!("fn survives");
    };
    let body = fh.get(ast).body.expect("body");
    let stmts = &body.get(ast).stmts;
    assert_eq!(stmts.len(), 2, "the kept let + next let: {stmts:?}");
    let StmtRef::Let(h) = stmts[0] else {
        panic!("the let keeps its node: {:?}", stmts[0]);
    };
    assert!(
        matches!(h.get(ast).init, ExprRef::Error(_)),
        "the damage is the Error init slot: {:?}",
        h.get(ast).init
    );
    assert!(matches!(stmts[1], StmtRef::Let(_)));
}

#[test]
fn recovery_frame_stays_within_the_one_depth_accounting() {
    // a malformed item after a deep-but-valid prefix does not invent an
    // extra depth row: recovery adds no AST-parent level of its own
    let mut src = String::from("offer function main() -> nil {\n");
    for _ in 0..10 {
        src.push_str("    if (true) {\n");
    }
    src.push_str(&"    }\n".repeat(10));
    src.push_str("}\n");
    let (_, diags) = parse(&src);
    assert!(
        diags.is_empty(),
        "valid nested source stays clean: {diags:?}"
    );

    // `RecoverFrame` source carries no separate depth accounting field
    let frame = parser_source("recover.rs");
    let start = frame.find("pub(crate) struct RecoverFrame {").unwrap();
    let end = frame[start..].find("\n}").unwrap() + start;
    let rec = &frame[start..end];
    assert!(
        !rec.contains("depth"),
        "RecoverFrame keeps no depth side channel"
    );
}

#[test]
fn primitive_header_fence_owns_only_its_own_diagnostic() {
    // a frame's recovery fence starts its diag watermark at its own
    // entry: an earlier item's diagnostic never rides the later fence
    // (edit ≡ cold: the cold full parse and the edit window's fresh
    // parse group the same rows on the same ErrorNode)
    let src = "let bad = 1;\nintrinsic primitive x) {\n    function m(self) -> nil;\n}\n";
    let (doc, diags) = parse(src);
    assert!(
        diags.iter().any(|d| d.message.contains("module constant")),
        "the earlier let row exists: {diags:?}"
    );
    let ast = doc.ast();
    let fence = ast
        .root()
        .items(ast)
        .iter()
        .find_map(|i| match i {
            ItemRef::Error(h)
                if h.get(ast)
                    .span
                    .text(doc.text(doc.span()))
                    .starts_with("intrinsic primitive x") =>
            {
                Some(*h)
            }
            _ => None,
        })
        .expect("the malformed primitive header fences");
    let e = fence.get(ast);
    assert_eq!(
        e.diags.len(),
        1,
        "the fence owns only its own fault row: {:?}",
        e.diags
    );
    assert_eq!(e.diags[0].message, "expected `{`, found `)`");
    assert!(
        !e.diags
            .iter()
            .any(|d| d.message.contains("module constant")),
        "the earlier item's row must not leak onto this fence: {:?}",
        e.diags
    );
}
