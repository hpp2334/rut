//! The `Self` production law — `Self` is a type spelling (and the head of
//! the `Self { .. }` record literal) only. Everywhere else it is a
//! reserved non-name: value-position `Self` (`Self`, `Self::new()`,
//! `let Self`, `Self` in interpolation reference position) is rejected
//! through the ordinary name-gate/path/interpolation diagnostics, with
//! the following statement parsing clean. The receiver `self` is the only
//! `SelfNode`.

mod common;

use common::{first_fn_body, parse};

use rut_ast::{ExprRef, ItemRef, ParamRef, Span, StmtRef, TyRef};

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
fn value_position_self_is_a_generic_path_refusal() {
    for expr in ["Self", "Self::new()"] {
        let src = format!("function f() -> nil {{\n    let x = {expr};\n    let after = 1;\n}}");
        let (doc, diags) = parse(&src);
        assert_eq!(diags.len(), 1, "{expr}: one diagnostic: {diags:?}");
        assert_eq!(
            diags[0].message, "expected a path segment, found `Self`",
            "{expr}: generic name-gate refusal: {diags:?}"
        );
        let at = src.find("Self").unwrap() as u32;
        assert_eq!(
            (diags[0].span.lo, diags[0].span.hi),
            (at, at + 4),
            "{expr}: anchored at the `Self` token"
        );
        assert_following_let(&doc);
        // THE let rung + THE INITIALIZER LAW: the failed statement keeps
        // its binding — a real `LetStmt` whose init is the Error slot
        // covering the whole statement through its `;` and carrying the
        // refusal — and NOTHING follows it but the next let (the fault
        // token belonged to the initializer, so there is no re-read
        // statement, no row-less tail)
        let ast = doc.ast();
        let body = first_fn_body(ast);
        let stmts = &body.get(ast).stmts;
        assert_eq!(stmts.len(), 2, "{expr}: one fault, one hole: {stmts:?}");
        let StmtRef::Let(h) = stmts[0] else {
            panic!("{expr}: the let keeps its node: {:?}", stmts[0]);
        };
        let ExprRef::Error(err) = h.get(ast).init else {
            panic!("{expr}: the init is the Error slot: {:?}", h.get(ast).init);
        };
        let let_at = src.find("let x").unwrap() as u32;
        let semi_hi = src.find(';').unwrap() as u32 + 1;
        assert_eq!(
            err.get(ast).span,
            Span::new(let_at, semi_hi),
            "{expr}: the slot covers the statement through its `;`"
        );
        assert_eq!(err.get(ast).diags.len(), 1, "{expr}: the one fault diag");
        assert_eq!(
            err.get(ast).diags[0].message,
            "expected a path segment, found `Self`",
            "{expr}: the slot carries the refusal"
        );
    }
}

#[test]
fn self_is_a_non_name_in_binding_and_segment_positions() {
    for (src, want) in [
        (
            "function f() -> nil { let Self = 1; }",
            "expected a binding name, found `Self`",
        ),
        (
            "struct S { public Self: int32; }",
            "expected a field name, found `Self`",
        ),
        (
            "function Self() -> nil { }",
            "expected a function name, found `Self`",
        ),
        (
            "function f(x: S) -> int32 { return x::Self; }",
            "expected a path segment, found `Self`",
        ),
    ] {
        let (_, diags) = parse(src);
        assert!(
            diags
                .iter()
                .any(|d| d.message == want && d.span.hi - d.span.lo == 4),
            "{src}: expected {want:?}, got {diags:?}"
        );
        assert!(
            !diags
                .iter()
                .any(|d| d.message.contains("`Self` is a type name")),
            "{src}: no retired special Self hint: {diags:?}"
        );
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
