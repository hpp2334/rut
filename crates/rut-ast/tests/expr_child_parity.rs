//! One expression child-walk enumeration — `expr_children` is exhaustive
//! over every `ExprRef` variant (no wildcard), the children doors reach
//! every child (through `InterpolationExpr` for an FStr target), and the
//! AST printer dump includes every child.

mod common;

use std::collections::BTreeSet;

use common::parse;

use rut_ast::{
    expr_children, Ast, AstPrinter, ElseBranch, ExprRef, FPartAst, Handle, InterpolationRef,
    ItemRef, MethodRef, NodeKindId, StmtRef, TreeIndex,
};

const SAMPLE: &str = r#"
enum Color { Red }
struct P { x: int32 }
struct C {
    x: int32;
    function m(self) -> nil {
        let e_self_expr = self;
        let e_field_self = self.x;
        let e_fstr_self = f"{self}";
        let e_fstr_path = f"{Color::Red}";
    }
}
function sample(a: int32, b: int32, xs: [int32], p: P, fut: Future<int32>, flag: boolean) -> nil {
    let e_lit = 1;
    let e_path = a;
    let e_call = foo(a);
    let e_method = a.foo();
    let e_field = p.x;
    let e_index = xs[0];
    let e_assert = a!;
    let e_unary = -a;
    let e_binary = a + b;
    let e_lambda = function (x: int32) -> int32 { x };
    let e_fstr = f"{a} {Color::Red}";
    let e_record = P { x: 1 };
    let e_tuple = (1, 2);
    let e_array = [1, 2];
    let e_repeat = [0; 2];
    let e_when = when (a) { 1 -> 2, else -> 3 };
    let e_if = if (flag) { 1 } else { 2 };
    let e_await = await fut;
    let e_async = async { 1 };
    let e_typeid = __builtin_typeof i32;
    let e_cast = a as int64;
    a = b;
}
"#;

const ERROR_SAMPLE: &str = r#"
function bad() -> nil {
    let e = f"{a + 1}";
    let after = 1;
}
"#;

fn kind_of(e: ExprRef) -> &'static str {
    match e {
        ExprRef::Block(_) => "Block",
        ExprRef::Lit(_) => "Lit",
        ExprRef::Path(_) => "Path",
        ExprRef::Self_(_) => "Self",
        ExprRef::Call(_) => "Call",
        ExprRef::Method(_) => "Method",
        ExprRef::Field(_) => "Field",
        ExprRef::Index(_) => "Index",
        ExprRef::Assert(_) => "Assert",
        ExprRef::Unary(_) => "Unary",
        ExprRef::Binary(_) => "Binary",
        ExprRef::Assign(_) => "Assign",
        ExprRef::Lambda(_) => "Lambda",
        ExprRef::FStr(_) => "FStr",
        ExprRef::Record(_) => "Record",
        ExprRef::Tuple(_) => "Tuple",
        ExprRef::ArrayLit(_) => "ArrayLit",
        ExprRef::ArrayRepeat(_) => "ArrayRepeat",
        ExprRef::WhenExpr(_) => "WhenExpr",
        ExprRef::If(_) => "If",
        ExprRef::Await(_) => "Await",
        ExprRef::AsyncBlock(_) => "AsyncBlock",
        ExprRef::Typeid(_) => "Typeid",
        ExprRef::Cast(_) => "Cast",
        ExprRef::Error(_) => "Error",
    }
}

struct Walk<'a> {
    ast: &'a Ast,
    seen: BTreeSet<&'static str>,
    edges: Vec<(ExprRef, ExprRef)>,
    fstr_targets: Vec<(Handle<rut_ast::FStrNode>, ExprRef)>,
}

impl<'a> Walk<'a> {
    fn expr(&mut self, e: ExprRef) {
        self.seen.insert(kind_of(e));
        let mut kids = Vec::new();
        expr_children(self.ast, e, &mut |c| kids.push(c));
        for &c in &kids {
            self.edges.push((e, c));
            if matches!(e, ExprRef::FStr(_)) {
                let ExprRef::FStr(fh) = e else { unreachable!() };
                self.fstr_targets.push((fh, c));
            }
            self.expr(c);
        }
    }

    fn block(&mut self, b: Handle<rut_ast::BlockNode>) {
        let d = b.get(self.ast);
        for s in &d.stmts {
            self.stmt(*s);
        }
        if let Some(t) = d.tail {
            self.expr(t);
        }
    }

    fn stmt(&mut self, s: StmtRef) {
        match s {
            StmtRef::Let(h) => self.expr(h.get(self.ast).init),
            StmtRef::If(h) => {
                let d = h.get(self.ast);
                self.expr(d.cond);
                self.block(d.then);
                let mut els = d.els;
                while let Some(e) = els {
                    match e {
                        ElseBranch::Block(b) => {
                            self.block(b);
                            break;
                        }
                        ElseBranch::If(ih) => {
                            let nd = ih.get(self.ast);
                            self.expr(nd.cond);
                            self.block(nd.then);
                            els = nd.els;
                        }
                    }
                }
            }
            StmtRef::While(h) => {
                let d = h.get(self.ast);
                self.expr(d.cond);
                self.block(d.body);
            }
            StmtRef::ForOf(h) => {
                let d = h.get(self.ast);
                self.expr(d.iter);
                self.block(d.body);
            }
            StmtRef::ForC(h) => {
                let d = h.get(self.ast);
                self.expr(d.init);
                self.expr(d.cond);
                self.expr(d.update);
                self.block(d.body);
            }
            StmtRef::Return(h) => {
                if let Some(v) = h.get(self.ast).value {
                    self.expr(v);
                }
            }
            StmtRef::When(h) => {
                let d = h.get(self.ast);
                self.expr(d.scrut);
                for arm in &d.arms {
                    self.expr(arm.get(self.ast).body);
                }
            }
            StmtRef::Expr(e) => self.expr(e),
            StmtRef::Break(_) | StmtRef::Continue(_) | StmtRef::Error(_) => {}
        }
    }

    fn item(&mut self, i: ItemRef) {
        match i {
            ItemRef::Fn(h) => {
                if let Some(b) = h.get(self.ast).body {
                    self.block(b);
                }
            }
            ItemRef::Struct(h) => {
                for m in &h.get(self.ast).methods {
                    if let MethodRef::Method(mh) = m {
                        if let Some(b) = mh.get(self.ast).body {
                            self.block(b);
                        }
                    }
                }
            }
            ItemRef::Interface(h) => {
                for m in &h.get(self.ast).methods {
                    if let MethodRef::Method(mh) = m {
                        if let Some(b) = mh.get(self.ast).body {
                            self.block(b);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn collect(doc: &rut_ast::Doc) -> Walk<'_> {
    let ast = doc.ast();
    let mut w = Walk {
        ast,
        seen: BTreeSet::new(),
        edges: Vec::new(),
        fstr_targets: Vec::new(),
    };
    for item in ast.root().items(ast) {
        w.item(*item);
    }
    w
}

const ALL_KINDS: &[&str] = &[
    "Block",
    "Lit",
    "Path",
    "Self",
    "Call",
    "Method",
    "Field",
    "Index",
    "Assert",
    "Unary",
    "Binary",
    "Assign",
    "Lambda",
    "FStr",
    "Record",
    "Tuple",
    "ArrayLit",
    "ArrayRepeat",
    "WhenExpr",
    "If",
    "Await",
    "AsyncBlock",
    "Typeid",
    "Cast",
    "Error",
];

#[test]
fn the_expr_child_walk_names_every_variant_explicitly() {
    // source check: the child walk has no wildcard skip and names every
    // variant (the exhaustive match is the one recursion door). The
    // walk's home is `src/ast/expr/mod.rs` — the expression slot owns
    // the question; the window is its trailing doc comment to EOF.
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/ast/expr/mod.rs"))
        .expect("ast/expr/mod.rs");
    let start = src
        .find("/// direct expression children")
        .expect("the one expression child walk");
    let body = &src[start..];
    assert!(
        !body.contains("_ =>"),
        "expr_children must have no wildcard arm:\n{body}"
    );
    for k in ALL_KINDS {
        assert!(
            body.contains(&format!("ExprRef::{k}")),
            "expr_children names every variant explicitly (missing {k})"
        );
    }
}

#[test]
fn corpus_sample_reaches_every_expr_kind_and_indexes_every_edge() {
    let (doc, diags) = parse(SAMPLE);
    assert!(diags.is_empty(), "sample parses clean: {diags:?}");
    let (err_doc, err_diags) = parse(ERROR_SAMPLE);
    assert!(
        !err_diags.is_empty(),
        "the error sample diagnoses its interpolation"
    );

    let w = collect(&doc);
    let we = collect(&err_doc);

    for k in ALL_KINDS {
        assert!(
            w.seen.contains(k) || we.seen.contains(k),
            "the sample must reach every ExprRef kind — missing {k}\nseen: {:?}",
            w.seen
        );
    }

    // the tree index reaches every expression child: the parent is in
    // the child's ancestor chain (FStr -> InterpolationExpr -> target)
    fn assert_index_edges(doc: &rut_ast::Doc, walk: &Walk<'_>) {
        let ast = doc.ast();
        let index = TreeIndex::build(ast);
        for (parent, child) in &walk.edges {
            let found = index.ancestors(child.any()).any(|a| a == parent.any());
            assert!(
                found,
                "the index reaches child {:?} from parent {:?}",
                kind_of(*child),
                kind_of(*parent)
            );
        }
    }
    assert_index_edges(&doc, &w);
    assert_index_edges(&err_doc, &we);

    // stronger FStr/index check on the valid document: each target's
    // ancestor chain includes the InterpolationExpr layer and the FStr
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    for (fh, target) in &w.fstr_targets {
        let chain: Vec<_> = index.ancestors(target.any()).collect();
        assert!(
            chain.iter().any(|a| a == &fh.any()),
            "the FStr node is an ancestor of its target: {:?}",
            target
        );
        assert!(
            chain.iter().any(|a| a.kind == NodeKindId::Interpolation),
            "the InterpolationExpr is on the target's ancestor chain: {:?}",
            chain.iter().map(|a| a.kind).collect::<Vec<_>>()
        );
    }
    // all three interpolation reference targets are visible in the
    // shared child walk (Path / Self_ / Error)
    let target_kinds: BTreeSet<&str> = w
        .fstr_targets
        .iter()
        .chain(we.fstr_targets.iter())
        .map(|(_, t)| kind_of(*t))
        .collect();
    assert!(target_kinds.contains("Path"), "{target_kinds:?}");
    assert!(target_kinds.contains("Self"), "{target_kinds:?}");
    assert!(target_kinds.contains("Error"), "{target_kinds:?}");

    // the AST printer dump includes every child kind (the printer walks
    // through the same index) and names Interpolation
    let json = format!(
        "{}{}",
        AstPrinter::json_of(&doc),
        AstPrinter::json_of(&err_doc)
    );
    for k in ALL_KINDS {
        assert!(
            json.contains(&format!("\"kind\":\"{k}\"")),
            "the AST dump includes a {k} node"
        );
    }
    assert!(
        json.contains("\"kind\":\"Interpolation\""),
        "the AST dump includes the InterpolationExpr node"
    );

    // explicit InterpolationRef coverage via the tree
    let mut ref_kinds = BTreeSet::new();
    for d in [&doc, &err_doc] {
        let a = d.ast();
        let mut fstrs = Vec::new();
        for item in a.root().items(a) {
            collect_fstrs_item(a, *item, &mut fstrs);
        }
        for fh in fstrs {
            for p in &fh.get(a).parts {
                if let FPartAst::Interpolation(ih) = p {
                    match ih.get(a).target {
                        InterpolationRef::Path(_) => ref_kinds.insert("Path"),
                        InterpolationRef::Self_(_) => ref_kinds.insert("Self"),
                        InterpolationRef::Error(_) => ref_kinds.insert("Error"),
                    };
                }
            }
        }
    }
    assert_eq!(ref_kinds.len(), 3, "{ref_kinds:?}");
}

#[test]
fn record_key_children_are_walked_once_in_source_order_and_indexed() {
    let src = r#"
struct P { x: int32; }
function f(k: string) -> nil {
    let a = P { x: 1 };
    let b = map::<string, int32> { k: 1 };
    let c = P { x };
    let d = P { x: k };
}
"#;
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    let body = common::last_fn_body(ast);
    let mut inits = Vec::new();
    for s in &body.get(ast).stmts {
        if let StmtRef::Let(lh) = s {
            inits.push(lh.get(ast).init);
        }
    }
    assert_eq!(inits.len(), 4, "four record initializers");

    let record_of = |e: ExprRef| match e {
        ExprRef::Record(h) => h,
        other => panic!("expected a record literal, found {other:?}"),
    };
    let kids = |e: ExprRef| {
        let mut out = Vec::new();
        expr_children(ast, e, &mut |c| out.push(c.any()));
        out
    };

    // explicit data-field label key then value
    let rec = record_of(inits[0]);
    let fields = &rec.get(ast).fields;
    assert_eq!(fields.len(), 1);
    let key = fields[0].key;
    let val = fields[0].value;
    assert_ne!(key.any(), val.any(), "an explicit key is its own node");
    assert_eq!(kids(ExprRef::Record(rec)), [key.any(), val.any()]);
    assert!(key.span(ast).lo < val.span(ast).lo, "key before value");
    assert_eq!(index.parent(key.any()), Some(rec.any()));
    assert_eq!(index.parent(val.any()), Some(rec.any()));
    assert_eq!(index.node_at(key.span(ast).lo), Some(key.any()));

    // explicit map key (a bare path value use) then value
    let rec = record_of(inits[1]);
    let fields = &rec.get(ast).fields;
    assert_eq!(fields.len(), 1);
    let key = fields[0].key;
    let val = fields[0].value;
    assert_ne!(key.any(), val.any());
    assert_eq!(kids(ExprRef::Record(rec)), [key.any(), val.any()]);
    assert_eq!(index.parent(key.any()), Some(rec.any()));
    assert_eq!(index.node_at(key.span(ast).lo), Some(key.any()));

    // data shorthand: one node serves both roles, yielded once
    let rec = record_of(inits[2]);
    let fields = &rec.get(ast).fields;
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].key.any(), fields[0].value.any());
    let want = fields[0].value;
    assert_eq!(kids(ExprRef::Record(rec)), [want.any()]);
    assert_eq!(index.parent(want.any()), Some(rec.any()));
    assert_eq!(index.node_at(want.span(ast).lo), Some(want.any()));

    // an explicit key that is itself a path difference
    let rec = record_of(inits[3]);
    let fields = &rec.get(ast).fields;
    assert_eq!(
        kids(ExprRef::Record(rec)),
        [fields[0].key.any(), fields[0].value.any()]
    );
}

fn collect_fstrs_item(ast: &Ast, item: ItemRef, out: &mut Vec<Handle<rut_ast::FStrNode>>) {
    fn expr(ast: &Ast, e: ExprRef, out: &mut Vec<Handle<rut_ast::FStrNode>>) {
        if let ExprRef::FStr(h) = e {
            out.push(h);
        }
        let mut kids = Vec::new();
        expr_children(ast, e, &mut |c| kids.push(c));
        for c in kids {
            expr(ast, c, out);
        }
    }
    fn block(ast: &Ast, b: Handle<rut_ast::BlockNode>, out: &mut Vec<Handle<rut_ast::FStrNode>>) {
        let d = b.get(ast);
        for s in &d.stmts {
            match s {
                StmtRef::Let(h) => expr(ast, h.get(ast).init, out),
                StmtRef::Expr(e) => expr(ast, *e, out),
                _ => {}
            }
        }
        if let Some(t) = d.tail {
            expr(ast, t, out);
        }
    }
    match item {
        ItemRef::Fn(h) => {
            if let Some(b) = h.get(ast).body {
                block(ast, b, out);
            }
        }
        ItemRef::Struct(h) => {
            for m in &h.get(ast).methods {
                if let MethodRef::Method(mh) = m {
                    if let Some(b) = mh.get(ast).body {
                        block(ast, b, out);
                    }
                }
            }
        }
        _ => {}
    }
}
