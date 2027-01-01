//! The binding pass's scope and coverage laws: every body and
//! initializer is walked, a binding is visible only after its
//! initializer, a parameter's declaration resolves to itself, and
//! nested lambdas are read completely (no depth truncation).

mod common;

use common::parse;

use rut_ast::{resolve_binding, BindKind, Binding, Doc};

fn bindings_named<'a>(doc: &'a Doc, bindings: &'a [Binding], name: &str) -> Vec<&'a Binding> {
    bindings
        .iter()
        .filter(|b| doc.text(b.name.span) == name)
        .collect()
}

fn binding_at(bindings: &[Binding], pos: u32, ident: rut_ast::IdentId) -> Option<&Binding> {
    resolve_binding(bindings, pos, ident)
}

#[test]
fn const_and_field_initializer_lambdas_bind_params_and_locals() {
    let src = "\
const f = function (p: int32) -> int32 { let q = p; return q; };

struct S {
    public g: function(int32) -> int32 = function (a: int32) -> int32 {
        let b = a;
        return b;
    };
}
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let bs = doc.bindings();
    let p = bindings_named(&doc, bs, "p");
    let q = bindings_named(&doc, bs, "q");
    let a = bindings_named(&doc, bs, "a");
    let b = bindings_named(&doc, bs, "b");
    assert_eq!(p.len(), 1, "const lambda param: {bs:?}");
    assert_eq!(q.len(), 1, "const lambda local: {bs:?}");
    assert_eq!(a.len(), 1, "field lambda param: {bs:?}");
    assert_eq!(b.len(), 1, "field lambda local: {bs:?}");
    assert_eq!(p[0].kind, BindKind::Param);
    assert_eq!(q[0].kind, BindKind::Let);
    assert_eq!(a[0].kind, BindKind::Param);
    assert_eq!(b[0].kind, BindKind::Let);

    // each initializer lambda's body resolves its own names
    let q_use = src.find("return q").unwrap() as u32 + 7;
    let hit = binding_at(bs, q_use, q[0].name.ident).expect("q resolves in its lambda body");
    assert_eq!(hit.name.span, q[0].name.span);
    let b_use = src.find("return b").unwrap() as u32 + 7;
    let hit = binding_at(bs, b_use, b[0].name.ident).expect("b resolves in its lambda body");
    assert_eq!(hit.name.span, b[0].name.span);
}

#[test]
fn a_let_initializer_cannot_resolve_to_the_binding_it_defines() {
    let src = "\
function go() -> int32 {
    let x = 1;
    if (true) {
        let x = x + 1;
        return x;
    }
    return x;
}
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let bs = doc.bindings();
    let xs = bindings_named(&doc, bs, "x");
    assert_eq!(xs.len(), 2, "outer and inner x: {xs:?}");
    let outer = xs[0];
    let inner = xs[1];
    assert!(outer.name.span.lo < inner.name.span.lo);

    // the initializer's RHS `x` is before the inner binding's scope
    let rhs = src.find("x + 1").unwrap() as u32;
    let hit = binding_at(bs, rhs, inner.name.ident).expect("RHS finds the outer x");
    assert_eq!(hit.name.span, outer.name.span, "RHS resolves outer");

    // after the initializer the inner binding shadows the outer one
    let inner_use = src.find("return x;\n    }").unwrap() as u32 + 7;
    let hit = binding_at(bs, inner_use, inner.name.ident).expect("inner use resolves");
    assert_eq!(hit.name.span, inner.name.span, "body resolves inner");

    // and the outer binding resumes after the block
    let outer_use = src.rfind("return x").unwrap() as u32 + 7;
    let hit = binding_at(bs, outer_use, inner.name.ident).expect("outer use resolves");
    assert_eq!(hit.name.span, outer.name.span, "after block resolves outer");
}

#[test]
fn destructured_let_names_are_visible_only_after_the_initializer() {
    let src = "\
function go() -> int32 {
    let (a, b) = (1, 2);
    let (a, b) = (a, b);
    return a + b;
}
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let bs = doc.bindings();
    let a_rows = bindings_named(&doc, bs, "a");
    let b_rows = bindings_named(&doc, bs, "b");
    assert_eq!(a_rows.len(), 2, "{bs:?}");
    assert_eq!(b_rows.len(), 2, "{bs:?}");
    let outer_a = a_rows[0];
    let inner_a = a_rows[1];
    let outer_b = b_rows[0];
    let inner_b = b_rows[1];

    let rhs_a = src.rfind("(a, b)").unwrap() as u32 + 1;
    let rhs_b = rhs_a + 3;
    let hit = binding_at(bs, rhs_a, inner_a.name.ident).expect("RHS a finds outer");
    assert_eq!(hit.name.span, outer_a.name.span);
    let hit = binding_at(bs, rhs_b, inner_b.name.ident).expect("RHS b finds outer");
    assert_eq!(hit.name.span, outer_b.name.span);

    let ret_a = src.rfind("return a").unwrap() as u32 + 7;
    let hit = binding_at(bs, ret_a, inner_a.name.ident).expect("return a finds inner");
    assert_eq!(hit.name.span, inner_a.name.span);
}

#[test]
fn a_for_c_counter_is_invisible_in_its_own_initializer() {
    let src = "\
function go() -> int32 {
    let i = 10;
    for (let i = i - 1; i > 0; i -= 1) {
        let y = i;
    }
    return i;
}
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let bs = doc.bindings();
    let is = bindings_named(&doc, bs, "i");
    assert_eq!(is.len(), 2, "outer let + loop counter: {is:?}");
    let outer = is[0];
    let counter = is[1];
    assert_eq!(counter.kind, BindKind::IterVar);
    assert_eq!(outer.kind, BindKind::Let);

    // RHS of the initializer resolves the outer binding
    let rhs = src.find("i - 1").unwrap() as u32;
    let hit = binding_at(bs, rhs, counter.name.ident).expect("init RHS finds outer");
    assert_eq!(hit.name.span, outer.name.span);

    // cond / update / body resolve the counter
    let cond = src.find("i > 0").unwrap() as u32;
    let hit = binding_at(bs, cond, counter.name.ident).expect("cond finds counter");
    assert_eq!(hit.name.span, counter.name.span);
    let update = src.find("i -= 1").unwrap() as u32;
    let hit = binding_at(bs, update, counter.name.ident).expect("update finds counter");
    assert_eq!(hit.name.span, counter.name.span);
    let body = src.find("y = i").unwrap() as u32 + 4;
    let hit = binding_at(bs, body, counter.name.ident).expect("body finds counter");
    assert_eq!(hit.name.span, counter.name.span);

    // after the loop the outer binding returns
    let ret = src.rfind("return i").unwrap() as u32 + 7;
    let hit = binding_at(bs, ret, counter.name.ident).expect("after loop finds outer");
    assert_eq!(hit.name.span, outer.name.span);
}

#[test]
fn a_parameter_declaration_resolves_to_the_parameter() {
    let src = "function go(p: int32) -> int32 {\n    let q = p;\n    q\n}\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let bs = doc.bindings();
    let p = bindings_named(&doc, bs, "p");
    assert_eq!(p.len(), 1, "{bs:?}");
    let param = p[0];
    let at_decl = binding_at(bs, param.name.span.lo, param.name.ident)
        .expect("the parameter declaration resolves");
    assert_eq!(at_decl.name.span, param.name.span);
    let at_use = src.find("= p").unwrap() as u32 + 2;
    let hit = binding_at(bs, at_use, param.name.ident).expect("use resolves");
    assert_eq!(hit.name.span, param.name.span);
}

#[test]
fn nested_lambdas_are_read_completely() {
    for n in [16usize, 20] {
        let mut body = format!("p{}", n - 1);
        for i in (0..n).rev() {
            body = if i + 1 == n {
                format!("function (p{i}: int32) -> int32 {{\n    let l{i} = p{i};\n    {body}\n}}")
            } else {
                format!(
                    "function (p{i}: int32) -> int32 {{\n    let l{i} = p{i};\n    let next{i} = {body};\n    l{i}\n}}"
                )
            };
        }
        let src = format!("const f = {body};\n");
        let (doc, diags) = parse(&src);
        assert!(
            diags.is_empty(),
            "{n} nested lambdas parse clean: {diags:?}"
        );
        let bs = doc.bindings();
        assert_eq!(
            bs.len(),
            3 * n - 1,
            "{n} nested lambdas bind every param/local"
        );
        for i in 0..n {
            let ps = bindings_named(&doc, bs, &format!("p{i}"));
            let ls = bindings_named(&doc, bs, &format!("l{i}"));
            assert_eq!(ps.len(), 1, "{n}: p{i} bound");
            assert_eq!(ls.len(), 1, "{n}: l{i} bound");
            assert_eq!(ps[0].kind, BindKind::Param);
            assert_eq!(ls[0].kind, BindKind::Let);
        }
    }
}
