//! Total derived reads: `bindings()`, `name_positions` and the printer
//! walk every parser-accepted tree completely (no depth truncation),
//! the name inventory carries generic parameter declarations and bound
//! types in source order, and a record key is emitted once.

mod common;

use common::parse;

use rut_ast::{AstPrinter, Doc};

fn name_texts(doc: &Doc) -> Vec<&str> {
    rut_ast::name_positions(doc.ast())
        .into_iter()
        .map(|(span, _)| doc.text(span))
        .collect()
}

fn name_count(doc: &Doc, want: &str) -> usize {
    rut_ast::name_positions(doc.ast())
        .into_iter()
        .filter(|&(span, _)| doc.text(span) == want)
        .count()
}

#[test]
fn nested_lambdas_are_read_completely_by_every_derived_walk() {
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

        // bindings: every parameter and local at every nesting level
        let bs = doc.bindings();
        assert_eq!(bs.len(), 3 * n - 1, "{n}: every lambda binds its names");
        for i in 0..n {
            assert_eq!(
                bs.iter()
                    .filter(|b| doc.text(b.name.span) == format!("p{i}"))
                    .count(),
                1,
                "{n}: p{i} bound"
            );
            assert_eq!(
                bs.iter()
                    .filter(|b| doc.text(b.name.span) == format!("l{i}"))
                    .count(),
                1,
                "{n}: l{i} bound"
            );
        }

        // name inventory: each declaration and every use, to the innermost
        assert_eq!(name_count(&doc, "f"), 1, "{n}: const name once");
        for i in 0..n {
            assert_eq!(
                name_count(&doc, &format!("p{i}")),
                2,
                "{n}: p{i} declaration and use"
            );
            assert_eq!(
                name_count(&doc, &format!("l{i}")),
                2,
                "{n}: l{i} declaration and use"
            );
            if i + 1 < n {
                assert_eq!(
                    name_count(&doc, &format!("next{i}")),
                    1,
                    "{n}: next{i} declaration"
                );
            }
        }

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

#[test]
fn generic_parameters_and_bounds_are_name_positions_in_source_order() {
    let (doc, diags) = parse("function f<A, T requires Show | int32, B>(x: T) -> nil { nil }\n");
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
    assert_eq!(
        name_texts(&doc),
        ["f", "A", "T", "Show", "int32", "B", "x", "T", "nil"]
    );

    let (doc, diags) = parse(
        "struct S<A, T requires Show | int32, B> {\n    v: T;\n    function g<U requires Show>(self, u: U) -> nil { nil }\n}\n",
    );
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
    assert_eq!(
        name_texts(&doc),
        ["S", "A", "T", "Show", "int32", "B", "v", "T", "g", "U", "Show", "u", "U", "nil"]
    );

    let (doc, diags) =
        parse("interface I<T> {\n    function m<U requires Show>(self) -> nil;\n}\n");
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
    assert_eq!(name_texts(&doc), ["I", "T", "m", "U", "Show", "nil"]);

    let (doc, diags) =
        parse("intrinsic primitive map<K, V> {\n    function length(self) -> int32;\n}\n");
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
    assert_eq!(name_texts(&doc), ["map", "K", "V", "length", "int32"]);

    let (doc, diags) = parse("type Alias = int32;\n");
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
    assert_eq!(name_texts(&doc), ["Alias", "int32"]);
}

#[test]
fn generic_type_arguments_are_name_positions() {
    let (doc, diags) = parse("function f<T>(x: Vec<T>) -> Box<T> { x }\n");
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
    assert_eq!(
        name_texts(&doc),
        ["f", "T", "x", "Vec", "T", "Box", "T", "x"]
    );
}

#[test]
fn record_key_is_emitted_once_after_its_head_type() {
    let src = "\
struct P { x: int32; }
function f(k: string) -> nil {
    let a = P { x: 1 };
    let b = map::<string, int32> { k: 1, \"s\": 2 };
    let c = P { x };
    nil
}
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");

    // `x` is the struct field declaration plus the keys of the two
    // record literals (`x: 1` and the `x` shorthand), never doubled
    assert_eq!(name_count(&doc, "x"), 3);

    let data_rec_lo = src.find("P { x: 1 }").unwrap() as u32;
    let data_rec_hi = data_rec_lo + "P { x: 1 }".len() as u32;
    let data_names: Vec<&str> = rut_ast::name_positions(doc.ast())
        .into_iter()
        .filter(|&(span, _)| span.lo >= data_rec_lo && span.lo < data_rec_hi)
        .map(|(span, _)| doc.text(span))
        .collect();
    assert_eq!(data_names, ["P", "x"], "head type then entry");

    let map_rec_lo = src.find("map::<string, int32> { k: 1, \"s\": 2 }").unwrap() as u32;
    let map_rec_hi = map_rec_lo + "map::<string, int32> { k: 1, \"s\": 2 }".len() as u32;
    let map_names: Vec<&str> = rut_ast::name_positions(doc.ast())
        .into_iter()
        .filter(|&(span, _)| span.lo >= map_rec_lo && span.lo < map_rec_hi)
        .map(|(span, _)| doc.text(span))
        .collect();
    assert_eq!(
        map_names,
        ["map", "string", "int32", "k"],
        "head type and arguments then map key"
    );

    // the key's own span appears exactly once in the inventory
    let key_lo = src.find("x: 1").unwrap() as u32;
    let key_hits: Vec<_> = rut_ast::name_positions(doc.ast())
        .into_iter()
        .filter(|&(span, _)| span.lo == key_lo)
        .collect();
    assert_eq!(key_hits.len(), 1, "the record key is emitted once");

    let map_key_lo = src.find("k: 1").unwrap() as u32;
    let map_key_hits: Vec<_> = rut_ast::name_positions(doc.ast())
        .into_iter()
        .filter(|&(span, _)| span.lo == map_key_lo)
        .collect();
    assert_eq!(map_key_hits.len(), 1, "the map key is emitted once");
}
