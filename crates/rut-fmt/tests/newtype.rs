//! The newtype decl's formatter round trip: `struct Name(Wrapped);`
//! prints back in its positional spelling — never as the desugared
//! braced body — reparses clean, and is idempotent.

use rut_ast::parser::Mode;
use rut_fmt::format;

fn fmt(src: &str) -> String {
    format(src, Mode::Impl, &rut_fmt::Style::default()).expect("formats")
}

#[test]
fn positional_decl_prints_back_positional() {
    let out = fmt("struct JsonI64(i64);\n");
    assert!(
        out.contains("struct JsonI64(i64);"),
        "the positional spelling survives: {out:?}"
    );
    assert!(
        !out.contains("{ inner"),
        "never the desugared body: {out:?}"
    );
}

#[test]
fn generic_and_pub_heads_print_positional() {
    for src in [
        "pub struct TheirJson(TheirType);\n",
        "struct Tail<T>([T]);\n",
        "struct HashWrap<K requires Hashable>(K);\n",
    ] {
        let out = fmt(src);
        let want = src.trim_end_matches('\n');
        assert!(
            out.contains(want),
            "{src}: the spelling survives the printer: {out:?}"
        );
        // reparse + idempotence
        let again = format(&out, Mode::Impl, &rut_fmt::Style::default()).expect("reformats");
        assert_eq!(out, again, "{src}: idempotent");
    }
}
