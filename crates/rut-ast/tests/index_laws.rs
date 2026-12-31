//! The index ≡ cold law — after every edit the derived cursor geometry
//! (deepest node, parent, ancestor chain) agrees with a cold parse at
//! every byte, observed through the public `Doc`/`Ast` doors.

use rut_ast::lexer::source::Edit;
use rut_ast::{AnyHandle, Ast, Doc, Interner};

/// a node's canonical identity — span + kind: slot indexes differ
/// between an edited tree and a cold rebuild, the shape may not
type NodeId = ((u32, u32), &'static str);

fn node_id(ast: &Ast, h: AnyHandle) -> NodeId {
    let s = ast.span_of(h);
    ((s.lo, s.hi), h.kind_name())
}

/// the ancestor chain of `h`, self first, as canonical identities
fn chain(ast: &Ast, h: AnyHandle) -> Vec<NodeId> {
    ast.ancestors(h).map(|a| node_id(ast, a)).collect()
}

/// the edit ≡ cold law as observed through the public geometry: after
/// every edit the text and the cursor answers — deepest node, parent,
/// and ancestor chain — agree with a cold parse at every byte.
fn assert_index_edit_cold(src0: &str, edits: &[&str]) {
    let mut doc = Doc::parse(src0.to_string(), &mut Interner::new());
    let mut old = src0.to_string();
    for (i, text) in edits.iter().enumerate() {
        doc.edit(Edit::between(&old, text), &mut Interner::new());
        old = (*text).to_string();
        let cold = Doc::parse(text.to_string(), &mut Interner::new());
        assert_eq!(doc.len(), cold.len(), "step {i}: text length differs");
        assert_eq!(
            doc.text(doc.span()),
            cold.text(cold.span()),
            "step {i}: document text differs"
        );
        let (a, c) = (doc.ast(), cold.ast());
        assert_eq!(
            node_id(a, a.root().any()),
            node_id(c, c.root().any()),
            "step {i}: root span differs"
        );
        for pos in 0..=doc.len() {
            let eh = a.node_at(pos);
            let ch = c.node_at(pos);
            assert_eq!(
                eh.map(|h| (h.kind_name(), a.span_of(h))),
                ch.map(|h| (h.kind_name(), c.span_of(h))),
                "step {i}: node_at({pos}) differs"
            );
            assert_eq!(
                eh.map(|h| a.parent(h).map(|p| (p.kind_name(), a.span_of(p)))),
                ch.map(|h| c.parent(h).map(|p| (p.kind_name(), c.span_of(p)))),
                "step {i}: parent of node_at({pos}) differs"
            );
            assert_eq!(
                eh.map(|h| chain(a, h)),
                ch.map(|h| chain(c, h)),
                "step {i}: ancestors of node_at({pos}) differ"
            );
        }
    }
}

#[test]
fn edited_index_equals_the_cold_rebuild_on_split_merge_delete() {
    // split: an item appended mid-file (two items where one was)
    assert_index_edit_cold(
        "let a = 1;\nlet b = 2;\nlet c = 3;\n",
        &["let a = 1;\nlet b = 2;\nlet d = 4;\nlet c = 3;\n"],
    );
    // merge + delete: two items collapse into one, then vanish
    assert_index_edit_cold(
        "let a = 1;\nlet b = 2;\nlet c = 3;\n",
        &["let a = 1;\nlet b = 2; let c = 3;\n", "let a = 1;\n"],
    );
    // the empty document, and back
    assert_index_edit_cold("let a = 1;\n", &["\n", "let x = 0;\n"]);
}

#[test]
fn edited_index_equals_the_cold_rebuild_through_fences_and_docs() {
    // a broken item (the fence is a real node in the index) beside
    // good ones, a doc comment that must RE-ATTACH after the edit,
    // and deep nesting after the boundary
    let src0 = "let ok = 1;\noops here\n\n/// adds\nfunction inc(x: int64) -> int64 { x + 1 }\n";
    let step1 =
        "let ok = 1;\nlet more = true;\n\n/// adds\nfunction inc(x: int64) -> int64 { x + 1 }\n";
    // the doc chain re-grafted onto a CHANGED head
    let step2 =
        "let ok = 1;\nlet more = true;\n\n/// doubles\nfunction inc(x: int64) -> int64 { x * 2 }\n";
    assert_index_edit_cold(src0, &[step1, step2]);
}

#[test]
fn edited_index_equals_the_cold_rebuild_on_literal_and_eof_edits() {
    // the window re-anchors inside a raw string; whitespace-only
    // growth at EOF rides the module-span corner
    let src0 = "let s = r#\"\nline one\nline two\n\"#;\nlet n = 2;\n";
    let step1 = "let s = r#\"\nline one\nline TWO\n\"#;\nlet n = 2;\n";
    let step2 = "let s = r#\"\nline one\nline TWO\n\"#;\nlet n = 2;   \n";
    assert_index_edit_cold(src0, &[step1, step2]);
}
