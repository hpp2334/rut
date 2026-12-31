//! Comment attachment law: a comment stays with the syntactic
//! container/gap it occupies — trailing comments stay on their token,
//! own-line comments stay at the enclosing container level, and a
//! comment inside an empty arm/block never migrates into the next arm.

use rut_ast::Interner;
use rut_fmt::{format, Style};

fn fmt(src: &str) -> String {
    format(src, &Style::default()).unwrap_or_else(|ds| panic!("refused: {}", ds[0].message))
}

fn assert_clean_and_idempotent(src: &str, out: &str) {
    let parsed = rut_ast::parser::parse_with_recover(out.to_string(), &mut Interner::new());
    assert!(
        parsed.ast().is_clean(),
        "formatted text does not parse clean: {:?}\n{out}",
        parsed.ast().errors()
    );
    assert_eq!(fmt(out), out, "formatting is not idempotent:\n{out}");
    assert!(!src.is_empty());
}

const COMMENTBUG: &str = "\
function f(x: int32) -> int32 {
    when (x) {
        0 -> { // [zero open]
            // [zero body]
        }, // [zero close]
        else -> { let z = 1; },
    }
    return 0;
}

offer function main() { let v = f(1); }
";

#[test]
fn commentbug_arm_comments_stay_in_the_zero_arm() {
    let out = fmt(COMMENTBUG);
    let zero_open = out.find("[zero open]").expect("zero open marker");
    let zero_body = out.find("[zero body]").expect("zero body marker");
    let zero_close = out.find("[zero close]").expect("zero close marker");
    let else_arm = out.find("else ->").expect("else arm");
    assert!(
        zero_open < zero_body && zero_body < zero_close && zero_close < else_arm,
        "zero-arm comments escaped into else:\n{out}"
    );
    assert!(
        out.contains("0 -> { // [zero open]"),
        "open comment stays on the arm brace:\n{out}"
    );
    assert!(
        out.contains("// [zero body]"),
        "body comment stays in the block:\n{out}"
    );
    assert!(
        out.contains("}, // [zero close]"),
        "close comment stays on the arm's comma:\n{out}"
    );
    assert!(
        out.contains("else -> { let z = 1; },"),
        "the else arm stays flat:\n{out}"
    );
    assert_clean_and_idempotent(COMMENTBUG, &out);
}

const COMMENTS2: &str = "\
// [c1] top
function f(a: int32) -> int32 {
    // [c2] before let
    let x = a /* [c3] inline after a */ + 1; // [c4] trailing let
    if (x > 0) { // [c5] after open brace
        // [c6] sole body line comment
    } // [c7] after closing brace
    let y = [
        1, // [c8] first
        // [c9] between elements
        2
        // [c10] before close bracket
    ];
    when (x) {
        0 -> { // [c11] arm open
            // [c12] arm body
        }, // [c13] after arm
        else -> { let z = 1; }, // [c14] else arm
    }
    return y[0] + 0
        // [c15] trailing return comment
    ;
}
offer function main() { let v = f(1); }
// [c16] eof
";

fn marker(out: &str, m: &str) -> usize {
    out.find(&format!("[{m}]"))
        .unwrap_or_else(|| panic!("missing marker [{m}] in:\n{out}"))
}

#[test]
fn comments2_all_sixteen_markers_stay_in_their_source_containers() {
    let out = fmt(COMMENTS2);
    for i in 1..=16 {
        let _ = marker(&out, &format!("c{i}"));
    }
    // c1 header; c2/c3/c4 in the `let x` statement
    let fn_f = out.find("function f").unwrap();
    assert!(marker(&out, "c1") < fn_f, "{out}");
    let let_x = out.find("let x").unwrap();
    let let_y = out.find("let y").unwrap();
    for m in ["c2", "c3", "c4"] {
        let p = marker(&out, m);
        assert!(let_x <= p || m == "c2", "{m} escaped let x:\n{out}");
        assert!(if m == "c2" { p < let_x } else { p < let_y }, "{m}:\n{out}");
    }
    assert!(
        out.contains("let x = a /* [c3] inline after a */ + 1; // [c4] trailing let"),
        "inline/trailing comments stay on their tokens:\n{out}"
    );
    // c5/c6 inside the if block, c7 trailing on its close
    let if_open = out.find("if (x > 0) { // [c5] after open brace").unwrap();
    let c6 = marker(&out, "c6");
    let c7 = marker(&out, "c7");
    assert!(if_open < c6 && c6 < c7 && c7 < let_y, "{out}");
    // c8/c9/c10 inside the array literal
    let arr_open = out[let_y..].find('[').unwrap() + let_y;
    let arr_close = out[arr_open..].find("];").unwrap() + arr_open;
    for m in ["c8", "c9", "c10"] {
        let p = marker(&out, m);
        assert!(arr_open < p && p < arr_close, "{m} escaped array:\n{out}");
    }
    // c11/c12 inside the zero arm block, c13 after its comma, c14 on else
    let when = out.find("when (x) {").unwrap();
    let zero = out.find("0 -> {").unwrap();
    let else_arm = out.find("else ->").unwrap();
    let when_close = out[else_arm..].find("}\n").unwrap() + else_arm;
    for m in ["c11", "c12", "c13"] {
        let p = marker(&out, m);
        assert!(zero < p && p < else_arm, "{m} escaped the zero arm:\n{out}");
    }
    assert!(when < zero, "{out}");
    let c14 = marker(&out, "c14");
    assert!(else_arm < c14 && c14 < when_close, "{out}");
    // c15 stays in the function body after the return; c16 at EOF
    let ret = out.find("return y[0] + 0").unwrap();
    let c15 = marker(&out, "c15");
    let c16 = marker(&out, "c16");
    assert!(ret < c15 && c15 < c16, "{out}");
    assert!(out.trim_end().ends_with("// [c16] eof"), "{out}");
    assert!(
        out.contains("else -> { let z = 1; }, // [c14] else arm"),
        "the else arm stays flat with its trailing comment:\n{out}"
    );
    assert_clean_and_idempotent(COMMENTS2, &out);
}

#[test]
fn comment_after_arm_comma_stays_at_arm_list_level() {
    let src = "function f(x: int32) -> int32 {\n    when (x) {\n        0 -> { 0 },\n        // before one\n        1 -> { 1 }, // after one\n        2 -> { 2 },\n    }\n}\n";
    let out = fmt(src);
    let before_one = out.find("// before one").unwrap();
    let one = out.find("1 ->").unwrap();
    let after_one = out.find("// after one").unwrap();
    let two = out.find("2 ->").unwrap();
    assert!(
        before_one < one && one < after_one && after_one < two,
        "arm comments stay between their neighbours:\n{out}"
    );
    assert!(out.contains("1 -> { 1 }, // after one"), "{out}");
    assert_clean_and_idempotent(src, &out);
}

#[test]
fn comment_inside_an_empty_block_is_drained_by_the_block_close() {
    let src = "function f() {\n    // [empty inner]\n}\n";
    let out = fmt(src);
    let open = out.find("function f() {").unwrap();
    let inner = out.find("// [empty inner]").unwrap();
    let close = out.find('}').unwrap();
    assert!(open < inner && inner < close, "{out}");
    assert_clean_and_idempotent(src, &out);
}
