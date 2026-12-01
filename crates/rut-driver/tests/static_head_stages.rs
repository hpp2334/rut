//! The static head resolves in stages — each stage's miss names its
//! kind. A qualified call's head (`JsonReader::of`'s `JsonReader`) is
//! resolved in ONE explicit stage; the member is resolved in a second
//! stage, an exhaustive match over the resolved head. Every stage owns
//! its miss: what failed, named in that stage's vocabulary, spanned at
//! that stage's own segment. No catch-all.
//!
//! The head's miss is the TYPE tier's own cascade — the same words,
//! the same order, the same head-only squiggle the annotation slot
//! (`r: JsonReader`) already answers. The member's miss names the kind
//! the arm holds (`no static \`m\` on struct \`S\``). The old
//! whole-path spellings (`unknown name \`A::b\``) are dead.

use rut_ast::parser::Mode;
use rut_lexer::diag::Diag;
use rut_lexer::span::Span;

fn compile(src: &str) -> rut_driver::Compiled {
    rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src, Mode::Impl).build())
        .build()
        .compile()
        .expect("the module composes")
}

fn msgs(ds: &[Diag]) -> Vec<String> {
    ds.iter().map(|d| d.msg.clone()).collect()
}

/// THE ITCH: a qualified call whose head binds nothing. The head
/// stage's miss is the annotation slot's own answer —
/// `unknown type \`JsonReader\``, head-only — never the old
/// whole-path `unknown name \`JsonReader::of\`` over the whole callee.
#[test]
fn an_unbound_head_names_the_type_at_the_head_segment() {
    let src = "entry fn main() {\n    let r = JsonReader::of(\"x\");\n}\n";
    let ds = compile(src).graph.diags;
    let ms = msgs(&ds);
    assert_eq!(ds.len(), 1, "one head miss, and nothing else: {ms:?}");
    assert_eq!(ms[0], "unknown type `JsonReader`", "{ms:?}");
    let lo = src.find("JsonReader").expect("the head segment") as u32;
    assert_eq!(
        ds[0].span,
        Span::new(lo, lo + 10),
        "the diag squiggles the head's name, not the whole callee: {ds:?}"
    );
}

/// THE ENUM ARM: a resolved enum head with a missing member names the
/// kind it holds, at the member segment.
#[test]
fn an_enum_heads_member_miss_names_the_enum_at_the_member_segment() {
    let src = "enum Dial { Low, High }\n\
               impl Dial {\n\
               \x20   pub fn flip() -> Dial { return Dial::Low; }\n\
               }\n\
               entry fn main() {\n\
               \x20   let x = Dial::hidden();\n\
               }\n";
    let ds = compile(src).graph.diags;
    let ms = msgs(&ds);
    assert_eq!(ds.len(), 1, "one member miss, and nothing else: {ms:?}");
    assert_eq!(ms[0], "no static `hidden` on enum `Dial`", "{ms:?}");
    let lo = src.find("hidden").expect("the member segment") as u32;
    assert_eq!(
        ds[0].span,
        Span::new(lo, lo + 6),
        "the diag squiggles the member segment: {ds:?}"
    );
}

/// THE STRUCT ARM: a resolved struct head with a missing member names
/// the kind, at the member segment.
#[test]
fn a_struct_heads_member_miss_names_the_struct_at_the_member_segment() {
    let src = "struct S { x: i32 }\n\
               impl S {\n\
               \x20   pub fn present() -> i32 { return 1; }\n\
               }\n\
               entry fn main() {\n\
               \x20   let v = S::missing();\n\
               }\n";
    let ds = compile(src).graph.diags;
    let ms = msgs(&ds);
    assert_eq!(ds.len(), 1, "one member miss, and nothing else: {ms:?}");
    assert_eq!(ms[0], "no static `missing` on struct `S`", "{ms:?}");
    let lo = src.find("missing").expect("the member segment") as u32;
    assert_eq!(
        ds[0].span,
        Span::new(lo, lo + 7),
        "the diag squiggles the member segment: {ds:?}"
    );
}

/// THE CLASS ARM: a resolved class head with a missing member names
/// the kind, at the member segment.
#[test]
fn a_class_heads_member_miss_names_the_class_at_the_member_segment() {
    let src = "class C { x: i32 }\n\
               impl C {\n\
               \x20   pub fn present() -> i32 { return 1; }\n\
               }\n\
               entry fn main() {\n\
               \x20   let v = C::missing();\n\
               }\n";
    let ds = compile(src).graph.diags;
    let ms = msgs(&ds);
    assert_eq!(ds.len(), 1, "one member miss, and nothing else: {ms:?}");
    assert_eq!(ms[0], "no static `missing` on class `C`", "{ms:?}");
    let lo = src.find("missing").expect("the member segment") as u32;
    assert_eq!(
        ds[0].span,
        Span::new(lo, lo + 7),
        "the diag squiggles the member segment: {ds:?}"
    );
}

/// THE BUILTIN ARM: a resolved builtin head (`bytes` — the ambient
/// constructor spelling) with a missing member names the builtin kind,
/// at the member segment.
#[test]
fn a_builtin_heads_member_miss_names_the_builtin_type_at_the_member_segment() {
    let src = "entry fn main() {\n    let b = bytes::nonsense();\n}\n";
    let ds = compile(src).graph.diags;
    let ms = msgs(&ds);
    assert_eq!(ds.len(), 1, "one member miss, and nothing else: {ms:?}");
    assert_eq!(
        ms[0], "no static `nonsense` on the builtin type `bytes`",
        "{ms:?}"
    );
    let lo = src.find("nonsense").expect("the member segment") as u32;
    assert_eq!(
        ds[0].span,
        Span::new(lo, lo + 8),
        "the diag squiggles the member segment: {ds:?}"
    );
}

/// THE CORE-NAME HEAD: a gated core surface name used as a static head
/// without the `use` keeps the not-in-scope fix — the head stage's
/// cascade rides `not_in_core_scope` verbatim, head-only. (Under the
/// ambient-vocabulary law every core name that can miss is gated; the
/// merge retired the old ambient arm — the one ambient core name,
/// `opaque`, resolves as a type head and never reaches this door.)
#[test]
fn a_core_name_head_keeps_the_not_in_scope_fix_at_the_head_segment() {
    let src = "entry fn main() {\n    let p = panic::nope();\n}\n";
    let ds = compile(src).graph.diags;
    let ms = msgs(&ds);
    assert_eq!(ds.len(), 1, "one head miss, and nothing else: {ms:?}");
    assert_eq!(
        ms[0], "`panic` is not in scope — `use core::{ panic }`",
        "{ms:?}"
    );
    let lo = src.find("panic").expect("the head segment") as u32;
    assert_eq!(
        ds[0].span,
        Span::new(lo, lo + 5),
        "the diag squiggles the head's name: {ds:?}"
    );
}
