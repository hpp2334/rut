//! The analysis envelope's gate — the sync lane's `{diags, tokens,
//! symbols}` answer, driven through the public `Lsp` the way the
//! extension calls it. Pins: the parse lane's diags (severity, source,
//! range), the delta token stream's decode, the check lane's merge
//! (the stamped doc compiles with its dep closure; an unstamped one
//! stays parse-only; a parse error is never doubled), and the span-0
//! refusal's silence.

use serde_json::Value;

mod common;

use common::*;

/// the parsed diags' (message-contains, line) rows
fn diag_rows(a: &Value) -> Vec<(String, i64)> {
    a["diags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["message"].as_str().unwrap_or_default().to_string(),
                d["range"]["start"]["line"].as_i64().unwrap_or(-1),
            )
        })
        .collect()
}

#[test]
fn analyze_end_to_end() {
    let mut s = S::boot();
    let uri = "file:///t/x.rut";
    let a = s.analyze(uri, "offer function main() -> nil {\n    let x = ;\n}\n");
    let diags = a["diags"].as_array().unwrap();
    assert!(!diags.is_empty(), "parse error must surface: {a}");
    assert_eq!(diags[0]["severity"], 1, "ERROR severity: {}", diags[0]);
    assert_eq!(diags[0]["source"], "rut", "{}", diags[0]);

    let clean = s.analyze(uri, "enum Color { Red }\n");
    assert!(clean["diags"].as_array().unwrap().is_empty(), "{clean}");
    let syms = clean["symbols"].as_array().unwrap();
    assert_eq!(syms.len(), 1, "{clean}");
    assert_eq!(syms[0]["name"], "Color");
    assert_eq!(syms[0]["kind"], sk::ENUM, "{}", syms[0]);
}

#[test]
fn the_delta_stream_decodes_onto_real_text() {
    // every token's absolute (line, char, len) must land on the exact
    // text it classified — the decode half of the wire contract
    let mut s = S::boot();
    let src = "enum Color { Red }\nfunction f(x: int32) -> nil {}\n";
    let uri = "file:///t/delta.rut";
    let a = s.analyze(uri, src);
    let toks = decode_tokens(src, &a);
    assert!(!toks.is_empty());
    for t in &toks {
        assert!(!t.text.is_empty(), "empty token at {}:{}", t.line, t.ch);
        assert!(
            t.text.chars().all(|c| !c.is_whitespace()),
            "token must not span whitespace: {t:?}"
        );
    }
    // spot the decode against known structs: the enum decl + member
    assert_eq!(types_of(&toks, "Color"), vec![t::ENUM], "{toks:?}");
    assert_eq!(types_of(&toks, "Red"), vec![t::ENUM_MEMBER], "{toks:?}");
    assert_eq!(types_of(&toks, "f"), vec![t::FUNCTION], "{toks:?}");
}

#[test]
fn export_re_export_classifies_as_the_keyword() {
    // `export { helper } from "util"` — the re-export prefix: `export`
    // is a reserved keyword, the specifier is a string token, and the
    // re-exported leaf keeps the cap-law struct
    let mut s = S::boot();
    let src = "export { helper } from \"util\";\n";
    let a = s.analyze("file:///t/pubuse.rut", src);
    let toks = decode_tokens(src, &a);
    assert_eq!(types_of(&toks, "export"), vec![t::KEYWORD], "{toks:?}");
    assert_eq!(types_of(&toks, "from"), vec![t::KEYWORD], "{toks:?}");
    assert_eq!(types_of(&toks, "\"util\""), vec![t::STRING], "{toks:?}");
    assert_eq!(types_of(&toks, "helper"), vec![t::FUNCTION], "{toks:?}");
}

#[test]
fn one_grammar_every_uri() {
    // ONE grammar for every document: `host fn` rows are ordinary
    // declarations beside ordinary source — the same file parses the
    // same at any uri, there is no declaration mode.
    let mut s = S::boot();
    let rows = "export host function ping() -> nil;\n";
    let a = s.analyze("file:///t/plugin.rut", rows);
    assert!(
        a["diags"].as_array().unwrap().is_empty(),
        "host rows parse clean in any file: {a}"
    );
    let b = s.analyze("file:///t/net/index.rut", rows);
    assert!(
        b["diags"].as_array().unwrap().is_empty(),
        "the uri spelling decides nothing: {b}"
    );
    // a struct with bodies is ordinary source everywhere
    let impl_class = "struct Box {\n    function make() -> int32 { return 0; }\n}\n";
    let c = s.analyze("file:///t/index.rut", impl_class);
    assert!(
        c["diags"].as_array().unwrap().is_empty(),
        "the struct is ordinary source: {c}"
    );
}

#[test]
fn no_package_context_is_parse_only_and_a_parse_error_is_never_doubled() {
    // the merge law through one door: the SAME broken text answers the
    // parse set unstamped (no package graph assembles), and the check
    // lane adds nothing when it IS stamped (the re-parse's duplicates
    // collapse — true duplicates only)
    let mut s = S::boot();
    let bad = "function main() -> nil {\n    let x = ;\n}\n";
    let plain = s.analyze("file:///ws/plain.rut", bad);
    let n = plain["diags"].as_array().unwrap().len();
    assert!(n > 0, "the parse error surfaces: {plain}");

    // stamped (the uri's stamp names its package — opening adopts
    // what the index lane laid down): the checker runs,
    // the merge collapses the re-parsed duplicates onto the parse set
    let app_uri = "file:///ws/dbl/app/index.rut";
    s.index_file_at(app_uri, bad, Some("dbl"), "index.rut");
    let merged = s.analyze(app_uri, bad);
    assert_eq!(
        merged["diags"].as_array().unwrap().len(),
        n,
        "the check lane adds nothing to a parse-error doc: {merged}"
    );
}

#[test]
fn check_enabled_doc_maps_lir_diags_to_ranges() {
    // the diagnosis pair over the stamped chain, with the exact
    // editor ranges: an assignment node ends at its VALUE (the `;` is
    // the statement's terminator), and the missing-field flag sits at
    // the literal's line
    let mut s = S::boot();
    let dep = "export struct Task {\n    public id: uint32;\n}\n";
    s.index_file_at(
        "file:///ws/rng/kit/index.rut",
        dep,
        Some("kit"),
        "index.rut",
    );
    let uri = "file:///ws/rng/app/index.rut";
    let doc =
        "import { Task } from \"kit\";\nfunction main() -> nil {\n    let checked: string = \" \";\n    checked = true;\n}\n";
    s.index_file_at(uri, doc, Some("app"), "index.rut");
    let a = s.analyze(uri, doc);
    let diags = a["diags"].as_array().unwrap();
    let mismatch = diags
        .iter()
        .find(|d| {
            d["message"]
                .as_str()
                .unwrap_or("")
                .contains("assignment type mismatch")
        })
        .unwrap_or_else(|| panic!("no assignment-mismatch diag: {a}"));
    assert_eq!(mismatch["source"], "rut", "{mismatch}");
    // the range covers the offending assignment — start at `checked`,
    // end at the value (not the `;`)
    let want_lo = byte_of(doc, "checked = true", 1);
    let want_hi = want_lo + "checked = true".len() as u32;
    assert_eq!(
        span_of(doc, mismatch),
        (want_lo as usize, want_hi as usize),
        "{mismatch}"
    );

    // half two: the missing record field flags at the literal
    let dep = "export struct Task {\n    public id: uint32;\n    public title: string;\n}\n";
    s.index_file_at(
        "file:///ws/rng/taskkit/index.rut",
        dep,
        Some("taskkit"),
        "index.rut",
    );
    let doc = "import { Task } from \"taskkit\";\nfunction main() -> nil {\n    let t = Task { title: \"x\" };\n}\n";
    let uri = "file:///ws/rng/app2/index.rut";
    s.index_file_at(uri, doc, Some("app2"), "index.rut");
    let a = s.analyze(uri, doc);
    let missing = a["diags"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| {
            d["message"]
                .as_str()
                .unwrap_or("")
                .contains("`id` is missing")
        })
        .unwrap_or_else(|| panic!("no missing-field diag: {a}"));
    assert_eq!(
        missing["range"]["start"]["line"], 2,
        "the Task literal's line: {missing}"
    );
}

#[test]
fn unattributable_spans_skip() {
    // a cyclic use between two dep groups is the graph walk's span-0
    // refusal — it must not light up anywhere: the merge degrades to
    // the parse set (clean here), never a misplaced squiggle
    let mut s = S::boot();
    s.index_file_at(
        "file:///ws/cyc/app/src/a.rut",
        "import { B } from \"@/b\";\nexport struct A {\n    public x: int32;\n    public b: ?B;\n}\n",
        Some("app"),
        "a.rut",
    );
    s.index_file_at(
        "file:///ws/cyc/app/src/b.rut",
        "import { A } from \"@/a\";\nexport struct B {\n    public y: int32;\n    public a: ?A;\n}\n",
        Some("app"),
        "b.rut",
    );
    let uri = "file:///ws/cyc/app/src/index.rut";
    let doc = "import { A } from \"@/a\";\nimport { B } from \"@/b\";\nfunction main() -> nil {\n    let a = A { x: 1, b: nil };\n    let _x = a.x;\n}\n";
    s.index_file_at(uri, doc, Some("app"), "index.rut");
    let a = s.analyze(uri, doc);
    assert!(
        a["diags"].as_array().unwrap().is_empty(),
        "span-0 refusals publish nothing: {a} — {:?}",
        diag_rows(&a)
    );
}

#[test]
fn a_package_name_that_is_not_a_package_name_composes_nothing() {
    // a malformed package stamp never reaches the builder door: its own
    // doc stays parse-only (the check lane's guard answers empty)
    let mut s = S::boot();
    let bad_uri = "file:///ws/bad/index.rut";
    let bad =
        "function main() -> nil {\n    let checked: string = \" \";\n    checked = true;\n}\n";
    s.index_file_at(bad_uri, bad, Some("not-a-pkg"), "index.rut");
    let a = s.analyze(bad_uri, bad);
    assert!(
        a["diags"].as_array().unwrap().is_empty(),
        "a malformed package name composes nothing: {a}"
    );

    // and a malformed group beside a legal package is skipped by the
    // world assembly: the legal package still checks
    let app_uri = "file:///ws/guarded/app/index.rut";
    let doc =
        "function main() -> nil {\n    let checked: string = \" \";\n    checked = true;\n}\n";
    s.index_file_at(app_uri, doc, Some("app"), "index.rut");
    let a = s.analyze(app_uri, doc);
    assert!(
        diag_rows(&a)
            .iter()
            .any(|(m, _)| m.contains("assignment type mismatch")),
        "the legal package still composes beside a malformed group: {a}"
    );
}

#[test]
fn a_star_on_a_use_line_is_one_parse_diag() {
    // the law reaches the editor as ONE parse diag on line 0, whether
    // the star is the leaf or a brace-list member
    let mut s = S::boot();
    let uri = "file:///t/star.rut";
    for src in [
        "import * from \"json\";\n",
        "import { parse, * } from \"json\";\n",
    ] {
        let a = s.analyze(uri, src);
        assert_eq!(
            diag_rows(&a),
            vec![(
                "a `*` names a namespace — `import * as name from \"…\"`".to_string(),
                0
            )],
            "{src:?}: {a}"
        );
    }
}

#[test]
fn a_use_inside_a_body_is_one_parse_diag() {
    // the top-level use law reaches the editor as ONE parse diag on the
    // line that spelled it — the old cascade killed the fn's block and
    // reported the body's tail at module scope (eight rows, none naming
    // the law); the body's other statements raise nothing
    let mut s = S::boot();
    let uri = "file:///t/nested-use.rut";
    let a = s.analyze(
        uri,
        "import { parse } from \"json\";\n\nfunction f() {\n    import { parse } from \"json\";\n    let x = 1;\n}\n",
    );
    assert_eq!(
        diag_rows(&a),
        vec![(
            "`import` is a top-level declaration — imports and re-exports live at the top of a file, not inside a body"
                .to_string(),
            3
        )],
        "{a}"
    );
    // the `pub` form — the re-export head
    let b = s.analyze(
        uri,
        "function f() {\n    export { parse } from \"json\";\n}\n",
    );
    assert_eq!(
        diag_rows(&b),
        vec![(
            "`export` marks a top-level declaration — exports and re-exports live at the top of a file, not inside a body"
                .to_string(),
            1
        )],
        "{b}"
    );
}
