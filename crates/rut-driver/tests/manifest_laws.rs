//! The manifest grammar's laws — `src/bundle/manifest/mod.rs`'s test
//! module, moved verbatim (the JSONC front stage, the strict-keys law,
//! the retired-key refusals, the dep tables, the wire pair).

use rut_driver::bundle::{parse_manifest, Manifest, PkgType};

const POUCH: &str = r#"
// pouch — the growable sequence package: Vec<T> in rut
{
  "name": "pouch"
}
"#;

#[test]
fn parses_name_and_entry() {
    // the post-repeal shape: the body is `mod.rut` beside the
    // manifest — the manifest names the pkg, spells its kind and
    // (for a host pkg) its surface. A lib pkg like pouch carries no
    // entry keys at all.
    let m = parse_manifest(POUCH).unwrap();
    assert_eq!(m.name.as_deref(), Some("pouch"));
    assert_eq!(m.entry.type_path, None);
    assert_eq!(m.pkg_type, PkgType::Lib);
    assert!(!m.type_declared);
}

#[test]
fn the_wire_pair_parses_and_consts_refuses() {
    // the wire pair is the CURRENT wire — the packer stamps it and
    // the bundle reader gates on it — so the one grammar parses it
    // (fields on `Manifest`); the retired `consts` table refuses
    // loudly, naming the fix
    let m =
        parse_manifest(r#"{"format": "rutbundle", "format_version": 13, "name": "x"}"#).unwrap();
    assert_eq!(m.format.as_deref(), Some("rutbundle"));
    assert_eq!(m.format_version, Some(13));
    let err = parse_manifest(r#"{"consts": 1}"#).unwrap_err();
    assert!(err.to_string().starts_with("consts: retired"), "{err}");
}

#[test]
fn the_retired_keys_refuse_even_value_shaped_wrong() {
    // the key's EXISTENCE is the crime, never its value (the
    // host_scope/namespace treatment) — the consts table refuses
    // shape-blind, and so do the pair's keys when the VALUE is
    // not what the grammar reads
    let err = parse_manifest(r#"{"format": 3}"#).unwrap_err();
    assert!(err.to_string().starts_with("format: expected"), "{err}");
    let err = parse_manifest(r#"{"format_version": "1"}"#).unwrap_err();
    assert!(
        err.to_string().starts_with("format_version: expected"),
        "{err}"
    );
    let err = parse_manifest(r#"{"consts": "nope"}"#).unwrap_err();
    assert!(err.to_string().starts_with("consts: retired"), "{err}");
}

#[test]
fn manifest_names_must_be_bare_package_names() {
    // scoped manifest names are retired — the diagnostic is
    // path-targeted and names the charset
    let err = parse_manifest(r#"{"name": "std:core"}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "name: 'std:core' is not a bare package name — expected [a-zA-Z0-9_]+"
    );
    let err = parse_manifest(r#"{"deps": {"std:math": {"path": "rut/calc"}}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps: 'std:math' is not a bare package name — expected [a-zA-Z0-9_]+"
    );
}

#[test]
fn deps_parse() {
    let text = r#"{"name": "app", "deps": {"core": {"path": "rut/core"}}}"#;
    let m = parse_manifest(text).unwrap();
    assert_eq!(m.deps.get("core").unwrap().get("path").unwrap(), "rut/core");
}

#[test]
fn pkg_type_defaults_to_lib_and_both_spellings_parse() {
    // absent `type` ⇒ lib — the ordinary source package
    let m = parse_manifest(r#"{"name": "pouch"}"#).unwrap();
    assert_eq!(m.pkg_type, PkgType::Lib);
    let m = parse_manifest(r#"{"name": "pouch", "type": "lib"}"#).unwrap();
    assert_eq!(m.pkg_type, PkgType::Lib);
    assert!(m.type_declared);
    // a host pkg SPELLS itself
    let m = parse_manifest(
        r#"{"name": "ink_host", "type": "host", "entry": {"type": "./ink_host.d.rut"}}"#,
    )
    .unwrap();
    assert_eq!(m.pkg_type, PkgType::Host);
}

#[test]
fn pkg_type_bad_value_is_path_targeted() {
    let err = parse_manifest(r#"{"name": "x", "type": "Host"}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "type: expected 'lib' or 'host', found 'Host'"
    );
    let err = parse_manifest(r#"{"name": "x", "type": "native"}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "type: expected 'lib' or 'host', found 'native'"
    );
}

#[test]
fn host_pkg_refuses_every_deps_table() {
    for table in ["deps", "dev-deps"] {
        let err = parse_manifest(&format!(
            r#"{{"name": "h", "type": "host", "entry": {{"type": "./h.d.rut"}}, "{table}": {{"ink": {{"path": "../ink"}}}}}}"#
        ))
        .unwrap_err();
        let want = format!(
            "`ink` appears in `[{table}]` of a `type = \"host\"` pkg — a host pkg is pure surface; the wrapper lib declares the dep, never the host pkg",
            table = table
        );
        assert_eq!(err.to_string(), want, "[{table}]");
    }
}

#[test]
fn host_pkg_entry_type_is_optional_mod_d_rut_is_the_default_root() {
    // the lib-parity amendment: `mod.d.rut` beside the manifest is
    // the auto-discovered default root, so `entry.type` is
    // OPTIONAL — the manifest cannot see files, so the
    // BOTH-missing refusal is the mount doors' law
    let m = parse_manifest(r#"{"name": "h", "type": "host"}"#).unwrap();
    assert_eq!(m.pkg_type, PkgType::Host);
    assert_eq!(m.entry.type_path, None);
    // a spelled entry still parses (and wins at the mount doors)
    let m =
        parse_manifest(r#"{"name": "h", "type": "host", "entry": {"type": "./h.d.rut"}}"#).unwrap();
    assert_eq!(m.entry.type_path.as_deref(), Some("./h.d.rut"));
}

#[test]
fn host_pkg_refuses_a_body() {
    // post-repeal, NO manifest can spell a body — the keys refuse
    // at the walk, before the host law fires (the mount doors
    // probe `mod.rut` and refuse the file-form body)
    let err = parse_manifest(
        r#"{"name": "h", "type": "host", "entry": {"type": "./h.d.rut", "lib": "./h.rut"}}"#,
    )
    .unwrap_err();
    assert!(err.to_string().contains("entry.lib: repealed"), "{err}");
}

#[test]
fn the_wire_pair_is_legal_optional_on_the_one_grammar() {
    // the packer stamps the pair into every packed manifest and
    // the bundle reader gates on it — so the ONE grammar parses
    // it (fields on `Manifest`), on a host manifest and a lib
    // manifest alike; a directory manifest carrying the pair is
    // unusual but harmless and legal
    let text = r#"{"format": "rutbundle", "format_version": 13, "name": "h", "type": "host", "entry": {"type": "./h.d.rut"}}"#;
    let m = parse_manifest(text).unwrap();
    assert_eq!(m.pkg_type, PkgType::Host);
    assert_eq!(m.format.as_deref(), Some("rutbundle"));
    assert_eq!(m.format_version, Some(13));
    let m = parse_manifest(r#"{"format_version": 13, "name": "x"}"#).unwrap();
    assert_eq!(m.format_version, Some(13));
}

#[test]
fn host_bundle_manifest_still_refuses_its_other_laws() {
    // the wire pair changes nothing else: the deps tables still
    // refuse WITH the pair present (`entry.type` stays optional —
    // the default-root discovery is the mount doors' law, never
    // the manifest's)
    for table in ["deps", "dev-deps"] {
        let err = parse_manifest(&format!(
            r#"{{"format": "rutbundle", "format_version": 13, "name": "h", "type": "host", "entry": {{"type": "./h.d.rut"}}, "{table}": {{"ink": {{"path": "../ink"}}}}}}"#
        ))
        .unwrap_err();
        assert!(
            err.to_string().contains("a host pkg is pure surface"),
            "[{table}]: {err}"
        );
    }
}

#[test]
fn format_version_must_be_an_integer() {
    // a JSON-legal but non-integer value trips the value law — the
    // reader gates on this field, so the grammar types it
    let err = parse_manifest(
        r#"{"format": "rutbundle", "format_version": "1", "name": "h", "type": "host", "entry": {"type": "./h.d.rut"}}"#,
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        r#"format_version: expected an integer, found "1""#
    );
    // a float is not an integer either — the JSON spellings are
    // the parser's business, the law only sees u64
    let err = parse_manifest(r#"{"format_version": 1.0}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "format_version: expected an integer, found 1.0"
    );
}

#[test]
fn syntax_errors_normalize_to_line_n() {
    // the syntax lane keeps the location: serde_json's message
    // under a `line N:` prefix — naming the ORIGINAL file's line
    // (the JSONC front stage never moves one)
    let err = parse_manifest("{\"name\": six}").unwrap_err();
    let msg = err.to_string();
    assert!(msg.starts_with("line 1: "), "{msg}");
    assert!(msg.contains("expected value"), "{msg}");
    let err = parse_manifest("{\n  \"name\": \"x\",\n  /\n}").unwrap_err();
    let msg = err.to_string();
    assert!(msg.starts_with("line 3: "), "{msg}");
}

#[test]
fn jsonc_comments_and_trailing_commas_parse() {
    // the full JSONC leniency: `//`, `/* */`, trailing commas —
    // at every table, the same value laws underneath
    let m = parse_manifest(
        r#"
// pouch — the growable sequence package
{
  // the header prose
  "name": "pouch", /* beside the value */
  "entry": {
// the surface
"type": "./pouch.d.rut", // trailing prose
  },
  "deps": {
"core": { "path": "rut/core", }, // the descriptor's tail
  },
  "style": { "indent": "2", },
}"#,
    )
    .unwrap();
    assert_eq!(m.name.as_deref(), Some("pouch"));
    assert_eq!(m.entry.type_path.as_deref(), Some("./pouch.d.rut"));
    assert_eq!(m.deps.get("core").unwrap().get("path").unwrap(), "rut/core");
    assert_eq!(m.style.get("indent").map(String::as_str), Some("2"));
}

#[test]
fn trailing_commas_are_legal_everywhere_json_was_not() {
    // the old syntax law refused these; the JSONC law parses them
    let m = parse_manifest(r#"{"name": "x", "deps": {"core": {"path": "p",},},}"#).unwrap();
    assert_eq!(m.deps.get("core").unwrap().get("path").unwrap(), "p");
}

#[test]
fn a_syntax_error_after_jsonc_syntax_names_the_original_line() {
    // the front stage's position law, through parse_manifest: the
    // comment block and the elided comma above do not move the line
    let err = parse_manifest(
        "{\n  // the header\n  /* multi\n     line */\n  \"name\": \"x\",\n  \"entry\": {\"type\": six},\n}",
    )
    .unwrap_err();
    let msg = err.to_string();
    assert!(msg.starts_with("line 6: "), "{msg}");
    assert!(msg.contains("expected value"), "{msg}");
}

#[test]
fn full_json_spellings_parse() {
    // standard JSON: \uXXXX escapes process to their characters,
    // integers ride u64 — the parser processes the spellings, the
    // value laws are unchanged
    let m = parse_manifest(r#"{"name": "p\u006Fuch"}"#).unwrap();
    assert_eq!(m.name.as_deref(), Some("pouch"));
    let m = parse_manifest(
        r#"{"name": "x", "format": "rutbundle", "format_version": 18446744073709551615}"#,
    )
    .unwrap();
    assert_eq!(m.format_version, Some(u64::MAX));
}

#[test]
fn duplicate_keys_are_last_wins() {
    // standard JSON semantics — serde_json keeps the last spelling,
    // the grammar adds no machinery (the TOML duplicate-key refusal
    // retired with the syntax)
    let m = parse_manifest(r#"{"name": "a", "name": "b"}"#).unwrap();
    assert_eq!(m.name.as_deref(), Some("b"));
    let m = parse_manifest(
        r#"{"deps": {"p": {"url": "https://x/a.rutbundle", "url": "https://x/b.rutbundle"}}}"#,
    )
    .unwrap();
    assert_eq!(
        m.deps.get("p").unwrap().get("url").unwrap(),
        "https://x/b.rutbundle"
    );
}

#[test]
fn name_type_mismatch_is_path_targeted() {
    // an integer is not a string — the value law's wording, the
    // path names the key
    let err = parse_manifest(r#"{"name": 3}"#).unwrap_err();
    assert_eq!(err.to_string(), "name: expected a string, found 3");
}

#[test]
fn unknown_top_level_keys_refuse_loudly_naming_the_key() {
    // the strict-keys law: the grammar carries NO unknown keys —
    // an unknown scalar, object, or array at the top level refuses
    // naming the key (no forward-compat lane, never a silent
    // ignore)
    let err = parse_manifest(r#"{"name": "x", "whatever": {"a": [1, 2]}}"#).unwrap_err();
    assert_eq!(err.to_string(), "manifest: unknown key 'whatever'");
    // the retired `peer-deps` table refuses the same way — no
    // retired-key lane, the grammar simply no longer knows it
    let err = parse_manifest(r#"{"name": "x", "peer-deps": {"pouch": {"path": "../pouch"}}}"#)
        .unwrap_err();
    assert_eq!(err.to_string(), "manifest: unknown key 'peer-deps'");
    // and the retired `inline` flag too
    let err = parse_manifest(r#"{"name": "ink", "inline": true}"#).unwrap_err();
    assert_eq!(err.to_string(), "manifest: unknown key 'inline'");
}

#[test]
fn the_known_objects_must_be_objects() {
    let err = parse_manifest(r#"{"entry": "./x.rut"}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "entry: expected an object, found \"./x.rut\""
    );
    let err = parse_manifest(r#"{"deps": []}"#).unwrap_err();
    assert_eq!(err.to_string(), "deps: expected an object, found []");
    let err = parse_manifest(r#"{"style": "indent=2"}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "style: expected an object, found \"indent=2\""
    );
    // and so must the whole document
    let err = parse_manifest("[1, 2]").unwrap_err();
    assert_eq!(err.to_string(), "manifest: expected a JSON object");
}

#[test]
fn the_ambiguity_law_rides_the_declared_kind_flag() {
    // the no-inference law: the manifest cannot see `mod.rut` (a
    // file), so the grammar only records whether `type` was
    // spelled — the MOUNT DOORS refuse the ambiguity
    // (`entry.type` + no declared kind + no `mod.rut`), naming
    // both fixes. Here: the flag travels.
    let m = parse_manifest(r#"{"name": "rt", "entry": {"type": "./rt.d.rut"}}"#).unwrap();
    assert!(!m.type_declared, "the kind was not spelled");
    // either spelling records it
    let m = parse_manifest(r#"{"name": "rt", "type": "host", "entry": {"type": "./rt.d.rut"}}"#)
        .unwrap();
    assert_eq!(m.pkg_type, PkgType::Host);
    assert!(m.type_declared);
    // an EXPLICIT `type = "lib"` with a surface and no body is the
    // sanctioned surface-only dev state — spelled, so no ambiguity
    let m = parse_manifest(r#"{"name": "dev", "type": "lib", "entry": {"type": "./dev.d.rut"}}"#)
        .unwrap();
    assert_eq!(m.pkg_type, PkgType::Lib);
    assert!(m.type_declared);
    // an UNDECLARED kind with a spelled surface parses here — the
    // ambiguity (no body on disk) refuses at the MOUNT DOORS,
    // naming both fixes; the manifest records only the flag
    let m = parse_manifest(r#"{"name": "rt", "entry": {"type": "./rt.d.rut"}}"#).unwrap();
    assert_eq!(m.pkg_type, PkgType::Lib);
    assert!(!m.type_declared);
}

#[test]
fn the_repealed_entry_keys_refuse_loudly() {
    // THE REPEAL: the directory grammar refuses all three keys, each
    // naming the fix — the root module is `mod.rut`; structure
    // lives in `mod` directories; the compiled view derives from
    // the surface
    let err = parse_manifest(r#"{"name": "x", "entry": {"lib": "./x.rut"}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "entry.lib: repealed — the root module is `mod.rut` beside the manifest: rename the file, drop the key"
    );
    let err = parse_manifest(r#"{"name": "x", "entry": {"libs": ["./a.rut"]}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "entry.libs: repealed — structure lives in `mod` directories: each file becomes `NAME/mod.rut` and the root declares `mod NAME;`"
    );
    let err = parse_manifest(r#"{"name": "x", "entry": {"ir": "./x.rutc"}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "entry.ir: repealed — the compiled view derives from the surface `entry.type` at pack time: drop the key"
    );
    // and the refusal fires even value-shaped wrong (the key's
    // existence is the crime, not its value)
    let err = parse_manifest(r#"{"entry": {"libs": "./a.rut"}}"#).unwrap_err();
    assert!(err.to_string().starts_with("entry.libs: repealed"), "{err}");
}

#[test]
fn entry_keys_are_path_targeted() {
    // the plan's canonical shape: the table's path, the key named
    // in the message — the refusal fires even value-shaped wrong
    // (the key's existence is the crime, not its value)
    let err = parse_manifest(r#"{"entry": {"lib": 3}}"#).unwrap_err();
    assert!(err.to_string().starts_with("entry.lib: repealed"), "{err}");
    let err = parse_manifest(r#"{"entry": {"libs": ["./a.rut", 1]}}"#).unwrap_err();
    assert!(err.to_string().starts_with("entry.libs: repealed"), "{err}");
    // unknown entry keys refuse (the entry strictness)
    let err = parse_manifest(r#"{"entry": {"type": "./x.d.rut", "feats": 1}}"#).unwrap_err();
    assert_eq!(err.to_string(), "entry: unknown key 'feats'");
}

#[test]
fn style_rows_are_string_typed() {
    let m = parse_manifest(r#"{"name": "x", "style": {"indent": "2"}}"#).unwrap();
    assert_eq!(m.style.get("indent").map(String::as_str), Some("2"));
    let err = parse_manifest(r#"{"style": {"indent": 2}}"#).unwrap_err();
    assert_eq!(err.to_string(), "style: expected a string for 'indent'");
}

#[test]
fn underscore_keys_retire_loudly_everywhere() {
    // the retired prose lane: an `_`-key refuses at EVERY table,
    // naming the key and the JSONC fix — never a silent ignore
    // (the migrated manifests speak `//` comments, which parse)
    let err = parse_manifest(r#"{"_comment": "prose", "name": "x"}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "manifest: `_comment` — the `_`-prefixed prose lane retired; JSONC comments are the prose now (write a `//` comment above the key)"
    );
    let err = parse_manifest(r#"{"entry": {"_note": "why", "lib": "./x.rut"}}"#).unwrap_err();
    assert!(
        err.to_string()
            .starts_with("entry: `_note` — the `_`-prefixed prose lane retired"),
        "{err}"
    );
    let err =
        parse_manifest(r#"{"deps": {"_private": "why", "core": {"path": "p"}}}"#).unwrap_err();
    assert!(err.to_string().starts_with("deps: `_private`"), "{err}");
    let err = parse_manifest(r#"{"deps": {"core": {"_hint": "why", "path": "p"}}}"#).unwrap_err();
    assert!(err.to_string().starts_with("deps.core: `_hint`"), "{err}");
    let err = parse_manifest(r#"{"dev-deps": {"p": {"_hint": "why", "path": ".."}}}"#).unwrap_err();
    assert!(err.to_string().starts_with("dev-deps.p: `_hint`"), "{err}");
    let err = parse_manifest(r#"{"style": {"_why": "2"}}"#).unwrap_err();
    assert!(err.to_string().starts_with("style: `_why`"), "{err}");
    // the JSONC spelling of the same prose parses — the fix works
    let m = parse_manifest("// prose\n{\"name\": \"x\"}").unwrap();
    assert_eq!(m.name.as_deref(), Some("x"));
}

#[test]
fn host_scope_retires_loudly_and_inline_refuses() {
    // `host_scope` (the retired registration-prefix override)
    // refuses at parse, naming the fix — the registration scope is
    // the package name. `inline` (the retired source-inlining
    // flag) lost its forward-compat ride with the strict-keys law:
    // it refuses as the unknown key it now is.
    let err = parse_manifest(
        r#"{"name": "ink_host", "entry": {"type": "./ink_host.d.rut"}, "host_scope": "ink_host"}"#,
    )
    .unwrap_err();
    assert!(err.to_string().starts_with("host_scope: retired"), "{err}");
    assert!(
        err.to_string()
            .contains("the registration scope is the package name"),
        "{err}"
    );
    let err = parse_manifest(r#"{"name": "ink", "inline": true}"#).unwrap_err();
    assert_eq!(err.to_string(), "manifest: unknown key 'inline'");
    // `namespace` (the retired qualified-access head) names the
    // spellings that replaced it — module paths and `pub use`
    // re-exports (D8: never "bare consts", the manifest no longer
    // carries any)
    let err = parse_manifest(r#"{"name": "x", "namespace": "Math"}"#).unwrap_err();
    assert!(
        err.to_string().contains(
            "module paths (`use calc::{ math }`) and `pub use` re-exports are the spellings now"
        ),
        "{err}"
    );
}

// ---- the dep kinds: the two tables, D4 — the T11
// manifest-error shapes ----

/// The pinned grammar: `deps` + `dev-deps`, the only dep tables.
const JSON: &str = r#"
{
  "name": "json",

  "dev-deps": {
"pouch":   { "path": "../pouch" },
"nmapset": { "path": "../nmapset" }
  }
}
"#;

#[test]
fn dev_tables_parse() {
    let m = parse_manifest(JSON).unwrap();
    assert!(m.dev_deps.contains_key("pouch"));
    assert_eq!(
        m.dev_deps.get("pouch").unwrap().get("path").unwrap(),
        "../pouch"
    );
    // the dev descriptor is `path`-only: no `optional` bool, no
    // `lib` group key — dev presence is name-based at the root
    assert_eq!(m.dev_deps.get("pouch").unwrap().len(), 1);
}

#[test]
fn manifest_lib_builds_presence_only_rows_the_grammar_rejects() {
    // the structural constructor: a lib manifest whose deps rows
    // are presence-only (empty descriptor maps) — legal HERE only,
    // the same shape as text refuses
    let m = Manifest::lib("app", &["ink", "pouch"]);
    assert_eq!(m.name.as_deref(), Some("app"));
    assert_eq!(m.pkg_type, PkgType::Lib);
    assert!(!m.type_declared);
    assert!(m.deps.contains_key("ink") && m.deps.contains_key("pouch"));
    assert!(m.deps.get("ink").unwrap().is_empty(), "presence-only");
    // the json grammar keeps its law: a pathless descriptor in TEXT
    // refuses loudly
    let err = parse_manifest(r#"{"name": "app", "deps": {"ink": {}}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.ink: the descriptor has no source — 'path' for a directory, or 'url' for a remote artifact"
    );
}

#[test]
fn t11_optional_rejected_inside_deps() {
    let err = parse_manifest(r#"{"deps": {"pouch": {"path": "../pouch", "optional": true}}}"#)
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.pouch: 'optional' is not a deps-descriptor key"
    );
}

#[test]
fn t11_unknown_descriptor_key_is_path_targeted() {
    let err = parse_manifest(r#"{"deps": {"pouch": {"path": "..", "feats": "x"}}}"#).unwrap_err();
    assert_eq!(err.to_string(), "deps.pouch: unknown key 'feats'");
    let err = parse_manifest(r#"{"dev-deps": {"pouch": {"path": "..", "git": "x"}}}"#).unwrap_err();
    assert_eq!(err.to_string(), "dev-deps.pouch: unknown key 'git'");
    // the dev descriptor keeps NO flags: the peer machinery's
    // `optional`/`lib` bits refuse as the unknown keys they now are
    let err =
        parse_manifest(r#"{"dev-deps": {"pouch": {"path": "..", "optional": true}}}"#).unwrap_err();
    assert_eq!(err.to_string(), "dev-deps.pouch: unknown key 'optional'");
    let err =
        parse_manifest(r#"{"dev-deps": {"pouch": {"path": "..", "lib": "./serde_pouch.rut"}}}"#)
            .unwrap_err();
    assert_eq!(err.to_string(), "dev-deps.pouch: unknown key 'lib'");
}

#[test]
fn t11_descriptor_must_be_an_object() {
    let err = parse_manifest(r#"{"deps": {"pouch": "../pouch"}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.pouch: expected an object, found \"../pouch\""
    );
}

#[test]
fn t11_d4_deps_beside_dev_is_the_collision() {
    let err = parse_manifest(
        r#"{"name": "j", "deps": {"pouch": {"path": "../pouch"}}, "dev-deps": {"pouch": {"path": "../pouch"}}}"#,
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "`pouch` appears in both `[deps]` and `[dev-deps]` — a package is either pulled transitively or held for development, never both"
    );
    // the fixture's dev-only pairing parses
    assert!(parse_manifest(JSON).is_ok());
}

// ---- the url source kind: one descriptor, one source; the
// retired pin ----

#[test]
fn url_dep_parses_and_the_pin_is_retired_in_directories() {
    // the url row's new shape: no pin — pins live in rut.lock
    let m = parse_manifest(
        r#"{"name": "app", "deps": {"pouch": {"url": "https://example.com/pouch.rutbundle"}}}"#,
    )
    .unwrap();
    let d = m.deps.get("pouch").unwrap();
    assert_eq!(d.get("url").unwrap(), "https://example.com/pouch.rutbundle");
    assert!(
        d.get("sha256").is_none(),
        "the pin is retired from the grammar"
    );
    // the retirement is LOUD (the host_scope treatment): the key's
    // existence is the crime, never a silent ignore
    let err = parse_manifest(
        r#"{"name": "app", "deps": {"pouch": {"url": "https://example.com/pouch.rutbundle", "sha256": "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"}}}"#,
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.pouch: 'sha256' retired — pins live in rut.lock (run `rut install`)"
    );
    // the refusal fires even value-shaped wrong (bad hex, beside
    // path — the key is retired, not its value)
    let err = parse_manifest(
        r#"{"deps": {"pouch": {"url": "https://x/p.rutbundle", "sha256": "nothex"}}}"#,
    )
    .unwrap_err();
    assert!(
        err.to_string().starts_with("deps.pouch: 'sha256' retired"),
        "{err}"
    );
    let err = parse_manifest(r#"{"deps": {"pouch": {"path": "../pouch", "sha256": "nothex"}}}"#)
        .unwrap_err();
    assert!(
        err.to_string().starts_with("deps.pouch: 'sha256' retired"),
        "{err}"
    );
}

#[test]
fn url_descriptor_refusal_matrix() {
    // url + path: one descriptor, one source
    let err = parse_manifest(
        r#"{"deps": {"pouch": {"url": "https://x/p.rutbundle", "path": "../pouch"}}}"#,
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.pouch: 'path' and 'url' are both set — one descriptor, one source: a directory or a remote url, never both"
    );
    // neither
    let err = parse_manifest(r#"{"deps": {"pouch": {}}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.pouch: the descriptor has no source — 'path' for a directory, or 'url' for a remote artifact"
    );
    // non-http(s)
    let err = parse_manifest(r#"{"deps": {"pouch": {"url": "ftp://x/p.rutbundle"}}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.pouch: 'url' must be an http(s) url, found 'ftp://x/p.rutbundle'"
    );
    // unknown keys keep the entry strictness
    let err =
        parse_manifest(r#"{"deps": {"pouch": {"url": "https://x/p", "feats": "x"}}}"#).unwrap_err();
    assert_eq!(err.to_string(), "deps.pouch: unknown key 'feats'");
}

#[test]
fn dev_tables_refuse_the_url_kind() {
    // `dev-deps` stays path-only — its rows mount only for the
    // pkg's own self-build walk (directories, never fetches)
    let err =
        parse_manifest(r#"{"dev-deps": {"pouch": {"url": "https://x/p.rutbundle"}}}"#).unwrap_err();
    assert_eq!(err.to_string(), "dev-deps.pouch: unknown key 'url'");
}
