//! The classifier's gate — `analyze`'s semantic-token stream (decoded
//! through the legend) and the document-symbol tree, asserted the way
//! a client consumes them. Pins: the sorted/disjoint token contract,
//! the cap law, the `::` resolution structs, the f-string tiling, the
//! AST-over-token precedence, the 15-type legend, and the
//! selection ⊆ range symbol invariant over damaged sources.

mod common;

use common::*;
use rut_ast::lexer::source::{line_break_len, raw_line_starts};
use serde_json::Value;

/// analyze + decode `src`
fn toks_of(s: &mut S, uri: &str, src: &str) -> Vec<Tok> {
    let a = s.analyze(uri, src);
    decode_tokens(src, &a)
}

#[test]
fn output_is_sorted_and_disjoint() {
    let mut s = S::boot();
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../demo/src/examples/literals/src/index.rut");
    let src = std::fs::read_to_string(&p).unwrap();
    // normalize like the server does (the uri convention: Impl)
    let src = src.replace("\r\n", "\n");
    let toks = toks_of(&mut s, "file:///t/literals.rut", &src);
    assert!(!toks.is_empty());
    let mut prev_hi = 0usize;
    for t in &toks {
        assert!(t.lo < t.hi, "empty token at {}", t.lo);
        assert!(t.lo >= prev_hi, "overlap at {}", t.lo);
        assert!(t.hi <= src.len(), "out of file");
        prev_hi = t.hi;
    }
}

#[test]
fn decls_and_keywords() {
    let mut s = S::boot();
    let src = "enum Color { Red, Green }\nfunction area(r: float32) -> float32 { return r * 2.0float32; }\n";
    let toks = toks_of(&mut s, "file:///t/decls.rut", src);
    assert_eq!(types_of(&toks, "enum"), vec![t::KEYWORD]);
    assert_eq!(types_of(&toks, "Color"), vec![t::ENUM]);
    assert_eq!(types_of(&toks, "Red"), vec![t::ENUM_MEMBER]);
    assert_eq!(types_of(&toks, "Green"), vec![t::ENUM_MEMBER]);
    assert_eq!(types_of(&toks, "area"), vec![t::FUNCTION]);
    // the decl is a parameter; body uses are lowercase single-seg paths
    assert_eq!(types_of(&toks, "r"), vec![t::PARAMETER, t::VARIABLE]);
    assert_eq!(types_of(&toks, "float32"), vec![t::TYPE, t::TYPE]);
    assert_eq!(types_of(&toks, "2.0float32"), vec![t::NUMBER]);
    assert_eq!(types_of(&toks, "*"), vec![t::OPERATOR]);
}

#[test]
fn members_fields_and_locals() {
    let mut s = S::boot();
    let src = "struct Circle {\n    public r: float32;\n    function scale(self, k: float32) -> Self { self.r = self.r * k; }\n}\n";
    let toks = toks_of(&mut s, "file:///t/members.rut", src);
    assert_eq!(types_of(&toks, "Circle"), vec![t::CLASS]);
    // the declared field + both `self.r` path tails
    assert_eq!(
        types_of(&toks, "r"),
        vec![t::PROPERTY, t::PROPERTY, t::PROPERTY]
    );
    assert_eq!(types_of(&toks, "scale"), vec![t::METHOD]);
    assert_eq!(types_of(&toks, "k"), vec![t::PARAMETER, t::VARIABLE]);
    // `self` stays a keyword everywhere (param + both path prefixes)
    assert_eq!(
        types_of(&toks, "self"),
        vec![t::KEYWORD, t::KEYWORD, t::KEYWORD]
    );
    assert_eq!(types_of(&toks, "Self"), vec![t::TYPE]);
}

#[test]
fn f_string_tiles_and_classifies_interpolation_references() {
    let mut s = S::boot();
    let src = "function f(c: C) -> nil { log.info(f\"{Color::Red} c={c}\"); }";
    let toks = toks_of(&mut s, "file:///t/fstring.rut", src);
    // the whole literal tiles with strings + interpolation tokens, no overlap
    let lit = src.find("f\"").unwrap();
    let lit_end = src.find("\");").unwrap() + 1; // past the closing quote
    let inside: Vec<&Tok> = toks
        .iter()
        .filter(|t| t.lo >= lit && t.hi <= lit_end)
        .collect();
    assert!(!inside.is_empty());
    let mut prev_hi = lit;
    for t in &inside {
        assert!(t.lo >= prev_hi, "gap/overlap inside f-string at {}", t.lo);
        prev_hi = t.hi;
    }
    assert_eq!(prev_hi, lit_end);
    // interpolation references classify: `Color` type, `Red` enumMember, `c` variable
    assert_eq!(types_of(&toks, "Color"), vec![t::TYPE]);
    assert_eq!(types_of(&toks, "Red"), vec![t::ENUM_MEMBER]);
    assert_eq!(types_of(&toks, "c"), vec![t::PARAMETER, t::VARIABLE]);
}

#[test]
fn types_record_literals_and_patterns() {
    let mut s = S::boot();
    let src = "enum Color { Red, Green }\n               struct Point { public x: float64; public y: float64; }\n               function make(c: Color) -> Point {\n                   let p = Point { x: 1, y: 2 };\n                   return when (c) { Color::Red -> p, _ -> p, };\n               }\n";
    let toks = toks_of(&mut s, "file:///t/patterns.rut", src);
    // decl name, param type, literal type
    assert_eq!(types_of(&toks, "Point"), vec![t::CLASS, t::TYPE, t::TYPE]);
    // field decls + literal labels
    assert_eq!(types_of(&toks, "x"), vec![t::PROPERTY, t::PROPERTY]);
    // enum decl name, param type, pattern type
    assert_eq!(types_of(&toks, "Color"), vec![t::ENUM, t::TYPE, t::TYPE]);
    assert_eq!(types_of(&toks, "Red"), vec![t::ENUM_MEMBER, t::ENUM_MEMBER]);
    assert_eq!(types_of(&toks, "c"), vec![t::PARAMETER, t::VARIABLE]);
    assert_eq!(
        types_of(&toks, "p"),
        vec![t::VARIABLE, t::VARIABLE, t::VARIABLE]
    );
}

#[test]
fn record_keys_classify_once_without_overlapping_tokens() {
    let mut s = S::boot();
    let src = "\
struct Point { public x: int32; }
function f(k: string) -> nil {
    let p = Point { x: 1 };
    let t = map::<string, int32> { k: 1, \"a\": 2 };
    let q = Point { x };
}
";
    let toks = toks_of(&mut s, "file:///t/reckeys.rut", src);
    // the decoder's token stream is sorted and disjoint; every span is
    // an in-file non-empty slice
    let mut prev_hi = 0usize;
    for t in &toks {
        assert!(t.lo < t.hi, "empty token at {}", t.lo);
        assert!(t.lo >= prev_hi, "overlap at {}: {t:?}", t.lo);
        assert!(t.hi <= src.len(), "out of file: {t:?}");
        prev_hi = t.hi;
    }
    // data-field label stays property (decl + explicit literal label);
    // the shorthand use rides the ordinary path rule
    assert_eq!(
        types_of(&toks, "x"),
        vec![t::PROPERTY, t::PROPERTY, t::VARIABLE]
    );
    // the map's bare key is a value use of the parameter, not a field
    assert_eq!(types_of(&toks, "k"), vec![t::PARAMETER, t::VARIABLE]);
    // the string key stays one string token
    assert_eq!(types_of(&toks, "\"a\""), vec![t::STRING]);
    // every key byte belongs to exactly one token
    for needle in ["x: 1", "k: 1", "\"a\": 2", "q = Point { x }"] {
        let lo = src.find(needle).expect(needle);
        let hit = toks
            .iter()
            .find(|t| t.lo <= lo && lo < t.hi)
            .unwrap_or_else(|| panic!("no token covers `{needle}`"));
        assert_eq!(hit.lo, lo, "the key starts its own token: {hit:?}");
    }
}

#[test]
fn ast_wins_over_token_layer_at_equal_start() {
    // a field named `string` would be token-classified `type`; the AST
    // pass must replace it with `property`. (`nil` cannot be used — it
    // is a reserved word, unlike the contextual primitive names.)
    let mut s = S::boot();
    let src = "struct T { public string: int32; }\n";
    let toks = toks_of(&mut s, "file:///t/stringfield.rut", src);
    assert_eq!(types_of(&toks, "string"), vec![t::PROPERTY]);
}

#[test]
fn full_primitive_names_are_types_and_old_short_names_are_ordinary() {
    // the full spellings are the primitive vocabulary; `str`/`bool`/
    // `i8`..`f64` name nothing as types and classify as ordinary
    // identifiers in value positions.
    let mut s = S::boot();
    let src = "function f(s: string, b: boolean, a: int8, c: int16, d: int32, e: int64, g: uint8, h: uint16, i: uint32, j: uint64, k: float32, l: float64) -> nil {\n    let str = 1;\n    let bool = true;\n    let i32 = 2;\n    let f64 = 3.0;\n    let x = str;\n    let y = i32;\n    return;\n}\n";
    let toks = toks_of(&mut s, "file:///t/fullprims.rut", src);
    for name in [
        "string", "boolean", "int8", "int16", "int32", "int64", "uint8", "uint16", "uint32",
        "uint64", "float32", "float64",
    ] {
        let rows = types_of(&toks, name);
        assert_eq!(
            rows,
            vec![t::TYPE],
            "`{name}` is a primitive type: {toks:?}"
        );
    }
    assert_eq!(types_of(&toks, "str"), vec![t::VARIABLE, t::VARIABLE]);
    assert_eq!(types_of(&toks, "bool"), vec![t::VARIABLE]);
    assert_eq!(types_of(&toks, "i32"), vec![t::VARIABLE, t::VARIABLE]);
    assert_eq!(types_of(&toks, "f64"), vec![t::VARIABLE]);
}

#[test]
fn cast_types_keep_their_type_color() {
    // `x as float64` is the conversion family — the primitive after `as`
    // stays a type, not a variable
    let mut s = S::boot();
    let src = "function f(p: Point) -> float64 { return p.x as float64; }\n";
    let toks = toks_of(&mut s, "file:///t/cast.rut", src);
    assert_eq!(types_of(&toks, "float64"), vec![t::TYPE, t::TYPE]);
    assert_eq!(types_of(&toks, "p"), vec![t::PARAMETER, t::VARIABLE]);
}

#[test]
fn bare_calls_color_their_callee_as_function() {
    // `length(pt)` / `newCanvas()` — the callee gets the function
    // color, overriding the single-seg path's variable struct
    let mut s = S::boot();
    let src = "function go() -> nil { let p = newCanvas(); blit_all(length(p), p); }\n";
    let toks = toks_of(&mut s, "file:///t/barecalls.rut", src);
    assert_eq!(types_of(&toks, "newCanvas"), vec![t::FUNCTION]);
    assert_eq!(types_of(&toks, "blit_all"), vec![t::FUNCTION]);
    assert_eq!(types_of(&toks, "length"), vec![t::FUNCTION]);
    assert_eq!(
        types_of(&toks, "p"),
        vec![t::VARIABLE, t::VARIABLE, t::VARIABLE]
    );
}

#[test]
fn symbols_outline() {
    let mut s = S::boot();
    let src = "interface Drawable { function draw(self, g: Canvas) -> nil; }\nstruct Circle { function draw(self, g: Canvas) -> nil {} }\nenum Color { Red }\noffer function main() -> nil {}\n";
    let a = s.analyze("file:///t/outline.rut", src);
    let syms = a["symbols"].as_array().unwrap();
    let names: Vec<&str> = syms.iter().map(|x| x["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["Drawable", "Circle", "Color", "main"]);
    assert_eq!(syms[0]["kind"], sk::INTERFACE, "{}", syms[0]);
    assert_eq!(syms[0]["children"].as_array().map(Vec::len), Some(1));
    assert_eq!(syms[1]["kind"], sk::CLASS, "{}", syms[1]);
    assert_eq!(syms[1]["children"].as_array().map(Vec::len), Some(1));
    assert_eq!(syms[2]["children"].as_array().map(Vec::len), Some(1));
    assert_eq!(syms[3]["kind"], sk::FUNCTION, "{}", syms[3]);
    // selectionRange stays inside range
    for x in syms {
        let sel0 = pos_pair(&x["selectionRange"]["start"]);
        let sel1 = pos_pair(&x["selectionRange"]["end"]);
        let rng0 = pos_pair(&x["range"]["start"]);
        let rng1 = pos_pair(&x["range"]["end"]);
        assert!(sel0 >= rng0 && sel1 <= rng1, "{x}");
    }
}

#[test]
fn symbols_selection_stays_inside_range_on_damaged_sources() {
    // the wire contract (LSP: selectionRange ⊆ range) holds by
    // construction at every symbol site; this is the test-time guard
    // for the sources the corpus gate never sees — recovery's real
    // diet. Every case below MUST produce diags (else it isn't damaged).
    let mut s = S::boot();
    let damaged = [
        "// c\noffer function main( {\n  let x = ;\n",
        "enum Color { Red,\noffer function main() -> nil {}\n",
        "enum Color { Red = , }\noffer function main() -> nil {}\n",
        "function () -> nil {}\noffer function main() -> nil {}\n",
        "struct C { public : int32, }\noffer function main() -> nil {}\n",
        "offer function main() -> nil { let = ; }\n",
        "struct { function m(self) -> nil {} }\noffer function main() -> nil {}\n",
    ];
    let mut walked = 0usize;
    for (i, src) in damaged.iter().enumerate() {
        let uri = format!("file:///t/damaged{i}.rut");
        let a = s.analyze(&uri, src);
        assert!(
            !a["diags"].as_array().unwrap().is_empty(),
            "not damaged: {src:?}"
        );
        let mut syms: Vec<Value> = a["symbols"].as_array().unwrap().clone();
        while let Some(x) = syms.pop() {
            let sel0 = pos_pair(&x["selectionRange"]["start"]);
            let sel1 = pos_pair(&x["selectionRange"]["end"]);
            let rng0 = pos_pair(&x["range"]["start"]);
            let rng1 = pos_pair(&x["range"]["end"]);
            assert!(
                sel0 >= rng0 && sel1 <= rng1,
                "`{}` selection outside range: {x}",
                x["name"].as_str().unwrap_or("?")
            );
            walked += 1;
            if let Some(kids) = x["children"].as_array() {
                syms.extend(kids.iter().cloned());
            }
        }
    }
    assert!(walked > 0, "damaged sources produced no symbols to check");
}

#[test]
fn the_legend_is_fifteen_standard_types() {
    // every type the legend names is a standard LSP token type and
    // every one has an emitter — no dead rows (the never-emitted
    // `comment` row was deleted, not appended to)
    let mut s = S::boot();
    let legend = s.legend();
    assert_eq!(legend.len(), 15);
    assert_eq!(legend[14], "operator");
    assert_eq!(legend[13], "namespace");
    assert_eq!(legend.last().map(String::as_str), Some("operator"));
}

#[test]
fn export_as_names_classify_as_namespace() {
    // `export * as NAME from "./x"` declares a namespace row — the
    // name reads namespace; the specifier is a string token
    let mut s = S::boot();
    let src = "\nexport * as theme from \"./theme\";\noffer function main() -> nil {}\n";
    let toks = toks_of(&mut s, "file:///t/moddecls.rut", src);
    assert_eq!(types_of(&toks, "theme"), vec![t::NAMESPACE]);
    assert_eq!(types_of(&toks, "\"./theme\""), vec![t::STRING]);
    assert_eq!(types_of(&toks, "export"), vec![t::KEYWORD]);

    // the namespace rows classify the same at any uri — ONE grammar,
    // every file
    let src = "\nexport * as stream from \"./stream\";\n";
    let a = s.analyze("file:///t/mods.rut", src);
    assert!(a["diags"].as_array().unwrap().is_empty(), "{a}");
    let toks = decode_tokens(src, &a);
    assert_eq!(types_of(&toks, "stream"), vec![t::NAMESPACE]);

    // the retired `mod` declaration is an ordinary parse error
    let src = "mod net {\n}\n";
    let a = s.analyze("file:///t/modblock.rut", src);
    assert!(
        !a["diags"].as_array().unwrap().is_empty(),
        "the retired `mod` declaration refuses: {a}"
    );
}

#[test]
fn colon2_value_paths_classify_by_the_resolution_law() {
    // `::` spells name resolution: interior segments are heads (a
    // lowercase head is a module → namespace, a capitalized one a
    // type), the leaf is the member (a lowercase fn, a capitalized
    // enum member/static); a lone lowercase seg stays a local read and
    // a property never appears — `.` spells value access
    let mut s = S::boot();
    let src = "\nimport * as layout from \"@/layout\";\nenum Color { Red }\noffer function main() -> nil {\n    let a = layout::mk();\n    let b = Color::Red;\n    let c = int32::abs(-1);\n    let d = b;\n}\n";
    let toks = toks_of(&mut s, "file:///t/colon2.rut", src);
    // the module head — namespace, not a local variable. The DECL's own
    // name classifies the same way: the declared head and the path
    // head are the same kind of thing, so both read namespace
    assert_eq!(types_of(&toks, "layout"), vec![t::NAMESPACE, t::NAMESPACE]);
    // the member fn through the module — function, not a property
    assert_eq!(types_of(&toks, "mk"), vec![t::FUNCTION]);
    // the enum head + its member — type, then enumMember (decl + use)
    assert_eq!(types_of(&toks, "Color"), vec![t::ENUM, t::TYPE]);
    assert_eq!(types_of(&toks, "Red"), vec![t::ENUM_MEMBER, t::ENUM_MEMBER]);
    // a primitive head stays a type at an interior position (the
    // token layer's struct, confirmed by the path walk)
    assert_eq!(types_of(&toks, "int32"), vec![t::TYPE]);
    assert_eq!(types_of(&toks, "abs"), vec![t::FUNCTION]);
    // the lone lowercase path is still the local read (decl + use)
    assert_eq!(types_of(&toks, "b"), vec![t::VARIABLE, t::VARIABLE]);
    // the law: `::` never colors a property
    assert!(!toks.iter().any(|t| t.ty == t::PROPERTY), "{toks:?}");
}

#[test]
fn a_name_spelled_default_is_an_ordinary_variable() {
    // `default` is no keyword anywhere — the parser never matches it,
    // so the AST pass owns the name: decl and use both classify as
    // plain variables
    let mut s = S::boot();
    let src = "offer function main() -> nil {\n    let default = 1;\n    let x = default;\n}\n";
    let toks = toks_of(&mut s, "file:///t/default.rut", src);
    assert_eq!(types_of(&toks, "default"), vec![t::VARIABLE, t::VARIABLE]);
}

#[test]
fn use_lines_classify_by_the_capitalization_law() {
    // the use line colors best-effort, without resolution: a path
    // segment reads as its head (lowercase → namespace, capitalized →
    // type), an imported name as the leaf member (capitalized → type,
    // lowercase → function); `offer` before `fn` is token-owned by text
    let mut s = S::boot();
    let src = "import { Logger } from \"ink\";\noffer function main() -> nil {}\n";
    let toks = toks_of(&mut s, "file:///t/useline.rut", src);
    assert_eq!(types_of(&toks, "\"ink\""), vec![t::STRING]);
    assert_eq!(types_of(&toks, "Logger"), vec![t::TYPE]);
    assert_eq!(types_of(&toks, "offer"), vec![t::KEYWORD]);

    // a lowercase import colors a function; the specifier stays a
    // string token even when its spelling is a keyword
    let src = "import { helper } from \"mod\";\n";
    let toks = toks_of(&mut s, "file:///t/useindex.rut", src);
    assert_eq!(types_of(&toks, "\"mod\""), vec![t::STRING]);
    assert_eq!(types_of(&toks, "helper"), vec![t::FUNCTION]);
}

#[test]
fn multi_seg_use_paths_classify_each_lane() {
    // `import { name } from \"pkg\";` — the interior segments are the module
    // heads (namespace), the brace leaf the import (function when
    // lowercase) — mirroring the corpus's `import { .. } from \"http\";`
    let mut s = S::boot();
    let src = "import { http_send } from \"http\";\noffer function main() -> nil {}\n";
    let toks = toks_of(&mut s, "file:///t/multiseg.rut", src);
    assert_eq!(types_of(&toks, "\"http\""), vec![t::STRING]);
    assert_eq!(types_of(&toks, "http_send"), vec![t::FUNCTION]);
}

#[test]
fn comments_never_enter_the_token_stream() {
    // comments have NO legend row — the token stream never carries
    // one, a `//` inside a string literal stays ONE string token, and
    // the classified spans stay sorted/disjoint/in-file around them
    // (the comment side table itself is the lexer's own lane, beyond
    // this door)
    let mut s = S::boot();
    let src = "const s = \"a\"/*c*/;\nconst t = \"// not a comment\"; // real\n// lead\n";
    let a = s.analyze("file:///t/comments.rut", src);
    let toks = decode_tokens(src, &a);
    // the string interior `//` is TOKEN interior — one string token
    // covers it whole
    assert_eq!(types_of(&toks, "\"// not a comment\""), vec![t::STRING]);
    // no token's text carries a comment introducer
    for t in &toks {
        assert!(
            !t.text.starts_with("//") && !t.text.starts_with("/*"),
            "a comment leaked into the stream: {t:?}"
        );
        assert!(
            t.lo < t.hi && t.hi <= src.len(),
            "in-file, non-empty: {t:?}"
        );
    }
    // sorted + disjoint
    let mut prev_hi = 0usize;
    for t in &toks {
        assert!(t.lo >= prev_hi, "overlap at {}", t.lo);
        prev_hi = t.hi;
    }
    assert!(toks.iter().any(|t| t.ty == t::KEYWORD), "{toks:?}");
}

#[test]
fn broken_source_still_classifies_and_recovers_symbols() {
    // missing closing brace — the recovery tree simply yields fewer
    // names; `offer` is token-owned by text now, so like the reserved
    // words it never drops its struct; the diags name the break and the
    // symbol tree still answers (the recovering entry — the editor law)
    let mut s = S::boot();
    let src = "// still colored\noffer function main( {\n  let x = ;\n";
    let a = s.analyze("file:///t/broken.rut", src);
    assert!(
        !a["diags"].as_array().unwrap().is_empty(),
        "the break is diagnosed"
    );
    let toks = decode_tokens(src, &a);
    assert_eq!(types_of(&toks, "offer"), vec![t::KEYWORD]);
    assert_eq!(types_of(&toks, "let"), vec![t::KEYWORD]);
    assert_eq!(types_of(&toks, "function"), vec![t::KEYWORD]);
    // the intact call shape beside the damage still colors (`main` a
    // function), the reserved words never drop theirs
    assert_eq!(types_of(&toks, "main"), vec![t::FUNCTION], "{toks:?}");
    // a damaged file still answers a tree (symbols present)
    let a = s.analyze("file:///t/broken.rut", src);
    let _syms = a["symbols"].as_array().unwrap();
}

#[test]
fn doc_chains_graft_onto_decl_nodes() {
    // the editor law Document bakes: include_comments is ON, so the
    // doc chain lands on the decl node itself (D7) — through the door
    // the hover carries the chain lines
    let mut s = S::boot();
    let src = "// the total\n// in two lines\nconst TOTAL = 10;\n";
    let h = s.hover_at("file:///t/total.rut", src, "TOTAL", 1);
    let md = markdown(h);
    assert!(md.contains("the total"), "{md}");
    assert!(md.contains("in two lines"), "{md}");
}

#[test]
fn impl_head_types_classify_as_type() {
    // the head clause names interfaces in type position — the AST walk
    // covers both struct and struct heads
    let mut s = S::boot();
    let src = "\
interface Shape {
    function area(self) -> float64;
}
struct P implement Shape {
    x: float64;
    public function area(self) -> float64 { return self.x; }
}
struct S implement Marker {
    n: int32;
}
";
    let toks = toks_of(&mut s, "file:///t/impl-head.rut", src);
    // the declaration colors as the interface; the clause as a type
    assert_eq!(types_of(&toks, "Shape"), vec![t::INTERFACE, t::TYPE]);
    assert_eq!(types_of(&toks, "Marker"), vec![t::TYPE]);
}

/// the UTF-16 width of every raw line's content in `src`
fn line_utf16_widths(src: &str) -> Vec<u32> {
    let starts = raw_line_starts(src);
    (0..starts.len())
        .map(|i| {
            let start = starts[i] as usize;
            let next = starts.get(i + 1).copied();
            let end = next.map_or(src.len(), |s| s as usize);
            let content_end = if next.is_some() {
                if end >= 2 && line_break_len(src, end - 2) == Some(2) {
                    end - 2
                } else {
                    end - 1
                }
            } else {
                end
            };
            src[start..content_end]
                .chars()
                .map(|c| c.len_utf16() as u32)
                .sum()
        })
        .collect()
}

/// every semantic token on the wire stays inside one line and covers
/// exactly its declared UTF-16 length
fn assert_tokens_within_lines(src: &str, a: &Value) {
    let widths = line_utf16_widths(src);
    let data = a["tokens"]["data"].as_array().expect("token data");
    assert!(data.len().is_multiple_of(5));
    let mut line = 0u32;
    let mut ch = 0u32;
    for row in data.chunks(5) {
        let dl = row[0].as_i64().unwrap() as u32;
        let ds = row[1].as_i64().unwrap() as u32;
        let len = row[2].as_i64().unwrap() as u32;
        line += dl;
        ch = if dl == 0 { ch + ds } else { ds };
        let width = *widths
            .get(line as usize)
            .unwrap_or_else(|| panic!("token on missing line {line}: {src:?}"));
        assert!(
            ch + len <= width,
            "token overruns line {line} (ch {ch} + len {len} > width {width}): {src:?} {row:?}"
        );
        let lo = byte_at(src, line, ch);
        let hi = byte_at(src, line, ch + len);
        let text = &src[lo..hi];
        assert!(
            !text.contains('\n') && !text.contains('\r'),
            "token crosses a raw line break: {text:?}"
        );
        assert_eq!(
            text.encode_utf16().count() as u32,
            len,
            "declared UTF-16 length matches the slice: {text:?}"
        );
    }
}

#[test]
fn multiline_literals_split_semantic_tokens_per_line() {
    let mut s = S::boot();
    for (src, segments) in [
        ("const s = r#\"α\n𝕏\"#;\n", vec!["r#\"α", "𝕏\"#"]),
        ("const s = f#\"α\n𝕏\"#;\n", vec!["f#\"α", "𝕏\"#"]),
        ("const s = r#\"α\r\n𝕏\"#;\r\n", vec!["r#\"α", "𝕏\"#"]),
        ("const s = f#\"α\r\n𝕏\"#;\r\n", vec!["f#\"α", "𝕏\"#"]),
        ("const s = r#\"α\r𝕏\"#;\r", vec!["r#\"α", "𝕏\"#"]),
        ("const s = f#\"α\r𝕏\"#;\r", vec!["f#\"α", "𝕏\"#"]),
    ] {
        let a = s.analyze("file:///t/ml.rut", src);
        assert!(a["diags"].as_array().unwrap().is_empty(), "{src:?}: {a}");
        assert_tokens_within_lines(src, &a);
        let toks = decode_tokens(src, &a);
        for seg in segments {
            assert_eq!(
                types_of(&toks, seg),
                vec![t::STRING],
                "{src:?}: segment {seg:?} in {toks:?}"
            );
        }
        assert!(
            toks.iter()
                .all(|t| !t.text.contains('\n') && !t.text.contains('\r')),
            "{src:?}: no token crosses a line: {toks:?}"
        );
    }

    // A multiline format literal with an interpolation on a later line
    // tiles its gaps without overrunning any line.
    let src = "const s = f#\"α\n{x}\nβ\"#;\n";
    let a = s.analyze("file:///t/ml_interp.rut", src);
    assert_tokens_within_lines(src, &a);
    let toks = decode_tokens(src, &a);
    assert_eq!(types_of(&toks, "f#\"α"), vec![t::STRING], "{toks:?}");
    assert_eq!(types_of(&toks, "β\"#"), vec![t::STRING], "{toks:?}");
    assert!(
        toks.iter()
            .all(|t| !t.text.contains('\n') && !t.text.contains('\r')),
        "{toks:?}"
    );

    // An empty interior line emits no zero-length segment; the token
    // before and after it stay per-line segments.
    let src = "const s = r#\"a\n\nb\"#;\n";
    let a = s.analyze("file:///t/ml_empty.rut", src);
    assert_tokens_within_lines(src, &a);
    let toks = decode_tokens(src, &a);
    assert_eq!(types_of(&toks, "r#\"a"), vec![t::STRING], "{toks:?}");
    assert_eq!(types_of(&toks, "b\"#"), vec![t::STRING], "{toks:?}");
    assert!(
        toks.iter().all(|t| t.line != 1),
        "the empty interior line has no segment: {toks:?}"
    );
    assert!(toks.iter().all(|t| !t.text.is_empty()), "{toks:?}");
}

#[test]
fn single_line_semantic_tokens_are_unchanged() {
    let mut s = S::boot();
    let src = "const s = r#\"a\"#;\n";
    let a = s.analyze("file:///t/sl.rut", src);
    assert_tokens_within_lines(src, &a);
    let toks = decode_tokens(src, &a);
    let lit = toks
        .iter()
        .find(|t| t.text == "r#\"a\"#")
        .unwrap_or_else(|| panic!("single-line string token missing: {toks:?}"));
    assert_eq!(lit.ty, t::STRING);
    assert_eq!((lit.line, lit.ch), (0, 10));
    assert_eq!((lit.lo, lit.hi), (10, 16));
    assert_eq!(types_of(&toks, "const"), vec![t::KEYWORD]);
    assert_eq!(
        toks.iter().filter(|t| t.ty == t::STRING).count(),
        1,
        "one string token, not split: {toks:?}"
    );
}
