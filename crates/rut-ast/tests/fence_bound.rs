//! THE FENCE BOUND (law 7): a fence is landed by the frame that keeps
//! it, in the list it belongs to — and once the diag budget has
//! overflowed, a list whose last slot is already an `Error` drops the
//! fences that follow. The dropped fence lands nothing, so a
//! million-token flood allocates a bounded handful of times (the
//! counting allocator measures the whole parse) and the tree the index
//! walks stays small: the items list holds at most the retained panel,
//! every entry an `Error` fence.

mod common;

use common::{count_allocs, first_fn_body};
use rut_ast::lexer::diag::{DIAG_MAX, DIAG_SUMMARY};
use rut_ast::{Doc, ExprRef, Interner, ItemRef, StmtRef};
fn parse(src: String) -> Doc {
    Doc::parse(src, &mut Interner::new())
}

/// the flood's tree shape: at most the retained panel of Error fences,
/// and the flat panel exactly `DIAG_MAX` rows plus the one summary.
fn assert_bounded_flood(doc: &Doc, allocs: usize) {
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert!(
        items.len() <= DIAG_MAX + 1,
        "the items list keeps at most the retained panel, got {} entries",
        items.len()
    );
    assert!(
        items.iter().all(|i| matches!(i, ItemRef::Error(_))),
        "every kept entry is an Error fence"
    );
    let errors = ast.errors();
    assert_eq!(
        errors.len(),
        DIAG_MAX + 1,
        "want 32 rows plus the summary, got {}: {errors:?}",
        errors.len()
    );
    let last = errors.last().expect("a panel row");
    assert_eq!(last.message, DIAG_SUMMARY, "summary is last: {errors:?}");
    assert!(
        allocs <= 1_000,
        "a dropped fence lands nothing: the whole 1M-token parse must \
         stay under 1,000 allocations, got {allocs}"
    );
}

#[test]
fn a_million_stray_semicolons_drop_their_fences_after_overflow() {
    let (allocs, doc) = count_allocs(|| parse(";".repeat(1_000_000)));
    assert_bounded_flood(&doc, allocs);
}

#[test]
fn a_million_stray_closers_drop_their_fences_after_overflow() {
    let (allocs, doc) = count_allocs(|| parse(")".repeat(1_000_000)));
    assert_bounded_flood(&doc, allocs);
}

#[test]
fn a_block_of_stray_semicolons_keeps_the_statements_after_it() {
    let src = {
        let mut s = String::from("function f() -> nil {\n");
        s.push_str(&";".repeat(100_000));
        s.push_str("\n    return 1;\n}\n");
        s
    };
    let doc = parse(src);
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let stmts = &body.get(ast).stmts;
    assert!(
        stmts.len() <= DIAG_MAX + 1,
        "the block's statement list keeps at most the retained panel, \
         got {} entries",
        stmts.len()
    );
    let fences = stmts
        .iter()
        .filter(|s| matches!(s, StmtRef::Error(_)))
        .count();
    assert!(
        fences <= DIAG_MAX,
        "at most the retained panel of Error fences, got {fences}"
    );
    // the statement after the flood survives as a real node
    assert!(matches!(stmts[stmts.len() - 1], StmtRef::Return(_)));
}

#[test]
fn below_the_cap_every_broken_region_keeps_its_one_fence() {
    // the pre-overflow shape (as 1A left it): the recovered statement
    // keeps its binding — a real `LetStmt` with an Error init slot, the
    // `;` consumed once, the next statement clean — one fence per
    // broken region, nothing dropped
    let src = "function f() -> nil {\n    let x = ;\n    let y = 2;\n}\n";
    let doc = parse(src.to_string());
    let ast = doc.ast();
    let errors = ast.errors();
    assert!(
        errors.len() < DIAG_MAX,
        "the file stays below the cap: {errors:?}"
    );
    let body = first_fn_body(ast);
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
