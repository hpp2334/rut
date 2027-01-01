//! The ONE record literal — data and map entries share one grammar.
//! The parser records the written key expression, the optional bare-name
//! field, the `:` flag, and the value; the AST printer exposes all four.

mod common;

use common::{last_fn_body, let_init, parse};

use rut_ast::{Ast, AstPrinter, Doc, ExprRef, ItemRef, StmtRef, TyRef};

fn init(src: &str) -> (Doc, ExprRef) {
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let e = let_init(ast, last_fn_body(ast));
    (doc, e)
}

fn struct_fields(ast: &Ast, e: ExprRef) -> &[rut_ast::FieldInit] {
    let ExprRef::Record(h) = e else {
        panic!("expected a record literal, found {e:?}");
    };
    &h.get(ast).fields
}

fn head_generics(doc: &rut_ast::Doc, e: ExprRef) -> Vec<String> {
    let ast = doc.ast();
    let ExprRef::Record(h) = e else {
        panic!("expected a record literal, found {e:?}");
    };
    let TyRef::Path(t) = h.get(ast).ty else {
        panic!("expected a path head");
    };
    t.get(ast).segs[0]
        .generics
        .iter()
        .map(|&g| {
            let TyRef::Path(p) = g else {
                panic!("expected a path type argument");
            };
            doc.text(p.get(ast).segs[0].name.span).to_string()
        })
        .collect()
}

#[test]
fn empty_map_literal_parses_as_the_record_literal() {
    let (doc, e) = init("function f() { let t = map::<K, V>{}; }");
    let ast = doc.ast();
    assert_eq!(head_generics(&doc, e), ["K", "V"]);
    assert!(struct_fields(ast, e).is_empty());
}

#[test]
fn map_entries_carry_expression_keys_and_colons() {
    let (doc, e) = init(r#"function f() { let t = map::<string, int32>{ "a": 1, "b": 2, }; }"#);
    let ast = doc.ast();
    let fs = struct_fields(ast, e);
    assert_eq!(fs.len(), 2, "the trailing comma adds no entry");
    for (fi, key) in fs.iter().zip(["a", "b"]) {
        assert!(fi.colon, "a map entry spells `key: value`");
        assert!(fi.field.is_none(), "a string key is no field name");
        let ExprRef::Lit(lh) = fi.key else {
            panic!("expected a string key, found {:?}", fi.key);
        };
        let rut_ast::Lit::Str(s) = &lh.get(ast).lit else {
            panic!("expected a string key");
        };
        assert_eq!(s, key);
        assert!(matches!(fi.value, ExprRef::Lit(_)));
    }
}

#[test]
fn alias_head_enters_the_same_literal() {
    let (doc, e) = init(r#"function f() { let t = Ages{ "a": 1 }; }"#);
    let ast = doc.ast();
    let ExprRef::Record(h) = e else {
        panic!("expected a record literal");
    };
    let TyRef::Path(t) = h.get(ast).ty else {
        panic!("expected a path head");
    };
    assert_eq!(doc.text(t.get(ast).segs[0].name.span), "Ages");
    assert_eq!(struct_fields(ast, e).len(), 1);
}

#[test]
fn path_head_records_carry_every_segment_and_generic() {
    let (doc, e) = init("function f() { let r = dep::Rec { x: 1 }; }");
    let ast = doc.ast();
    let ExprRef::Record(h) = e else {
        panic!("expected a path-head record literal");
    };
    let TyRef::Path(t) = h.get(ast).ty else {
        panic!("expected a path head");
    };
    let names: Vec<String> = t
        .get(ast)
        .segs
        .iter()
        .map(|s| doc.text(s.name.span).to_string())
        .collect();
    assert_eq!(names, ["dep", "Rec"]);
    assert_eq!(struct_fields(ast, e).len(), 1);

    let (doc, e) = init("function f() { let r = a::Box::<int32> { v: 1 }; }");
    let ast = doc.ast();
    let ExprRef::Record(h) = e else {
        panic!("expected a generic path-head record literal");
    };
    let TyRef::Path(t) = h.get(ast).ty else {
        panic!("expected a path head");
    };
    let names: Vec<String> = t
        .get(ast)
        .segs
        .iter()
        .map(|s| doc.text(s.name.span).to_string())
        .collect();
    assert_eq!(names, ["a", "Box"]);
    let segs = &t.get(ast).segs;
    assert!(segs[0].generics.is_empty());
    assert_eq!(segs[1].generics.len(), 1);
    let TyRef::Path(g) = segs[1].generics[0] else {
        panic!("expected a path type argument");
    };
    assert_eq!(doc.text(g.get(ast).segs[0].name.span), "int32");
    assert_eq!(struct_fields(ast, e).len(), 1);
}

#[test]
fn nested_literal_is_a_record_value() {
    let (doc, e) = init(r#"function f() { let t = Outer{ "a": Inner{ "b": 1 } }; }"#);
    let ast = doc.ast();
    let fs = struct_fields(ast, e);
    assert!(matches!(fs[0].value, ExprRef::Record(_)));
}

#[test]
fn data_shorthand_spells_no_colon_and_keeps_the_field() {
    let (doc, e) = init(
        "struct P { x: int32; }\n\
         function f(x: int32) -> P { let p = P { x }; p }",
    );
    let ast = doc.ast();
    let fs = struct_fields(ast, e);
    assert_eq!(fs.len(), 1);
    assert!(!fs[0].colon, "the shorthand spells no colon");
    assert_eq!(doc.text(fs[0].field.expect("a bare field name").span), "x");
    assert!(matches!(fs[0].key, ExprRef::Path(_)));
    assert!(matches!(fs[0].value, ExprRef::Path(_)));
}

#[test]
fn printer_exposes_key_field_colon_and_value() {
    let (doc, _) = init(
        "struct P { x: int32; }\n\
         function f(x: int32) -> P { let p = P { x, y: 1 }; p }",
    );
    let json = AstPrinter::json_of(&doc);
    let _: serde_json::Value =
        serde_json::from_str(&json).expect("the printed AST is a JSON document");
    assert!(json.contains("\"kind\":\"Struct\""), "{json}");
    assert!(json.contains("\"field\":\"x\""), "{json}");
    assert!(json.contains("\"colon\":false"), "{json}");
    assert!(json.contains("\"colon\":true"), "{json}");
    assert!(json.contains("\"key\":"), "{json}");
    let text = AstPrinter::text_of(&doc);
    assert!(text.contains("- x:"), "{text}");
}

#[test]
fn for_of_destructures_like_a_let() {
    let (doc, diags) = parse("function f(m: int32) { for (const (k, v) of m) { let _x = k; } }");
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let body = last_fn_body(ast);
    let StmtRef::ForOf(h) = body.get(ast).stmts[0] else {
        panic!("expected a for-of, got {:?}", body.get(ast).stmts[0]);
    };
    let d = h.get(ast);
    assert_eq!(doc.text(d.var.span), "k", "the first name is `var`");
    let names: Vec<&str> = d
        .destructure
        .as_ref()
        .expect("the pattern is recorded")
        .iter()
        .map(|n| doc.text(n.span))
        .collect();
    assert_eq!(names, ["k", "v"], "the full list, first name included");
    assert!(d.is_const);
}

#[test]
fn plain_for_of_keeps_an_absent_pattern() {
    let (doc, diags) = parse("function f(m: int32) { for (const p of m) { let _x = p; } }");
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let body = last_fn_body(ast);
    let StmtRef::ForOf(h) = body.get(ast).stmts[0] else {
        panic!("expected a for-of");
    };
    let d = h.get(ast);
    assert_eq!(doc.text(d.var.span), "p");
    assert!(d.destructure.is_none());
}

#[test]
fn binding_pass_registers_every_destructured_loop_name() {
    let (doc, diags) = parse("function f(m: int32) { for (const (k, v) of m) { let _x = k; } }");
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let names: Vec<&str> = doc
        .bindings()
        .iter()
        .filter(|b| matches!(b.kind, rut_ast::BindKind::IterVar))
        .map(|b| doc.text(b.name.span))
        .collect();
    assert_eq!(names, ["k", "v"], "both destructured names are bound");
}

#[test]
fn an_unterminated_record_literal_still_returns() {
    // the recovery loop must make progress at EOF: an interpolation
    // followed by an open record-literal token and never closed used to
    // spin the struct frame forever
    let (doc, diags) = parse("function f() { let x = f\"CHECKSUM {sint {\n}");
    assert!(!diags.is_empty(), "the incomplete text reports its gap");
    assert!(!doc.is_empty());
    let (doc2, diags2) = parse("function f() { let x = Point {\n");
    assert!(!diags2.is_empty(), "the open literal reports its brace");
    assert!(!doc2.is_empty());
}

#[test]
fn record_key_nodes_hang_off_their_literal_and_answer_node_at() {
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
    let body = last_fn_body(ast);
    let stmts = &body.get(ast).stmts;

    let records: Vec<ExprRef> = stmts
        .iter()
        .map(|s| match s {
            StmtRef::Let(lh) => lh.get(ast).init,
            other => panic!("expected a let, got {other:?}"),
        })
        .collect();
    assert_eq!(records.len(), 3);

    // data literal key and map literals' keys are all real child nodes
    for (i, e) in records.iter().enumerate() {
        let ExprRef::Record(rh) = *e else {
            panic!("expected a record literal at {i}, found {e:?}");
        };
        let rec = rh.any();
        let fields = &rh.get(ast).fields;
        for fi in fields {
            if fi.key.any() == fi.value.any() {
                assert!(!fi.colon, "only a shorthand shares the node");
                assert_eq!(ast.parent(fi.key.any()), Some(rec));
                assert_eq!(
                    ast.node_at(fi.key.span(ast).lo),
                    Some(fi.key.any()),
                    "the shorthand node is indexed once"
                );
            } else {
                for child in [fi.key, fi.value] {
                    assert_eq!(
                        ast.parent(child.any()),
                        Some(rec),
                        "record entry child has the literal as parent"
                    );
                    assert_eq!(
                        ast.node_at(child.span(ast).lo),
                        Some(child.any()),
                        "record entry child is reachable through node_at"
                    );
                    assert!(
                        ast.ancestors(child.any()).any(|a| a == rec),
                        "record entry child has the literal in its ancestor chain"
                    );
                }
            }
        }
    }

    // the map's bare-path key preserves its bare-label hint too
    let ExprRef::Record(mh) = records[1] else {
        unreachable!()
    };
    let fields = &mh.get(ast).fields;
    assert_eq!(doc.text(fields[0].key.span(ast)), "k");
    assert_eq!(fields[0].key.any(), {
        let ExprRef::Path(ph) = fields[0].key else {
            panic!("a bare key is a path");
        };
        ph.any()
    });
    assert!(fields[0].field.is_some(), "the bare-label hint stays");
}

#[test]
fn primitive_map_declaration_is_an_item() {
    let (doc, diags) = parse("intrinsic primitive map<K, V> { function length(self) -> int32; }");
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Primitive(h) = ast.root().items(ast)[0] else {
        panic!("expected a primitive item");
    };
    assert_eq!(h.get(ast).generics.len(), 2);
}
