//! Depth budgets and the C2/C3 contracts: deep input is
//! one clean `Diag`, never a host crash; the iterative parser runs on a
//! tiny thread stack that recursive descent would overflow.

mod common;

use common::parse;
use rut_ast::lexer::MAX_DEPTH;

fn in_fn(body: &str) -> String {
    format!("function f() -> nil {{ {body} }}")
}

/// N nested `if (true)` blocks — rut has no bare block statements, so
/// nesting goes through loop bodies (v1's enter() counted these)
fn nested_ifs(n: usize, inner: &str) -> String {
    format!("{}{inner}{}", "if (true) { ".repeat(n), "} ".repeat(n))
}

fn assert_one_depth_no_cascade(src: &str) {
    let (_, diags) = parse(src);
    let depth: Vec<_> = diags
        .iter()
        .filter(|d| d.message == "nesting too deep")
        .collect();
    assert_eq!(
        depth.len(),
        1,
        "want exactly one `nesting too deep`, got: {diags:?}"
    );
    assert!(
        !diags
            .iter()
            .any(|d| d.message.contains("expected an expression")),
        "no `expected an expression` cascade, got: {diags:?}"
    );
    assert_eq!(
        diags.len(),
        1,
        "no token-sync cascade behind the one depth row: {diags:?}"
    );
}

#[test]
fn depth_budget_is_a_diag_not_a_crash() {
    // 100k-deep parens: one clean "nesting too deep", never a host crash (C3)
    let src = format!(
        "function f() -> nil {{ let x = {}1{}; }}",
        "(".repeat(100_000),
        ")".repeat(100_000)
    );
    assert_one_depth_no_cascade(&src);
}

#[test]
fn unary_chain_is_one_diag() {
    // 100k prefix `!` — v1 recursed parse_unary per op; the frame machine
    // sweeps iteratively and bounds the chain by the depth budget
    let src = in_fn(&format!("let x = {}1;", "!".repeat(100_000)));
    let (_, diags) = parse(&src);
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.message == "nesting too deep")
            .count(),
        1,
        "want one nesting diag, got: {diags:?}"
    );
    assert!(
        !diags
            .iter()
            .any(|d| d.message.contains("expected an expression")),
        "no cascade, got: {diags:?}"
    );
}

#[test]
fn block_budget_is_max_depth() {
    // Every structural parent counts (fn body + each `if` + each block):
    // the innermost `let`'s init expression sits one level inside the
    // last block. The cap is exact: one less parses clean, one more is
    // the single budget verdict with no cascade.
    let cap = ((MAX_DEPTH as usize) - 2) / 2;
    let ok = in_fn(&nested_ifs(cap, "let x = 1;"));
    let (_, diags) = parse(&ok);
    assert!(
        diags.is_empty(),
        "{cap} nested if bodies must parse clean: {diags:?}"
    );
    let deep = in_fn(&nested_ifs(cap + 1, "let x = 1;"));
    assert_one_depth_no_cascade(&deep);
}

#[test]
fn worked_depth_formula_boundary_is_31() {
    // 1 (function body Block) + 2N (If + Block) + 1 (let init) <= 64
    // => N = 31; the 32nd nested if/while is one `nesting too deep` row.
    let cap = (MAX_DEPTH as usize - 2) / 2;
    assert_eq!(cap, 31, "the documented worked example gives N = 31");
    for (kw, cond) in [("if", "true"), ("while", "false")] {
        for inner in ["let x = 1;", "n += 1;"] {
            let build = |n: usize| {
                in_fn(&format!(
                    "let n = 0; {}{inner}{}",
                    format!("{kw} ({cond}) {{ ").repeat(n),
                    "} ".repeat(n)
                ))
            };
            let (_, diags) = parse(&build(cap));
            assert!(
                diags.is_empty(),
                "{cap} nested `{kw}` bodies with `{inner}` parse clean: {diags:?}"
            );
            assert_one_depth_no_cascade(&build(cap + 1));
        }
    }
}

#[test]
fn expression_budget_is_64() {
    // Top-level const: the init expression frame is level 1, so 63
    // nested parens reach exactly MAX_DEPTH and parse clean; 64 trips it.
    let ok = format!("const x = {}1{};\n", "(".repeat(63), ")".repeat(63));
    let (_, diags) = parse(&ok);
    assert!(
        diags.is_empty(),
        "63 nested parens must parse clean: {diags:?}"
    );
    let deep = format!("const x = {}1{};\n", "(".repeat(64), ")".repeat(64));
    assert_one_depth_no_cascade(&deep);
}

#[test]
fn nested_if_while_for_and_if_expr_are_bounded() {
    let deep = in_fn(&nested_ifs(200, "let x = 1;"));
    assert_one_depth_no_cascade(&deep);

    let while_src = in_fn(&format!(
        "{}let x = 1;{}",
        "while (true) { ".repeat(200),
        "} ".repeat(200)
    ));
    assert_one_depth_no_cascade(&while_src);

    let for_src = in_fn(&format!(
        "{}let x = 1;{}",
        "for (let i = 0; i < 1; i += 1) { ".repeat(200),
        "} ".repeat(200)
    ));
    assert_one_depth_no_cascade(&for_src);

    let if_expr = format!(
        "const x = {}1{};\n",
        "if (true) { ".repeat(200),
        "} else { 0 } ".repeat(200)
    );
    assert_one_depth_no_cascade(&if_expr);
}

#[test]
fn left_assoc_binary_and_postfix_chains_are_bounded() {
    let plus = in_fn(&format!("let x = {}1;", "1 + ".repeat(300)));
    assert_one_depth_no_cascade(&plus);

    let fields = in_fn(&format!("let x = a{};", ".b".repeat(300)));
    assert_one_depth_no_cascade(&fields);

    let indexes = in_fn(&format!("let x = a{};", "[0]".repeat(300)));
    assert_one_depth_no_cascade(&indexes);

    let calls = in_fn(&format!("let x = f{};", "()".repeat(300)));
    assert_one_depth_no_cascade(&calls);

    let asserts = in_fn(&format!("let x = a{};", "!".repeat(300)));
    assert_one_depth_no_cascade(&asserts);
}

#[test]
fn cast_chains_are_bounded() {
    let src = format!("const x = 1{};\n", " as int64".repeat(300));
    assert_one_depth_no_cascade(&src);

    let mixed = format!("const x = {}1{};\n", "!".repeat(40), " as int64".repeat(40));
    assert_one_depth_no_cascade(&mixed);
}

#[test]
fn expression_depth_combines_across_structural_wraps() {
    // Review repro: 63 prefixes over a 64-link field chain (AST depth 127).
    let prefixes_fields = format!("const x = {}a{};\n", "!".repeat(63), ".b".repeat(64));
    assert_one_depth_no_cascade(&prefixes_fields);

    // Field links + postfix asserts combine past the cap.
    let fields_asserts = format!("const x = a{}{};\n", ".b".repeat(40), "!".repeat(40));
    assert_one_depth_no_cascade(&fields_asserts);

    // Prefixes + cast chain combine past the cap.
    let prefixes_casts = format!("const x = {}1{};\n", "!".repeat(40), " as int64".repeat(40));
    assert_one_depth_no_cascade(&prefixes_casts);

    // Container children contribute their depth through the wrapper.
    let array_inner = format!("const x = [{}a{}];\n", "!".repeat(35), ".b".repeat(35));
    assert_one_depth_no_cascade(&array_inner);
    let tuple_inner = format!("const x = ({}a{}, 1);\n", "!".repeat(35), ".b".repeat(35));
    assert_one_depth_no_cascade(&tuple_inner);
    let record_inner = format!(
        "const x = Pt {{ x: {}a{} }};\n",
        "!".repeat(35),
        ".b".repeat(35)
    );
    assert_one_depth_no_cascade(&record_inner);

    // An f-string is a leaf expression whose children carry the same
    // depth through the wrappers.
    let fstr_inner = format!(
        "const s = {}f\"{{a}}\"{};\n",
        "!".repeat(35),
        ".b".repeat(35)
    );
    assert_one_depth_no_cascade(&fstr_inner);

    // If/when expression wrappers carry their children's depth.
    let if_inner = format!(
        "const x = if (true) {{ {}a{} }} else {{ 0 }};\n",
        "!".repeat(35),
        ".b".repeat(35)
    );
    assert_one_depth_no_cascade(&if_inner);
    let when_inner = format!(
        "const x = when (1) {{ _ -> {}a{} }};\n",
        "!".repeat(35),
        ".b".repeat(35)
    );
    assert_one_depth_no_cascade(&when_inner);

    // Lambda bodies and async blocks carry the same one depth value.
    let lambda_inner = format!(
        "const f = function (x) {{ {}x{}; }};\n",
        "!".repeat(35),
        ".b".repeat(35)
    );
    assert_one_depth_no_cascade(&lambda_inner);
    let async_inner = format!(
        "const f = async {{ {}a{} }};\n",
        "!".repeat(35),
        ".b".repeat(35)
    );
    assert_one_depth_no_cascade(&async_inner);
}

#[test]
fn generic_postfix_method_chain_skims_its_angles() {
    let src = format!("const x = a{};\n", ".b::<int64>()".repeat(80));
    assert_one_depth_no_cascade(&src);
}

#[test]
fn statement_depth_is_counted_and_fenced() {
    // Review repro: 62 nested while bodies in one fn used to parse clean
    // at ~126 AST levels (statement nodes uncounted). Now every While/
    // Let/For statement adds one level and fences past MAX_DEPTH.
    let deep_while = in_fn(&format!(
        "{}let x = 1;{}",
        "while (true) { ".repeat(62),
        "} ".repeat(62)
    ));
    assert_one_depth_no_cascade(&deep_while);

    let cap = (MAX_DEPTH as usize - 2) / 2;
    let ok_while = in_fn(&format!(
        "{}let x = 1;{}",
        "while (true) { ".repeat(cap),
        "} ".repeat(cap)
    ));
    let (_, diags) = parse(&ok_while);
    assert!(
        diags.is_empty(),
        "{cap} nested whiles must parse clean: {diags:?}"
    );
    let over_while = in_fn(&format!(
        "{}let x = 1;{}",
        "while (true) { ".repeat(cap + 1),
        "} ".repeat(cap + 1)
    ));
    assert_one_depth_no_cascade(&over_while);

    let deep_for_c = in_fn(&format!(
        "{}let x = 1;{}",
        "for (let i = 0; i < 1; i += 1) { ".repeat(62),
        "} ".repeat(62)
    ));
    assert_one_depth_no_cascade(&deep_for_c);

    let deep_for_of = in_fn(&format!(
        "{}let x = 1;{}",
        "for (let y of ys) { ".repeat(62),
        "} ".repeat(62)
    ));
    assert_one_depth_no_cascade(&deep_for_of);

    // The statement node itself counts: 63 field links in a Let are
    // over-budget once the Let statement parent is included.
    let deep_let = in_fn(&format!("let x = a{};", ".b".repeat(63)));
    assert_one_depth_no_cascade(&deep_let);

    let deep_return = in_fn(&format!("return a{};", ".b".repeat(63)));
    assert_one_depth_no_cascade(&deep_return);
}

#[test]
fn type_depth_combines_at_expression_wraps() {
    // Review repro: 62 nested `?` types in a cast + 60 `+ 1` operations.
    let cast_ops = format!(
        "const x = 1 as {}int64{};\n",
        "?".repeat(62),
        " + 1".repeat(60)
    );
    assert_one_depth_no_cascade(&cast_ops);

    let typeid_ops = format!(
        "const x = __builtin_typeof {}int64{};\n",
        "?".repeat(62),
        " + 1".repeat(60)
    );
    assert_one_depth_no_cascade(&typeid_ops);

    // Lambda parameter type depth flows into the lambda node (+1) and
    // then into the surrounding expression operations.
    let lambda_param = format!(
        "const f = (function (x: {}int64) {{ x }}){};\n",
        "?".repeat(60),
        " + 1".repeat(5)
    );
    assert_one_depth_no_cascade(&lambda_param);

    // Pattern-arm generic type depth flows into the when expression.
    let pattern_arm = format!(
        "const x = when (1) {{ Pt<{}int64>::X -> 1 }}{};\n",
        "?".repeat(60),
        " + 1".repeat(4)
    );
    assert_one_depth_no_cascade(&pattern_arm);
}

#[test]
fn expression_generic_type_depth_combines_with_wrappers() {
    // Path head generic + call, path segment generic, postfix generic
    // call, and record-literal head generic: each carries its 62-deep
    // type argument through the expression wrapper and following ops.
    let cases = [
        format!(
            "const x = Foo::<{}int64>(1){};\n",
            "?".repeat(62),
            " + 1".repeat(60)
        ),
        format!(
            "const x = Foo::<{}int64>::X{};\n",
            "?".repeat(62),
            " + 1".repeat(60)
        ),
        format!(
            "const x = Foo::Bar::<{}int64>(1){};\n",
            "?".repeat(62),
            " + 1".repeat(60)
        ),
        format!(
            "const x = a.b::<{}int64>(){};\n",
            "?".repeat(62),
            " + 1".repeat(60)
        ),
        format!(
            "const x = Foo::<{}int64> {{ y: 1 }}{};\n",
            "?".repeat(62),
            " + 1".repeat(60)
        ),
    ];
    for src in &cases {
        assert_one_depth_no_cascade(src);
    }

    // The same shape with the type depth in a call argument still
    // carries through the enclosing call and following ops.
    let method_arg = format!(
        "const x = a.b(Foo::<{}int64>(1)){};\n",
        "?".repeat(62),
        " + 1".repeat(60)
    );
    assert_one_depth_no_cascade(&method_arg);
}

#[test]
fn break_and_continue_statements_are_counted() {
    // Review repro: nested if blocks + lambda body holding `break;` at
    // AST depth 65 (the `1` sibling fences); break/continue must count
    // their statement node and set last_expr_depth exactly like return.
    let nested = "if (true) { ".repeat(30);
    let close = "} ".repeat(30);
    for kw in ["break", "continue"] {
        let deep = in_fn(&format!(
            "{nested}let x = function () {{ {kw}; }}; let y = 1; {close}"
        ));
        assert_one_depth_no_cascade(&deep);
    }
}

#[test]
fn deep_types_are_bounded() {
    let generic = format!(
        "const x: {}int64{} = 0;\n",
        "Vec<".repeat(200),
        ">".repeat(200)
    );
    assert_one_depth_no_cascade(&generic);

    let map = format!(
        "const x: {}int64, int64{} = 0;\n",
        "map<".repeat(200),
        ">".repeat(200)
    );
    assert_one_depth_no_cascade(&map);

    let nullable = format!("const x: {}int64 = 0;\n", "?".repeat(200));
    assert_one_depth_no_cascade(&nullable);

    let array = format!(
        "const x: {}int64{} = 0;\n",
        "[".repeat(200),
        "]".repeat(200)
    );
    assert_one_depth_no_cascade(&array);

    let tuple = format!(
        "const x: {}int64{} = 0;\n",
        "(".repeat(200),
        ")".repeat(200)
    );
    assert_one_depth_no_cascade(&tuple);

    let real_tuple = format!(
        "const x: {}int64{} = 0;\n",
        "(int64, ".repeat(200),
        ")".repeat(200)
    );
    assert_one_depth_no_cascade(&real_tuple);

    let fn_ty = format!(
        "const x: {}int64{} = 0;\n",
        "function(".repeat(200),
        ")".repeat(200)
    );
    assert_one_depth_no_cascade(&fn_ty);

    let fn_ret = format!(
        "const x: {}int64{} = 0;\n",
        "function(int64) -> function(".repeat(200),
        ")".repeat(200)
    );
    assert_one_depth_no_cascade(&fn_ret);
}

#[test]
fn nested_when_is_bounded() {
    let src = format!(
        "const x = {}1{};\n",
        "when (1) { _ -> ".repeat(200),
        " }".repeat(200)
    );
    assert_one_depth_no_cascade(&src);
}

#[test]
fn deep_fstrings_are_bounded() {
    // A plain reference interpolation within the budget parses clean;
    // nesting format literals inside an interpolation is no longer a
    // grammar production — it is one parser diagnostic, never a hang.
    let (_, diags) = parse("const s = f\"{a}\";\nconst after = 1;\n");
    assert!(diags.is_empty(), "plain reference parses: {diags:?}");
    let malformed = format!("const s = {}1", "f\"{".repeat(1000));
    let (_, diags) = parse(&malformed);
    assert!(
        !diags.is_empty() && diags.len() <= 4,
        "deep malformed input is bounded: {diags:?}"
    );
    assert!(
        diags
            .iter()
            .all(|d| !d.message.contains("format-string") && !d.message.contains("placeholder")),
        "no superseded interpolation vocabulary: {diags:?}"
    );
}

/// C2 in the flesh: the frame machine parses nesting that is deep for a
/// host stack but inside the single budget, on a thread whose stack a
/// recursive-descent parser (13 frames/level) would overflow.
#[test]
fn parses_on_a_tiny_stack() {
    let src = in_fn(&format!(
        "{}let x = {}1{} + f({}2{});{}",
        "if (true) { ".repeat(8),
        "(".repeat(20),
        ")".repeat(20),
        "(".repeat(10),
        ")".repeat(10),
        "} ".repeat(8)
    ));
    let child = std::thread::Builder::new()
        .stack_size(96 * 1024) // 96 KiB — a fraction of the 1 MiB default
        .spawn(move || {
            let (_, diags) = parse(&src);
            assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
        })
        .expect("spawn");
    child.join().expect("tiny-stack parse must not crash");
}

/// malformed input must terminate (no hang, no panic); the v1-hang sites
/// (unterminated blocks/bodies) terminate cleanly via the frame machine
#[test]
fn malformed_input_terminates() {
    let cases = [
        "function f() -> nil {",
        "function f() -> nil ",
        "struct C {",
        "struct C { function m(",
        "interface T { function m",
        "when (x) {",
        "function f() { when (x) { 1 -> } }",
        "implement T for C {",
        "import {",
        "import { A",
        "import { A,",
        "import * as",
        "struct D { x",
        "enum E {",
        "function f() -> nil { let ",
        "function f() -> nil { let x = (1, }",
        "function f() -> nil { for (let x }",
        "function f() -> nil { let x = f\"{;}",
        "$",
        "function f() -> nil { ] }",
        "export(pkg) function",
        "function f<K where K",
    ];
    for src in cases {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        let _ = std::format!("{:?}", ast.root());
        // termination itself is the contract; most cases also diagnose
        let _ = diags.len();
    }
    // a few known shapes must produce diags
    for src in [
        "function f() -> nil {",
        "function f() -> nil ",
        "struct C {",
        "struct C { function m(",
        "struct D { x",
        "interface T { function m",
        "enum E {",
        "import {",
        "when (x) {",
        "function f() -> nil { let ",
    ] {
        let (_, diags) = parse(src);
        assert!(!diags.is_empty(), "`{src}` should produce diags");
    }
}
