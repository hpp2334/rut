//! THE ENVELOPE LAW — a node's span is the envelope of its own tokens
//! and its slots: it starts at its first token or slot and ends at its
//! last. A slot whose region the cursor never reached is EMPTY: it
//! spans nothing, at the cursor. The three violation classes the
//! whole-tree audit found on legal inputs, pinned through `Doc::parse`
//! and the typed reads:
//!
//! - class A — a binary's right operand fails at its first token: the
//!   hole is `[prev_end, prev_end]` inside its `Binary` and carries
//!   its fault's row;
//! - class B — a when-arm's pattern fails at its head: the arm starts
//!   at the hole (its first slot), not at the head token;
//! - class C — an unbraced block owns no `{`: it spans its statements
//!   when it holds any, nothing when it holds none (the empty rung is
//!   also pinned in `node_spans.rs` — re-stated here beside the new
//!   cases as the law's empty arm).

mod common;

use common::{first_fn_body, let_init, parse};
use rut_ast::{BinaryNode, ExprRef, Handle, ItemRef, PatRef, Span, StmtRef};

/// the init of the first let, dug into its `Binary` — every class A
/// shape is `let x = LHS OP ;`
fn first_binary(ast: &rut_ast::Ast) -> Handle<BinaryNode> {
    let body = first_fn_body(ast);
    match let_init(ast, body) {
        ExprRef::Binary(b) => b,
        other => panic!("the damaged initializer is a Binary, got {other:?}"),
    }
}

#[test]
fn class_a_the_operands_hole_is_empty_at_the_cursor() {
    // the plan's exact tree: Binary 23..26 { Lit 23..24, Error 26..26
    // rows=1 } — the hole is the empty slot at the cursor, never the
    // whitespace gap ahead of it
    let (doc, _) = parse("function f() { let x = 1 + ; }");
    let ast = doc.ast();
    let bin = first_binary(ast);
    let b = bin.get(ast);
    assert_eq!(b.span, Span::new(23, 26), "the binary ends at its operator");
    assert_eq!(b.lhs.span(ast), Span::new(23, 24), "the lhs survived");
    let ExprRef::Error(hole) = b.rhs else {
        panic!("the rhs is the fence");
    };
    let hole = hole.get(ast);
    assert_eq!(
        hole.span,
        Span::new(26, 26),
        "the hole is empty at the cursor"
    );
    assert_eq!(
        hole.span,
        Span::new(b.span.hi, b.span.hi),
        "[prev_end, prev_end]"
    );
    assert_eq!(hole.diags.len(), 1, "the hole carries its fault's row");
}

#[test]
fn class_a_the_hole_rides_each_operator_and_the_paren_group() {
    // `a * ;` — the operator's hi is the cursor
    let (doc, _) = parse("function f() { let x = a * ; }");
    let ast = doc.ast();
    let bin = first_binary(ast);
    let b = bin.get(ast);
    assert_eq!(b.span, Span::new(23, 26));
    let ExprRef::Error(hole) = b.rhs else {
        panic!("the rhs is the fence");
    };
    assert_eq!(hole.get(ast).span, Span::new(26, 26));
    assert!(!hole.get(ast).diags.is_empty(), "the hole carries its row");

    // `a == ;` — a two-byte operator: the cursor ends at 27
    let (doc, _) = parse("function f() { let x = a == ; }");
    let ast = doc.ast();
    let bin = first_binary(ast);
    let b = bin.get(ast);
    assert_eq!(b.span, Span::new(23, 27));
    let ExprRef::Error(hole) = b.rhs else {
        panic!("the rhs is the fence");
    };
    assert_eq!(hole.get(ast).span, Span::new(27, 27));

    // `(1 + )` — the paren group folds to its Binary; the hole is the
    // empty slot before the group's `)`
    let (doc, _) = parse("function f() { let x = (1 + ); }");
    let ast = doc.ast();
    let bin = first_binary(ast);
    let b = bin.get(ast);
    assert_eq!(b.span, Span::new(24, 27));
    let ExprRef::Error(hole) = b.rhs else {
        panic!("the rhs is the fence");
    };
    assert_eq!(hole.get(ast).span, Span::new(27, 27));
}

#[test]
fn class_a_the_eof_rungs_hole_at_the_operators_end() {
    // `function f() { let x = 1 + ;` — the unterminated rung: the
    // operand fails at the `;` it must not consume
    let (doc, _) = parse("function f() { let x = 1 + ;");
    let ast = doc.ast();
    let bin = first_binary(ast);
    let b = bin.get(ast);
    assert_eq!(b.span, Span::new(23, 26));
    let ExprRef::Error(hole) = b.rhs else {
        panic!("the rhs is the fence");
    };
    assert_eq!(hole.get(ast).span, Span::new(26, 26));
    assert!(!hole.get(ast).diags.is_empty(), "the hole carries its row");

    // `function f() { let x = 1 + ` — the bare EOF rung: the operand
    // fails at Eof, the hole sits at the operator's hi
    let (doc, _) = parse("function f() { let x = 1 + ");
    let ast = doc.ast();
    let bin = first_binary(ast);
    let b = bin.get(ast);
    assert_eq!(b.span, Span::new(23, 26));
    let ExprRef::Error(hole) = b.rhs else {
        panic!("the rhs is the fence");
    };
    assert_eq!(hole.get(ast).span, Span::new(26, 26));
}

/// the first fn's first when — statement or block tail — and its arms
/// (`when (x) { .. }` directly before the block's `}` rides the tail
/// expression slot, so both homes are read)
fn first_when_arms(ast: &rut_ast::Ast) -> Vec<rut_ast::Handle<rut_ast::WhenArmNode>> {
    let body = first_fn_body(ast);
    let blk = body.get(ast);
    match blk.stmts.first() {
        Some(StmtRef::When(w)) => w.get(ast).arms.clone(),
        Some(ref s) => panic!("expected a when stmt, got {s:?}"),
        None => match blk.tail.expect("the block holds a tail expression") {
            ExprRef::WhenExpr(w) => w.get(ast).arms.clone(),
            ref e => panic!("expected a when tail, got {e:?}"),
        },
    }
}

#[test]
fn class_b_the_arm_starts_at_its_hole() {
    // the plan's exact tree: WhenArm 25..30 { Error 25..25 rows=1,
    // Lit 29..30 } — the pattern failed at the `->` it never consumed;
    // the arm starts at the hole, not at the head token
    let (doc, _) = parse("function f() { when (x) { -> 1 } }");
    let ast = doc.ast();
    let arms = first_when_arms(ast);
    assert_eq!(arms.len(), 1);
    let arm = arms[0].get(ast);
    assert_eq!(
        arm.span,
        Span::new(25, 30),
        "the arm starts at its first slot"
    );
    assert_eq!(arm.pats.len(), 1);
    let PatRef::Error(hole) = arm.pats[0] else {
        panic!("the pattern slot is the fence");
    };
    let hole = hole.get(ast);
    assert_eq!(
        hole.span,
        Span::new(25, 25),
        "the hole is empty at the cursor"
    );
    assert_eq!(arm.span.lo, hole.span.lo, "the arm starts at the hole");
    assert_eq!(hole.diags.len(), 1, "the hole carries its fault's row");
}

#[test]
fn class_b_second_arm_hole_at_the_previous_arms_end() {
    // `1 -> 2 -> 3` — arm 2's pattern fails at the `->`; the hole is
    // the empty slot at arm 1's end and arm 2 starts there
    let (doc, _) = parse("function f() { when (x) { 1 -> 2 -> 3 } }");
    let ast = doc.ast();
    let arms = first_when_arms(ast);
    assert_eq!(arms.len(), 2);
    let arm2 = arms[1].get(ast);
    let PatRef::Error(hole) = arm2.pats[0] else {
        panic!("arm 2's pattern slot is the fence");
    };
    let hole = hole.get(ast);
    assert_eq!(hole.span.lo, hole.span.hi, "the hole is empty");
    assert_eq!(arm2.span.lo, hole.span.lo, "the arm starts at the hole");
    assert_eq!(hole.span.lo, 32, "the hole sits at arm 1's end");

    // the comma rung, full (`1 -> 2, -> 3` wrapped) — the hole rides
    // at the comma's hi, before the head token
    let (doc, _) = parse("function f() { when (x) { 1 -> 2, -> 3 } }");
    let ast = doc.ast();
    let arms = first_when_arms(ast);
    assert_eq!(arms.len(), 2);
    let arm2 = arms[1].get(ast);
    let PatRef::Error(hole) = arm2.pats[0] else {
        panic!("arm 2's pattern slot is the fence");
    };
    let hole = hole.get(ast);
    assert_eq!(hole.span.lo, hole.span.hi, "the hole is empty");
    assert_eq!(arm2.span.lo, hole.span.lo, "the arm starts at the hole");
    assert_eq!(hole.span.lo, 33, "the hole sits at the comma's end");

    // the EOF rung (the closing braces cut — the net's base-3 drop 4):
    // arm 2 still starts at its hole, before its body's last token
    let (doc, _) = parse("function f() { when (x) { 1 -> 2, -> 3");
    let ast = doc.ast();
    let arms = first_when_arms(ast);
    assert_eq!(arms.len(), 2, "both arms ride at the EOF rung");
    let arm2 = arms[1].get(ast);
    let PatRef::Error(hole) = arm2.pats[0] else {
        panic!("arm 2's pattern slot is the fence");
    };
    let hole = hole.get(ast);
    assert_eq!(arm2.span.lo, hole.span.lo, "the arm starts at the hole");
}

/// the first fn item's body block
fn first_fn_block(ast: &rut_ast::Ast) -> rut_ast::Handle<rut_ast::BlockNode> {
    for i in ast.root().items(ast) {
        if let ItemRef::Fn(h) = *i {
            return h.get(ast).body.expect("the fn carries its lax body");
        }
    }
    panic!("no fn item in the module");
}

#[test]
fn class_c_the_unbraced_block_spans_its_statements() {
    // the plan's exact tree: Block 17..22 { Error 17..18, Error 19..22
    // } inside Fn 0..22 — the block never received its `{` yet spans
    // the statements its recovery fenced
    let (doc, _) = parse("function f() -> () { }");
    let ast = doc.ast();
    let blk = first_fn_block(ast).get(ast);
    assert_eq!(
        blk.span,
        Span::new(17, 22),
        "the block spans its statements"
    );
    assert_eq!(blk.stmts.len(), 2);
    assert_eq!(blk.stmts[0].span(ast), Span::new(17, 18));
    assert_eq!(blk.stmts[1].span(ast), Span::new(19, 22));
    assert_eq!(
        blk.span.lo,
        blk.stmts[0].span(ast).lo,
        "starts at its first slot"
    );
    let ItemRef::Fn(f) = ast.root().items(ast)[0] else {
        panic!("the first item is the fn");
    };
    assert_eq!(f.get(ast).span, Span::new(0, 22), "Fn 0..22");
}

#[test]
fn class_c_statement_holding_unbraced_blocks() {
    // `function f() -> () { let a = 1; }` — the block spans from its
    // first fenced statement through its last consumed token
    let (doc, _) = parse("function f() -> () { let a = 1; }");
    let ast = doc.ast();
    let blk = first_fn_block(ast).get(ast);
    assert_eq!(blk.span, Span::new(17, 33));
    assert_eq!(blk.span.lo, blk.stmts[0].span(ast).lo);

    // `function f() -> int32 return 1; }` — the plan's exact tree:
    // Block 22..33 { Return 22..31 }
    let (doc, _) = parse("function f() -> int32 return 1; }");
    let ast = doc.ast();
    let blk = first_fn_block(ast).get(ast);
    assert_eq!(blk.span, Span::new(22, 33));
    assert_eq!(blk.stmts.len(), 1);
    assert_eq!(blk.stmts[0].span(ast), Span::new(22, 31), "Return 22..31");

    // `function f() -> ()` — the EOF rung whose block holds one fence:
    // it spans exactly that fence
    let (doc, _) = parse("function f() -> ()");
    let ast = doc.ast();
    let blk = first_fn_block(ast).get(ast);
    assert_eq!(blk.span, Span::new(17, 18));
    assert_eq!(blk.stmts.len(), 1);
    assert_eq!(blk.stmts[0].span(ast), Span::new(17, 18));

    // `function f() return 1; }` — no ret clause at all: the lax block
    // spans the return it parsed
    let (doc, _) = parse("function f() return 1; }");
    let ast = doc.ast();
    let blk = first_fn_block(ast).get(ast);
    assert_eq!(blk.span, Span::new(13, 24));
    assert_eq!(blk.stmts.len(), 1);
    assert_eq!(blk.stmts[0].span(ast), Span::new(13, 22));
}

#[test]
fn the_empty_unbraced_block_still_spans_nothing() {
    // the law's empty arm — an unbraced block that holds nothing is
    // the empty slot at the cursor (the same fact `node_spans.rs`
    // pins at its EOF rung; stated here beside the law's cases)
    let src = "struct Thing {\npublic x: int32;\n}\nfunction f() -> \n";
    let (doc, _) = parse(src);
    let ast = doc.ast();
    let blk = first_fn_block(ast).get(ast);
    assert!(
        blk.stmts.is_empty() && blk.tail.is_none(),
        "the block holds nothing"
    );
    let n = blk.span.lo;
    assert_eq!(blk.span, Span::new(n, n), "the block spans nothing");
}
