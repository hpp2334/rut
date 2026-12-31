//! The `Self` production law — `Self` is a type spelling (and the head of
//! the `Self { .. }` record literal) only. Any value-position `Self`
//! (`Self`, `Self::new()`, `Self` in interpolation reference position) is
//! one parser diagnostic at the `Self` token, with the following
//! statement parsing clean. The receiver `self` is the only `SelfNode`.

mod common;

use common::{first_fn_body, parse};

use rut_ast::{ExprRef, ItemRef, ParamRef, StmtRef, TyRef};

const SELF_TYPE_ONLY: &str = "`Self` is a type name, not a value — spell the struct's own name (`C::new(..)`, not `Self::new(..)`) or use `self`";

fn assert_following_let(doc: &rut_ast::Doc) {
    let ast = doc.ast();
    let body = first_fn_body(ast);
    assert!(
        body.get(ast).stmts.iter().any(|s| match s {
            StmtRef::Let(h) => doc.text(h.get(ast).name.span) == "after",
            _ => false,
        }),
        "the following statement parses clean: {:?}",
        body.get(ast).stmts
    );
}

#[test]
fn value_position_self_is_one_located_diagnostic() {
    for expr in ["Self", "Self::new()"] {
        let src = format!("function f() -> nil {{\n    let x = {expr};\n    let after = 1;\n}}");
        let (doc, diags) = parse(&src);
        assert_eq!(diags.len(), 1, "{expr}: one diagnostic: {diags:?}");
        assert_eq!(diags[0].message, SELF_TYPE_ONLY, "{expr}: {diags:?}");
        let at = src.find("Self").unwrap() as u32;
        assert_eq!(
            (diags[0].span.lo, diags[0].span.hi),
            (at, at + 4),
            "{expr}: anchored at the `Self` token"
        );
        assert_following_let(&doc);
        // no value-position SelfNode is allocated for the rejected spelling
        let ast = doc.ast();
        let body = first_fn_body(ast);
        for stmt in &body.get(ast).stmts {
            if let StmtRef::Let(h) = stmt {
                if doc.text(h.get(ast).name.span) == "x" {
                    assert!(
                        matches!(h.get(ast).init, ExprRef::Error(_)),
                        "{expr}: the failed initializer is fenced as Error: {:?}",
                        h.get(ast).init
                    );
                }
            }
        }
    }
}

#[test]
fn self_record_literal_is_the_self_ty_head() {
    let src =
        "struct C { r: int32; function m(self) -> Self { let x = Self { r: 1 }; return x; } }\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "record literal parses clean: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(sh) = ast.root().items(ast)[0] else {
        panic!("struct expected");
    };
    let rut_ast::MethodRef::Method(mh) = sh.get(ast).methods[0] else {
        panic!("method expected");
    };
    let body = mh.get(ast).body.expect("method body");
    let StmtRef::Let(lh) = body.get(ast).stmts[0] else {
        panic!("let expected");
    };
    let ExprRef::Record(rh) = lh.get(ast).init else {
        panic!("record literal expected: {:?}", lh.get(ast).init);
    };
    let TyRef::Self_(ty) = rh.get(ast).ty else {
        panic!("SelfTyNode head expected: {:?}", rh.get(ast).ty);
    };
    assert_eq!(doc.text(ty.get(ast).span), "Self");
}

#[test]
fn self_in_type_positions_is_self_ty() {
    let src = "struct C { r: int32; function m(self) -> Self { return self; } }\n\
               function a(p: ?Self) -> nil { }\n\
               function b(p: [Self]) -> nil { }\n";
    let (doc, diags) = parse(src);
    assert!(
        diags.is_empty(),
        "Self in type positions parses clean: {diags:?}"
    );
    let ast = doc.ast();
    let items = ast.root().items(ast);
    // `-> Self`
    let ItemRef::Struct(sh) = items[0] else {
        panic!("struct expected");
    };
    let rut_ast::MethodRef::Method(mh) = sh.get(ast).methods[0] else {
        panic!("method expected");
    };
    let ret = mh.get(ast).ret.expect("return type");
    let TyRef::Self_(h) = ret else {
        panic!("`-> Self` must be TyRef::Self_, got {ret:?}");
    };
    assert_eq!(doc.text(h.get(ast).span), "Self");
    // `?Self`
    let ItemRef::Fn(fa) = items[1] else {
        panic!("fn expected");
    };
    let ParamRef::Param(pa) = fa.get(ast).params[0] else {
        panic!("param expected");
    };
    let TyRef::Opt(opt) = pa.get(ast).ty.expect("param type") else {
        panic!("Opt expected");
    };
    assert!(
        matches!(opt.get(ast).inner, TyRef::Self_(_)),
        "`?Self` inner is SelfTy"
    );
    // `[Self]`
    let ItemRef::Fn(fb) = items[2] else {
        panic!("fn expected");
    };
    let ParamRef::Param(pb) = fb.get(ast).params[0] else {
        panic!("param expected");
    };
    let TyRef::Array(arr) = pb.get(ast).ty.expect("param type") else {
        panic!("Array expected");
    };
    assert!(
        matches!(arr.get(ast).elem, TyRef::Self_(_)),
        "`[Self]` element is SelfTy"
    );
}

#[test]
fn self_node_is_the_receiver_spelling_only() {
    let src = "struct C { r: int32; function m(self) -> int32 { let x = self.r; return x; } }\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(sh) = ast.root().items(ast)[0] else {
        panic!("struct expected");
    };
    let rut_ast::MethodRef::Method(mh) = sh.get(ast).methods[0] else {
        panic!("method expected");
    };
    let body = mh.get(ast).body.expect("method body");
    let let_init = common::let_init(ast, body);
    let ExprRef::Field(fh) = let_init else {
        panic!("field access expected: {let_init:?}");
    };
    let ExprRef::Self_(s) = fh.get(ast).recv else {
        panic!("receiver expected: {:?}", fh.get(ast).recv);
    };
    assert_eq!(doc.text(s.get(ast).span), "self");
}
