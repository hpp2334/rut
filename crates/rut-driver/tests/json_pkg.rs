//! The json pkg's gate (the reflection rewrite; this suite is the
//! contract). DOM-free and pure — the `store.rs` precedent: every
//! test drives the pkg through its entry surface on a plain VM and
//! asserts canonical strings, no DOM, no clock, no host surface.
//!
//! The fixtures: `tests/data/jsonpkg` (json — the base surface end to
//! end, plus the custom codec lane) and `tests/data/jsonlight` (json
//! alone — the fixture lists only json, a minimal entry set over the
//! same base).
//!
//! Entry answer shape:
//!   successes  ->  `OK:<payload>`
//!   failures   ->  `ERR:<Kind>@<at>:<got>:<expected>`   (decode)
//!                  `ERR:<Kind>@<at>:<path>`             (encode)

mod common;
use common::empty;

use std::path::Path;
use std::rc::Rc;

use rut_vm::interp::Vm;

const PKG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/jsonpkg");
const LIGHT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/jsonlight");

fn vm_at(dir: &str) -> Vm {
    let loaded = common::load(Path::new(dir), &empty()).expect("mount");
    // json's writer rides the strbuild pkg — its `strbuild_host` rows
    // are in this closure's declared set, so the bodies install
    // through the same chain; the walker's `core_host` reflect rows
    // are the engine's own seeded pkg (never a registry entry)
    let program = loaded
        .pkgs()
        .iter()
        .cloned()
        .fold(
            rut_driver::Bundle::builder().root(loaded.pkg_name()),
            |b, p| b.pkg(p),
        )
        .pkg(rut_native::tree_pkg("strbuild_host").expect("the toolchain tree's rut/strbuild_host"))
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        // the host BODY bindings are not program data — they ride the
        // one non-bundle door
        .host(rut_std::strbuild::pkg())
        .build()
        .compile()
        .expect("compile the walk");
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {}",
        compiled
            .graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let flat = rut_core::link::flatten(compiled.graph.program.expect("linked program"));
    rut_vm::verify::verify(&flat).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(400_000_000),
        heap_limit_bytes: Some(256 * 1024 * 1024),
        interrupt_every: 1024,
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(flat))
        .limits(limits)
        .hosts(compiled.hosts)
        .build()
        .expect("vm")
}

fn dec(entry: &str, doc: &str) -> String {
    let mut vm = vm_at(PKG);
    vm.call(entry, (doc.to_string(),))
        .unwrap_or_else(|e| panic!("{entry}({doc:?}): {e:?}"))
}

fn dec_expect(entry: &str, doc: &str, want: &str) {
    let out = dec(entry, doc);
    assert_eq!(out, want, "{entry}({doc:?})");
}

// ---- the exactly-one-nil invariant (survey §2.8, §3 matrix 1) ----

#[test]
fn exactly_one_nil_decode() {
    for doc in ["42", "", "1 2", "1.5", "-", "[1,2", "true", "{}"] {
        let mut vm = vm_at(PKG);
        let out: String = vm.call("pair_dec_i64", (doc.to_string(),)).unwrap();
        assert!(
            out == "OK" || out == "ERR",
            "pair_dec_i64({doc:?}) must answer exactly one non-nil: {out}"
        );
    }
}

#[test]
fn exactly_one_nil_encode() {
    let mut vm = vm_at(PKG);
    let out: String = vm.call("pair_enc_i64", (42i64,)).unwrap();
    assert_eq!(out, "OK");
}

// ---- i64: the §2.4 table, row by row ----

#[test]
fn i64_decode_edges() {
    let cases = [
        ("0", "OK:0"),
        ("-0", "OK:0"),
        ("42", "OK:42"),
        ("-17", "OK:-17"),
        (" 42 ", "OK:42"),
        // i64::MIN / MAX exact — never a silent wrap
        ("-9223372036854775808", "OK:-9223372036854775808"),
        ("9223372036854775807", "OK:9223372036854775807"),
        // the first overflow, either sign: WrongType naming the lexeme
        (
            "9223372036854775808",
            "ERR:WrongType@0:9223372036854775808:an i64",
        ),
        (
            "-9223372036854775809",
            "ERR:WrongType@0:-9223372036854775809:an i64",
        ),
        // a float LEXEME into i64: WrongType, the whole lexeme in `got`
        ("1.5", "ERR:WrongType@0:1.5:an i64"),
        ("1e3", "ERR:WrongType@0:1e3:an i64"),
        ("-2.5e-3", "ERR:WrongType@0:-2.5e-3:an i64"),
        // leading zeros are invalid JSON (the integer part)
        ("01", "ERR:Unexpected@0:01:a JSON number"),
        // empty and non-number docs
        ("", "ERR:Truncated@0::an i64"),
        ("-", "ERR:Truncated@1::an i64"),
        ("true", "ERR:WrongType@0:t:an i64"),
        ("t", "ERR:WrongType@0:t:an i64"),
    ];
    for (doc, want) in cases {
        dec_expect("dec_i64", doc, want);
    }
}

#[test]
fn i64_encode_decimal() {
    let mut vm = vm_at(PKG);
    for (v, want) in [
        (0i64, "0"),
        (-17i64, "-17"),
        (9223372036854775807, "9223372036854775807"),
        (-9223372036854775808, "-9223372036854775808"),
    ] {
        let out: String = vm.call("enc_i64", (v,)).unwrap();
        assert_eq!(out, want);
    }
}

// ---- u64: the integer fold beyond i64's reach (gnu64) ----

#[test]
fn u64_decode_edges() {
    let cases = [
        ("0", "OK:0"),
        // u64::MAX exact — the fold pre-checks its bound
        ("18446744073709551615", "OK:18446744073709551615"),
        // the first overflow: WrongType naming the lexeme
        (
            "18446744073709551616",
            "ERR:WrongType@0:18446744073709551616:a u64",
        ),
        // a signed lexeme has no u64 reading
        ("-1", "ERR:WrongType@0:-1:a u64"),
        ("1.5", "ERR:WrongType@0:1.5:a u64"),
    ];
    for (doc, want) in cases {
        dec_expect("dec_u64", doc, want);
    }
}

// ---- the narrow widths: the 64-bit read, the honest range gate ----

#[test]
fn narrow_widths_range_check() {
    let cases = [
        ("-5", "dec_i8", "OK:-5"),
        ("127", "dec_i8", "OK:127"),
        ("128", "dec_i8", "ERR:WrongType@0::an i8 in range"),
        ("-129", "dec_i8", "ERR:WrongType@0::an i8 in range"),
        ("255", "dec_u8", "OK:255"),
        ("0", "dec_u8", "OK:0"),
        ("256", "dec_u8", "ERR:WrongType@0::a u8 in range"),
        ("-1", "dec_u8", "ERR:WrongType@0::a u8 in range"),
    ];
    for (doc, entry, want) in cases {
        dec_expect(entry, doc, want);
    }
}

// ---- f64: tier 1 exact, the round-trip law (survey §2.4) ----

#[test]
fn f64_decode_and_shortest_encode() {
    let cases = [
        ("0.1", "OK:0.1"),
        ("1.5", "OK:1.5"),
        ("2.5", "OK:2.5"),
        ("-0.25", "OK:-0.25"),
        ("3", "OK:3"),
        // -0.0: the sign survives decode and re-encode
        ("-0.0", "OK:-0"),
        ("1e22", "OK:10000000000000000000000"),
        ("1e-22", "OK:0.0000000000000000000001"),
        ("9007199254740992", "OK:9007199254740992"),
        ("3.141592653589793", "OK:3.141592653589793"),
    ];
    for (doc, want) in cases {
        dec_expect("dec_f64", doc, want);
    }
}

#[test]
fn f64_round_trip_stability() {
    // survey §2.4's round-trip law. Tier-1-safe samples are bit-exact;
    // tier-2 shapes (huge exponents, >18-digit mantissas) are disclosed
    // ±ulp — they assert STABILITY (decode∘encode∘decode fixes), never
    // bit-exactness against the literal parse.
    let docs = [
        "0.1",
        "1.5",
        "2.5",
        "-0.25",
        "1e22",
        "-1e22",
        "3",
        "1e-22",
        "9007199254740992",
        "3.141592653589793",
        "-2.5e-21",
        "123.456e-20",
    ];
    for doc in docs {
        let mut vm = vm_at(PKG);
        let out: String = vm.call("f64_rt", (doc.to_string(),)).unwrap();
        assert_eq!(out, "STABLE", "f64_rt({doc:?})");
    }
}

#[test]
fn f64_tier2_edges_stable() {
    // MAX, MIN_POSITIVE: Display's full expansion re-decodes to the SAME
    // value — stability, the survey's disclosed tier-2 honesty
    for doc in [
        "1.7976931348623157e308",
        "2.2250738585072014e-308",
        "-2.5e-22",
    ] {
        let mut vm = vm_at(PKG);
        let out: String = vm.call("f64_rt", (doc.to_string(),)).unwrap();
        assert_eq!(out, "STABLE", "f64_rt({doc:?})");
    }
}

// ---- bool: literals only; `1`/`0` are WrongType ----

#[test]
fn bool_laws() {
    let cases = [
        ("true", "OK:true"),
        ("false", "OK:false"),
        (" true ", "OK:true"),
        ("1", "ERR:WrongType@0:1:a bool"),
        ("0", "ERR:WrongType@0:0:a bool"),
        ("tru", "ERR:Unexpected@0:tru:true or false"),
        ("trueX", "ERR:Trailing@4:X:end of input"),
        ("", "ERR:Truncated@0::a bool"),
    ];
    for (doc, want) in cases {
        dec_expect("dec_bool", doc, want);
    }
    let mut vm = vm_at(PKG);
    let t: String = vm.call("enc_bool", (true,)).unwrap();
    assert_eq!(t, "true");
    let mut vm = vm_at(PKG);
    let f: String = vm.call("enc_bool", (false,)).unwrap();
    assert_eq!(f, "false");
}

// ---- str: the RFC 8259 escape set, both directions ----

#[test]
fn str_decode_escapes() {
    let cases = [
        // the shorthands
        ("\"a\\nb\"", "OK:a\nb"),
        ("\"a\\tb\"", "OK:a\tb"),
        ("\"\\b\\f\\r\"", "OK:\u{8}\u{c}\r"),
        ("\"\\\\\"", "OK:\\"),
        ("\"\\\"\"", "OK:\""),
        ("\"\\/\"", "OK:/"),
        // \\u escapes, surrogate pairs
        ("\"\\u4E16\"", "OK:世"),
        ("\"\\ud83d\\ude00\"", "OK:\u{1f600}"),
        // an unpaired surrogate is invalid JSON rut cannot represent —
        // Unexpected, never a silent replacement char
        ("\"\\uD800\"", "ERR:Unexpected@8:\\uD800:a surrogate pair"),
        ("\"\\uDEAD\"", "ERR:Unexpected@8:\\uDEAD:a codepoint"),
        // a broken \\u is a grammar miss
        ("\"\\uZZ\"", "ERR:Unexpected@6:Z:4 hex digits"),
        // raw control characters are invalid JSON
        ("\"a\nb\"", "ERR:Unexpected@2:\n:a string"),
        // non-ASCII passes through verbatim
        ("\"世\"", "OK:世"),
        // unterminated
        ("\"abc", "ERR:Truncated@4::a string"),
        // not a string
        ("42", "ERR:WrongType@0:4:a string"),
    ];
    for (doc, want) in cases {
        dec_expect("dec_str", doc, want);
    }
}

#[test]
fn str_encode_escapes() {
    let cases = [
        // the escape set: quote, backslash, C0 shorthands, \u00xx;
        // DEL and non-ASCII pass through verbatim
        ("plain", "\"plain\""),
        ("a\"b", "\"a\\\"b\""),
        ("a\\b", "\"a\\\\b\""),
        ("a\nb", "\"a\\nb\""),
        ("a\tb", "\"a\\tb\""),
        ("\u{1}", "\"\\u0001\""),
        ("\u{1f}", "\"\\u001f\""),
        ("世", "\"世\""),
        ("\u{7f}", "\"\u{7f}\""),
    ];
    for (arg, want) in cases {
        let mut vm = vm_at(PKG);
        let out: String = vm.call("enc_str", (arg.to_string(),)).unwrap();
        assert_eq!(out, want, "enc_str({arg:?})");
    }
}

#[test]
fn str_escape_round_trips() {
    // decode(encode(s)) == s, bit-exact, across the whole escape set
    let samples = [
        "plain",
        "",
        "a\"b",
        "a\\b",
        "a\nb\tc\rd",
        "\u{8}\u{c}",
        "\u{1}\u{1f}",
        "世界",
        "\u{7f}",
        "mixed \"q\" \\ / end\n",
    ];
    for s in samples {
        let mut vm = vm_at(PKG);
        let out: String = vm.call("str_rt", (s.to_string(),)).unwrap();
        assert_eq!(out, "RT", "str_rt({s:?})");
    }
}

// ---- [T]: the walker's array lane ----

#[test]
fn arr_decodes() {
    let cases = [
        ("[]", "OK:len=0"),
        ("[7]", "OK:len=1:7"),
        ("[7,8,9]", "OK:len=3:7:8:9"),
        ("[1, 2 , 3]", "OK:len=3:1:2:3"),
        // nested arrays: the element type answers first
        ("[[1,2],[3]]", "ERR:WrongType@1:[:an i64"),
    ];
    for (doc, want) in cases {
        dec_expect("dec_arr", doc, want);
    }
}

#[test]
fn arr_errors() {
    let cases = [
        ("[1,2", "ERR:Truncated@4::the container's closer"),
        ("[1,]", "ERR:Unexpected@3:]:an element or member"),
    ];
    for (doc, want) in cases {
        dec_expect("dec_arr", doc, want);
    }
}

#[test]
fn arr_encodes() {
    let mut vm = vm_at(PKG);
    let empty: String = vm.call("enc_arr_empty", ()).unwrap();
    assert_eq!(empty, "[]");
    let mut vm = vm_at(PKG);
    let three: String = vm.call("enc_arr_three", ()).unwrap();
    assert_eq!(three, "[7,8,9]");
    let mut vm = vm_at(PKG);
    let nested: String = vm.call("enc_arr_nested", ()).unwrap();
    assert_eq!(nested, "OK:[[1,2],[3]]");
}

// ---- ?T: null answers the (nil, nil) success (the top-level lift) ----

#[test]
fn opt_mapping() {
    let cases = [
        // the null case: (nil, nil) — successful absence, err == nil
        // disambiguates it from a decode failure
        ("null", "OK:nil"),
        ("55", "OK:55"),
        ("\"x\"", "ERR:WrongType@0:\":an i64"),
    ];
    for (doc, want) in cases {
        dec_expect("dec_q_i64", doc, want);
    }
    let mut vm = vm_at(PKG);
    let nil_doc: String = vm.call("enc_q_nil", ()).unwrap();
    assert_eq!(nil_doc, "null");
    let mut vm = vm_at(PKG);
    let val_doc: String = vm.call("enc_q_val", (55i64,)).unwrap();
    assert_eq!(val_doc, "55");
}

// ---- the struct lane: the walker reads the pub face ----

#[test]
fn struct_lane_decodes_the_pub_face() {
    // enc_row: the pub fields in declaration order; the map field is
    // the OLD BOUNDARY, now legal (the relaxation this phase lands);
    // the optional nil field answers null
    let mut vm = vm_at(PKG);
    let enc: String = vm.call("enc_row", ()).unwrap();
    assert_eq!(
        enc,
        "{\"id\":7,\"name\":\"seven\",\"scores\":{\"a\":1,\"b\":2},\"note\":null}"
    );
    let mut vm = vm_at(PKG);
    let dec: String = vm
        .call(
            "dec_row",
            (r#"{"id":7,"name":"seven","scores":{"a":1,"b":2},"note":null}"#.to_string(),),
        )
        .unwrap();
    assert_eq!(dec, "OK:7:seven:2:nil");
    // the optional field present decodes verbatim
    let mut vm = vm_at(PKG);
    let dec: String = vm
        .call(
            "dec_row",
            (r#"{"id":1,"name":"a","scores":{},"note":"hey"}"#.to_string(),),
        )
        .unwrap();
    assert_eq!(dec, "OK:1:a:0:hey");
}

#[test]
fn struct_round_trips_field_by_field() {
    // the full round trip, the map<str, i32> field included (the old
    // boundary, pinned legal), the optional verbatim
    let mut vm = vm_at(PKG);
    let out: String = vm.call("row_rt", ()).unwrap();
    assert_eq!(out, "RT", "the map-field struct round trip");
}

#[test]
fn single_field_record_round_trips() {
    let mut vm = vm_at(PKG);
    let out: String = vm.call("one_rt", ()).unwrap();
    assert_eq!(out, "RT:41");
}

#[test]
fn struct_strictness() {
    // an unknown key is WrongType naming the key, at the position past
    // its colon (`{"extra":` is 9 codepoints)
    dec_expect(
        "dec_row_unknown_key",
        r#"{"extra":9}"#,
        "ERR:WrongType@9:extra:a known field",
    );
    // a missing non-optional field is an error, in declaration order
    // (`{"id":1}` is 8 codepoints; `name` answers first)
    dec_expect(
        "dec_row_missing_field",
        r#"{"id":1}"#,
        "ERR:WrongType@8::field `name`",
    );
    // a missing OPTIONAL field lands nil (the ?T reading)
    dec_expect(
        "dec_row",
        r#"{"id":2,"name":"b","scores":{}}"#,
        "OK:2:b:0:nil",
    );
}

// ---- enum ----

#[test]
fn enum_laws() {
    let mut vm = vm_at(PKG);
    let on: String = vm.call("enc_shade", (true,)).unwrap();
    assert_eq!(on, "\"On\"");
    let mut vm = vm_at(PKG);
    let off: String = vm.call("enc_shade", (false,)).unwrap();
    assert_eq!(off, "\"Off\"");
    let cases = [
        ("\"On\"", "OK:On"),
        ("\"Off\"", "OK:Off"),
        (" \"Off\" ", "OK:Off"),
        // an unknown member name: WrongType naming the text, at the
        // token the walker captured
        (
            "\"Sideways\"",
            "ERR:WrongType@0:Sideways:an enum member of Shade",
        ),
        // a non-string doc: the string door's own error answers first
        ("7", "ERR:WrongType@0:7:a string"),
    ];
    for (doc, want) in cases {
        dec_expect("dec_shade", doc, want);
    }
}

// ---- map: the keyed table rides the walker (the wrappers' job, bare) ----

#[test]
fn map_families_decode() {
    for (entry, doc, want) in [
        ("dec_map_str", "{}", "OK:len=0"),
        ("dec_map_str", r#"{"k":1}"#, "OK:len=1"),
        ("dec_map_i64", r#"{"1":2}"#, "OK:len=1"),
        ("dec_map_bool", r#"{"true":2}"#, "OK:len=1"),
        ("dec_map_u64", r#"{"1":2}"#, "OK:len=1"),
    ] {
        dec_expect(entry, doc, want);
    }

    // an unparsable key text is WrongType naming the text
    dec_expect(
        "dec_map_i64_bad_key",
        r#"{"x":2}"#,
        "ERR:WrongType@5:x:an i64 key",
    );

    // bytes keys have no JSON spelling: `{}` is a legal empty map; any
    // member answers WrongType with the key union's disclosure
    dec_expect("dec_map_bytes", "{}", "OK:len=0");
    dec_expect(
        "dec_map_bytes",
        r#"{"k":1}"#,
        "ERR:WrongType@5:k:a str/i64/u64/bool key",
    );
}

// ---- set: `map<K, nil>` rides the KEYS' JSON array ----

#[test]
fn set_round_trips_as_the_key_array() {
    let mut vm = vm_at(PKG);
    let enc: String = vm.call("enc_set", ()).unwrap();
    assert_eq!(enc, "[\"alpha\",\"beta\"]", "the set's array spelling");
    let mut vm = vm_at(PKG);
    let out: String = vm.call("set_rt", ()).unwrap();
    assert_eq!(out, "RT", "the set round trip");
}

// ---- the boundary pins: shapes with no JSON spelling ----

#[test]
fn unspellable_targets_refuse() {
    // bytes: encode answers KeyUnsupported at the (empty) output
    let mut vm = vm_at(PKG);
    let enc: String = vm.call("enc_bytes", (b"AB".to_vec(),)).unwrap();
    assert_eq!(enc, "ERR:KeyUnsupported@0:$");
    // bytes: decode has no reflective shape
    dec_expect(
        "dec_bytes",
        "\"x\"",
        "ERR:WrongType@0::no reflective shape: bytes",
    );

    // an interface target: no reflective shape (decode); a SEALED
    // interface value encodes through its payload's effective type —
    // the value side never reports Interface, the concrete cell does
    dec_expect(
        "dec_iface",
        "{}",
        "ERR:WrongType@0::no reflective shape: [interface] Marker",
    );
    let mut vm = vm_at(PKG);
    let enc: String = vm.call("enc_iface", ()).unwrap();
    assert_eq!(enc, "{\"n\":2}", "the sealed value's pub face");

    // an opaque target
    dec_expect(
        "dec_opaque",
        "7",
        "ERR:WrongType@0::no reflective shape: opaque",
    );
    let mut vm = vm_at(PKG);
    let enc: String = vm.call("enc_opaque", ()).unwrap();
    assert_eq!(enc, "ERR:KeyUnsupported@0:$");

    // a fn target: no reflective shape (the name spelling is the
    // engine's; the refusal is the law)
    let out = dec("dec_fn", "1");
    assert!(
        out.starts_with("ERR:WrongType@0::no reflective shape: "),
        "fn target: {out}"
    );
    let mut vm = vm_at(PKG);
    let enc: String = vm.call("enc_fn", ()).unwrap();
    assert_eq!(enc, "ERR:KeyUnsupported@0:$");
}

#[test]
fn all_private_fields_encode_empty_and_decode_refuses() {
    // the pub face is the wire: a sealed struct encodes `{}`
    let mut vm = vm_at(PKG);
    let enc: String = vm.call("sealed_enc", ()).unwrap();
    assert_eq!(enc, "{}");
    // and the decode refuses — there is nothing to build with
    dec_expect(
        "sealed_dec",
        "{}",
        "ERR:WrongType@0::no reflective shape: Sealed",
    );
}

// ---- the custom lane (§5.5): `OverriddenJsonCodec` ----
//
// The fixture never names the codec interface in a value position:
// every hit below rides the DECLARED pair alone (the declared-fill
// law's json-side pin — get/dispatch hit a pair that never statically
// crossed).

#[test]
fn codec_pair_shape_round_trips() {
    // encode: the get dispatch answers the declaration — `[x, y]`
    let mut vm = vm_at(PKG);
    let enc: String = vm.call("point_enc", ()).unwrap();
    assert_eq!(enc, "[1,2]");
    // decode: the dispatch dispatch answers the same declaration
    dec_expect("point_dec", "[9,8]", "OK:9:8");
    // and the pair round-trips
    let mut vm = vm_at(PKG);
    let rt: String = vm.call("point_rt", ()).unwrap();
    assert_eq!(rt, "RT");
}

#[test]
fn codec_dispatches_at_any_depth_both_ways() {
    // the codec under an array element, a map value, and a nested
    // struct field — plain containers, zero code on the user side
    let mut vm = vm_at(PKG);
    let out: String = vm.call("nested_rt", ()).unwrap();
    assert_eq!(out, "RT", "the any-depth two-way dispatch");
}

#[test]
fn undeclared_types_answer_the_kind_walk() {
    // the two-nils death, half one: dispatch nil = UNDECLARED — the
    // method never ran and the reader is untouched, so the plain
    // struct's object decodes through the kind walk
    dec_expect("undeclared_point", "{\"p\":[1,2],\"n\":9}", "OK:1:2:9");
}

#[test]
fn the_composite_composes_default_and_custom_cores() {
    // A{B{C}}: encode dispatches on the b field (B's shell over
    // write_json(One)), the plain fields ride the walker
    let mut vm = vm_at(PKG);
    let enc: String = vm.call("abc_enc", ()).unwrap();
    assert_eq!(enc, "{\"b\":{\"v\":2,\"c\":{\"v\":7}},\"n\":1}");
    // and the whole composite round-trips through the dispatch chain
    let mut vm = vm_at(PKG);
    let rt: String = vm.call("abc_rt", ()).unwrap();
    assert_eq!(rt, "RT");
}

#[test]
fn codec_pair_error_half_goes_home_without_fail() {
    // the two-nils death, half two: B's of_json answers a SEMANTIC
    // failure WITHOUT touching the reader's channel — the walker's
    // unpack files the pair's error half itself (`{"b":{"v":2}` is 12
    // codepoints when B's object closes)
    dec_expect(
        "abc_missing_c",
        "{\"b\":{\"v\":2},\"n\":1}",
        "ERR:WrongType@12::field `c`",
    );
}

#[test]
fn codec_pair_stream_error_passes_through() {
    // the pair's stream-error half: B's of_json returns the reader's
    // own error and it lands verbatim (the `\"x\"` value at 10)
    dec_expect(
        "abc_stream_err",
        "{\"b\":{\"c\":\"x\"},\"n\":1}",
        "ERR:WrongType@10:\":an object",
    );
}

#[test]
fn codec_encode_error_restamps_the_cursor_facts() {
    // the codec returns a clean Misuse with author-filled at/path —
    // the walker's w.fail stamps the CURSOR's facts instead: `{"l":`
    // is 4 codepoints in, path $.l
    let mut vm = vm_at(PKG);
    let out: String = vm.call("lies_enc", ()).unwrap();
    assert_eq!(out, "ERR:Misuse@5:$.l", "the re-stamp");
}

#[test]
fn codec_encode_sticky_stream_error_stands() {
    // the codec fails the stream itself (NotFinite at the fail site,
    // `{"s":` = 5 codepoints) and hands back w.error() — the walker's
    // w.fail is a no-op, the stream's first error keeps its own stamp
    let mut vm = vm_at(PKG);
    let out: String = vm.call("sticky_enc", ()).unwrap();
    assert_eq!(out, "ERR:NotFinite@5:$.s", "the sticky first error");
}

// ---- the depth limit: 128, both directions, recoverable ----

#[test]
fn depth_decode() {
    // the reader's own container ops enforce the cap directly: 200 open
    // brackets answer Depth at the 129th (a DIRECT schema like `[i64]`
    // answers WrongType at the first type mismatch long before doc
    // nesting accrues — the type, not the doc, is the law)
    let mut vm = vm_at(PKG);
    let out: String = vm.call("reader_depth", ()).unwrap();
    assert!(out.starts_with("ERR:Depth@"), "deep decode: {out}");

    // 100 levels: inside the cap, the reader stays clean
    let mut vm = vm_at(PKG);
    let okout: String = vm.call("reader_depth_ok", ()).unwrap();
    assert_eq!(okout, "NOERR");
}

#[test]
fn depth_encode() {
    let mut vm = vm_at(PKG);
    let deep: String = vm.call("enc_deep", (200i32,)).unwrap();
    assert!(deep.starts_with("ERR:Depth@"), "deep encode: {deep}");
    let mut vm = vm_at(PKG);
    let okdeep: String = vm.call("enc_deep", (100i32,)).unwrap();
    assert_eq!(okdeep, "NOERR");
}

// ---- trailing garbage, truncation ----

#[test]
fn trailing_and_truncated() {
    let cases = [
        ("dec_i64", "1 2", "ERR:Trailing@2:2:end of input"),
        ("dec_i64", "1 x", "ERR:Trailing@2:x:end of input"),
        ("dec_i64", "{}", "ERR:WrongType@0:{:an i64"),
        ("dec_arr", "[1] ]", "ERR:Trailing@4:]:end of input"),
    ];
    for (entry, doc, want) in cases {
        dec_expect(entry, doc, want);
    }
}

// ---- the writer's public surface ----

#[test]
fn writer_surface() {
    let mut vm = vm_at(PKG);
    let out: String = vm.call("writer_demo", ()).unwrap();
    assert_eq!(
        out,
        "OK:{\"name\":\"rut\",\"n\":-7,\"ok\":true,\"x\":1.5,\"rows\":[1,2]}"
    );
}

#[test]
fn writer_not_finite() {
    // inf/nan have NO JSON spelling — the walker's float lane files
    // NotFinite at the output offset, with the lazily-built path
    let mut vm = vm_at(PKG);
    let out: String = vm.call("writer_not_finite", (f64::INFINITY,)).unwrap();
    assert_eq!(out, "ERR:NotFinite@7:$.bad");
}

// ---- the reader's public surface + skip ----

#[test]
fn reader_surface() {
    let cases = [
        ("{\"name\": \"rut\", \"age\": 9}", "OK:rut:9"),
        (
            // unknown keys skip grammatically (containers included)
            "{\"name\": \"a\", \"age\": 1, \"unknown\": {\"deep\": [true, null]}}",
            "OK:a:1",
        ),
    ];
    for (doc, want) in cases {
        let mut vm = vm_at(PKG);
        let out: String = vm.call("reader_walk", (doc.to_string(),)).unwrap();
        assert_eq!(out, want, "reader_walk({doc:?})");
    }
}

// ---- decode_json_bytes: STRICT UTF-8, never the lossy shortcut ----

#[test]
fn bytes_entry() {
    let mut vm = vm_at(PKG);
    let clean: String = vm.call("dec_bytes_i64", (b"17".to_vec(),)).unwrap();
    assert_eq!(clean, "OK:17");

    // 0xFF in the middle: InvalidUtf8 at the octet, hex `got`
    let mut vm = vm_at(PKG);
    let bad: String = vm.call("dec_bytes_i64", (vec![b'1', 0xFF, b'2'],)).unwrap();
    assert_eq!(bad, "ERR:InvalidUtf8@1:0xff:UTF-8");

    // a CJK lead octet with the continuation missing
    let mut vm = vm_at(PKG);
    let trunc: String = vm.call("dec_bytes_i64", (vec![0xE3],)).unwrap();
    assert_eq!(trunc, "ERR:InvalidUtf8@1:0x00:UTF-8");

    // C0 AF — the overlong '/', classically nasty — the lead octet C0
    // itself is rejected (an overlong lead can never start a sequence)
    let mut vm = vm_at(PKG);
    let overlong: String = vm.call("dec_bytes_i64", (vec![0xC0, 0xAF],)).unwrap();
    assert_eq!(overlong, "ERR:InvalidUtf8@0:0xc0:UTF-8");

    // an ED A0 continuation (surrogate range) — rejected
    let mut vm = vm_at(PKG);
    let surrogate: String = vm
        .call("dec_bytes_i64", (vec![b'"', 0xED, 0xA0, 0x80, b'"'],))
        .unwrap();
    assert!(
        surrogate.starts_with("ERR:InvalidUtf8"),
        "ed-a0: {surrogate}"
    );

    // F4 90 (beyond U+10FFFF) — rejected
    let mut vm = vm_at(PKG);
    let beyond: String = vm
        .call("dec_bytes_i64", (vec![0xF4, 0x90, 0x80, 0x80],))
        .unwrap();
    assert!(beyond.starts_with("ERR:InvalidUtf8"), "f4-90: {beyond}");

    // clean multi-byte content rides the same str cursor
    let mut vm = vm_at(PKG);
    let world: String = vm
        .call("dec_bytes_i64", ("-5".as_bytes().to_vec(),))
        .unwrap();
    assert_eq!(world, "OK:-5");
    let mut vm = vm_at(PKG);
    let cjk: String = vm
        .call("dec_bytes_str", ("\"\u{4e16}\"".as_bytes().to_vec(),))
        .unwrap();
    assert_eq!(cjk, "OK:世");
}

// ---- every error kind reachable (survey §3 matrix 1) ----

#[test]
fn every_decode_kind_reachable() {
    let mut vm = vm_at(PKG);
    let wt: String = vm.call("dec_i64", ("true".to_string(),)).unwrap();
    assert!(wt.contains("WrongType"), "{wt}");
    let mut vm = vm_at(PKG);
    let tr: String = vm.call("dec_i64", ("".to_string(),)).unwrap();
    assert!(tr.contains("Truncated"), "{tr}");
    let mut vm = vm_at(PKG);
    let un: String = vm.call("dec_str", ("\"\\uZZ\"".to_string(),)).unwrap();
    assert!(un.contains("Unexpected"), "{un}");
    let mut vm = vm_at(PKG);
    let dp: String = vm.call("reader_depth", ()).unwrap();
    assert!(dp.contains("Depth"), "{dp}");
    let mut vm = vm_at(PKG);
    let tl: String = vm.call("dec_i64", ("1 x".to_string(),)).unwrap();
    assert!(tl.contains("Trailing"), "{tl}");
    let mut vm = vm_at(PKG);
    let iu: String = vm.call("dec_bytes_i64", (vec![0xFFu8],)).unwrap();
    assert!(iu.contains("InvalidUtf8"), "{iu}");
}

#[test]
fn every_encode_kind_reachable() {
    // Depth: the cyclic writer (the expected failure — data, never a
    // trap); NotFinite: inf; KeyUnsupported: a bytes target — live
    // since the reflection rewrite (the walker's Bytes arm)
    let mut vm = vm_at(PKG);
    let deep: String = vm.call("enc_deep", (200i32,)).unwrap();
    assert!(deep.starts_with("ERR:Depth"), "{deep}");
    let mut vm = vm_at(PKG);
    let inf: String = vm.call("writer_not_finite", (f64::INFINITY,)).unwrap();
    assert_eq!(inf, "ERR:NotFinite@7:$.bad");
    let mut vm = vm_at(PKG);
    let key: String = vm.call("enc_bytes", (vec![1u8, 2u8],)).unwrap();
    assert_eq!(key, "ERR:KeyUnsupported@0:$");
}

// ---- the LIGHT consumer: json mounts base-only ----

#[test]
fn light_consumer_base_rows() {
    let mut vm = vm_at(LIGHT);
    let enc_i: String = vm.call("enc_i", (42i64,)).unwrap();
    assert_eq!(enc_i, "42");
    let mut vm = vm_at(LIGHT);
    let dec_i: String = vm.call("dec_i", ("-17".to_string(),)).unwrap();
    assert_eq!(dec_i, "OK:-17");
    let mut vm = vm_at(LIGHT);
    let dec_o: String = vm.call("dec_o", ("\"x\"".to_string(),)).unwrap();
    assert_eq!(dec_o, "OK:x");
    let mut vm = vm_at(LIGHT);
    let dec_b: String = vm.call("dec_b", ("true".to_string(),)).unwrap();
    assert_eq!(dec_b, "OK:true");
    let mut vm = vm_at(LIGHT);
    let dec_f: String = vm.call("dec_f", ("0.1".to_string(),)).unwrap();
    assert_eq!(dec_f, "OK:0.1");
    let mut vm = vm_at(LIGHT);
    let dec_a: String = vm.call("dec_a", ("[3,4]".to_string(),)).unwrap();
    assert_eq!(dec_a, "OK:len=2:3:4");
    let mut vm = vm_at(LIGHT);
    let dec_q: String = vm.call("dec_q", ("null".to_string(),)).unwrap();
    assert_eq!(dec_q, "nil");
    let mut vm = vm_at(LIGHT);
    // enc_a's own return is the nullable ?str (the entry surface's
    // Option crossing); read it as an Option
    let arr: Option<String> = vm.call("enc_a", ()).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(arr, Some("[1,2]".to_string()));
}

// ---- the json-perf batch phase 1: the reader's per-byte classification
// and the writer's chunk-buffer shape (unit pins through the public
// surface; the Rust side computes the expectations independently) ----

/// the expected per-codepoint struct for `classify_one`, computed HERE.
/// The rut ladder is: digit probe, ws probe, in-string probe — so the
/// ws trio answers 'w' even though it is ALSO a raw control in-string
/// (the dual classification the LUT experiment's bit 1|16 had to
/// carry; the probe pins the observable behavior, not the mechanism):
///   d digit (0-9), w whitespace, q string terminator,
///   c raw control (in-string), e the escape char, . content
fn expect_class(cp: u32) -> char {
    if (0x30..=0x39).contains(&cp) {
        return 'd';
    }
    match cp {
        // the quote and the backslash are in-string structs first
        0x22 => return 'q',
        0x5C => return 'e',
        // whitespace (the ws probe fires before the in-string one)
        0x09 | 0x0A | 0x0D | 0x20 => return 'w',
        _ => {}
    }
    if cp < 0x20 {
        return 'c';
    }
    '.'
}

#[test]
fn reader_byte_classification_total() {
    let mut want = String::new();
    for cp in 0..=255u32 {
        want.push(expect_class(cp));
    }
    let mut vm = vm_at(PKG);
    let out: String = vm.call("classify_report", ()).unwrap();
    assert_eq!(out.len(), 256, "one struct char per codepoint");
    assert_eq!(out, want, "total byte classification");
}

#[test]
fn reader_byte_classification_more() {
    // the array-context classification under the comma law: only the
    // comma itself and bytes the element grammar merges (digits) keep
    // the pair alive; `]` closes cleanly; whitespace and `-` are now
    // rejected (a missing comma is Unexpected), as is everything else
    let mut want = String::new();
    for cp in 0..=255u32 {
        want.push(match cp {
            0x2C | 0x30..=0x39 => ',',
            0x5D => ']',
            _ => '.',
        });
    }
    let mut vm = vm_at(PKG);
    let out: String = vm.call("classify_more_report", ()).unwrap();
    assert_eq!(out.len(), 256, "one struct char per codepoint");
    assert_eq!(out, want, "total comma/closer classification");
}

#[test]
fn writer_chunk_shapes_output_identical() {
    // the oracle is built HERE from the serde model, independently of
    // the writer's internal chunking: `{"big":[0,..,399],"nest":{..}}`
    let mut big = String::from("[");
    for i in 0..400 {
        if i > 0 {
            big.push(',');
        }
        big.push_str(&i.to_string());
    }
    big.push(']');
    let want = format!(
        "OK:{{\"big\":{},\"nest\":{{\"a\":[[\"x\\\"y\",null],{{}}],\"s\":\"tab\\there\\n\"}},\"empty\":{{}}}}",
        big
    );
    let mut vm = vm_at(PKG);
    let out: String = vm.call("writer_chunk_shapes", ()).unwrap();
    assert_eq!(out, want, "chunked writer output byte-identical");
}

#[test]
fn writer_chunk_flat_stream_and_dangling() {
    // a containerless stream crosses the cap too; the top-level shape
    // concatenates values with no separators (the caller's contract)
    let mut flat = String::new();
    for i in 0..300 {
        flat.push_str(&i.to_string());
    }
    let mut vm = vm_at(PKG);
    let out: String = vm.call("writer_flat_stream", ()).unwrap();
    assert_eq!(out, format!("OK:{flat}"));

    // the terminal door: a dangling key is Misuse, not a partial buffer
    let mut vm = vm_at(PKG);
    let out: String = vm.call("writer_finish_dangling", ()).unwrap();
    assert_eq!(out, "ERR:Misuse@12:$.dangling");
}

// ---- the new-law fixtures: the comma law, empty keys, offset, Misuse ----

#[test]
fn comma_law_is_strict() {
    // a member/element after the first requires a comma
    let mut vm = vm_at(PKG);
    let obj: String = vm
        .call("dec_comma_obj", (r#"{"id":1 "name":"a"}"#.to_string(),))
        .unwrap();
    assert!(obj.starts_with("ERR:Unexpected@8:"), "{obj}");

    let mut vm = vm_at(PKG);
    let arr: String = vm.call("dec_comma_arr", ("[1 2]".to_string(),)).unwrap();
    assert!(arr.starts_with("ERR:Unexpected@3:"), "{arr}");

    // a trailing comma is still a grammar miss
    let mut vm = vm_at(PKG);
    let trailing: String = vm.call("dec_comma_arr", ("[1,]".to_string(),)).unwrap();
    assert_eq!(trailing, "ERR:Unexpected@3:]:an element or member");
}

#[test]
fn empty_key_is_a_key() {
    dec_expect("dec_empty_key", r#"{"":1}"#, "OK:len=1");
}

#[test]
fn reader_offset_skips_whitespace() {
    let mut vm = vm_at(PKG);
    let out: String = vm.call("reader_offset", ("  {}".to_string(),)).unwrap();
    assert_eq!(out, "OK:4");
}

#[test]
fn writer_misuse_is_data() {
    let mut vm = vm_at(PKG);
    let key: String = vm.call("writer_misuse_key", ()).unwrap();
    assert_eq!(key, "ERR:Misuse@0:$");

    let mut vm = vm_at(PKG);
    let end: String = vm.call("writer_misuse_end", ()).unwrap();
    assert_eq!(end, "ERR:Misuse@1:$.?");
}

#[test]
fn writer_chunk_error_offsets() {
    // NotFinite after a field run: at counts the drained chunk too —
    // `{"a":1,"bad":` is 13 bytes
    let mut vm = vm_at(PKG);
    let out: String = vm
        .call("writer_not_finite_after_run", (f64::INFINITY,))
        .unwrap();
    assert_eq!(out, "ERR:NotFinite@13:$.bad");

    // Depth with a pending chunk: the outer object counts toward the
    // cap, so the 128th bracket fails the sticky model and the pending
    // key never emits: `{"x":` + 127 brackets = 132
    let mut vm = vm_at(PKG);
    let out: String = vm.call("writer_depth_key_offset", ()).unwrap();
    assert!(
        out.starts_with("ERR:Depth@132:$.x[1]"),
        "depth offset through the chunk: {out}"
    );
}
