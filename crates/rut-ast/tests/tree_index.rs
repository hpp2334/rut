//! TreeIndex + AnyHandle — the generic machinery's pins: `node_at`'s
//! deepest-match (operator bytes, error fences), the ancestor chain
//! through the closed-position kinds (BlockNode, WhenArmNode), the
//! parent rows, the whole-tree printer rows, and the
//! canonical-comparable determinism obligation (same tree → same bytes).
//! The reference rows come from the printer's own JSON
//! (`common::json_rows`) — the oracle spelling, independent of the
//! production edges.

mod common;

use common::parse;

use rut_ast::{
    AnyHandle, Ast, AstPrinter, BinaryNode, BlockNode, EnumMemberNode, ErrorNode, LetStmtNode,
    MethodDeclNode, ModuleNode, NodeKindId, Span, StructNode, TreeIndex, TyPathNode, WhenArmNode,
    WhenExprNode,
};

/// the reference row list — the printer's own node rows, `(span, kind)`
/// in `id` order (the wire is frozen, so the printer's bytes are the
/// independent oracle).
fn reference_rows(doc: &rut_ast::Doc) -> Vec<(Span, String)> {
    common::json_rows(doc)
}

/// the old linear cursor scan, kept only in the test as the oracle: the
/// minimal-width span over the printer's rows. Equal-span ties are the
/// same span, so the answer is unique.
fn reference_span_at(rows: &[(Span, String)], pos: u32) -> Option<Span> {
    rows.iter()
        .filter(|&&(s, _)| s.lo <= pos && pos < s.hi)
        .min_by_key(|&&(s, _)| s.hi - s.lo)
        .map(|&(s, _)| s)
}

/// the reference answer must match `node_at`: the minimal-width row
/// span, except where the printer folds the node into a display field —
/// an enum member's row lives in the enum's `members` idents, so a
/// member answer only has to sit inside the reference span.
fn assert_node_at_matches(
    index: &TreeIndex,
    ast: &Ast,
    rows: &[(Span, String)],
    pos: u32,
    name: &str,
) {
    let answer = index.node_at(pos);
    let want = reference_span_at(rows, pos);
    match answer {
        None => assert_eq!(
            want, None,
            "{name}: node_at({pos}) answered where no row spans"
        ),
        Some(h) => {
            let span = ast.span_of(h);
            if h.is::<EnumMemberNode>() {
                let reference = want.unwrap_or_else(|| {
                    panic!("{name}: node_at({pos}) hit the member {span:?} with no containing row")
                });
                assert!(
                    reference.lo <= span.lo && span.hi <= reference.hi,
                    "{name}: the member {span:?} escapes its row {reference:?} at {pos}"
                );
            } else {
                assert_eq!(Some(span), want, "{name}: node_at({pos}) diverged");
            }
        }
    }
}

fn assert_matches_reference_everywhere(src: &str) {
    let (doc, _) = parse(src);
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    let rows = reference_rows(&doc);
    let name = format!("{src:?}");
    let len = src.len() as u32;
    for pos in 0..=len {
        assert_node_at_matches(&index, ast, &rows, pos, &name);
    }
    for pos in [len.wrapping_add(1), u32::MAX / 2, u32::MAX - 1, u32::MAX] {
        assert_node_at_matches(&index, ast, &rows, pos, &name);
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
    let index = TreeIndex::build(ast);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");

    // an operator byte: only the binary (and its enclosing windows)
    // contain it — the deepest match is the BinaryNode itself
    let plus = SRC.find("v + 1").unwrap() as u32 + 2;
    let h = index
        .node_at(plus)
        .expect("the operator sits inside the fn");
    assert!(
        h.is::<BinaryNode>(),
        "deepest at `+` is the binary, got {:?}",
        h.kind
    );

    // an operand byte: the leaf under it is deeper than any wrapper
    let w = SRC.find("w * h").unwrap() as u32;
    let h = index.node_at(w).expect("the operand sits inside area");
    assert!(
        !h.is::<BinaryNode>(),
        "the operand's leaf wins, not the binary"
    );

    // a node's exact END is outside it: the byte after `let x = 2;`
    // belongs to the block, never the let
    let stmt = SRC.find("let x = 2;").unwrap() as u32 + "let x = 2;".len() as u32;
    let h = index
        .node_at(stmt)
        .expect("the block owns the byte after ;");
    assert!(
        h.downcast::<LetStmtNode>().is_none(),
        "the let ends at its own hi — got {:?}",
        h.kind
    );

    // dead space past the last item answers None
    assert_eq!(index.node_at(u32::MAX), None);
}

#[test]
fn node_at_lands_on_error_fences() {
    let (doc, diags) = parse(BROKEN);
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    // one fault, one diagnostic: the generic declaration row owns the
    // region (no duplicate generic row from the recovery transaction)
    assert_eq!(diags.len(), 1, "one row for the one garbage item");
    assert_eq!(diags[0].message, "expected a declaration, found `oops`");
    let pos = BROKEN.find("oops").unwrap() as u32;
    let h = index.node_at(pos).expect("the fence covers the garbage");
    assert!(
        h.is::<ErrorNode>(),
        "the fenced region is an ErrorNode, got {:?}",
        h.kind
    );
    // the fence is a root-level item: its parent IS the module
    assert_eq!(index.parent(h).map(|p| p.is::<ModuleNode>()), Some(true));
}

#[test]
fn ancestors_walk_the_closed_positions() {
    let (doc, _) = parse(SRC);
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    // inside the when arm's body block — the chain crosses BlockNode
    // and WhenArmNode (positions that hold exactly one kind and never
    // an Error)
    let pos = SRC.find("let y = g;").unwrap() as u32;
    let h = index.node_at(pos).expect("the arm body owns the stmt");
    let chain: Vec<AnyHandle> = index.ancestors(h).collect();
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
    let index = TreeIndex::build(ast);
    // the method's parent is its type decl; the method body block's
    // parent is the method; the root has no parent
    let plus = SRC.find("v + 1").unwrap() as u32 + 2;
    let bin = index.node_at(plus).unwrap();
    let method = index
        .ancestors(bin)
        .find(|&a| a.is::<MethodDeclNode>())
        .expect("the binary sits inside hit()");
    let owner = index.parent(method).expect("the method has an owner");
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
    let body_owner = index.parent(body).expect("the block has an owner");
    assert_eq!(body_owner, method, "the closed position names the method");
    // and the struct's parent is the module
    let module = index.parent(owner).expect("the struct has an owner");
    assert!(module.is::<ModuleNode>(), "the struct hangs off the module");
    let root = ast.root().any();
    assert_eq!(index.parent(root), None, "the root has no parent");
}

#[test]
fn span_of_agrees_with_the_typed_span() {
    let (doc, _) = parse(SRC);
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    let root = ast.root();
    let any = root.any();
    assert_eq!(ast.span_of(any), root.span(ast));
    // every ancestor address, checked against its typed span
    let pos = SRC.find("v + 1").unwrap() as u32 + 2;
    for a in index.ancestors(index.node_at(pos).unwrap()) {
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
    let index = TreeIndex::build(ast);
    let json = AstPrinter::json_of(&doc);
    // the method body block — a closed position (Handle<BlockNode>)
    let pos = SRC.find("v + 1").unwrap() as u32;
    let body = index
        .ancestors(index.node_at(pos).unwrap())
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
    let arm = index
        .ancestors(index.node_at(pos).unwrap())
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
    let ty = index.node_at(ty_pos).expect("the annotation covers int32");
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
    let fence = TreeIndex::build(broken_ast)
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
fn the_root_alone_has_no_parent() {
    let (doc, _) = parse(SRC);
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    // the root is the one address `parent` refuses
    let root = ast.root().any();
    assert_eq!(index.parent(root), None, "the root has no parent");
    // every other json_rows-derived address carries its parent row
    let rows = reference_rows(&doc);
    let mut checked = 0;
    for &(s, _) in &rows {
        if s.lo == s.hi {
            continue; // a zero-width row contains no position
        }
        let h = index
            .node_at(s.lo)
            .unwrap_or_else(|| panic!("the row {s:?} has no node at its start"));
        assert_ne!(index.parent(h), None, "{h:?} at {s:?} lost its parent row");
        checked += 1;
    }
    assert!(checked > 0, "the tree has rows");
}

/// The parent row is a fact of every address the tree minted, stated
/// where it can break: a forged address (a plain record — its fields
/// are `pub`) into `TreeIndex::parent` names its missing row in debug,
/// before the release index read. The kind is one this tree laid a row
/// table for (`let` statements are children of blocks); `#9999` is
/// past every row the tree minted.
#[test]
#[should_panic(expected = "every non-root address has its parent row (LetStmt #9999)")]
fn a_forged_address_names_its_missing_parent_row() {
    let (doc, _) = parse(SRC);
    let index = TreeIndex::build(doc.ast());
    let forged = AnyHandle {
        kind: NodeKindId::LetStmt,
        idx: 9999,
    };
    let _ = index.parent(forged);
}

#[test]
fn same_tree_same_bytes() {
    // the canonical-comparable obligation: two cold parses of the
    // same text produce byte-identical JSON, text, node_at answers,
    // and ancestor chains — the edit≡cold tests will diff these bytes
    let (da_doc, da) = parse(SRC);
    let (db_doc, db) = parse(SRC);
    let (a, b) = (da_doc.ast(), db_doc.ast());
    let (ia, ib) = (TreeIndex::build(a), TreeIndex::build(b));
    assert_eq!(da.len(), db.len(), "clean parse, twice");
    assert_eq!(AstPrinter::json_of(&da_doc), AstPrinter::json_of(&db_doc));
    assert_eq!(AstPrinter::text_of(&da_doc), AstPrinter::text_of(&db_doc));

    let pos = SRC.find("let y = g;").unwrap() as u32;
    let ha = ia.node_at(pos).unwrap();
    let hb = ib.node_at(pos).unwrap();
    assert_eq!(ha.kind, hb.kind);
    assert_eq!(ha.idx, hb.idx);
    let chain_a: Vec<AnyHandle> = ia.ancestors(ha).collect();
    let chain_b: Vec<AnyHandle> = ib.ancestors(hb).collect();
    assert_eq!(chain_a, chain_b);
}

#[test]
fn impl_clause_types_hang_off_the_type_head() {
    let src = "struct C implement Foo<Bar> { x: int32; }\nstruct S implement A, B { y: int32; }\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");

    // the interface leaf's parent is the struct
    let foo = src.find("Foo").unwrap() as u32;
    let h = index.node_at(foo).expect("the clause target has a node");
    assert!(h.is::<TyPathNode>(), "got {:?}", h.kind);
    let owner = index.parent(h).expect("the target has an owner");
    assert!(
        owner.is::<StructNode>(),
        "Foo's parent is the struct, got {:?}",
        owner.kind
    );

    // the generic argument's parent is the interface path, then the struct
    let bar = src.find("Bar").unwrap() as u32;
    let arg = index.node_at(bar).expect("the generic arg has a node");
    let path = index.parent(arg).expect("the arg has an owner");
    assert!(
        path.is::<TyPathNode>(),
        "the arg rides Foo, got {:?}",
        path.kind
    );
    let owner = index.parent(path).expect("the path has an owner");
    assert!(owner.is::<StructNode>(), "got {:?}", owner.kind);

    // a struct's clause targets hang off the struct too
    let a = src.find("A,").unwrap() as u32;
    let h = index.node_at(a).expect("the struct's first target");
    let owner = index.parent(h).expect("the target has an owner");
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
    let index = TreeIndex::build(ast);

    // the key byte's deepest node is the key expression, whose parent
    // is the record literal (never the enclosing let or block)
    let data_key = src.find("x: 1").unwrap() as u32;
    let h = index.node_at(data_key).expect("data key node");
    assert!(h.is::<rut_ast::PathNode>(), "got {:?}", h.kind);
    let owner = index.parent(h).expect("the key has a parent");
    assert!(owner.is::<rut_ast::RecordLitNode>(), "got {:?}", owner.kind);

    let map_key = src.find("k: 1").unwrap() as u32;
    let h = index.node_at(map_key).expect("map key node");
    assert!(h.is::<rut_ast::PathNode>(), "got {:?}", h.kind);
    let owner = index.parent(h).expect("the map key has a parent");
    assert!(owner.is::<rut_ast::RecordLitNode>(), "got {:?}", owner.kind);

    let string_key = src.find("\"s\": 2").unwrap() as u32;
    let h = index.node_at(string_key).expect("string key node");
    assert!(h.is::<rut_ast::LitNode>(), "got {:?}", h.kind);
    let owner = index.parent(h).expect("the string key has a parent");
    assert!(owner.is::<rut_ast::RecordLitNode>(), "got {:?}", owner.kind);

    // shorthand: the key/value node is a child of the record too
    let shorthand = src.find("P { x }").unwrap() as u32 + 4;
    let h = index.node_at(shorthand).expect("shorthand node");
    let owner = index.parent(h).expect("the shorthand node has a parent");
    assert!(owner.is::<rut_ast::RecordLitNode>(), "got {:?}", owner.kind);
    assert!(
        index.ancestors(h).any(|a| a.is::<rut_ast::RecordLitNode>()),
        "the key rides its record's ancestor chain"
    );
}

#[test]
fn equal_spans_pick_the_later_stable_row() {
    // the module root and its sole item share the same span; the item
    // is the later row in the stable construction order and must win
    let src = "const x = 1;";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    let item = ast.root().items(ast)[0].any();
    let rows = reference_rows(&doc);
    assert_eq!(
        rows.iter().filter(|&&(s, _)| s == Span::new(0, 12)).count(),
        2,
        "the root and the item share the full span"
    );
    for pos in 0..=src.len() as u32 {
        assert_eq!(
            index.node_at(pos).map(|h| ast.span_of(h)),
            reference_span_at(&rows, pos),
            "equal-span tie at {pos}"
        );
    }
    assert_eq!(index.node_at(0), Some(item), "the item beats the root");
    assert_eq!(
        index.node_at(9),
        Some(item),
        "the item owns the byte before `1`"
    );
    assert_eq!(index.node_at(12), None, "the end is half-open");
    assert_eq!(index.node_at(u32::MAX), None);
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

#[test]
fn node_at_matches_the_reference_linear_scan_on_corpus() {
    let files = common::corpus_files();
    assert!(!files.is_empty(), "the corpus roots must exist");
    const ALL_POSITIONS_WORK: usize = 2_000_000;
    for path in &files {
        let src = std::fs::read_to_string(path).expect("corpus file is readable");
        let (doc, _) = parse(&src);
        let ast = doc.ast();
        let index = TreeIndex::build(ast);
        let rows = reference_rows(&doc);
        let len = src.len() as u32;
        let work = (len as usize + 1).saturating_mul(rows.len());
        let name = path.display().to_string();
        if work <= ALL_POSITIONS_WORK {
            for pos in 0..=len {
                assert_node_at_matches(&index, ast, &rows, pos, &name);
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
                assert_node_at_matches(&index, ast, &rows, pos, &name);
            }
        }
        assert_node_at_matches(&index, ast, &rows, u32::MAX, &name);
    }
}
