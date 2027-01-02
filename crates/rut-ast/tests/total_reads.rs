//! The printer's total read: the printer walks every parser-accepted
//! tree completely (no depth truncation) — 16- and 20-deep nested
//! lambdas print whole, every lambda row present, no truncation
//! placeholder. (The bindings and name-inventory reads that rode this
//! suite moved to the LSP's per-file records — `hover`/
//! `references` envelope pins re-home their laws.)

mod common;

use common::parse;

use rut_ast::AstPrinter;

#[test]
fn nested_lambdas_are_printed_completely() {
    for n in [16usize, 20] {
        let mut body = format!("l{}", n - 1);
        for i in (0..n).rev() {
            body = if i + 1 == n {
                format!("function (p{i}: int32) -> int32 {{\n    let l{i} = p{i};\n    {body}\n}}")
            } else {
                format!(
                    "function (p{i}: int32) -> int32 {{\n    let l{i} = p{i};\n    let next{i} = {body};\n    l{i}\n}}"
                )
            };
        }
        let src = format!("const f = {body};\n");
        let (doc, diags) = parse(&src);
        assert!(
            diags.is_empty(),
            "{n} nested lambdas parse clean: {diags:?}"
        );

        // printer: every lambda row present, no truncation placeholder
        let json = AstPrinter::json_of(&doc);
        assert!(
            !json.contains("truncated"),
            "{n}: printer never truncates: {json}"
        );
        assert_eq!(
            json.matches("\"kind\":\"Lambda\"").count(),
            n,
            "{n}: every lambda row printed"
        );
        assert!(
            json.contains(&format!("\"l{}\"", n - 1)),
            "{n}: innermost local printed: {json}"
        );
    }
}
