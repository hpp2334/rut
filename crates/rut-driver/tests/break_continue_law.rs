//! Outside-loop `break`/`continue` is one located compile diagnostic on the
//! statement-error path (exit 1), never a recorder-slice panic.

mod common;
use rut_driver::Diag;

fn diags(src: &str) -> Vec<Diag> {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile()
    {
        Ok(c) => c.diags().to_vec(),
        Err(e) => vec![common::test_diag(e.message)],
    }
}

fn one_outside(src: &str, word: &str, at_src: &str) -> Diag {
    let ds = diags(src);
    let ms: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
    assert_eq!(ds.len(), 1, "expected one diagnostic, got {ms:?}");
    let d = ds.into_iter().next().expect("one diag");
    assert_eq!(d.message, format!("`{word}` outside a loop"));
    let at = src.find(at_src).expect("offending token") as u32;
    assert_eq!((d.start, d.end), (at, at + at_src.len() as u32), "span");
    d
}

#[test]
fn break_directly_in_main_is_one_diagnostic() {
    one_outside(
        r#"
offer function main() -> nil {
    break;
}
"#,
        "break",
        "break;",
    );
}

#[test]
fn continue_directly_in_main_is_one_diagnostic() {
    one_outside(
        r#"
offer function main() -> nil {
    continue;
}
"#,
        "continue",
        "continue;",
    );
}

#[test]
fn break_inside_if_outside_a_loop_is_one_diagnostic() {
    one_outside(
        r#"
offer function main() -> nil {
    if (true) {
        break;
    }
}
"#,
        "break",
        "break;",
    );
}

#[test]
fn continue_inside_if_outside_a_loop_is_one_diagnostic() {
    one_outside(
        r#"
offer function main() -> nil {
    if (true) {
        continue;
    }
}
"#,
        "continue",
        "continue;",
    );
}

#[test]
fn break_inside_when_arm_outside_a_loop_is_one_diagnostic() {
    one_outside(
        r#"
offer function main() -> nil {
    when (true) {
        true -> { break; },
        else -> nil,
    }
}
"#,
        "break",
        "break;",
    );
}

#[test]
fn continue_inside_when_arm_outside_a_loop_is_one_diagnostic() {
    one_outside(
        r#"
offer function main() -> nil {
    when (true) {
        true -> { continue; },
        else -> nil,
    }
}
"#,
        "continue",
        "continue;",
    );
}
