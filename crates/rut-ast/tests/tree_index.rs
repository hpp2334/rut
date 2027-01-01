//! TreeIndex + AnyHandle — the generic machinery's pins: `node_at`'s
//! deepest-match (operator bytes, error fences), the ancestor chain
//! through the closed-position kinds (BlockNode, WhenArmNode), the
//! parent rows, the whole-tree printer rows, and the
//! canonical-comparable determinism obligation (same tree → same bytes).

mod common;

use common::parse;

use rut_ast::{
    expr_children, AliasNode, AnyHandle, ArrayLitNode, ArrayRepeatNode, AssertNode, AssignNode,
    Ast, AstPrinter, AsyncBlockNode, AwaitNode, BinaryNode, BlockNode, CallNode, CastNode,
    EnumNode, ErrorNode, ExprRef, FPartAst, FStrNode, FieldDeclNode, FieldNode, FnNode, ForCNode,
    ForOfNode, IfExprNode, IfNode, InterfaceNode, InterpolationExpr, LambdaNode, LetStmtNode,
    MethodDeclNode, MethodNode, ModuleConstNode, ModuleNode, NodeKind, NodeKindId, ParamNode,
    PatLitNode, PatPathNode, PathNode, PrimitiveNode, RecordLitNode, ReturnNode, Span, StructNode,
    TupleNode, TyArrayNode, TyFnNode, TyOptNode, TyPathNode, TyTupleNode, TyUnionNode, TypeidNode,
    UnaryNode, WhenArmNode, WhenExprNode, WhenStmtNode, WhileNode,
};

fn push_expr(ast: &Ast, out: &mut Vec<AnyHandle>, e: ExprRef) {
    expr_children(ast, e, &mut |c| out.push(c.any()));
}

/// Independent mirror of the index's child enumeration, used only to
/// rebuild the reference row list through the public typed AST.
fn test_children(ast: &Ast, h: AnyHandle) -> Vec<AnyHandle> {
    let mut out = Vec::new();
    if let Some(n) = h.downcast::<ModuleNode>() {
        out.extend(n.get(ast).items.iter().map(|i| i.any()));
    } else if let Some(n) = h.downcast::<AliasNode>() {
        out.push(n.get(ast).target.any());
    } else if let Some(n) = h.downcast::<ModuleConstNode>() {
        let d = n.get(ast);
        if let Some(t) = d.ty {
            out.push(t.any());
        }
        out.push(d.init.any());
    } else if let Some(n) = h.downcast::<EnumNode>() {
        out.extend(n.get(ast).members.iter().map(|m| m.any()));
    } else if let Some(n) = h.downcast::<StructNode>() {
        let d = n.get(ast);
        out.extend(d.requires.iter().map(|&(_, t)| t.any()));
        out.extend(d.impls.iter().map(|t| t.any()));
        out.extend(d.fields.iter().map(|f| f.any()));
        out.extend(d.methods.iter().map(|m| m.any()));
    } else if let Some(n) = h.downcast::<InterfaceNode>() {
        out.extend(n.get(ast).methods.iter().map(|m| m.any()));
    } else if let Some(n) = h.downcast::<FnNode>() {
        let d = n.get(ast);
        out.extend(d.bounds.iter().map(|&(_, t)| t.any()));
        out.extend(d.params.iter().map(|p| p.any()));
        if let Some(r) = d.ret {
            out.push(r.any());
        }
        if let Some(b) = d.body {
            out.push(b.any());
        }
    } else if let Some(n) = h.downcast::<PrimitiveNode>() {
        out.extend(n.get(ast).members.iter().map(|m| m.any()));
    } else if let Some(n) = h.downcast::<FieldDeclNode>() {
        let d = n.get(ast);
        out.push(d.ty.any());
        if let Some(i) = d.init {
            out.push(i.any());
        }
    } else if let Some(n) = h.downcast::<MethodDeclNode>() {
        let d = n.get(ast);
        out.extend(d.bounds.iter().map(|&(_, t)| t.any()));
        out.extend(d.params.iter().map(|p| p.any()));
        if let Some(r) = d.ret {
            out.push(r.any());
        }
        if let Some(b) = d.body {
            out.push(b.any());
        }
    } else if let Some(n) = h.downcast::<ParamNode>() {
        if let Some(t) = n.get(ast).ty {
            out.push(t.any());
        }
    } else if let Some(n) = h.downcast::<LetStmtNode>() {
        let d = n.get(ast);
        if let Some(t) = d.ty {
            out.push(t.any());
        }
        out.push(d.init.any());
    } else if let Some(n) = h.downcast::<IfNode>() {
        let d = n.get(ast);
        out.push(d.cond.any());
        out.push(d.then.any());
        if let Some(e) = d.els {
            out.push(e.any());
        }
    } else if let Some(n) = h.downcast::<WhileNode>() {
        let d = n.get(ast);
        out.push(d.cond.any());
        out.push(d.body.any());
    } else if let Some(n) = h.downcast::<ForOfNode>() {
        let d = n.get(ast);
        out.push(d.iter.any());
        out.push(d.body.any());
    } else if let Some(n) = h.downcast::<ForCNode>() {
        let d = n.get(ast);
        out.push(d.init.any());
        out.push(d.cond.any());
        out.push(d.update.any());
        out.push(d.body.any());
    } else if let Some(n) = h.downcast::<ReturnNode>() {
        if let Some(v) = n.get(ast).value {
            out.push(v.any());
        }
    } else if let Some(n) = h.downcast::<WhenStmtNode>() {
        let d = n.get(ast);
        out.push(d.scrut.any());
        out.extend(d.arms.iter().map(|a| a.any()));
    } else if let Some(n) = h.downcast::<BlockNode>() {
        out.extend(n.get(ast).stmts.iter().map(|s| s.any()));
        push_expr(ast, &mut out, ExprRef::Block(n));
    } else if let Some(n) = h.downcast::<PathNode>() {
        out.extend(
            n.get(ast)
                .segs
                .iter()
                .flat_map(|s| s.generics.iter().copied())
                .map(|t| t.any()),
        );
    } else if let Some(n) = h.downcast::<FStrNode>() {
        out.extend(n.get(ast).parts.iter().filter_map(|p| match p {
            FPartAst::Lit(_) => None,
            FPartAst::Interpolation(interp) => Some(interp.any()),
        }));
    } else if let Some(n) = h.downcast::<InterpolationExpr>() {
        out.push(n.get(ast).target.any());
    } else if let Some(n) = h.downcast::<CallNode>() {
        push_expr(ast, &mut out, ExprRef::Call(n));
    } else if let Some(n) = h.downcast::<MethodNode>() {
        push_expr(ast, &mut out, ExprRef::Method(n));
        out.extend(n.get(ast).generics.iter().map(|t| t.any()));
    } else if let Some(n) = h.downcast::<FieldNode>() {
        push_expr(ast, &mut out, ExprRef::Field(n));
    } else if let Some(n) = h.downcast::<rut_ast::IndexNode>() {
        push_expr(ast, &mut out, ExprRef::Index(n));
    } else if let Some(n) = h.downcast::<UnaryNode>() {
        push_expr(ast, &mut out, ExprRef::Unary(n));
    } else if let Some(n) = h.downcast::<BinaryNode>() {
        push_expr(ast, &mut out, ExprRef::Binary(n));
    } else if let Some(n) = h.downcast::<AssignNode>() {
        push_expr(ast, &mut out, ExprRef::Assign(n));
    } else if let Some(n) = h.downcast::<LambdaNode>() {
        let d = n.get(ast);
        out.extend(d.params.iter().map(|p| p.any()));
        if let Some(r) = d.ret {
            out.push(r.any());
        }
        push_expr(ast, &mut out, ExprRef::Lambda(n));
    } else if let Some(n) = h.downcast::<RecordLitNode>() {
        out.push(n.get(ast).ty.any());
        push_expr(ast, &mut out, ExprRef::Record(n));
    } else if let Some(n) = h.downcast::<TupleNode>() {
        push_expr(ast, &mut out, ExprRef::Tuple(n));
    } else if let Some(n) = h.downcast::<ArrayLitNode>() {
        push_expr(ast, &mut out, ExprRef::ArrayLit(n));
    } else if let Some(n) = h.downcast::<ArrayRepeatNode>() {
        push_expr(ast, &mut out, ExprRef::ArrayRepeat(n));
    } else if let Some(n) = h.downcast::<WhenExprNode>() {
        let d = n.get(ast);
        out.push(d.scrut.any());
        out.extend(d.arms.iter().map(|a| a.any()));
    } else if let Some(n) = h.downcast::<IfExprNode>() {
        let d = n.get(ast);
        out.push(d.cond.any());
        out.push(d.then.any());
        if let Some(e) = d.els {
            out.push(e.any());
        }
    } else if let Some(n) = h.downcast::<AwaitNode>() {
        push_expr(ast, &mut out, ExprRef::Await(n));
    } else if let Some(n) = h.downcast::<AssertNode>() {
        push_expr(ast, &mut out, ExprRef::Assert(n));
    } else if let Some(n) = h.downcast::<AsyncBlockNode>() {
        push_expr(ast, &mut out, ExprRef::AsyncBlock(n));
    } else if let Some(n) = h.downcast::<TypeidNode>() {
        out.push(n.get(ast).ty.any());
    } else if let Some(n) = h.downcast::<CastNode>() {
        out.push(n.get(ast).ty.any());
        push_expr(ast, &mut out, ExprRef::Cast(n));
    } else if let Some(n) = h.downcast::<TyPathNode>() {
        out.extend(
            n.get(ast)
                .segs
                .iter()
                .flat_map(|s| s.generics.iter().copied())
                .map(|t| t.any()),
        );
    } else if let Some(n) = h.downcast::<TyFnNode>() {
        let d = n.get(ast);
        out.extend(d.params.iter().map(|t| t.any()));
        if let Some(r) = d.ret {
            out.push(r.any());
        }
    } else if let Some(n) = h.downcast::<TyOptNode>() {
        out.push(n.get(ast).inner.any());
    } else if let Some(n) = h.downcast::<TyArrayNode>() {
        out.push(n.get(ast).elem.any());
    } else if let Some(n) = h.downcast::<TyTupleNode>() {
        out.extend(n.get(ast).elems.iter().map(|t| t.any()));
    } else if let Some(n) = h.downcast::<TyUnionNode>() {
        out.extend(n.get(ast).elems.iter().map(|t| t.any()));
    } else if let Some(n) = h.downcast::<PatLitNode>() {
        out.push(n.get(ast).expr.any());
    } else if let Some(n) = h.downcast::<PatPathNode>() {
        out.extend(
            n.get(ast)
                .segs
                .iter()
                .flat_map(|s| s.generics.iter().copied())
                .map(|t| t.any()),
        );
    } else if let Some(n) = h.downcast::<WhenArmNode>() {
        let d = n.get(ast);
        out.extend(d.pats.iter().map(|p| p.any()));
        out.push(d.body.any());
    }
    out
}

fn reference_rows(ast: &Ast) -> Vec<(Span, AnyHandle)> {
    let mut rows = Vec::new();
    let mut stack = vec![ast.root().any()];
    while let Some(h) = stack.pop() {
        rows.push((ast.span_of(h), h));
        for child in test_children(ast, h) {
            stack.push(child);
        }
    }
    rows.sort_by_key(|(s, _)| (s.lo, s.hi));
    rows
}

/// the old linear cursor scan, kept only in the test as the oracle.
fn reference_node_at(rows: &[(Span, AnyHandle)], pos: u32) -> Option<AnyHandle> {
    let mut best: Option<(Span, AnyHandle)> = None;
    for &(s, h) in rows {
        if s.lo > pos {
            break;
        }
        if pos < s.hi && best.is_none_or(|(bs, _)| s.hi - s.lo <= bs.hi - bs.lo) {
            best = Some((s, h));
        }
    }
    best.map(|(_, h)| h)
}

fn assert_matches_reference_everywhere(src: &str) {
    let (doc, _) = parse(src);
    let ast = doc.ast();
    let rows = reference_rows(ast);
    let len = src.len() as u32;
    for pos in 0..=len {
        assert_eq!(
            ast.node_at(pos),
            reference_node_at(&rows, pos),
            "node_at({pos}) diverged on {src:?}"
        );
    }
    for pos in [len.wrapping_add(1), u32::MAX / 2, u32::MAX - 1, u32::MAX] {
        assert_eq!(
            ast.node_at(pos),
            reference_node_at(&rows, pos),
            "node_at({pos}) diverged past the source on {src:?}"
        );
    }
}

const SRC: &str = "\
const g = 1;

function area(w: int32, h: int32) -> int32 {
    w * h
}

function main() {
    let x = 2;
    when (x) {
        1 -> { let y = g; y }
        _ -> 0
    }
}

struct Boxed {
    v: int32;

    function hit(self, v: int32) -> int32 {
        v + 1
    }
}
";

/// the garbage item fenced at the top level (the fence's span carries
/// the diag rows) — node_at must land ON it
const BROKEN: &str = "const ok = 1;\noops here\n";

#[test]
fn node_at_finds_the_deepest_node() {
    let (doc, diags) = parse(SRC);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");

    // an operator byte: only the binary (and its enclosing windows)
    // contain it — the deepest match is the BinaryNode itself
    let plus = SRC.find("v + 1").unwrap() as u32 + 2;
    let h = ast.node_at(plus).expect("the operator sits inside the fn");
    assert!(
        h.is::<BinaryNode>(),
        "deepest at `+` is the binary, got {:?}",
        h.kind
    );

    // an operand byte: the leaf under it is deeper than any wrapper
    let w = SRC.find("w * h").unwrap() as u32;
    let h = ast.node_at(w).expect("the operand sits inside area");
    assert!(
        !h.is::<BinaryNode>(),
        "the operand's leaf wins, not the binary"
    );

    // a node's exact END is outside it: the byte after `let x = 2;`
    // belongs to the block, never the let
    let stmt = SRC.find("let x = 2;").unwrap() as u32 + "let x = 2;".len() as u32;
    let h = ast.node_at(stmt).expect("the block owns the byte after ;");
    assert!(
        h.downcast::<LetStmtNode>().is_none(),
        "the let ends at its own hi — got {:?}",
        h.kind
    );

    // dead space past the last item answers None
    assert_eq!(ast.node_at(u32::MAX), None);
}

#[test]
fn node_at_lands_on_error_fences() {
    let (doc, diags) = parse(BROKEN);
    let ast = doc.ast();
    // one fault, one diagnostic: the generic declaration row owns the
    // region (no duplicate generic row from the recovery transaction)
    assert_eq!(diags.len(), 1, "one row for the one garbage item");
    assert_eq!(diags[0].message, "expected a declaration, found `oops`");
    let pos = BROKEN.find("oops").unwrap() as u32;
    let h = ast.node_at(pos).expect("the fence covers the garbage");
    assert!(
        h.is::<ErrorNode>(),
        "the fenced region is an ErrorNode, got {:?}",
        h.kind
    );
    // the fence is a root-level item: its parent IS the module
    assert_eq!(ast.parent(h).map(|p| p.is::<ModuleNode>()), Some(true));
}

#[test]
fn ancestors_walk_the_closed_positions() {
    let (doc, _) = parse(SRC);
    let ast = doc.ast();
    // inside the when arm's body block — the chain crosses BlockNode
    // and WhenArmNode (positions that hold exactly one kind and never
    // an Error)
    let pos = SRC.find("let y = g;").unwrap() as u32;
    let h = ast.node_at(pos).expect("the arm body owns the stmt");
    let chain: Vec<AnyHandle> = ast.ancestors(h).collect();
    let kinds: Vec<NodeKindId> = chain.iter().map(|a| a.kind).collect();
    assert!(
        chain.iter().any(|&a| a.is::<WhenArmNode>()),
        "the when arm is in the chain: {kinds:?}"
    );
    assert!(
        chain.iter().any(|&a| a.is::<BlockNode>()),
        "the arm's block is in the chain: {kinds:?}"
    );
    assert!(
        chain.iter().any(|&a| a.is::<WhenExprNode>()),
        "the tail when expr is in the chain: {kinds:?}"
    );
    // the chain is the spine: arm → stmt → … → module, self first
    assert_eq!(
        kinds.last(),
        Some(&NodeKindId::Module),
        "the root closes: {kinds:?}"
    );
    assert_eq!(chain[0], h, "the walk starts at the node itself");
}

#[test]
fn parent_rows_answer_the_owners() {
    let (doc, _) = parse(SRC);
    let ast = doc.ast();
    // the method's parent is its type decl; the method body block's
    // parent is the method; the root has no parent
    let plus = SRC.find("v + 1").unwrap() as u32 + 2;
    let bin = ast.node_at(plus).unwrap();
    let method = ast
        .ancestors(bin)
        .find(|&a| a.is::<MethodDeclNode>())
        .expect("the binary sits inside hit()");
    let owner = ast.parent(method).expect("the method has an owner");
    assert!(
        owner.is::<StructNode>(),
        "hit()'s owner is the struct, got {:?}",
        owner.kind
    );
    let body = method
        .downcast::<MethodDeclNode>()
        .unwrap()
        .get(ast)
        .body
        .expect("hit() has a body")
        .any();
    let body_owner = ast.parent(body).expect("the block has an owner");
    assert_eq!(body_owner, method, "the closed position names the method");
    // and the struct's parent is the module
    let module = ast.parent(owner).expect("the struct has an owner");
    assert!(module.is::<ModuleNode>(), "the struct hangs off the module");
    let root = ast.root().any();
    assert_eq!(ast.parent(root), None, "the root has no parent");
}

#[test]
fn span_of_agrees_with_the_typed_span() {
    let (doc, _) = parse(SRC);
    let ast = doc.ast();
    let root = ast.root();
    let any = root.any();
    assert_eq!(ast.span_of(any), root.span(ast));
    // every ancestor address, checked against its typed span
    let pos = SRC.find("v + 1").unwrap() as u32 + 2;
    for a in ast.ancestors(ast.node_at(pos).unwrap()) {
        if let Some(m) = a.downcast::<MethodDeclNode>() {
            assert_eq!(ast.span_of(a), m.span(ast));
        }
        if let Some(b) = a.downcast::<BlockNode>() {
            assert_eq!(ast.span_of(a), b.span(ast));
        }
    }
}

#[test]
fn tree_renders_the_whole_tree_as_json_of() {
    let (doc, _) = parse(SRC);
    let tree = AstPrinter::tree(&doc);
    assert_eq!(
        AstPrinter::json(&tree),
        AstPrinter::json_of(&doc),
        "the tree door renders the one JSON contract"
    );
}

#[test]
fn tree_prints_the_closed_positions_and_the_fence() {
    let (doc, _) = parse(SRC);
    let ast = doc.ast();
    let json = AstPrinter::json_of(&doc);
    // the method body block — a closed position (Handle<BlockNode>)
    let pos = SRC.find("v + 1").unwrap() as u32;
    let body = ast
        .ancestors(ast.node_at(pos).unwrap())
        .find(|&a| a.is::<BlockNode>())
        .expect("the method body is in the chain");
    assert_eq!(
        ast.span_of(body),
        body.downcast::<BlockNode>().unwrap().span(ast)
    );
    assert!(
        json.contains("\"kind\":\"Block\""),
        "the block row is in the tree: {json}"
    );
    // the when arm — the other closed position (Handle<WhenArmNode>)
    let pos = SRC.find("let y = g;").unwrap() as u32;
    let arm = ast
        .ancestors(ast.node_at(pos).unwrap())
        .find(|&a| a.is::<WhenArmNode>())
        .expect("the arm is in the chain");
    assert_eq!(
        ast.span_of(arm),
        arm.downcast::<WhenArmNode>().unwrap().span(ast)
    );
    assert!(
        json.contains("\"kind\":\"WhenArm\""),
        "the arm row is in the tree: {json}"
    );
    // a type position (the hit() param's annotation)
    let ty_pos = SRC.find("self, v: int32").unwrap() as u32 + 9;
    let ty = ast.node_at(ty_pos).expect("the annotation covers int32");
    assert!(
        ty.is::<TyPathNode>(),
        "the param type is a TyPath, got {:?}",
        ty.kind
    );
    assert!(
        json.contains("\"kind\":\"TyPath\""),
        "the TyPath row is in the tree: {json}"
    );
    // a pattern position (the arm's `1 ->`)
    let pat = arm.downcast::<WhenArmNode>().unwrap().get(ast).pats[0].any();
    assert!(
        pat.is::<rut_ast::PatLitNode>(),
        "the arm's first pattern is a PatLit, got {:?}",
        pat.kind
    );
    assert!(
        json.contains("\"kind\":\"PatLit\""),
        "the PatLit row is in the tree: {json}"
    );
    // the error fence (from the broken module)
    let (broken, _) = parse(BROKEN);
    let broken_ast = broken.ast();
    let fence = broken_ast
        .node_at(BROKEN.find("oops").unwrap() as u32)
        .unwrap();
    assert_eq!(
        broken_ast.span_of(fence),
        fence.downcast::<ErrorNode>().unwrap().span(broken_ast)
    );
    let json = AstPrinter::json_of(&broken);
    assert!(
        json.contains("\"kind\":\"Error\"") && json.contains("\"diag\":\""),
        "the fence row carries its diags: {json}"
    );
}

#[test]
fn a_dead_slot_has_no_parent() {
    let (doc, _) = parse(SRC);
    let ast = doc.ast();
    // a fabricated address into a dead (never-allocated) slot
    let dead = AnyHandle {
        kind: BlockNode::KIND,
        idx: u32::MAX,
    };
    // the doors degrade, never lie: no parent, and span_of refuses
    assert_eq!(ast.parent(dead), None);
}

#[test]
#[should_panic(expected = "stale AnyHandle")]
fn span_of_refuses_a_dead_slot() {
    let (doc, _) = parse(SRC);
    let ast = doc.ast();
    let dead = AnyHandle {
        kind: BlockNode::KIND,
        idx: u32::MAX,
    };
    let _ = ast.span_of(dead);
}

#[test]
fn same_tree_same_bytes() {
    // the canonical-comparable obligation: two cold parses of the
    // same text produce byte-identical JSON, text, node_at answers,
    // and ancestor chains — the edit≡cold tests will diff these bytes
    let (da_doc, da) = parse(SRC);
    let (db_doc, db) = parse(SRC);
    let (a, b) = (da_doc.ast(), db_doc.ast());
    assert_eq!(da.len(), db.len(), "clean parse, twice");
    assert_eq!(AstPrinter::json_of(&da_doc), AstPrinter::json_of(&db_doc));
    assert_eq!(AstPrinter::text_of(&da_doc), AstPrinter::text_of(&db_doc));

    let pos = SRC.find("let y = g;").unwrap() as u32;
    let ha = a.node_at(pos).unwrap();
    let hb = b.node_at(pos).unwrap();
    assert_eq!(ha.kind, hb.kind);
    assert_eq!(ha.idx, hb.idx);
    let chain_a: Vec<AnyHandle> = a.ancestors(ha).collect();
    let chain_b: Vec<AnyHandle> = b.ancestors(hb).collect();
    assert_eq!(chain_a, chain_b);
}

#[test]
fn impl_clause_types_hang_off_the_type_head() {
    let src = "struct C implement Foo<Bar> { x: int32; }\nstruct S implement A, B { y: int32; }\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");

    // the interface leaf's parent is the struct
    let foo = src.find("Foo").unwrap() as u32;
    let h = ast.node_at(foo).expect("the clause target has a node");
    assert!(h.is::<TyPathNode>(), "got {:?}", h.kind);
    let owner = ast.parent(h).expect("the target has an owner");
    assert!(
        owner.is::<StructNode>(),
        "Foo's parent is the struct, got {:?}",
        owner.kind
    );

    // the generic argument's parent is the interface path, then the struct
    let bar = src.find("Bar").unwrap() as u32;
    let arg = ast.node_at(bar).expect("the generic arg has a node");
    let path = ast.parent(arg).expect("the arg has an owner");
    assert!(
        path.is::<TyPathNode>(),
        "the arg rides Foo, got {:?}",
        path.kind
    );
    let owner = ast.parent(path).expect("the path has an owner");
    assert!(owner.is::<StructNode>(), "got {:?}", owner.kind);

    // a struct's clause targets hang off the struct too
    let a = src.find("A,").unwrap() as u32;
    let h = ast.node_at(a).expect("the struct's first target");
    let owner = ast.parent(h).expect("the target has an owner");
    assert!(
        owner.is::<rut_ast::StructNode>(),
        "A's parent is the struct, got {:?}",
        owner.kind
    );
}

#[test]
fn record_literal_keys_are_indexed_children_with_parents() {
    let src = "\
struct P { x: int32; }
function f(k: string) -> nil {
    let a = P { x: 1 };
    let b = map::<string, int32> { k: 1, \"s\": 2 };
    let c = P { x };
}
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();

    // the key byte's deepest node is the key expression, whose parent
    // is the record literal (never the enclosing let or block)
    let data_key = src.find("x: 1").unwrap() as u32;
    let h = ast.node_at(data_key).expect("data key node");
    assert!(h.is::<rut_ast::PathNode>(), "got {:?}", h.kind);
    let owner = ast.parent(h).expect("the key has a parent");
    assert!(owner.is::<rut_ast::RecordLitNode>(), "got {:?}", owner.kind);

    let map_key = src.find("k: 1").unwrap() as u32;
    let h = ast.node_at(map_key).expect("map key node");
    assert!(h.is::<rut_ast::PathNode>(), "got {:?}", h.kind);
    let owner = ast.parent(h).expect("the map key has a parent");
    assert!(owner.is::<rut_ast::RecordLitNode>(), "got {:?}", owner.kind);

    let string_key = src.find("\"s\": 2").unwrap() as u32;
    let h = ast.node_at(string_key).expect("string key node");
    assert!(h.is::<rut_ast::LitNode>(), "got {:?}", h.kind);
    let owner = ast.parent(h).expect("the string key has a parent");
    assert!(owner.is::<rut_ast::RecordLitNode>(), "got {:?}", owner.kind);

    // shorthand: the key/value node is a child of the record too
    let shorthand = src.find("P { x }").unwrap() as u32 + 4;
    let h = ast.node_at(shorthand).expect("shorthand node");
    let owner = ast.parent(h).expect("the shorthand node has a parent");
    assert!(owner.is::<rut_ast::RecordLitNode>(), "got {:?}", owner.kind);
    assert!(
        ast.ancestors(h).any(|a| a.is::<rut_ast::RecordLitNode>()),
        "the key rides its record's ancestor chain"
    );
}

#[test]
fn impl_clause_names_are_in_the_inventory() {
    let src =
        "struct C implement Shape<Inner> { x: int32; }\nstruct S implement Marker { y: int32; }\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let names = rut_ast::name_positions(ast);
    let has = |want: &str| names.iter().any(|&(sp, _)| doc.text(sp) == want);
    assert!(has("Shape"), "the interface leaf is a name position");
    assert!(has("Inner"), "the generic argument is a name position");
    assert!(has("Marker"), "the struct's marker is a name position");
}

#[test]
fn equal_spans_pick_the_later_stable_row() {
    // the module root and its sole item share the same span; the item
    // is the later row in the stable construction order and must win
    let src = "const x = 1;";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let item = ast.root().items(ast)[0].any();
    let rows = reference_rows(ast);
    assert_eq!(
        rows.iter().filter(|&&(s, _)| s == Span::new(0, 12)).count(),
        2,
        "the root and the item share the full span"
    );
    for pos in 0..=src.len() as u32 {
        assert_eq!(
            ast.node_at(pos),
            reference_node_at(&rows, pos),
            "equal-span tie at {pos}"
        );
    }
    assert_eq!(ast.node_at(0), Some(item), "the item beats the root");
    assert_eq!(
        ast.node_at(9),
        Some(item),
        "the item owns the byte before `1`"
    );
    assert_eq!(ast.node_at(12), None, "the end is half-open");
    assert_eq!(ast.node_at(u32::MAX), None);
}

#[test]
fn node_at_matches_the_reference_linear_scan_on_edge_sources() {
    let mut generated = String::from("function many() -> int32 {\n");
    for i in 0..64 {
        generated.push_str(&format!("    let v{i} = {i} + 1;\n"));
    }
    generated.push_str("    let last = 0;\n    last\n}\n");
    let sources: Vec<String> = vec![
        SRC.to_string(),
        BROKEN.to_string(),
        String::new(),
        "   \n\t\n".to_string(),
        "const x = 1;".to_string(),
        "struct Thing {\npublic x: int32;\n}\nfunction f() -> \n".to_string(),
        "const ok = 1;\noops here\nfunction f() {\n    let x = ;\n}\n".to_string(),
        "function f(a: int32, b: int32) -> int32 {\n    let r = a + b * 2;\n    if (r > 0) { r } else { 0 }\n}\n".to_string(),
        "struct P { x: int32; }\nfunction f(k: string) -> nil {\n    let m = map::<string, int32> { k: 1, \"é\": 2 };\n    let t = (m, [1, 2]);\n    nil\n}\n".to_string(),
        "struct S<T requires Show> implement Foo<Bar> {\n    public x: T;\n    function m<U>(self, u: U) -> ?T { nil }\n}\n".to_string(),
        "function f(xs: [int32], fut: Future<int32>) -> int32 {\n    let a = when (xs[0]) { 1 -> 2, else -> 3 };\n    let b = async { await fut };\n    let t = f\"x={a}\";\n    let r = when (a) { 1 -> { let y = 1; y }, else -> 0 };\n    r\n}\n".to_string(),
        generated,
    ];
    for src in &sources {
        assert_matches_reference_everywhere(src);
    }
}

fn corpus_files() -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let roots = [
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo/src/examples"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../pkgs"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/rut-driver/builtin"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../benches/workloads"),
    ];
    let mut stack = roots.to_vec();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rut") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn node_at_matches_the_reference_linear_scan_on_corpus() {
    let files = corpus_files();
    assert!(!files.is_empty(), "the corpus roots must exist");
    const ALL_POSITIONS_WORK: usize = 2_000_000;
    for path in &files {
        let src = std::fs::read_to_string(path).expect("corpus file is readable");
        let (doc, _) = parse(&src);
        let ast = doc.ast();
        let rows = reference_rows(ast);
        let len = src.len() as u32;
        let work = (len as usize + 1).saturating_mul(rows.len());
        if work <= ALL_POSITIONS_WORK {
            for pos in 0..=len {
                assert_eq!(
                    ast.node_at(pos),
                    reference_node_at(&rows, pos),
                    "{}: node_at({pos}) diverged",
                    path.display()
                );
            }
        } else {
            // larger files: deterministic samples plus every endpoint
            // edge of every row's span, still compared to the scan
            let step = (len / 1024).max(1);
            let mut probes: Vec<u32> = (0..=len).step_by(step as usize).collect();
            for &(s, _) in &rows {
                probes.extend([s.lo.saturating_sub(1), s.lo, s.hi.saturating_sub(1), s.hi]);
            }
            probes.sort_unstable();
            probes.dedup();
            for pos in probes {
                assert_eq!(
                    ast.node_at(pos),
                    reference_node_at(&rows, pos),
                    "{}: node_at({pos}) diverged",
                    path.display()
                );
            }
        }
        assert_eq!(
            ast.node_at(u32::MAX),
            reference_node_at(&rows, u32::MAX),
            "{}: node_at(u32::MAX) diverged",
            path.display()
        );
    }
}
