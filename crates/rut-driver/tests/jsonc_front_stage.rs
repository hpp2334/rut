//! The JSONC front stage through the public doors — every manifest and
//! lock parse rides `jsonc::strip` (the same stage, pinned by
//! `lock_laws.rs`'s front-stage test), so the comment/comma laws pin
//! through `parse_manifest`/`parse_lock`: comments in every table
//! position, strings immune, trailing commas at every nesting level,
//! CRLF, the block-comment corners, and the position law (a syntax
//! error names the ORIGINAL line). Re-pinned from `jsonc.rs`'s
//! `#[cfg(test)]` module (Phase 8): same scenarios, same names — the
//! assertions ride the grammar doors, the strip-internal byte shapes
//! died with them.

use rut_driver::{parse_lock, parse_manifest};

// ---- comments in every position; strings are immune ----

#[test]
fn comments_in_every_table_position() {
    let text = r#"{
  // before the root's first key
  "name": "x", // after a value
  /* a block comment on its own line */
  "entry": {
    // inside entry
    "type": "./x.d.rut", /* beside a value */
  },
  "deps": {
    // inside the deps table
    "core": {
      // inside a descriptor
      "path": "rut/core", // trailing prose
    },
  },
  "style": {
    // inside style
    "indent": "2",
  },
}
// after the root"#;
    let m = parse_manifest(text).expect("comments in every position parse");
    assert_eq!(m.name.as_deref(), Some("x"));
    assert_eq!(
        m.entry.type_path.as_deref(),
        Some("./x.d.rut"),
        "the entry table's row rides"
    );
    assert_eq!(
        m.deps["core"].get("path").map(String::as_str),
        Some("rut/core"),
        "the descriptor's row rides"
    );
    assert_eq!(
        m.style.get("indent").map(String::as_str),
        Some("2"),
        "the style row rides"
    );
}

#[test]
fn comments_inside_strings_are_not_stripped() {
    // the string state machine: a url value carries `//` (and a block
    // comment mark) and rides verbatim; escaped quotes keep the string
    // open across `//`
    let text = r#"{
  "name": "x",
  "deps": {
    "p": {
      "url": "https://example.com/p.rutbundle // not a comment /* neither */",
    },
  },
  "style": {
    "prose": "he said \"hi\" // and the quote kept the string open",
    "block": "a/*b*/c",
  },
}"#;
    let m = parse_manifest(text).expect("comment marks inside strings are text");
    assert_eq!(
        m.deps["p"].get("url").map(String::as_str),
        Some("https://example.com/p.rutbundle // not a comment /* neither */"),
        "the url row rides whole — `//` inside the string is not a comment"
    );
    assert_eq!(
        m.style.get("prose").map(String::as_str),
        Some("he said \"hi\" // and the quote kept the string open"),
    );
    assert_eq!(m.style.get("block").map(String::as_str), Some("a/*b*/c"));
}

#[test]
fn comment_marks_in_keys_ride_into_the_unknown_key_refusal() {
    // a key's comment marks are TEXT — they ride into the grammar's
    // strict-keys law, which refuses LOUDLY naming the key
    let text = r#"{"na//me": "x"}"#;
    let err = parse_manifest(text).unwrap_err();
    assert!(err.to_string().contains("unknown key 'na//me'"), "{err}");
}

// ---- trailing commas at every nesting level ----

#[test]
fn trailing_commas_at_every_nesting_level() {
    // object levels through the manifest: root, deps table, descriptor,
    // dev-deps, entry, style
    let text = r#"{
  "name": "x",
  "entry": {"type": "./x.d.rut",},
  "deps": {"core": {"path": "rut/core",},},
  "dev-deps": {"p": {"path": "..",}},
  "style": {"indent": "2",},
}"#;
    let m = parse_manifest(text).expect("trailing commas at every object level parse");
    assert_eq!(
        m.deps["core"].get("path").map(String::as_str),
        Some("rut/core")
    );
    assert_eq!(m.dev_deps["p"].get("path").map(String::as_str), Some(".."));
    assert_eq!(
        m.entry.type_path.as_deref(),
        Some("./x.d.rut"),
        "the entry table rides"
    );
    assert_eq!(m.style.get("indent").map(String::as_str), Some("2"));
    // the ARRAY level through the lock (the same front stage): the
    // deps list and each row object
    let lock = r#"{
  "format": "rutlock",
  "format_version": 1,
  "deps": [
    { "pkg": "p", "url": "https://x/p.zip", "sha256": "2f6e6a20c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e", },
  ],
}"#;
    let parsed = parse_lock(lock).expect("trailing commas at the array level parse");
    assert_eq!(parsed.deps().len(), 1);
    assert_eq!(parsed.deps()[0].pkg, "p");
}

#[test]
fn a_comment_may_sit_between_the_comma_and_its_closer() {
    // the trailing-comma probe skips whole comments — the manifest's
    // table and the lock's array both elide a comma whose closer sits
    // behind one
    let text = "{\n  \"style\": {\"a\": \"1\", /* why */ },\n  \"name\": \"x\", // why\n}";
    let m = parse_manifest(text).expect("a comment behind the comma elides it");
    assert_eq!(m.style.get("a").map(String::as_str), Some("1"));
    let lock = "{\n  \"format\": \"rutlock\",\n  \"format_version\": 1,\n  \"deps\": [\n    \
                { \"pkg\": \"p\", \"url\": \"https://x/p.zip\", \
                \"sha256\": \"2f6e6a20c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e\" }, \
                /* why */\n  ],\n}";
    let parsed = parse_lock(lock).expect("the lock's array elides it too");
    assert_eq!(parsed.deps().len(), 1);
}

#[test]
fn real_commas_ride() {
    // a comma followed by another member is NOT trailing — the elider
    // must not touch it (the whole document parses, and every member
    // of the two-row table is present, only if the real separators
    // survived)
    let text = r#"{"name": "x", "deps": {"a": {"path": "rut/a"}, "b": {"path": "rut/b"}}}"#;
    let m = parse_manifest(text).expect("real commas ride");
    assert_eq!(m.deps.len(), 2, "both rows rode — no comma was elided");
    assert_eq!(m.deps["b"].get("path").map(String::as_str), Some("rut/b"));
}

// ---- CRLF ----

#[test]
fn crlf_lines_survive_comments_and_trailing_commas() {
    let text = "{\r\n  // header\r\n  \"name\": \"x\", /* mid */\r\n  \"entry\": {\"type\": \"./x.d.rut\",},\r\n}\r\n";
    let m = parse_manifest(text).expect("CRLF survives the stage");
    assert_eq!(m.name.as_deref(), Some("x"));
    assert_eq!(m.entry.type_path.as_deref(), Some("./x.d.rut"));
}

// ---- block comments: first `*/` closes; no nesting ----

#[test]
fn the_first_close_ends_a_block_comment() {
    // `/* a /* b */` is ONE comment: the inner `/*` is text
    let text = r#"/* a /* b */ {"name": "x"}"#;
    let m = parse_manifest(text).expect("the first close ends the comment");
    assert_eq!(m.name.as_deref(), Some("x"));
}

#[test]
fn a_late_close_is_code_and_refuses() {
    // after the first `*/` the rest is code — `*/` out here is the
    // syntax error it always was
    let text = r#"{"name": "x"} /* outer /* inner */ still-open */"#;
    let err = parse_manifest(text).unwrap_err();
    assert!(err.to_string().contains("trailing characters"), "{err}");
}

#[test]
fn multiline_block_comments_keep_the_line_count() {
    // THE position law's shape: the comment's newlines are kept, so
    // the mistake AFTER a multiline comment reports on its ORIGINAL
    // line — nothing moved
    let text = "{\n  /* one\n     two\n     three */\n  \"name\": six\n}";
    let err = parse_manifest(text).unwrap_err();
    assert!(err.to_string().starts_with("line 5:"), "{err}");
}

// ---- the error lanes: serde_json's own wording, original lines ----

#[test]
fn unterminated_block_comment_is_serde_jsons_eof() {
    let text = "{\n  /* never closed\n  \"name\": \"x\"\n}";
    let err = parse_manifest(text).unwrap_err();
    assert!(err.to_string().contains("EOF while parsing"), "{err}");
}

#[test]
fn a_bare_slash_is_the_syntax_error_it_always_was() {
    // a lone `/` starts nothing — leave it for serde_json to refuse
    let text = "{\n  \"name\": \"x\",\n  / bad\n}";
    let err = parse_manifest(text).unwrap_err();
    assert!(err.to_string().contains("line 3"), "{err}");
}

#[test]
fn syntax_errors_name_the_original_line_after_jsonc_syntax() {
    // THE position law, end to end: comments and an elided comma
    // above the mistake do not move the line the parser reports —
    // the refusal carries the `line N:` prefix naming the ORIGINAL
    // file's line
    let text = "{\n  // the header\n  /* multi\n     line */\n  \"name\": \"x\",\n  \"entry\": {\"type\": six},\n}";
    let err = parse_manifest(text).unwrap_err();
    assert!(err.to_string().starts_with("line 6:"), "{err}");
}
