//! Unit pins — the exact-byte laws the corpus's conformance suite
//! deliberately does NOT pin: comment reattachment shapes, literal
//! verbatim preservation, re-paren decisions, `[style]` parsing.

mod common;

use common::span_free;
use rut_ast::parser::parse_with_recover;
use rut_ast::AstPrinter;
use rut_ast::Interner;
use rut_fmt::{format, Style};

fn fmt(src: &str) -> String {
    format(src, &Style::default()).unwrap_or_else(|ds| panic!("refused: {}", ds[0].message))
}

fn fmt_style(src: &str, style: &Style) -> String {
    format(src, style).unwrap_or_else(|ds| panic!("refused: {}", ds[0].message))
}

// ---- comments ----

#[test]
fn trailing_comment_rides_its_statement() {
    assert_eq!(
        fmt("function f() {\n    let x = 1;   // the answer\n}"),
        "function f() {\n    let x = 1; // the answer\n}\n"
    );
}

#[test]
fn own_line_comment_stays_own_line() {
    assert_eq!(
        fmt("function f() {\n    // preamble\n    let x = 1;\n}"),
        "function f() {\n    // preamble\n    let x = 1;\n}\n"
    );
}

#[test]
fn file_header_comments_survive() {
    assert_eq!(
        fmt("// header\nimport { Logger } from \"ink\";\n"),
        "// header\nimport { Logger } from \"ink\";\n"
    );
}

// ---- import edges: clauses, specifiers, the vis keyword ----

#[test]
fn import_edges_print_canonically() {
    // the five spellings print canonically; the clause rides the
    // ident_list layout, the specifier is the RAW slice (verbatim)
    assert_eq!(
        fmt("import { A, B } from \"ink\";\n"),
        "import { A, B } from \"ink\";\n"
    );
    // the tight spellings open up
    assert_eq!(
        fmt("import{A,B}from\"ink\";\n"),
        "import { A, B } from \"ink\";\n"
    );
    assert_eq!(
        fmt("import { a as b } from \"ink\";\n"),
        "import { a as b } from \"ink\";\n"
    );
    assert_eq!(
        fmt("import * as x from \"@/layout/grid\";\n"),
        "import * as x from \"@/layout/grid\";\n"
    );
    assert_eq!(
        fmt("export { A } from \"ink\";\n"),
        "export { A } from \"ink\";\n"
    );
    assert_eq!(
        fmt("export(pkg) { A } from \"ink\";\n"),
        "export(pkg) { A } from \"ink\";\n"
    );
    assert_eq!(
        fmt("export * as net from \"./net\";\n"),
        "export * as net from \"./net\";\n"
    );
}

#[test]
fn file_tail_comments_survive() {
    assert_eq!(
        fmt("function f() {}\n// the tail\n"),
        "function f() {\n}\n// the tail\n"
    );
}

#[test]
fn runs_of_blanks_collapse_to_one() {
    assert_eq!(
        fmt("function a() {}\n\n\n\nfunction b() {}\n"),
        "function a() {\n}\n\nfunction b() {\n}\n"
    );
}

#[test]
fn block_comments_survive_multi_line() {
    let out = fmt("function f() {\n    /* one\n   two */\n    let x = 1;\n}");
    assert!(out.contains("/* one"), "{out}");
    assert!(out.contains("two */"), "{out}");
}

#[test]
fn comment_inside_empty_block_survives() {
    let out = fmt("function f() { /* only */ }");
    assert!(out.contains("/* only */"), "{out}");
}

// ---- literals ----

#[test]
fn floats_keep_their_dot_and_suffix() {
    // `9.0float32` must not come back as `9float32` (that re-lexes as a
    // suffixed INT and refuses to compile) — verbatim guarantees it
    assert_eq!(
        fmt("function f() {\n    let a = 9.0float32;\n}"),
        "function f() {\n    let a = 9.0float32;\n}\n"
    );
    // non-canonical spellings survive byte-exact
    assert_eq!(
        fmt("function f() {\n    let a = 2.50;\n}"),
        "function f() {\n    let a = 2.50;\n}\n"
    );
    assert_eq!(
        fmt("function f() {\n    let a = 1e10float64;\n}"),
        "function f() {\n    let a = 1e10float64;\n}\n"
    );
}

#[test]
fn inf_reprints_bare_with_no_suffix() {
    // the ident-fold literal carries the WORD's span — the verbatim
    // slice re-lexes as the same ident, which folds again
    assert_eq!(
        fmt("function f() {\n    let a = inf;\n    let b = -inf;\n}"),
        "function f() {\n    let a = inf;\n    let b = -inf;\n}\n"
    );
}

#[test]
fn nan_reprints_bare_with_no_suffix() {
    // `nan` is the `inf` twin — the word's span reprints verbatim
    assert_eq!(
        fmt("function f() {\n    let a = nan;\n    let b = -nan;\n}"),
        "function f() {\n    let a = nan;\n    let b = -nan;\n}\n"
    );
}

#[test]
fn ints_keep_their_radix_and_underscores() {
    assert_eq!(
        fmt("function f() {\n    let a = 0xff;\n}"),
        "function f() {\n    let a = 0xff;\n}\n"
    );
    // the reported case: the color literal's hex + suffix survive
    assert_eq!(
        fmt("export const PAGE_BG: uint64 = 0xF8FAFCFFuint64;\n"),
        "export const PAGE_BG: uint64 = 0xF8FAFCFFuint64;\n"
    );
    assert_eq!(
        fmt("function f() {\n    let a = 0b1010;\n    let b = 0o777;\n    let c = 1_000_000;\n    let d = 7uint64;\n}"),
        "function f() {\n    let a = 0b1010;\n    let b = 0o777;\n    let c = 1_000_000;\n    let d = 7uint64;\n}\n"
    );
}

#[test]
fn strings_keep_their_escape_spellings() {
    assert_eq!(
        fmt("function f() {\n    let s = \"a\\tb\\n\\\"q\\\"\";\n}"),
        "function f() {\n    let s = \"a\\tb\\n\\\"q\\\"\";\n}\n"
    );
}

#[test]
fn non_canonical_escapes_stay_as_written() {
    // `\u000041` is `A` — the six-digit hex spelling survives anyway (the
    // old printer re-spelled the decoded content to a bare `A`)
    assert_eq!(
        fmt("function f() {\n    let s = \"\\u000041\";\n}"),
        "function f() {\n    let s = \"\\u000041\";\n}\n"
    );
    // a legal non-canonical hex spelling survives too (`a` needs no
    // escape inside a double-quoted string)
    assert_eq!(
        fmt("function f() {\n    let s = \"\\u000061\";\n}"),
        "function f() {\n    let s = \"\\u000061\";\n}\n"
    );
    // the strict lexeme law refuses the undocumented apostrophe escape
    let err = format(
        "function f() {\n    let s = \"it\\'s\";\n}",
        &Style::default(),
    )
    .expect_err("\\' is an unknown escape");
    assert!(
        err.iter()
            .any(|d| d.message.contains("unknown escape") && d.message.contains("\\'")),
        "{err:?}"
    );
}

#[test]
fn the_reported_repro_formats_to_itself() {
    let src = "export const PAGE_BG: uint64 = 0xF8FAFCFFuint64;\n";
    let once = fmt(src);
    assert_eq!(once, src, "byte-identical");
    assert_eq!(fmt(&once), once, "idempotent");
}

#[test]
fn raw_strings_survive_verbatim() {
    assert_eq!(
        fmt("function f() {\n    let r = r\"C:\\t\\x\";\n}"),
        "function f() {\n    let r = r\"C:\\t\\x\";\n}\n"
    );
}

// ---- hash-leveled multi-line literals ----

#[test]
fn multiline_raw_prints_verbatim_at_level_one() {
    assert_eq!(
        fmt("function f() {\n    let s = r#\"a\nb\"#;\n}"),
        "function f() {\n    let s = r#\"a\nb\"#;\n}\n"
    );
}

#[test]
fn raw_embedded_quotes_print_at_level_one() {
    assert_eq!(
        fmt("function f() {\n    let q = r#\"she said \"never\"\"#;\n}"),
        "function f() {\n    let q = r#\"she said \"never\"\"#;\n}\n"
    );
}

#[test]
fn raw_hash_runs_pick_the_minimal_level() {
    // value `a"#b` needs level 2 — verbatim keeps it (and nothing
    // downgrades a fitting level anymore)
    assert_eq!(
        fmt("function f() {\n    let s = r##\"a\"#b\"##;\n}"),
        "function f() {\n    let s = r##\"a\"#b\"##;\n}\n"
    );
}

#[test]
fn raw_hash_levels_survive_verbatim() {
    // the author's hash level is spelling, not value — it survives
    // even when a lower level would fit
    assert_eq!(
        fmt("function f() {\n    let x = r#\"plain\"#;\n}"),
        "function f() {\n    let x = r#\"plain\"#;\n}\n"
    );
}

#[test]
fn multiline_fstr_prints_hash_form_with_real_newlines() {
    assert_eq!(
        fmt("function f() {\n    let t = f#\"line {x}\nmore\"#;\n}"),
        "function f() {\n    let t = f#\"line {x}\nmore\"#;\n}\n"
    );
}

#[test]
fn single_line_fstr_stays_level_zero() {
    assert_eq!(
        fmt("function f() {\n    let t = f\"a {x} b\";\n}"),
        "function f() {\n    let t = f\"a {x} b\";\n}\n"
    );
}

#[test]
fn fstr_escaped_newline_stays_escaped_level_zero() {
    // `f"a\nb"` spells the newline as an escape — the spelling
    // survives; NO promotion to the hash-leveled form
    assert_eq!(
        fmt("function f() {\n    let t = f\"a\\nb\";\n}"),
        "function f() {\n    let t = f\"a\\nb\";\n}\n"
    );
}

#[test]
fn fstr_chunk_bytes_stay_verbatim_interpolations_reprint() {
    // the interpolation source slice is printed VERBATIM — spacing and
    // comments inside `{ ... }` are not the formatter's business
    assert_eq!(
        fmt("function f() {\n    let t = f\"{ x }\";\n}"),
        "function f() {\n    let t = f\"{ x }\";\n}\n"
    );
    // escaped braces beside an interpolation survive byte-exact (`{{`
    // chunk bytes then the interpolation's lone opener)
    assert_eq!(
        fmt("function f() {\n    let x = 1;\n    let t = f\"{{{x}}}\";\n}"),
        "function f() {\n    let x = 1;\n    let t = f\"{{{x}}}\";\n}\n"
    );
    // adjacent interpolations, an empty template, and a comment inside
    // the interpolation stay verbatim
    assert_eq!(
        fmt("function f() {\n    let a = 1;\n    let b = 2;\n    let t = f\"{a}{ b /* c */ }\";\n    let e = f\"\";\n}"),
        "function f() {\n    let a = 1;\n    let b = 2;\n    let t = f\"{a}{ b /* c */ }\";\n    let e = f\"\";\n}\n"
    );
}

#[test]
fn interpolation_spans_print_verbatim_at_every_level() {
    // a comment inside the interpolation stays verbatim at every hash
    // level, including a multiline block comment at level >= 1
    assert_eq!(
        fmt("function f() {\n    let s = f\"{a /* c */}\";\n}"),
        "function f() {\n    let s = f\"{a /* c */}\";\n}\n"
    );
    for level in 1..=2 {
        let h = "#".repeat(level);
        let src = format!("function f() {{\n    let s = f{h}\"{{a /* one\n two */}}\"{h};\n}}");
        let want = format!("function f() {{\n    let s = f{h}\"{{a /* one\n two */}}\"{h};\n}}\n");
        assert_eq!(fmt(&src), want, "level {level}");
    }
    // a wide interpolation never receives a layout newline: the
    // enclosing let breaks instead, the interpolation stays one line
    let comment = "c".repeat(90);
    let src = format!("function f(a: int32) -> int32 {{ let s = f\"{{a /* {comment} */}}\"; s }}");
    let out = fmt(&src);
    assert!(
        out.contains(&format!("f\"{{a /* {comment} */}}\"")),
        "the interpolation stays one line: {out}"
    );
}

#[test]
fn multiline_literals_are_idempotent() {
    let src = "function f() {\n    let s = r#\"a\nb\"#;\n    let t = f#\"line {x}\nmore\"#;\n}";
    let once = fmt(src);
    assert_eq!(fmt(&once), once);
    // the verbatim spellings re-lex to themselves — idempotence holds
    let src = "function f() {\n    let a = 0xF8FAFCFFuint64;\n    let b = 2.50;\n    let c = 1e10float64;\n    let d = \"\\u000041\";\n    let t = f\"{{{x}}}\";\n}";
    let once = fmt(src);
    assert_eq!(fmt(&once), once);
}

// ---- parens / precedence ----

#[test]
fn grouping_parens_survive_where_flat_would_invert() {
    // `(1 + 2) * 3` — the parens ARE the tree
    assert_eq!(
        fmt("function f() {\n    let a = (1 + 2) * 3;\n}"),
        "function f() {\n    let a = (1 + 2) * 3;\n}\n"
    );
    // flat shapes stay bare
    assert_eq!(
        fmt("function f() {\n    let a = 1 + 2 * 3;\n}"),
        "function f() {\n    let a = 1 + 2 * 3;\n}\n"
    );
    // same-level rhs keeps its grouping
    assert_eq!(
        fmt("function f() {\n    let a = 10 - (2 + 3);\n}"),
        "function f() {\n    let a = 10 - (2 + 3);\n}\n"
    );
    assert_eq!(
        fmt("function f() {\n    let a = 10 - 2 - 3;\n}"),
        "function f() {\n    let a = 10 - 2 - 3;\n}\n"
    );
}

#[test]
fn unary_needs_parens_over_a_binary_operand() {
    // `-((1 * 2))` in the source is Unary(Mul) — printing `-1 * 2` would
    // parse to a DIFFERENT tree (Mul(Neg, ..)) — the printer re-parens
    let out = fmt("function f() {\n    let a = -(1 * 2);\n}");
    assert!(out.contains("-(1 * 2)"), "{out}");
}

#[test]
fn paren_group_on_a_record_literal_survives_every_postfix_role() {
    // a composite literal leaves the atom frame — the paren group is
    // the only way back into the postfix loop — so every postfix role
    // keeps it: the callee, the field, method and index receivers
    assert_eq!(
        fmt("function f() -> int32 { let x = (P { a: 1 }).a; x }"),
        "function f() -> int32 {\n    let x = (P { a: 1 }).a;\n    x\n}\n"
    );
    assert_eq!(
        fmt("function f() -> int32 { let x = (P { a: 1 }).m(); x }"),
        "function f() -> int32 {\n    let x = (P { a: 1 }).m();\n    x\n}\n"
    );
    assert_eq!(
        fmt("function f(i: int32) -> int32 { let x = (P { a: 1 })[i]; x }"),
        "function f(i: int32) -> int32 {\n    let x = (P { a: 1 })[i];\n    x\n}\n"
    );
    assert_eq!(
        fmt("function f(a: int32) -> int32 { let x = (P { a: 1 })(a); x }"),
        "function f(a: int32) -> int32 {\n    let x = (P { a: 1 })(a);\n    x\n}\n"
    );
}

#[test]
fn paren_group_on_array_repeat_and_tuple_survives() {
    // arrays, repeats and tuples leave the atom frame like a record
    // literal — their groups ride every postfix role
    assert_eq!(
        fmt("function f(a: int32, b: int32, i: int32) -> int32 { let x = ([a, b])[i]; x }"),
        "function f(a: int32, b: int32, i: int32) -> int32 {\n    let x = ([a, b])[i];\n    x\n}\n"
    );
    assert_eq!(
        fmt("function f(a: int32, i: int32) -> int32 { let x = ([a; 2])[i]; x }"),
        "function f(a: int32, i: int32) -> int32 {\n    let x = ([a; 2])[i];\n    x\n}\n"
    );
    assert_eq!(
        fmt("function f(a: int32, b: int32) -> int32 { let x = ([a, b]).length(); x }"),
        "function f(a: int32, b: int32) -> int32 {\n    let x = ([a, b]).length();\n    x\n}\n"
    );
    assert_eq!(
        fmt("function f(a: int32, b: int32, i: int32) -> int32 { let x = ((a, b))[i]; x }"),
        "function f(a: int32, b: int32, i: int32) -> int32 {\n    let x = ((a, b))[i];\n    x\n}\n"
    );
}

#[test]
fn paren_group_on_a_lambda_survives() {
    // a lambda's body is a full expression, so the bare spelling
    // swallows the postfix chain or the operator — the group is the
    // lambda's boundary in every constrained position
    assert_eq!(
        fmt("function f() -> int32 { let x = (function (x: int32) -> int32 { x })(1); x }"),
        "function f() -> int32 {\n    let x = (function (x: int32) -> int32 { x })(1);\n    x\n}\n"
    );
    assert_eq!(
        fmt("function f() -> int32 { let x = (function (x: int32) -> int32 { x }).a; x }"),
        "function f() -> int32 {\n    let x = (function (x: int32) -> int32 { x }).a;\n    x\n}\n"
    );
    assert_eq!(
        fmt("function f() -> int32 { let x = (function (x: int32) -> int32 { x }) + 1; x }"),
        "function f() -> int32 {\n    let x = (function (x: int32) -> int32 { x }) + 1;\n    x\n}\n"
    );
    assert_eq!(
        fmt("function f() -> int64 { let x = (function (a: int32) -> int32 { a }) as int64; x }"),
        "function f() -> int64 {\n    let x = (function (a: int32) -> int32 { a }) as int64;\n    x\n}\n"
    );
    assert_eq!(
        fmt("function f(a: boolean, b: boolean) -> boolean { let x = a < (function (b: boolean) -> boolean { b }); x }"),
        "function f(a: boolean, b: boolean) -> boolean {\n    let x = a < (function (b: boolean) -> boolean { b });\n    x\n}\n"
    );
}

#[test]
fn paren_group_on_unary_and_await_survives() {
    // a prefix wraps the whole postfix chain from its atom, so the
    // bare spelling re-nests: `-a.x` is Unary(Field) where `(-a).x`
    // is Field(Unary) — the group is the boundary
    assert_eq!(
        fmt("function f() -> int32 { let x = (-a).x; x }"),
        "function f() -> int32 {\n    let x = (-a).x;\n    x\n}\n"
    );
    assert_eq!(
        fmt("function f() -> boolean { let x = (!a).x; x }"),
        "function f() -> boolean {\n    let x = (!a).x;\n    x\n}\n"
    );
    assert_eq!(
        fmt("function f() -> int32 { let x = (await g()).x; x }"),
        "function f() -> int32 {\n    let x = (await g()).x;\n    x\n}\n"
    );
}

#[test]
fn level_six_operator_keeps_its_left_group() {
    // level 6 is not associative: the bare spelling either re-nests or
    // is rejected (`a < b < c`), so a level-6 left operand under a
    // level-6 operator keeps its group — the two pairs
    assert_eq!(
        fmt("function f() -> boolean { let x = (a < b) < c; x }"),
        "function f() -> boolean {\n    let x = (a < b) < c;\n    x\n}\n"
    );
    assert_eq!(
        fmt("function f() -> boolean { let x = (a < b) >= c; x }"),
        "function f() -> boolean {\n    let x = (a < b) >= c;\n    x\n}\n"
    );
}

#[test]
fn cast_keeps_its_group_before_a_less_than() {
    // in type position `<` opens generic arguments, so the bare
    // `a as int64 < b` feeds `< b` to the cast's type parse and dies —
    // the group is load-bearing for the parse itself
    assert_eq!(
        fmt("function f() -> boolean { let x = (a as int64) < b; x }"),
        "function f() -> boolean {\n    let x = (a as int64) < b;\n    x\n}\n"
    );
}

#[test]
fn the_type_vocabulary_prints_its_one_spelling() {
    // `__builtin_typeof T` — the folded identity value (the raw-id
    // word; the type-position `typeof` lane is gone, the word is an
    // ordinary identifier now). The spelling prints back exactly as
    // written.
    assert_eq!(
        fmt("function f() -> uint32 { let x = __builtin_typeof map<string, float64>; x }"),
        "function f() -> uint32 {\n    let x = __builtin_typeof map<string, float64>;\n    x\n}\n"
    );
}

#[test]
fn a_receiver_paren_is_kept_only_when_it_carries_meaning() {
    // a receiver chain re-associates left: `(q.b).c` and `q.b.c` are
    // the same tree, and so are `(k[i]).m()` and `k[i].m()` — those
    // groups drop. An operator receiver re-nests bare
    // (`h ^ b as uint32 .m()` is not the same chain), so those stay.
    assert_eq!(
        fmt("function f() -> int32 { let y = (q.b).c; y }"),
        "function f() -> int32 {\n    let y = q.b.c;\n    y\n}\n"
    );
    assert_eq!(
        fmt("function f(x: int64) -> int64 { let y = (k[i]).wrapping_add(x); y }"),
        "function f(x: int64) -> int64 {\n    let y = k[i].wrapping_add(x);\n    y\n}\n"
    );
    assert_eq!(
        fmt("function f(x: uint64) -> uint64 { let y = (b as uint64).wrapping_add(x); y }"),
        "function f(x: uint64) -> uint64 {\n    let y = (b as uint64).wrapping_add(x);\n    y\n}\n"
    );
    assert_eq!(
        fmt("function f() -> int32 { let y = (n - 11).wrapping_mul(5); y }"),
        "function f() -> int32 {\n    let y = (n - 11).wrapping_mul(5);\n    y\n}\n"
    );
}

// ---- [style] ----

#[test]
fn style_defaults_are_the_corpus_conventions() {
    let s = Style::default();
    assert_eq!(s.indent_width, 4);
    assert_eq!(s.max_width, 100);
}

#[test]
fn style_manifest_parses_and_validates() {
    let mut m = std::collections::BTreeMap::new();
    m.insert("indent_width".to_string(), "2".to_string());
    m.insert("max_width".to_string(), "60".to_string());
    m.insert("brand_new_knob".to_string(), "ignored".to_string()); // forward-compat
    let s = rut_fmt::style::from_manifest(&m).unwrap();
    assert_eq!(s.indent_width, 2);
    assert_eq!(s.max_width, 60);

    m.insert("indent_width".to_string(), "9".to_string());
    let err = rut_fmt::style::from_manifest(&m).expect_err("out of range refused");
    assert!(err.contains("indent_width"), "{err}");
    m.insert("indent_width".to_string(), "wide".to_string());
    let err = rut_fmt::style::from_manifest(&m).expect_err("non-decimal refused");
    assert!(err.contains("indent_width"), "{err}");
    m.insert("indent_width".to_string(), "2.0".to_string());
    assert!(
        rut_fmt::style::from_manifest(&m).is_err(),
        "decimal strings only — `2.0` is refused"
    );
}

#[test]
fn style_knobs_actually_color_the_output() {
    let src = "function f() {\n    let x = 1;\n}";
    let two = fmt_style(
        src,
        &Style {
            indent_width: 2,
            max_width: 100,
        },
    );
    assert!(two.contains("\n  let x = 1;"), "{two}");
}

// ---- the width law ----

#[test]
fn long_call_breaks_one_per_line_with_trailing_comma() {
    let out = fmt("function f() {\n    let x = a_very_long_function_name_deliberately_so(alpha, beta, gamma, delta, epsilon, zeta, eta, theta, iota, kappa, lambda, mu);\n}");
    assert!(
        out.contains("a_very_long_function_name_deliberately_so(\n"),
        "expected a broken arg list:\n{out}"
    );
    assert!(out.contains("mu,\n"), "expected a trailing comma:\n{out}");
}

#[test]
fn short_stays_flat() {
    assert_eq!(
        fmt("function f() {\n    let x = add(1, 2);\n}"),
        "function f() {\n    let x = add(1, 2);\n}\n"
    );
}

// ---- the primitive item ----

#[test]
fn full_name_primitives_and_suffixes_round_trip() {
    let src = "\
struct S {
    a: string;
    b: boolean;
    c: int8;
    d: int16;
    e: int32;
    f: int64;
    g: uint8;
    h: uint16;
    i: uint32;
    j: uint64;
    k: float32;
    l: float64;
}
function f() -> (uint8, int8, uint32, float32, float64) {
    let small = 10uint8;
    let neg = -128int8;
    let hex = 0xFF_uint32;
    let pi = 3.14float32;
    let big = 1e300float64;
    (small, neg, hex, pi, big)
}
";
    assert_eq!(fmt(src), src);
}

#[test]
fn old_primitive_words_are_ordinary_identifiers() {
    let src = "\
function f() -> int32 {
    let str = 1;
    let bool = true;
    let i32 = 3;
    let f64 = 4.0;
    let len = 5;
    let col = 6;
    str + i32
}
";
    assert_eq!(fmt(src), src);
}

#[test]
fn impl_mode_round_trips_a_primitive_int() {
    // a boot primitive is a TOP-LEVEL intrinsic item now — ambient by
    // kind, no visibility or modifier prefix beyond the `intrinsic`
    // linkage; the print re-derives nothing
    let src = "intrinsic primitive int32 {\n\
               function wrapping_add(self, y: int32) -> int32;\n\
               function checked_add(self, y: int32) -> (int32, boolean);\n\
               function from_code(n: uint32) -> string;\n\
               }\n";
    let out = format(src, &Style::default()).unwrap();
    assert_eq!(
        out,
        "intrinsic primitive int32 {\n    function wrapping_add(self, y: int32) -> int32;\n    function checked_add(self, y: int32) -> (int32, boolean);\n    function from_code(n: uint32) -> string;\n}\n"
    );
    // the round trip is exact
    assert_eq!(format(&out, &Style::default()).unwrap(), out);
}

#[test]
fn impl_mode_round_trips_a_generic_primitive() {
    // the keyed primitive's head carries its two type parameters
    let src = "intrinsic primitive map<K, V> {\n\
               function put(self, k: K, v: V) -> boolean;\n\
               function get(self, k: K) -> ?V;\n\
               }\n";
    let out = format(src, &Style::default()).unwrap();
    assert_eq!(
        out,
        "intrinsic primitive map<K, V> {\n    function put(self, k: K, v: V) -> boolean;\n    function get(self, k: K) -> ?V;\n}\n"
    );
    assert_eq!(format(&out, &Style::default()).unwrap(), out);
}

#[test]
fn impl_mode_round_trips_a_primitive_float() {
    // the float math surface re-prints verbatim — the bodies are
    // ordinary primitive members (builtin's `primitives.rut` shape)
    let src = "intrinsic primitive float64 {\n\
               function sqrt(self) -> float64;\n\
               function pow(self, y: float64) -> float64;\n\
               function atan2(self, x: float64) -> float64;\n\
               function fma(self, y: float64, z: float64) -> float64;\n\
               function signum(self) -> float64;\n\
               }\n";
    let out = format(src, &Style::default()).unwrap();
    assert_eq!(
        out,
        "intrinsic primitive float64 {\n    function sqrt(self) -> float64;\n    function pow(self, y: float64) -> float64;\n    function atan2(self, x: float64) -> float64;\n    function fma(self, y: float64, z: float64) -> float64;\n    function signum(self) -> float64;\n}\n"
    );
    assert_eq!(format(&out, &Style::default()).unwrap(), out);
}

#[test]
fn impl_mode_round_trips_the_intrinsic_surface() {
    // the engine linkage prints on fn/struct/primitive heads; the
    // struct keeps its bodiless members, the primitive its signatures
    let src = "export intrinsic function panic(message: string) -> nil;\n\
               \n\
               export intrinsic struct StackTrace {\n\
               public function length(self) -> int32;\n\
               }\n\
               \n\
               intrinsic primitive string {\n\
               function length(self) -> int32;\n\
               }\n";
    let out = format(src, &Style::default()).unwrap();
    assert_eq!(
        out,
        "export intrinsic function panic(message: string) -> nil;\n\nexport intrinsic struct StackTrace {\n    public function length(self) -> int32;\n}\n\nintrinsic primitive string {\n    function length(self) -> int32;\n}\n"
    );
    assert_eq!(format(&out, &Style::default()).unwrap(), out);
}

#[test]
fn round_trips_a_host_fn_row() {
    // a host row is an ordinary decl in any body file — the printer
    // reprints the bodiless signature with its `;`
    let src = "export host function string_len(s: string) -> int32;\n";
    let out = format(src, &Style::default()).unwrap();
    assert_eq!(out, src);
    assert_eq!(format(&out, &Style::default()).unwrap(), out);
}

#[test]
fn impl_mode_round_trips_a_bodiless_intrinsic() {
    // a bodiless `pub fn` is core's intrinsic surface — the printer
    // prints the signature with its `;`, never a body
    let src = "export function panic(message: string) -> nil;\n";
    let out = format(src, &Style::default()).unwrap();
    assert_eq!(out, src);
    assert_eq!(format(&out, &Style::default()).unwrap(), out);
}

// ---- block tails (the `}`-closed last statement: no `;`) ----

#[test]
fn fn_body_tail_prints_without_semicolon() {
    assert_eq!(
        fmt("function f() -> int32 { 5 }"),
        "function f() -> int32 {\n    5\n}\n"
    );
}

#[test]
fn tail_after_statements_round_trips() {
    let src = "function f() -> int32 {\n    let a = 1;\n    a + a\n}\n";
    assert_eq!(fmt(src), src);
}

#[test]
fn tail_comments_ride_the_tail_element() {
    // a leading run drains own-line before the tail; a trailing run
    // rides its line — the tail has the statement hooks, minus the `;`
    let src = "function f() -> int32 {\n    // leading\n    5 // trail\n}\n";
    assert_eq!(fmt(src), src);
}

#[test]
fn lambda_block_tail_prints_inline() {
    assert_eq!(
        fmt("function f() -> int32 { let g: function() -> int32 = function () -> int32 { 4 }; g }"),
        "function f() -> int32 {\n    let g: function() -> int32 = function () -> int32 { 4 };\n    g\n}\n"
    );
}

#[test]
fn when_arm_block_tails_print_inline() {
    // the arm blocks' tails stay flat (no `;` inside the arm braces)
    assert_eq!(
        fmt("function f(x: int32) -> int32 { let w = when (x) { 0 -> { 1 }, else -> { 2 } }; w }"),
        "function f(x: int32) -> int32 {\n    let w =\n        when (x) {\n            0 -> { 1 },\n            else -> { 2 },\n        };\n    w\n}\n"
    );
}

#[test]
fn statement_if_with_tail_arms_prints_multiline() {
    assert_eq!(
        fmt("function fact(n: int32) -> int32 { if (n <= 1) { 1 } else { n * fact(n - 1) } }"),
        "function fact(n: int32) -> int32 {\n    if (n <= 1) {\n        1\n    } else {\n        n * fact(n - 1)\n    }\n}\n"
    );
}

// ---- async blocks ----

#[test]
fn an_async_block_keeps_its_tail_through_formatting() {
    // the mint's tail is the block's VALUE — the arm used to print the
    // statements and drop the tail (`async { 1 + 2 }` → `async { }`).
    // The formatted output's dump must hold the whole
    // `Block { stmts: [], tail: Binary }`.
    let out = fmt("function f() {\n    let x = async { 1 + 2 };\n}");
    let p = parse_with_recover(out, &mut Interner::new());
    assert!(
        p.ast().is_clean(),
        "the formatted text must reparse clean: {:?}",
        p.ast().errors()
    );
    let dump = rut_ast::AstPrinter::text_of(&p);
    let body = dump
        .split("AsyncBlock")
        .nth(1)
        .expect("the AsyncBlock must be in the dump");
    let (_, after_stmts) = body
        .split_once("stmts:")
        .expect("the body's Block dumps its stmts");
    let (between, after_tail) = after_stmts
        .split_once("tail:")
        .expect("the tail must survive formatting");
    assert!(
        !between.contains('@'),
        "the async body must hold no statements:\n{dump}"
    );
    assert!(
        after_tail.contains("Binary"),
        "the tail must be the `1 + 2` binary:\n{dump}"
    );
}

#[test]
fn an_async_block_is_idempotent() {
    // the arm never advanced `passed` past the block's `{`, so a second
    // pass inserted an empty line after `async {` (ground truth 9)
    let src = "function f() {\n    let f = async { a = 1; a };\n}";
    let once = fmt(src);
    assert_eq!(fmt(&once), once, "fmt(fmt(x)) != fmt(x)");
    assert!(
        !once.contains("async {\n\n"),
        "an empty line after `async {{`:\n{once}"
    );
}

// ---- if expressions (the atom beside `when`) ----

#[test]
fn if_expression_in_let_prints_like_the_statement_spelling() {
    // one spelling for both forms; the arms ride the let's flat window
    assert_eq!(
        fmt("function f(c: boolean) -> int32 { let x = if (c) { 1 } else { 2 }; x }"),
        "function f(c: boolean) -> int32 {\n    let x = if (c) { 1 } else { 2 };\n    x\n}\n"
    );
}

#[test]
fn if_expression_chain_and_operand_shapes() {
    // the else-if chain keeps the statement grammar's spelling
    assert_eq!(
        fmt("function f(a: boolean, b: boolean) -> int32 { let x = if (a) { 1 } else if (b) { 2 } else { 3 }; x }"),
        "function f(a: boolean, b: boolean) -> int32 {\n    let x = if (a) { 1 } else if (b) { 2 } else { 3 };\n    x\n}\n"
    );
    // a binary operand needs no parens (prefix form, no ambiguity)
    assert_eq!(
        fmt("function f(c: boolean) -> int32 { let x = 1 + if (c) { 2 } else { 3 }; x }"),
        "function f(c: boolean) -> int32 {\n    let x = 1 + if (c) { 2 } else { 3 };\n    x\n}\n"
    );
    // as a call argument the argument list's own break law applies
    assert_eq!(
        fmt("function g(v: int32) -> int32 { v } function f(c: boolean) -> int32 { g(if (c) { 1 } else { 2 }) }"),
        "function g(v: int32) -> int32 {\n    v\n}\nfunction f(c: boolean) -> int32 {\n    g(\n        if (c) {\n            1\n        } else {\n            2\n        },\n    )\n}\n"
    );
}

#[test]
fn statement_if_trailing_semicolon_normalizes_away() {
    // the `;` after the statement form only ever discards; the printer
    // prints statement-ifs without one (round-trip stable)
    let once = fmt("function f(c: boolean) -> int32 { if (c) { 1 } else { 2 }; 0 }");
    assert_eq!(
        once,
        "function f(c: boolean) -> int32 {\n    if (c) {\n        1\n    } else {\n        2\n    }\n    0\n}\n"
    );
    assert_eq!(fmt(&once), once, "idempotent");
}

// ---- loop headers + the const head ----

#[test]
fn loop_header_const_survives_parse_fmt_parse() {
    // the const head prints verbatim: `for (const t of xs)` (the
    // per-iteration opt-out) and `const x = ..;` (the binding head) —
    // a field-write target prints bare (`t.x = 1;`: the parser takes
    // whatever operand stood left of `=`, so the bare and the
    // parenthesized spellings are the same `Assign`, and the group
    // drops), and a write through a const binding prints untouched
    // (shallow by law)
    let of_once = fmt("function f(xs: Vec<int32>) -> nil { for (const t of xs) { t.x = 1; } }");
    assert_eq!(
        of_once,
        "function f(xs: Vec<int32>) -> nil {\n    for (const t of xs) {\n        t.x = 1;\n    }\n}\n"
    );
    assert_eq!(fmt(&of_once), of_once, "idempotent");

    let head_once = fmt("function f() -> nil { const x: int32 = 1; x; }");
    assert_eq!(
        head_once,
        "function f() -> nil {\n    const x: int32 = 1;\n    x;\n}\n"
    );
    assert_eq!(fmt(&head_once), head_once, "idempotent");

    let c_once = fmt("function f(n: int32) -> nil { for (let i = 0; i < n; i += 1) { } }");
    assert_eq!(
        c_once,
        "function f(n: int32) -> nil {\n    for (let i = 0; i < n; i += 1) {\n    }\n}\n"
    );
    assert_eq!(fmt(&c_once), c_once, "idempotent");
}

#[test]
fn plain_headers_print_exactly_as_before() {
    // the unflagged spellings are byte-identical to the pre-`const` printer
    assert_eq!(
        fmt("function f(xs: Vec<int32>) -> nil { for (let t of xs) { } }"),
        "function f(xs: Vec<int32>) -> nil {\n    for (let t of xs) {\n    }\n}\n"
    );
    assert_eq!(
        fmt("function f(n: int32) -> nil { for (let i = 0; i < n; i += 1) { } }"),
        "function f(n: int32) -> nil {\n    for (let i = 0; i < n; i += 1) {\n    }\n}\n"
    );
    assert_eq!(
        fmt("function f() -> nil { let x = 1; x; }"),
        "function f() -> nil {\n    let x = 1;\n    x;\n}\n"
    );
}

// ---- refusal ----

#[test]
fn a_source_with_diags_is_refused_never_guessed() {
    let ds = format("function f( {", &Style::default());
    let err = ds.expect_err("a non-clean tree is refused");
    assert!(!err.is_empty(), "the refusal carries diagnostics");
    assert!(
        err.iter()
            .any(|d| d.message.contains("unclosed") || d.message.contains("expected")),
        "the refusal names the parse fault: {err:?}"
    );
    // the unclosed-brace input keeps its bytes: fmt never guesses a closer
    let src = "offer function main() {\n    let x = 1;\n";
    let err = format(src, &Style::default()).expect_err("unclosed brace refused");
    assert!(
        err.iter().any(|d| d.message.contains("unclosed `{`")),
        "the refusal names the missing `}}`: {err:?}"
    );
}

// ---- the postfix assert `e!` ----

/// the assert's reprint: the operand rides the paren struct (an
/// operator child keeps its group, a postfix child never does), the
/// `!` trails tight, and every spelling is idempotent
#[test]
fn postfix_assert_reprints() {
    // bare postfix children: no parens ever
    for (src, want) in [
        (
            "function f() -> nil { let v = t!; }",
            "function f() -> nil {\n    let v = t!;\n}\n",
        ),
        (
            "function f() -> nil { let v = t!!; }",
            "function f() -> nil {\n    let v = t!!;\n}\n",
        ),
        (
            "function f() -> nil { let v = t!.m(); }",
            "function f() -> nil {\n    let v = t!.m();\n}\n",
        ),
        (
            "function f() -> nil { let v = a[i]!; }",
            "function f() -> nil {\n    let v = a[i]!;\n}\n",
        ),
        (
            "function f() -> nil { let v = m(1)!; }",
            "function f() -> nil {\n    let v = m(1)!;\n}\n",
        ),
        (
            "function f() -> nil { let v = f!(0); }",
            "function f() -> nil {\n    let v = f!(0);\n}\n",
        ),
    ] {
        let out = fmt(src);
        assert_eq!(out, want, "`{src}`");
        assert_eq!(fmt(&out), out, "`{src}`: NOT idempotent");
    }

    // an operator child keeps its group: `(a + b)!`, `(-a)!` — the
    // bare spelling would re-nest the `!` inside the operator
    // (`a + b!`, `-a!`)
    for (src, want) in [
        (
            "function f() -> nil { let v = (a + b)!; }",
            "function f() -> nil {\n    let v = (a + b)!;\n}\n",
        ),
        (
            "function f() -> nil { let v = (-a)!; }",
            "function f() -> nil {\n    let v = (-a)!;\n}\n",
        ),
        (
            "function f() -> nil { let v = (a as int64)!; }",
            "function f() -> nil {\n    let v = (a as int64)!;\n}\n",
        ),
        (
            "function f() -> nil { let v = (await f())!; }",
            "function f() -> nil {\n    let v = (await f())!;\n}\n",
        ),
    ] {
        let out = fmt(src);
        assert_eq!(out, want, "`{src}`");
        assert_eq!(fmt(&out), out, "`{src}`: NOT idempotent");
    }
}

/// the tree is preserved across the reprint: fmt's output re-parses to
/// the same span-free shape (the semantic_equiv law, one cell)
#[test]
fn postfix_assert_reprint_preserves_the_tree() {
    let src = "function f() -> nil { let v = (a + b)!.m(1)!; }";
    let out = fmt(src);
    let in_doc = parse_with_recover(src.to_string(), &mut Interner::new());
    let out_doc = parse_with_recover(out.clone(), &mut Interner::new());
    assert!(
        in_doc.ast().is_clean() && out_doc.ast().is_clean(),
        "both sides parse clean"
    );
    let want = span_free(&AstPrinter::text_of(&in_doc));
    let got = span_free(&AstPrinter::text_of(&out_doc));
    assert_eq!(got, want, "the tree changed under formatting");
}
