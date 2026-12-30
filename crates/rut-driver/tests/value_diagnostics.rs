//! Value diagnostics: incompatible equality names both types and says
//! comparisons need the same type, mixed `?T`/`T` equality names the
//! optional-compare fix instead of a deref hint, non-equality
//! arithmetic/bit operators keep their equal-width wording for numeric
//! mismatches, and non-numeric arithmetic names the found type.

mod common;

fn compile(src: &str) -> common::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.msg)],
            program: None,
        },
    }
}

fn diags_of(src: &str) -> Vec<String> {
    compile(src)
        .diags
        .into_iter()
        .map(|d| d.msg)
        .collect::<Vec<_>>()
}

fn one_diag(src: &str) -> String {
    let ds = diags_of(src);
    assert_eq!(ds.len(), 1, "want exactly one diagnostic: {ds:?}");
    ds.into_iter().next().expect("one diagnostic")
}

#[test]
fn bytes_and_str_equality_says_same_type() {
    for (op, body) in [
        (
            "==",
            "let b = bytes::from([1]); let s = \"a\"; let x = b == s;",
        ),
        (
            "!=",
            "let b = bytes::from([1]); let s = \"a\"; let x = b != s;",
        ),
    ] {
        let src = format!("offer function main() -> nil {{ {body} }}");
        let msg = one_diag(&src);
        assert_eq!(
            msg, "cannot compare `bytes` with `str` — operands must have the same type",
            "operator {op}: {msg}"
        );
    }
}

#[test]
fn mixed_optional_and_required_equality_names_the_optional_compare_fix() {
    for op in ["==", "!="] {
        for (decl, expr) in [
            (
                "let o: ?i32 = 1; let t: i32 = 1;",
                format!("let x = o {op} t;"),
            ),
            (
                "let o: ?i32 = 1; let t: i32 = 1;",
                format!("let x = t {op} o;"),
            ),
        ] {
            let src = format!("offer function main() -> nil {{ {decl} {expr} }}");
            let msg = one_diag(&src);
            assert_eq!(
                msg, "mixed optional compare — spell `p! == t` or compare the optional with `nil`",
                "operator {op}, expression {expr}: {msg}"
            );
        }
    }
}

#[test]
fn nested_expected_peel_inside_equality_rhs_keeps_the_assert_demand() {
    let src = "\
function takes(v: i32) -> i32 { return v; }
offer function main() -> nil {
    let x: i32 = 1;
    let o: ?i32 = 2;
    let ok = x == takes(o);
}
";
    let msg = one_diag(src);
    assert_eq!(
        msg,
        "`?i32` derefs only through `!` — spell the assert (`v!`)"
    );
}

#[test]
fn non_equality_arithmetic_and_bit_width_wording_is_unchanged() {
    for (op, want) in [
        (
            "+",
            "operands must have equal width: `i32` vs `u8` — convert first",
        ),
        (
            "&",
            "operands must have equal width: `i32` vs `u8` — convert first",
        ),
    ] {
        let src = format!(
            "offer function main() -> nil {{ let x: i32 = 1; let y: u8 = 2; let z = x {op} y; }}"
        );
        let msg = one_diag(&src);
        assert_eq!(msg, want, "operator {op}: {msg}");
    }
    let arithmetic = "offer function main() -> nil { let x = 1 + true; }";
    assert_eq!(
        one_diag(arithmetic),
        "arithmetic needs numbers — found `bool`"
    );
}
