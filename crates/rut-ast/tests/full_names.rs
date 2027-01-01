//! The full-name surface law at the frontend: `string`, `boolean`,
//! `int8`..`int64`, `uint8`..`uint64`, `float32`/`float64` are the
//! primitive spellings and numeric suffixes; the old abbreviations are
//! ordinary identifiers and old suffixes are invalid.

mod common;

use common::parse;

use rut_ast::lexer::lexer::Lexer;
use rut_ast::lexer::token::{FloatSuffix, IntSuffix, Tok};

fn lex(
    src: &str,
) -> (
    Vec<rut_ast::lexer::token::Token>,
    Vec<rut_ast::lexer::diag::Diag>,
) {
    let out = Lexer::new(src).run();
    (out.toks, out.diags)
}
use rut_ast::parser::{is_primitive_ty, PRIMITIVE_TYS};
use rut_ast::sym;

#[test]
fn primitive_table_is_the_full_names_in_canonical_order() {
    assert_eq!(
        PRIMITIVE_TYS,
        &[
            "boolean", "string", "bytes", "nil", "float32", "float64", "int8", "int16", "int32",
            "int64", "uint8", "uint16", "uint32", "uint64", "map",
        ]
    );
    for name in PRIMITIVE_TYS {
        assert!(is_primitive_ty(name), "`{name}` is a primitive type");
    }
    for old in [
        "str", "bool", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64", "f32", "f64",
    ] {
        assert!(
            !is_primitive_ty(old),
            "`{old}` is an ordinary identifier, not a primitive type"
        );
    }
}

#[test]
fn old_abbreviations_stay_ordinary_identifiers() {
    let src = "\
function bindings() {
    let str = 1;
    let bool = 2;
    let i32 = 3;
    let f64 = 4.0;
    let len = 5;
    let col = 6;
}
function f(str: string, flag: boolean, n: int32) -> string { return str; }
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
    assert!(doc.ast().is_clean());
}

#[test]
fn full_name_numeric_suffixes_lex_to_their_internal_suffixes() {
    let (toks, diags) = lex("10uint8");
    assert!(diags.is_empty(), "clean lex expected: {diags:?}");
    assert!(matches!(toks[0].tok, Tok::Int(10, Some(IntSuffix::U8))));

    let (toks, diags) = lex("-128int8");
    assert!(diags.is_empty(), "clean lex expected: {diags:?}");
    assert!(matches!(toks[0].tok, Tok::Minus));
    assert!(matches!(toks[1].tok, Tok::Int(128, Some(IntSuffix::I8))));

    let (toks, diags) = lex("0xFF_uint32");
    assert!(diags.is_empty(), "clean lex expected: {diags:?}");
    assert!(matches!(toks[0].tok, Tok::Int(255, Some(IntSuffix::U32))));

    let (toks, diags) = lex("3.14float32");
    assert!(diags.is_empty(), "clean lex expected: {diags:?}");
    assert!(matches!(
        toks[0].tok,
        Tok::Float(bits, Some(FloatSuffix::F32))
            if f64::from_bits(bits) == "3.14".parse::<f64>().unwrap()
    ));

    let (toks, diags) = lex("1e300float64");
    assert!(diags.is_empty(), "clean lex expected: {diags:?}");
    assert!(matches!(
        toks[0].tok,
        Tok::Float(bits, Some(FloatSuffix::F64))
            if f64::from_bits(bits) == "1e300".parse::<f64>().unwrap()
    ));
}

#[test]
fn old_suffixes_are_invalid_numeric_suffixes() {
    for src in ["10u8", "3.14f32", "10uint8x", "3.14float32x"] {
        let (_, diags) = lex(src);
        assert!(
            diags
                .iter()
                .any(|d| d.message.contains("invalid numeric suffix")),
            "`{src}` must be refused as an invalid numeric suffix: {diags:?}"
        );
    }
}

#[test]
fn full_member_spellings_are_the_well_known_rows() {
    let i = rut_ast::Interner::new();
    assert_eq!(i.lookup("length"), Some(sym::LEN));
    assert_eq!(i.lookup("column"), Some(sym::COL));
    assert_eq!(i.lookup("len"), None, "`len` is an ordinary identifier");
    assert_eq!(i.lookup("col"), None, "`col` is an ordinary identifier");
    let src = "\
function f(s: string, st: StackTrace) -> int32 {
    let a = s.length();
    let b = st.column(0);
    return a + b;
}
";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
}
