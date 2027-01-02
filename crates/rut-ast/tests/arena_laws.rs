//! The handle laws — the capsule stays `Send + Sync` and an
//! `AnyHandle` downcasts by kind first, observed through the public
//! `Doc`/`Ast` doors — plus the allocation doors' pins: every span in
//! a parsed tree is ordered (the one `Ast::alloc` door asserts it per
//! node), a capped panel holds `DIAG_MAX` rows plus the one summary
//! row, and a dead address is NAMED in debug through the one public
//! surface that reaches the assert (`Ast::span_of` over a forged
//! `AnyHandle`).
//!
//! What cannot be pinned here, and why:
//! - a second `Ast::set_root` — the "the root is sealed once" assert
//!   has no public trigger: the door is `pub(crate)` and the parse
//!   lane calls it exactly once (`Parser::parse`), so no public door
//!   can re-seal a root;
//! - `Arena::insert`'s u32 boundary — it needs an arena past
//!   `u32::MAX` slots, and no public door builds one;
//! - the typed `Arena::get` read over a forged index — `Handle::new`
//!   and the handle's `idx` are `pub(crate)`, so a typed handle with a
//!   chosen slot cannot exist outside the crate (the frontend batch
//!   made handles unmintable); the forged-`AnyHandle` dispatch below
//!   is the reachable spelling of the same assert.

use rut_ast::lexer::diag::{DIAG_MAX, DIAG_SUMMARY};
use rut_ast::{AnyHandle, Ast, Doc, ImportNode, Interner, ModuleNode, NodeKindId, TreeIndex};

#[test]
fn ast_is_send_sync() {
    // the index is plain data — the capsule stays Send + Sync
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<rut_ast::Ast>();
    assert_send_sync::<AnyHandle>();
}

#[test]
fn any_handle_downcasts_by_kind_first() {
    // real handles from a parsed document: the module root and an
    // import edge — each address names one kind, and its downcast
    // finds it
    let doc = Doc::parse(
        "import { bar } from \"foo\";\n".to_string(),
        &mut Interner::new(),
    );
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    let module = ast.root();
    let module_any = module.any();
    let import_any = index.node_at(0).expect("the import edge starts at byte 0");
    assert!(import_any.is::<ImportNode>(), "got {:?}", import_any.kind);
    let import_h = import_any
        .downcast::<ImportNode>()
        .expect("the kind matches");
    assert_eq!(import_h.any(), import_any);
    assert_eq!(
        import_any.downcast::<ModuleNode>(),
        None,
        "never the wrong arena"
    );

    assert_eq!(module_any.downcast::<ModuleNode>(), Some(module));
    assert_eq!(
        module_any.downcast::<ImportNode>(),
        None,
        "never the wrong arena"
    );
    assert!(module_any.is::<ModuleNode>());
    assert!(!module_any.is::<ImportNode>());
    assert_eq!(AnyHandle::from(module), module_any);
    assert_eq!(module_any.kind, NodeKindId::Module);
    assert_eq!(import_any.kind, NodeKindId::Import);

    // two real kinds from this tree — the module root and the import
    // edge, each the first node of its own arena, so both sit at slot
    // #0: the kind is the only difference the address carries
    let ai = module_any;
    let ao = import_any;
    assert_eq!(ai.idx, ao.idx, "both arenas hand out slot #0 here");
    assert_ne!(ai, ao, "same idx, different kind — different addresses");
}

/// a source with every allocation shape: clean items, part damage (an
/// `Error` slot inside the `let`), and a fenced garbage item — so the
/// whole-tree walk below crosses the typed doors AND the recovery
/// marker
const MIXED: &str = "const ok = 1;\nfunction f() {\n    let x = ;\n}\noops here\n";

/// the whole-tree span walk — every address from the root, each read
/// through the public `span_of` dispatch
fn collect_spans(ast: &Ast, h: AnyHandle, spans: &mut Vec<(u32, u32)>) {
    let s = ast.span_of(h);
    spans.push((s.lo, s.hi));
    h.children(ast, &mut |c| collect_spans(ast, c, spans));
}

/// THE ALLOCATION LAW's reachable pin: every node enters its arena
/// through `Ast::alloc` — the one allocation door that `allocate` and
/// `alloc_plain` both ride — whose assert states the span is ordered.
/// So the finished tree states it whole: every span on every address
/// reads lo <= hi.
#[test]
fn every_node_span_is_ordered() {
    let doc = Doc::parse(MIXED.to_string(), &mut Interner::new());
    let ast = doc.ast();
    let mut spans = Vec::new();
    collect_spans(ast, ast.root().any(), &mut spans);
    // a floor, not a shape pin: the module, the clean const item, its
    // literal, the fn and its body block are clean-parse nodes the
    // walk must reach (recovery shapes around the damage may move)
    assert!(
        spans.len() >= 5,
        "the walk reaches the items, not just the root: {spans:?}"
    );
    assert!(
        spans.iter().all(|&(lo, hi)| lo <= hi),
        "every node span is ordered: {spans:?}"
    );
}

/// The dead address is NAMED in debug: `AnyHandle` is a plain record
/// (its fields are `pub`), so a forged address can be spelled outside,
/// and `Ast::span_of` dispatches it into the arena's `get` — the same
/// assert the typed door states, through the one public surface that
/// reaches it. Release keeps the bare index panic.
#[test]
#[should_panic(expected = "arena slot #424242 holds a Lit node")]
fn a_dead_address_is_named_in_debug() {
    let doc = Doc::parse("let n = 1;\n".to_string(), &mut Interner::new());
    let forged = AnyHandle {
        kind: NodeKindId::Lit,
        idx: 424242,
    };
    let _ = doc.ast().span_of(forged);
}

/// The panel pin: a parse whose raw faults exceed the budget finishes
/// with exactly `DIAG_MAX` retained rows plus the one summary row —
/// the bound `Ast::set_errors` asserts at the construction door,
/// observed here through the public `errors()` view. The flood shape
/// is the uniform one: stray `;` at item position, one refusal per
/// token (the parser_diag_flood lane pins the same shape at a million
/// tokens).
#[test]
fn the_panel_holds_the_cap_and_the_summary() {
    let doc = Doc::parse(";".repeat(64), &mut Interner::new());
    let panel = doc.ast().errors();
    assert_eq!(
        panel.len(),
        DIAG_MAX + 1,
        "the finished panel caps at DIAG_MAX plus the summary row: {}",
        panel.len()
    );
    assert_eq!(
        panel.last().map(|d| d.message.as_str()),
        Some(DIAG_SUMMARY),
        "the one summary row closes the capped panel"
    );
}
