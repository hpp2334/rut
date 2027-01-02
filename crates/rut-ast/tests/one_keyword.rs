//! The one-keyword law: `function` is the only function keyword — a named
//! declaration, an anonymous closure, and the function type
//! `function(P..) -> R`. `lambda`, `fn`, `def`, and `func` stay ordinary
//! identifiers.

mod common;

use common::parse;

use rut_ast::parser::is_reserved_kw;

#[test]
fn function_is_the_only_reserved_function_keyword() {
    assert!(is_reserved_kw("function"));
    for word in ["lambda", "fn", "def", "func"] {
        assert!(
            !is_reserved_kw(word),
            "`{word}` is an ordinary identifier, not a reserved keyword"
        );
    }
}

#[test]
fn ordinary_function_words_parse_as_names() {
    let src = "\
type Func = int32;

function fn(x: int32) -> int32 {
    let lambda = 1;
    let fn = 2;
    let def = 3;
    let func = 4;
    return x + lambda + fn + def + func;
}

function def() -> int32 {
    return fn(1);
}

function func() -> int32 {
    return def();
}
";
    let (_, diags) = parse(src);
    assert!(
        diags.is_empty(),
        "lambda/fn/def/func are ordinary identifiers: {diags:?}"
    );
}

#[test]
fn one_keyword_spells_named_anonymous_and_type() {
    let src = "\
function f(x: int32) -> int32 {
    return x;
}

function forms() -> int32 {
    let g: function(int32) -> int32 = function (x: int32) -> int32 { return x; };
    let h: function(int32) -> int32 = f;
    return g(1) + h(2);
}
";
    let (_, diags) = parse(src);
    assert!(
        diags.is_empty(),
        "named, anonymous, and function-type forms all parse clean: {diags:?}"
    );
}

#[test]
fn named_function_in_a_body_is_still_refused() {
    let src = "\
function outer() -> int32 {
    function inner() -> int32 { return 1; }
    return 0;
}
";
    let (_, diags) = parse(src);
    assert!(
        diags
            .iter()
            .any(|d| d.message == "a `function` declaration cannot appear inside a body"),
        "a named function declaration is module-level: {diags:?}"
    );
}
