//! One expression child-walk parity at the LSP layer — semantic-token
//! and name classifications see every expression shape, including an
//! interpolation's `Path`/`Self_` targets, and no `ExprRef` child is
//! skipped by the classifier/name recursion (Block/Lambda/When/If/Call/
//! Method/Field/Index/Binary/Record/Array/FStr interpolation).

mod common;

use common::*;
use serde_json::Value;

fn toks_of(s: &mut S, uri: &str, src: &str) -> Vec<Tok> {
    let a = s.analyze(uri, src);
    decode_tokens(src, &a)
}

const SRC: &str = r#"
enum Color { Red }
struct Rec { x: int32 }
struct Boxed {
    v: int32;
    public function show(self) -> string {
        let snapshot = self.v;
        return f"{self} {snapshot}";
    }
}
function helper(v: int32) -> int32 { return v; }
function go(flag: boolean, opt: ?int32, xs: [int32], rec: Rec) -> int32 {
    let target = 1;
    let call = helper(target);
    let meth = target.wrapping_add(1);
    let fld = rec.x;
    let idx = xs[0];
    let asrt = opt!;
    let bin = target + 2;
    let lam = function (q: int32) -> int32 { return q + target; };
    let rec2 = Rec { x: target };
    let tup = (target, 2);
    let arr = [target, 3];
    let rep = [target; 2];
    let wh = when (target) { 1 -> 10, else -> 20 };
    let iff = if (flag) { target } else { 0 };
    let cast = target as int64;
    let neg = -target;
    target += 1;
    let tid = __builtin_typeof i32;
    let asy = async { 1 };
    let aw = await asy;
    let fs = f"{target} {rec} {Color::Red} {flag}";
    target
}
"#;

fn tok_offsets(src: &str, uri: &str, hits: &[Value]) -> Vec<u32> {
    let mut out: Vec<u32> = hits
        .iter()
        .filter(|l| l["uri"] == uri)
        .map(|l| span_of(src, l).0 as u32)
        .collect();
    out.sort();
    out.dedup();
    out
}

fn word_offsets(src: &str, word: &str) -> Vec<u32> {
    let mut out = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0;
    while i + word.len() <= bytes.len() {
        if &src[i..i + word.len()] == word {
            let before_ok =
                i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let after = i + word.len();
            let after_ok = after == bytes.len()
                || !(bytes[after].is_ascii_alphanumeric() || bytes[after] == b'_');
            if before_ok && after_ok {
                out.push(i as u32);
            }
        }
        i += 1;
    }
    out
}

#[test]
fn semantic_tokens_see_every_expr_shape_and_interpolation_reference() {
    let mut s = S::boot();
    let uri = "file:///t/exprwalk.rut";
    let toks = toks_of(&mut s, uri, SRC);
    // Call callee / Method / Field / Index / FStr interpolation targets
    assert!(
        types_of(&toks, "helper").contains(&t::FUNCTION),
        "free call callee: {:?}",
        types_of(&toks, "helper")
    );
    assert!(
        types_of(&toks, "wrapping_add").contains(&t::METHOD),
        "method member: {:?}",
        types_of(&toks, "wrapping_add")
    );
    assert!(
        types_of(&toks, "x").contains(&t::PROPERTY),
        "record field label/use: {:?}",
        types_of(&toks, "x")
    );
    assert!(
        types_of(&toks, "xs")
            .iter()
            .any(|&ty| ty == t::PARAMETER || ty == t::VARIABLE),
        "index receiver: {:?}",
        types_of(&toks, "xs")
    );
    // the interpolation's references: a Path variable, a struct variable,
    // an enum-member path, a bool variable, and `self` as keyword
    let target_uses = word_offsets(SRC, "target").len();
    assert_eq!(
        types_of(&toks, "target")
            .iter()
            .filter(|&&ty| ty == t::VARIABLE)
            .count(),
        target_uses,
        "every expression child shape classifies its `target` occurrence: {:?}",
        types_of(&toks, "target")
    );
    assert!(
        types_of(&toks, "rec").contains(&t::PARAMETER),
        "interpolation Path parameter: {:?}",
        types_of(&toks, "rec")
    );
    assert!(
        types_of(&toks, "Color").contains(&t::TYPE),
        "interpolation path type segment: {:?}",
        types_of(&toks, "Color")
    );
    assert!(
        types_of(&toks, "Red").contains(&t::ENUM_MEMBER),
        "interpolation enum member: {:?}",
        types_of(&toks, "Red")
    );
    assert!(
        types_of(&toks, "self").contains(&t::KEYWORD),
        "interpolation self keyword: {:?}",
        types_of(&toks, "self")
    );
    assert_eq!(
        types_of(&toks, "snapshot")
            .iter()
            .filter(|&&ty| ty == t::VARIABLE)
            .count(),
        2,
        "declaration + interpolation Path local: {:?}",
        types_of(&toks, "snapshot")
    );
}

#[test]
fn expr_children_visitor_pins_child_order_on_nested_nodes() {
    use rut_ast::{expr_children, Ast, Doc, ExprRef, Interner, ItemRef, StmtRef};
    let src = r#"
function g(a: int32, b: int32) -> int32 { a }
function f(a: int32, b: int32) -> int32 {
    let call = g(a, b, a);
    let meth = call.m(a).n(b);
    let bin = a + b;
    let tup = (a, b, a);
    let iff = if (a) { b } else if (b) { a } else { b };
    let fs = f"{a}{b}";
    iff
}
"#;
    let doc = rut_ast::parser::parse_with_recover(src.to_string(), &mut Interner::new());
    assert!(doc.ast().is_clean(), "order fixture parses clean");
    let ast = doc.ast();
    let Some(ItemRef::Fn(fh)) = ast.root().items(ast).last() else {
        panic!("last item is the fn");
    };
    let body = fh.get(ast).body.expect("fn body");
    let mut inits = Vec::new();
    for s in &body.get(ast).stmts {
        if let StmtRef::Let(lh) = s {
            inits.push(lh.get(ast).init);
        }
    }
    fn label(doc: &Doc, ast: &Ast, e: ExprRef) -> String {
        match e {
            ExprRef::Path(h) => doc.text(h.get(ast).segs[0].name.span).to_string(),
            ExprRef::Block(h) => match h.get(ast).tail {
                Some(t) => format!("blk({})", label(doc, ast, t)),
                None => "blk(nil)".into(),
            },
            ExprRef::Self_(_) => "self".into(),
            _ => "other".into(),
        }
    }
    let labels = |e: ExprRef| {
        let mut out = Vec::new();
        expr_children(ast, e, &mut |c| out.push(label(&doc, ast, c)));
        out
    };
    assert_eq!(labels(inits[0]), ["g", "a", "b", "a"]);
    // `(call.m(a)).n(b)`: the outer method's children are its receiver
    // then its args; the inner receiver's own children are call then a
    assert_eq!(labels(inits[1]), ["other", "b"]);
    let ExprRef::Method(outer) = inits[1] else {
        panic!("method init");
    };
    assert_eq!(labels(outer.get(ast).recv), ["call", "a"]);
    assert_eq!(labels(inits[2]), ["a", "b"]);
    assert_eq!(labels(inits[3]), ["a", "b", "a"]);
    assert_eq!(labels(inits[4]), ["a", "blk(b)", "b", "blk(a)", "blk(b)"]);
    assert_eq!(labels(inits[5]), ["a", "b"]);
}

#[test]
fn record_key_uses_are_walked_and_resolve_through_the_key_node() {
    let mut s = S::boot();
    let src = "\
struct Point { public x: int32; }
function f(k: string) -> nil {
    let p = Point { x: 1 };
    let t = map::<string, int32> { k: 2 };
    let u = k;
}
";
    let uri = "file:///t/reckeys.rut";
    let toks = toks_of(&mut s, uri, src);
    let mut prev_hi = 0usize;
    for t in &toks {
        assert!(t.lo >= prev_hi, "overlapping token: {t:?}");
        prev_hi = t.hi;
    }
    assert_eq!(
        types_of(&toks, "x"),
        vec![t::PROPERTY, t::PROPERTY],
        "field decl + data label: {:?}",
        types_of(&toks, "x")
    );
    // the map bare key and the ordinary use both read as the parameter
    assert_eq!(
        types_of(&toks, "k"),
        vec![t::PARAMETER, t::VARIABLE, t::VARIABLE]
    );
    // the map key resolves to the binding, not a field
    let hits = s.def_in(uri, src, "{ k: 2 }", 1, 2);
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(span_of(src, &hits[0]).0, src.find("k: string").unwrap());
}

#[test]
fn references_and_rename_walk_every_expr_child_and_interpolation() {
    let mut s = S::boot();
    let uri = "file:///t/exprwalk.rut";
    let hits = s.refs_in(uri, SRC, "let target", 1, 4, false);
    let got = tok_offsets(SRC, uri, &hits);
    let mut want = word_offsets(SRC, "target");
    // without include_declaration, the binding's own declaration is not
    // in the use list
    let decl = SRC.find("let target").unwrap() as u32 + 4;
    want.retain(|&o| o != decl);
    assert_eq!(
        got, want,
        "every expression child use of `target` is found (Block/Call/Method/Binary/Lambda/Record/Tuple/Array/When/If/Cast/FStr)"
    );
    assert!(
        got.contains(&(SRC.find("f\"{target}").unwrap() as u32 + 3)),
        "the interpolation target reference is in the set: {got:?}"
    );
    let with_decl = tok_offsets(SRC, uri, &s.refs_in(uri, SRC, "let target", 1, 4, true));
    assert!(
        with_decl.contains(&decl),
        "includeDeclaration appends the binding decl: {with_decl:?}"
    );

    let a = s.rename_in(uri, SRC, "let target", 1, 4, "renamed");
    assert!(a["reject"].is_null(), "the rename is accepted: {a:?}");
    let edits = a["edits"].as_array().expect("edit rows");
    let edited = tok_offsets(SRC, uri, edits);
    for off in want {
        assert!(
            edited.contains(&off),
            "rename edits the use at byte {off}: {edited:?}"
        );
    }
    assert!(
        edited.contains(&(SRC.find("f\"{target}").unwrap() as u32 + 3)),
        "rename edits the interpolation reference: {edited:?}"
    );
}
