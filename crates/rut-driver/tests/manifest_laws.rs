//! The manifest grammar's laws — `src/bundle/manifest/mod.rs`'s test
//! module, moved (the JSONC front stage, the strict-keys law, the
//! retired-key refusals, the dep tables, the `.zip` url law).

use rut_driver::{parse_manifest, parse_manifest_named, Manifest};

const GEN: &str = r#"
// gen — a hermetic fixture package (parser laws only)
{
  "name": "gen"
}
"#;

#[test]
fn parses_the_name() {
    // the one-package shape: the manifest names the pkg; the root
    // module is `src/index.rut` — no `type`, no `entry`
    let m = parse_manifest(GEN).unwrap();
    assert_eq!(m.name.as_deref(), Some("gen"));
}

#[test]
fn consts_refuses() {
    // the retired `consts` table refuses loudly, naming the fix. The
    // source zip has no wire version — `format`/`format_version` are
    // ordinary unknown keys (the strict-keys law below).
    let err = parse_manifest(r#"{"consts": 1}"#).unwrap_err();
    assert!(err.to_string().starts_with("consts: retired"), "{err}");
}

#[test]
fn the_retired_keys_refuse_even_value_shaped_wrong() {
    // the key's EXISTENCE is the crime, never its value (the
    // host_scope/namespace treatment) — the consts table refuses
    // shape-blind. The retired wire pair is an unknown key now: any
    // value refuses through the strict-keys law, never a value law.
    let err = parse_manifest(r#"{"format": 3}"#).unwrap_err();
    assert_eq!(err.to_string(), "manifest: unknown key 'format'");
    let err = parse_manifest(r#"{"format_version": "1"}"#).unwrap_err();
    assert_eq!(err.to_string(), "manifest: unknown key 'format_version'");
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
    let err = parse_manifest(r#"{"deps": {"std:math": {"path": "pkgs/ink/rut"}}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps: 'std:math' is not a bare package name — expected [a-zA-Z0-9_]+"
    );
}

#[test]
fn deps_parse() {
    let text = r#"{"name": "app", "deps": {"core": {"path": "rut/core"}}}"#;
    let m = parse_manifest(text).unwrap();
    assert_eq!(m.deps.get("core").unwrap().path().unwrap(), "rut/core");
}

#[test]
fn version_is_optional_and_strict_canonical_x_y_z() {
    let m = parse_manifest(r#"{"name": "flow"}"#).unwrap();
    assert_eq!(m.version, None);
    for version in ["0.0.0", "1.2.3", "4294967295.4294967295.4294967295"] {
        let text = format!(r#"{{"name": "flow", "version": "{version}"}}"#);
        let m = parse_manifest(&text).unwrap();
        assert_eq!(m.version.map(|v| v.to_string()).as_deref(), Some(version));
    }
    for bad in [
        "v1.2.3",
        "1.2",
        "1.2.3.4",
        "01.2.3",
        "1.02.3",
        "1.2.03",
        "-1.2.3",
        "1.2.3-rc",
        "1.2.3 ",
        "",
        "4294967296.0.0",
    ] {
        let text = format!(r#"{{"name": "flow", "version": "{bad}"}}"#);
        let err = parse_manifest(&text).unwrap_err();
        assert!(
            err.to_string().starts_with("version: "),
            "{bad}: the refusal is path-targeted: {err}"
        );
    }
    let err = parse_manifest(r#"{"name": "flow", "version": 123}"#).unwrap_err();
    assert_eq!(err.to_string(), "version: expected a string, found 123");
}

#[test]
fn parsed_version_and_request_vocabulary() {
    use rut_driver::{version_satisfies, Version, VersionRequest};

    let v = Version::parse("1.2.3").expect("a canonical version");
    assert_eq!(
        v,
        Version {
            major: 1,
            minor: 2,
            patch: 3
        }
    );
    assert_eq!(v.to_string(), "1.2.3");
    for bad in ["v1.2.3", "1.2", "01.2.3", "4294967296.0.0", ""] {
        assert!(Version::parse(bad).is_err(), "{bad}");
    }

    let exact = VersionRequest::parse("1.2.3").expect("exact request");
    let minor = VersionRequest::parse("1.2").expect("minor request");
    let major = VersionRequest::parse("1").expect("major request");
    let latest = VersionRequest::parse("latest").expect("latest request");
    assert_eq!(exact.to_string(), "1.2.3");
    assert_eq!(minor.to_string(), "1.2");
    assert_eq!(major.to_string(), "1");
    assert_eq!(latest.to_string(), "latest");
    assert!(version_satisfies(&exact, &v));
    assert!(version_satisfies(&minor, &v));
    assert!(version_satisfies(&major, &v));
    assert!(version_satisfies(&latest, &v));
    assert!(!version_satisfies(
        &VersionRequest::parse("1.3").unwrap(),
        &v
    ));
    assert!(!version_satisfies(&VersionRequest::parse("2").unwrap(), &v));
    for bad in ["1.2.3.4", "v1", "01", "1.02", "1.2-rc", ""] {
        assert!(VersionRequest::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_kind_and_entry_keys_refuse_with_the_retirement_message() {
    // THE ONE-PACKAGE LAW: `type` and `entry` are retired — one
    // package kind (a `host fn` row rides any package's module tree),
    // one root (`src/index.rut`). Each refusal names the law; both fire
    // shape-blind (the value never reaches a type law).
    let err = parse_manifest(r#"{"name": "x", "type": "lib"}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "type: retired — there is one package kind; a `host function` row rides any package's file set"
    );
    let err = parse_manifest(r#"{"name": "x", "type": "host"}"#).unwrap_err();
    assert!(err.to_string().starts_with("type: retired"), "{err}");
    let err = parse_manifest(r#"{"name": "x", "type": 3}"#).unwrap_err();
    assert!(err.to_string().starts_with("type: retired"), "{err}");
    let err = parse_manifest(r#"{"name": "x", "entry": {"type": "./x.rut"}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "entry: retired — the root module is `src/index.rut` under the package; a file joins the package when an import names it"
    );
    let err = parse_manifest(r#"{"entry": 3}"#).unwrap_err();
    assert!(err.to_string().starts_with("entry: retired"), "{err}");
}

#[test]
fn syntax_errors_carry_line_and_column() {
    // the located parser reports `line:col:` over the ORIGINAL bytes
    let err = parse_manifest("{\"name\": six}").unwrap_err();
    assert_eq!(err.to_string(), "1:10: expected value");
    let err = parse_manifest("{\n  \"name\": \"x\",\n  /\n}").unwrap_err();
    assert_eq!(err.to_string(), "3:3: expected object key");
    // the named door prefixes the file path
    let err = parse_manifest_named(
        "app/rut.jsonc",
        "{\n  \"name\": \"x\",\n  \"style\": {\"indent\": six},\n}",
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "app/rut.jsonc:3:23: expected value");
}

#[test]
fn jsonc_comments_and_trailing_commas_parse() {
    // the full JSONC leniency: `//`, `/* */`, trailing commas —
    // at every table, the same value laws underneath
    let m = parse_manifest(
        r#"
// gen — a hermetic fixture package
{
  // the header prose
  "name": "gen", /* beside the value */
  "deps": {
"core": { "path": "rut/core", }, // the descriptor's tail
  },
  "style": { "indent": "2", },
}"#,
    )
    .unwrap();
    assert_eq!(m.name.as_deref(), Some("gen"));
    assert_eq!(m.deps.get("core").unwrap().path().unwrap(), "rut/core");
    assert_eq!(m.style.get("indent").map(String::as_str), Some("2"));
}

#[test]
fn trailing_commas_are_legal_everywhere_json_was_not() {
    // the old syntax law refused these; the JSONC law parses them
    let m = parse_manifest(r#"{"name": "x", "deps": {"core": {"path": "p",},},}"#).unwrap();
    assert_eq!(m.deps.get("core").unwrap().path().unwrap(), "p");
}

#[test]
fn a_syntax_error_after_jsonc_syntax_names_the_original_line_and_column() {
    // the located parser's position law, through parse_manifest: the
    // comment block and trailing comma above do not move the location
    let err = parse_manifest(
        "{\n  // the header\n  /* multi\n     line */\n  \"name\": \"x\",\n  \"style\": {\"indent\": six},\n}",
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "6:23: expected value");
    let err = parse_manifest_named(
        "app/rut.jsonc",
        "{\n  // the header\n  \"name\": \"x\",\n  \"style\": {\"indent\": six},\n}",
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "app/rut.jsonc:4:23: expected value");
}

#[test]
fn full_json_spellings_parse() {
    // standard JSON: \uXXXX escapes process to their characters,
    // integers ride u64 — the parser processes the spellings, the
    // value laws are unchanged
    let m = parse_manifest(r#"{"name": "g\u0065n"}"#).unwrap();
    assert_eq!(m.name.as_deref(), Some("gen"));
    let m = parse_manifest(r#"{"name": "x", "style": {"indent": "2"}}"#).unwrap();
    assert_eq!(m.style.get("indent").map(String::as_str), Some("2"));
}

#[test]
fn duplicate_keys_refuse_with_line_and_column() {
    // duplicate object keys are refused at the second key span —
    // no silent last-wins or first-wins policy remains
    let err = parse_manifest(r#"{"name": "a", "name": "b"}"#).unwrap_err();
    assert_eq!(err.to_string(), "1:15: duplicate key `name` in manifest");
    let err =
        parse_manifest(r#"{"deps": {"p": {"url": "https://x/a.zip", "url": "https://x/b.zip"}}}"#)
            .unwrap_err();
    assert_eq!(err.to_string(), "1:43: duplicate key `url` in deps.p");
    // the named door prefixes the file path and names the table
    let err = parse_manifest_named(
        "app/rut.jsonc",
        "{\n  \"name\": \"app\",\n  \"deps\": {\n    \"corelib\": {\"path\": \"a\"},\n    \"corelib\": {\"path\": \"b\"}\n  }\n}",
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "app/rut.jsonc:5:5: duplicate key `corelib` in deps"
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
    let err =
        parse_manifest(r#"{"name": "x", "peer-deps": {"gen": {"path": "../gen"}}}"#).unwrap_err();
    assert_eq!(err.to_string(), "manifest: unknown key 'peer-deps'");
    // and the retired `inline` flag too
    let err = parse_manifest(r#"{"name": "ink", "inline": true}"#).unwrap_err();
    assert_eq!(err.to_string(), "manifest: unknown key 'inline'");
}

#[test]
fn the_known_tables_must_be_objects() {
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
    // (JSONC manifests speak `//` comments, which parse)
    let err = parse_manifest(r#"{"_comment": "prose", "name": "x"}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "manifest: `_comment` — the `_`-prefixed prose lane retired; JSONC comments are the prose now (write a `//` comment above the key)"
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
    let err = parse_manifest(r#"{"name": "ink", "host_scope": "ink"}"#).unwrap_err();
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
            "namespaces (`import { math } from \"calc\"`) and `export … from` re-exports are the spellings now"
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
"gen":   { "path": "../gen" },
"flow":  { "path": "../flow" }
  }
}
"#;

#[test]
fn dev_tables_parse() {
    let m = parse_manifest(JSON).unwrap();
    assert!(m.dev_deps.contains_key("gen"));
    assert_eq!(m.dev_deps.get("gen").unwrap().path().unwrap(), "../gen");
    // the dev descriptor is `path`-only: no `optional` bool, no
    // `lib` group key — dev presence is name-based at the root
    let dev = m.dev_deps.get("gen").unwrap();
    assert!(dev.path().is_some() && dev.url().is_none() && dev.version().is_none());
}

#[test]
fn manifest_lib_builds_presence_only_rows_the_grammar_rejects() {
    // the structural constructor: a manifest whose deps rows
    // are presence-only (empty descriptor maps) — legal HERE only,
    // the same shape as text refuses
    let m = Manifest::lib("app", &["ink", "gen"]);
    assert_eq!(m.name.as_deref(), Some("app"));
    assert!(m.deps.contains_key("ink") && m.deps.contains_key("gen"));
    assert!(m.deps.get("ink").unwrap().is_empty(), "presence-only");
    // the json grammar keeps its law: a pathless descriptor in TEXT
    // refuses loudly
    let err = parse_manifest(r#"{"name": "app", "deps": {"ink": {}}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.ink: the descriptor has no source — 'path' for a directory, 'url' for a remote artifact, or 'version' for a registry package"
    );
}

#[test]
fn t11_optional_rejected_inside_deps() {
    let err =
        parse_manifest(r#"{"deps": {"gen": {"path": "../gen", "optional": true}}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.gen: 'optional' is not a deps-descriptor key"
    );
}

#[test]
fn t11_unknown_descriptor_key_is_path_targeted() {
    let err = parse_manifest(r#"{"deps": {"gen": {"path": "..", "feats": "x"}}}"#).unwrap_err();
    assert_eq!(err.to_string(), "deps.gen: unknown key 'feats'");
    let err = parse_manifest(r#"{"dev-deps": {"gen": {"path": "..", "git": "x"}}}"#).unwrap_err();
    assert_eq!(err.to_string(), "dev-deps.gen: unknown key 'git'");
    // the dev descriptor keeps NO flags: the peer machinery's
    // `optional`/`lib` bits refuse as the unknown keys they now are
    let err =
        parse_manifest(r#"{"dev-deps": {"gen": {"path": "..", "optional": true}}}"#).unwrap_err();
    assert_eq!(err.to_string(), "dev-deps.gen: unknown key 'optional'");
    let err = parse_manifest(r#"{"dev-deps": {"gen": {"path": "..", "lib": "./serde_gen.rut"}}}"#)
        .unwrap_err();
    assert_eq!(err.to_string(), "dev-deps.gen: unknown key 'lib'");
}

#[test]
fn t11_descriptor_must_be_an_object() {
    let err = parse_manifest(r#"{"deps": {"gen": "../gen"}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.gen: expected an object, found \"../gen\""
    );
}

#[test]
fn t11_d4_deps_beside_dev_is_the_collision() {
    let err = parse_manifest(
        r#"{"name": "j", "deps": {"gen": {"path": "../gen"}}, "dev-deps": {"gen": {"path": "../gen"}}}"#,
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "`gen` appears in both `[deps]` and `[dev-deps]` — a package is either pulled transitively or held for development, never both"
    );
    // the fixture's dev-only pairing parses
    assert!(parse_manifest(JSON).is_ok());
}

// ---- the url source kind: one descriptor, one source; the
// retired pin ----

#[test]
fn url_dep_parses_and_the_pin_is_retired_in_directories() {
    // the url row's new shape: no pin — pins live in rut.lock; the
    // one transport is a source zip ending `.zip`
    let m = parse_manifest(
        r#"{"name": "app", "deps": {"gen": {"url": "https://example.com/gen.zip"}}}"#,
    )
    .unwrap();
    let d = m.deps.get("gen").unwrap();
    assert_eq!(d.url().unwrap(), "https://example.com/gen.zip");
    assert!(
        d.path().is_none() && d.version().is_none(),
        "the pin is retired from the grammar"
    );
    // the retirement is LOUD (the host_scope treatment): the key's
    // existence is the crime, never a silent ignore
    let err = parse_manifest(
        r#"{"name": "app", "deps": {"gen": {"url": "https://example.com/gen.zip", "sha256": "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"}}}"#,
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.gen: 'sha256' retired — pins live in rut.lock (run `rut install`)"
    );
    // the refusal fires even value-shaped wrong (bad hex, beside
    // path — the key is retired, not its value)
    let err =
        parse_manifest(r#"{"deps": {"gen": {"url": "https://x/p.zip", "sha256": "nothex"}}}"#)
            .unwrap_err();
    assert!(
        err.to_string().starts_with("deps.gen: 'sha256' retired"),
        "{err}"
    );
    let err =
        parse_manifest(r#"{"deps": {"gen": {"path": "../gen", "sha256": "nothex"}}}"#).unwrap_err();
    assert!(
        err.to_string().starts_with("deps.gen: 'sha256' retired"),
        "{err}"
    );
}

#[test]
fn url_descriptor_refusal_matrix() {
    // url + path: one descriptor, one source
    let err = parse_manifest(r#"{"deps": {"gen": {"url": "https://x/p.zip", "path": "../gen"}}}"#)
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.gen: 'path' and 'url' are both set — one descriptor, one source: a directory or a remote url, never both"
    );
    // neither
    let err = parse_manifest(r#"{"deps": {"gen": {}}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.gen: the descriptor has no source — 'path' for a directory, 'url' for a remote artifact, or 'version' for a registry package"
    );
    // non-http(s)
    let err = parse_manifest(r#"{"deps": {"gen": {"url": "ftp://x/p.zip"}}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.gen: 'url' must be an http(s) url, found 'ftp://x/p.zip'"
    );
    // an http(s) url whose path does not end `.zip` refuses — the one
    // transport is a source zip
    let err = parse_manifest(r#"{"deps": {"gen": {"url": "https://x/p.tgz"}}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "deps.gen: 'url' must name a source zip ending .zip"
    );
    // the `.zip` check reads the PATH: a query/fragment suffix is
    // stripped first (an `.zip` path with a query parses)
    let m = parse_manifest(r#"{"deps": {"gen": {"url": "https://x/p.zip?v=1"}}}"#).unwrap();
    assert_eq!(
        m.deps.get("gen").unwrap().url().unwrap(),
        "https://x/p.zip?v=1"
    );
    // and it is ASCII-case-insensitive on the extension
    let m = parse_manifest(r#"{"deps": {"gen": {"url": "https://x/p.ZIP"}}}"#).unwrap();
    assert_eq!(m.deps.get("gen").unwrap().url().unwrap(), "https://x/p.ZIP");
    // unknown keys keep the entry strictness
    let err = parse_manifest(r#"{"deps": {"gen": {"url": "https://x/p.zip", "feats": "x"}}}"#)
        .unwrap_err();
    assert_eq!(err.to_string(), "deps.gen: unknown key 'feats'");
}

#[test]
fn dev_tables_refuse_the_url_kind() {
    // `dev-deps` stays path-only — its rows mount only for the
    // pkg's own self-build walk (directories, never fetches)
    let err = parse_manifest(r#"{"dev-deps": {"gen": {"url": "https://x/p.zip"}}}"#).unwrap_err();
    assert_eq!(err.to_string(), "dev-deps.gen: unknown key 'url'");
}

#[test]
fn the_engine_package_name_is_reserved() {
    // a user manifest cannot NAME the engine package: first-mount-wins
    // would otherwise let a user tree shadow the language's surface
    let err = parse_manifest(r#"{"name": "builtin"}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "`builtin` is reserved — it names the language's engine package; choose another package name"
    );
    // nor declare a dep (or dev-dep) row under it
    let err = parse_manifest(r#"{"deps": {"builtin": {"path": "../shadow"}}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "`builtin` is reserved — the engine package rides every world; a `[deps]` row cannot name it"
    );
    let err = parse_manifest(r#"{"dev-deps": {"builtin": {"path": "../shadow"}}}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "`builtin` is reserved — the engine package rides every world; a `[dev-deps]` row cannot name it"
    );
    // the embedding record still parses (its name is the engine's)
    assert_eq!(
        parse_manifest(r#"{"name": "app"}"#)
            .unwrap()
            .name
            .as_deref(),
        Some("app")
    );
}

#[test]
fn registry_and_version_descriptors_parse_with_the_manifest_origin() {
    let m = parse_manifest(
        r#"{
  "name": "app",
  "registry": "https://registry.example",
  "deps": {
    "flow": { "version": "1.2" },
    "json": { "version": "latest" },
    "one": { "version": "1" },
    "exact": { "version": "1.2.3" }
  }
}"#,
    )
    .unwrap();
    assert_eq!(m.registry.as_deref(), Some("https://registry.example"));
    assert_eq!(
        m.deps
            .get("flow")
            .unwrap()
            .version()
            .map(|v| v.to_string())
            .as_deref(),
        Some("1.2")
    );
    assert_eq!(
        m.deps
            .get("json")
            .unwrap()
            .version()
            .map(|v| v.to_string())
            .as_deref(),
        Some("latest")
    );
    // canonical origin forms incl port
    for origin in ["http://localhost:8787", "https://reg.example:443"] {
        let m = parse_manifest(&format!(r#"{{"name": "a", "registry": "{origin}"}}"#)).unwrap();
        assert_eq!(m.registry.as_deref(), Some(origin));
    }
    for bad in [
        "ftp://registry.example",
        "https://registry.example/",
        "https://registry.example/api",
        "https://registry.example?x=1",
        "https://registry.example#frag",
        "https://user@registry.example",
        "https://registry.example:notaport",
        "registry.example",
    ] {
        let err = parse_manifest(&format!(r#"{{"name": "a", "registry": "{bad}"}}"#)).unwrap_err();
        assert!(err.to_string().starts_with("registry: "), "{bad}: {err}");
    }
    // version request validation
    for bad in [
        "1.2.3.4", "v1.2", "01.2", "1.02", "1.2-rc", "1.2.3.0", "", "1..2",
    ] {
        let err = parse_manifest(&format!(
            r#"{{"name": "a", "registry": "https://r.example", "deps": {{"flow": {{"version": "{bad}"}}}}}}"#
        ))
        .unwrap_err();
        assert!(err.to_string().starts_with("deps.flow: "), "{bad}: {err}");
    }
    // a version descriptor requires top-level registry
    let err = parse_manifest(r#"{"name": "a", "deps": {"flow": {"version": "1.2"}}}"#).unwrap_err();
    assert!(
        err.to_string()
            .contains("deps.flow: a `version` descriptor requires a top-level `registry` origin"),
        "{err}"
    );
    // exactly one source: version beside path/url refuses
    let err = parse_manifest(
        r#"{"name": "a", "registry": "https://r.example", "deps": {"flow": {"version": "1.2", "url": "https://x/p.zip"}}}"#,
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("'url' and 'version' are both set"),
        "{err}"
    );
    // dev-deps stays path-only
    let err = parse_manifest(
        r#"{"name": "a", "registry": "https://r.example", "dev-deps": {"flow": {"version": "1.2"}}}"#,
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "dev-deps.flow: unknown key 'version'");
}

// ---- host.providers grammar acceptance matrix -------------------------

const VALID_PROVIDERS: &str = r#"{
  "name": "pkg",
  "host": {
    "providers": [
      { "kind": "native", "target": "x86_64-unknown-linux-gnu",
        "artifact": "host/native/x86_64-unknown-linux-gnu/libp_provider.so", "abi": 1 },
      { "kind": "wasi", "target": "wasm32-wasip3",
        "artifact": "host/wasi/wasm32-wasip3/p.wasi.wasm", "abi": 1,
        "imports": ["wasi:cli", "wasi:clocks", "wasi:random", "wasi:filesystem", "wasi:sockets", "wasi:http"] },
      { "kind": "web-wasm", "target": "wasm32-unknown-unknown",
        "artifact": "host/web-wasm/p.web.wasm", "abi": 1,
        "imports": ["browser:console", "browser:fetch"] }
    ]
  }
}"#;

#[test]
fn host_providers_rows_parse_in_declaration_order() {
    let m = parse_manifest(VALID_PROVIDERS).expect("provider manifest");
    let rows = &m.host.providers;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].kind.name(), "native");
    assert_eq!(rows[0].target, "x86_64-unknown-linux-gnu");
    assert_eq!(
        rows[0].artifact,
        "host/native/x86_64-unknown-linux-gnu/libp_provider.so"
    );
    assert_eq!(rows[0].abi, 1);
    assert!(rows[0].imports.is_empty());
    assert_eq!(rows[1].kind.name(), "wasi");
    assert_eq!(
        rows[1].imports,
        vec![
            "wasi:cli",
            "wasi:clocks",
            "wasi:random",
            "wasi:filesystem",
            "wasi:sockets",
            "wasi:http"
        ]
    );
    assert_eq!(rows[1].target, "wasm32-wasip3");
    assert_eq!(rows[1].artifact, "host/wasi/wasm32-wasip3/p.wasi.wasm");
    assert_eq!(rows[2].kind.name(), "web-wasm");
    assert_eq!(rows[2].imports, vec!["browser:console", "browser:fetch"]);
}

#[test]
fn host_providers_refuse_bad_kind_target_channel_imports_and_duplicates() {
    let one = |body: &str| format!(r#"{{"name": "pkg", "host": {{"providers": [{body}]}}}}"#);
    let cases: Vec<(String, &str)> = vec![
        (
            one(r#"{"kind": "gpu", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu/p.so", "abi": 1}"#),
            "kind must be \"wasi\", \"native\", \"web-wasm\", or \"rust\", found 'gpu'",
        ),
        (
            one(r#"{"kind": "native", "artifact": "host/native/x86_64-unknown-linux-gnu/p.so", "abi": 1}"#),
            "missing required key 'target'",
        ),
        (
            one(r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu/p.so"}"#),
            "missing required key 'abi'",
        ),
        (
            one(r#"{"kind": "native", "target": "x86_64", "artifact": "host/native/x86_64/p.so", "abi": 1}"#),
            "target 'x86_64' is not accepted for kind 'native'",
        ),
        (
            one(r#"{"kind": "native", "target": "X86_64-unknown-linux-gnu", "artifact": "host/native/X86_64-unknown-linux-gnu/p.so", "abi": 1}"#),
            "target 'X86_64-unknown-linux-gnu' is not accepted for kind 'native'",
        ),
        (
            one(r#"{"kind": "wasi", "target": "wasm32-unknown-unknown", "artifact": "host/wasi/wasm32-wasip3/p.wasm", "abi": 1}"#),
            "target 'wasm32-unknown-unknown' is not accepted for kind 'wasi' — expected wasm32-wasip3",
        ),
        (
            one(r#"{"kind": "wasi", "target": "wasm32-wasip1", "artifact": "host/wasi/wasm32-wasip3/p.wasm", "abi": 1}"#),
            "target 'wasm32-wasip1' is not accepted for kind 'wasi' — expected wasm32-wasip3",
        ),
        (
            one(r#"{"kind": "wasi", "target": "wasm32-wasip3", "artifact": "host/wasi/wasm32-wasip1/p.wasm", "abi": 1}"#),
            "artifacts live under 'host/wasi/wasm32-wasip3/'",
        ),
        (
            one(r#"{"kind": "web-wasm", "target": "wasm32-wasip3", "artifact": "host/web-wasm/p.wasm", "abi": 1}"#),
            "target 'wasm32-wasip3' is not accepted for kind 'web-wasm'",
        ),
        (
            one(r#"{"kind": "web-wasm", "target": "wasm32-wasip1", "artifact": "host/web-wasm/p.wasm", "abi": 1}"#),
            "target 'wasm32-wasip1' is not accepted for kind 'web-wasm'",
        ),
        (
            one(r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "host/web-wasm/p.so", "abi": 1}"#),
            "artifact 'host/web-wasm/p.so' is not a canonical channel path",
        ),
        (
            one(r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu/../p.so", "abi": 1}"#),
            "no empty, dot, or `..` components are allowed",
        ),
        (
            one(r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "/host/native/x86_64-unknown-linux-gnu/p.so", "abi": 1}"#),
            "must be a package-relative path with `/` separators",
        ),
        (
            one(r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu", "abi": 1}"#),
            "is not a canonical channel path",
        ),
        (
            one(r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu/p.so", "abi": 2}"#),
            "abi must be 1 (the only provider ABI version), found 2",
        ),
        (
            one(r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu/p.so", "abi": "1"}"#),
            "abi must be the integer 1",
        ),
        (
            one(r#"{"kind": "wasi", "target": "wasm32-wasip3", "artifact": "host/wasi/wasm32-wasip3/p.wasm", "abi": 1, "imports": ["browser:console"]}"#),
            "a wasi provider declares wasi capabilities only",
        ),
        (
            one(r#"{"kind": "web-wasm", "target": "wasm32-unknown-unknown", "artifact": "host/web-wasm/p.wasm", "abi": 1, "imports": ["wasi:cli"]}"#),
            "a web-wasm provider declares browser capabilities only",
        ),
        (
            one(r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu/p.so", "abi": 1, "imports": ["browser:console"]}"#),
            "native providers must not declare imports",
        ),
        (
            one(r#"{"kind": "wasi", "target": "wasm32-wasip3", "artifact": "host/wasi/wasm32-wasip3/p.wasm", "abi": 1, "imports": ["browser:gpu"]}"#),
            "unknown capability 'browser:gpu' (catalog v2)",
        ),
        (
            one(r#"{"kind": "wasi", "target": "wasm32-wasip3", "artifact": "host/wasi/wasm32-wasip3/p.wasm", "abi": 1, "imports": ["wasi:stdio"]}"#),
            "unknown capability 'wasi:stdio' (catalog v2)",
        ),
        (
            one(r#"{"kind": "wasi", "target": "wasm32-wasip3", "artifact": "host/wasi/wasm32-wasip3/p.wasm", "abi": 1, "imports": ["wasi:proc"]}"#),
            "unknown capability 'wasi:proc' (catalog v2)",
        ),
        (
            one(r#"{"kind": "wasi", "target": "wasm32-wasip3", "artifact": "host/wasi/wasm32-wasip3/p.wasm", "abi": 1, "imports": ["wasi:fs"]}"#),
            "unknown capability 'wasi:fs' (catalog v2)",
        ),
        (
            one(r#"{"kind": "wasi", "target": "wasm32-wasip3", "artifact": "host/wasi/wasm32-wasip3/p.wasm", "abi": 1, "imports": ["wasi:cli", "wasi:cli"]}"#),
            "duplicate capability 'wasi:cli'",
        ),
        (
            one(r#"{"kind": "wasi", "target": "wasm32-wasip3", "artifact": "host/wasi/wasm32-wasip3/p.wasm", "abi": 1, "imports": "wasi:cli"}"#),
            "imports must be an array of capability names",
        ),
        (
            one(r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu/p.so", "abi": 1, "entry": "p"}"#),
            "unknown key 'entry'",
        ),
        (
            format!(
                r#"{{"name": "pkg", "host": {{"providers": [{}, {}]}}}}"#,
                r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu/a.so", "abi": 1}"#,
                r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu/b.so", "abi": 1}"#
            ),
            "duplicate row for kind 'native' target 'x86_64-unknown-linux-gnu'",
        ),
        (
            r#"{"name": "pkg", "host": {"providers": [], "other": 1}}"#.to_string(),
            "host: unknown key 'other'",
        ),
        (
            r#"{"name": "pkg", "host": []}"#.to_string(),
            "host: expected an object, found []",
        ),
        (
            r#"{"name": "pkg", "host": {"providers": {}}}"#.to_string(),
            "host.providers: expected an array, found {}",
        ),
    ];
    for (text, needle) in cases {
        let err = match parse_manifest(&text) {
            Ok(_) => panic!("expected refusal {needle:?} for {text}"),
            Err(e) => e,
        };
        let msg = err.to_string();
        assert!(
            msg.contains(needle),
            "{text}\n  got: {msg}\n want: {needle}"
        );
    }
}

// ---- host.providers kind "rust": exact closed shape, no artifact --------

#[test]
fn rust_provider_row_parses_with_the_exact_shape() {
    let m = parse_manifest(
        r#"{
  "name": "myhost",
  "host": {
    "providers": [
      { "kind": "rust", "abi": 1 }
    ]
  }
}"#,
    )
    .expect("rust provider manifest");
    let rows = &m.host.providers;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].kind, rut_driver::ProviderKind::Rust);
    assert_eq!(rows[0].kind.name(), "rust");
    assert_eq!(rows[0].abi, 1);
    assert!(rows[0].target.is_empty());
    assert!(rows[0].artifact.is_empty());
    assert!(rows[0].imports.is_empty());
    assert_eq!(rows[0].kind, rut_driver::ProviderKind::Rust);
    assert_eq!(
        rut_driver::ProviderKind::from_name("rust"),
        Some(rows[0].kind)
    );
}

#[test]
fn rust_provider_row_coexists_with_web_wasm_only() {
    let m = parse_manifest(
        r#"{
  "name": "myhost",
  "host": {
    "providers": [
      { "kind": "rust", "abi": 1 },
      { "kind": "web-wasm", "target": "wasm32-unknown-unknown",
        "artifact": "host/web-wasm/myhost.web.wasm", "abi": 1,
        "imports": ["browser:console"] }
    ]
  }
}"#,
    )
    .expect("rust + web-wasm manifest");
    assert_eq!(m.host.providers.len(), 2);
    assert_eq!(m.host.providers[0].kind.name(), "rust");
    assert_eq!(m.host.providers[1].kind.name(), "web-wasm");
    assert_eq!(
        m.host.providers[1].imports,
        vec!["browser:console".to_string()]
    );
    // and in the other declaration order too
    let m = parse_manifest(
        r#"{
  "name": "myhost",
  "host": {
    "providers": [
      { "kind": "web-wasm", "target": "wasm32-unknown-unknown",
        "artifact": "host/web-wasm/myhost.web.wasm", "abi": 1 },
      { "kind": "rust", "abi": 1 }
    ]
  }
}"#,
    )
    .expect("web-wasm + rust manifest");
    assert_eq!(m.host.providers[0].kind.name(), "web-wasm");
    assert_eq!(m.host.providers[1].kind.name(), "rust");
}

#[test]
fn rust_provider_row_refuses_bad_kinds_free_shape_and_coexist() {
    let one = |body: &str| format!(r#"{{"name": "pkg", "host": {{"providers": [{body}]}}}}"#);
    let cases: Vec<(String, &str)> = vec![
        // no aliases: the kind set is closed
        (
            one(r#"{"kind": "rs", "abi": 1}"#),
            "kind must be \"wasi\", \"native\", \"web-wasm\", or \"rust\", found 'rs'",
        ),
        (
            one(r#"{"kind": "in-process", "abi": 1}"#),
            "kind must be \"wasi\", \"native\", \"web-wasm\", or \"rust\", found 'in-process'",
        ),
        (
            one(r#"{"kind": "host", "abi": 1}"#),
            "kind must be \"wasi\", \"native\", \"web-wasm\", or \"rust\", found 'host'",
        ),
        // exact closed shape: target/artifact/imports/entry/url/path/unknown refused
        (
            one(r#"{"kind": "rust", "abi": 1, "target": "x86_64-unknown-linux-gnu"}"#),
            "'target' is not allowed",
        ),
        (
            one(r#"{"kind": "rust", "abi": 1, "artifact": "host/rust/p"}"#),
            "'artifact' is not allowed",
        ),
        (
            one(r#"{"kind": "rust", "abi": 1, "imports": ["browser:console"]}"#),
            "'imports' is not allowed",
        ),
        (
            one(r#"{"kind": "rust", "abi": 1, "imports": []}"#),
            "'imports' is not allowed",
        ),
        (
            one(r#"{"kind": "rust", "abi": 1, "entry": "p"}"#),
            "unknown key 'entry'",
        ),
        (
            one(r#"{"kind": "rust", "abi": 1, "url": "https://x/p.zip"}"#),
            "unknown key 'url'",
        ),
        (
            one(r#"{"kind": "rust", "abi": 1, "path": "provider"}"#),
            "unknown key 'path'",
        ),
        (
            one(r#"{"kind": "rust", "abi": 1, "whatever": true}"#),
            "unknown key 'whatever'",
        ),
        // abi must be the integer 1 (same constant, absent/wrong refused)
        (one(r#"{"kind": "rust"}"#), "missing required key 'abi'"),
        (
            one(r#"{"kind": "rust", "abi": 2}"#),
            "abi must be 1 (the only provider ABI version), found 2",
        ),
        (
            one(r#"{"kind": "rust", "abi": "1"}"#),
            "abi must be the integer 1",
        ),
        // duplicate rust rows rejected
        (
            format!(
                r#"{{"name": "pkg", "host": {{"providers": [{}, {}]}}}}"#,
                r#"{"kind": "rust", "abi": 1}"#, r#"{"kind": "rust", "abi": 1}"#
            ),
            "duplicate row for kind 'rust'",
        ),
        // rust never coexists with wasi or native (both orders, both rows named)
        (
            format!(
                r#"{{"name": "pkg", "host": {{"providers": [{}, {}]}}}}"#,
                r#"{"kind": "rust", "abi": 1}"#,
                r#"{"kind": "wasi", "target": "wasm32-wasip3", "artifact": "host/wasi/wasm32-wasip3/p.wasm", "abi": 1}"#
            ),
            "kind 'wasi' cannot coexist with host.providers[0] kind 'rust'",
        ),
        (
            format!(
                r#"{{"name": "pkg", "host": {{"providers": [{}, {}]}}}}"#,
                r#"{"kind": "wasi", "target": "wasm32-wasip3", "artifact": "host/wasi/wasm32-wasip3/p.wasm", "abi": 1}"#,
                r#"{"kind": "rust", "abi": 1}"#
            ),
            "kind 'rust' cannot coexist with host.providers[0] kind 'wasi'",
        ),
        (
            format!(
                r#"{{"name": "pkg", "host": {{"providers": [{}, {}]}}}}"#,
                r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu/p.so", "abi": 1}"#,
                r#"{"kind": "rust", "abi": 1}"#
            ),
            "kind 'rust' cannot coexist with host.providers[0] kind 'native'",
        ),
        (
            format!(
                r#"{{"name": "pkg", "host": {{"providers": [{}, {}]}}}}"#,
                r#"{"kind": "rust", "abi": 1}"#,
                r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu/p.so", "abi": 1}"#
            ),
            "kind 'native' cannot coexist with host.providers[0] kind 'rust'",
        ),
    ];
    for (text, needle) in cases {
        let err = match parse_manifest(&text) {
            Ok(_) => panic!("expected refusal {needle:?} for {text}"),
            Err(e) => e,
        };
        let msg = err.to_string();
        assert!(
            msg.contains(needle),
            "{text}\n  got: {msg}\n want: {needle}"
        );
    }
}

fn pkg_build_error(
    manifest: Manifest,
    files: Vec<rut_driver::ProviderFileRecord>,
) -> Result<(), String> {
    let built = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = rut_driver::Pkg::builder("pkg", "export function main() {}")
            .manifest(manifest)
            .provider_files(files)
            .build();
    }));
    match built {
        Ok(()) => Ok(()),
        Err(payload) => Err(payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_string()))
            .unwrap_or_else(|| "non-string panic".to_string())),
    }
}

#[test]
fn validation_layer_accepts_rust_declaration_without_provider_files() {
    let m =
        parse_manifest(r#"{"name": "pkg", "host": {"providers": [{"kind": "rust", "abi": 1}]}}"#)
            .unwrap();
    assert_eq!(pkg_build_error(m, Vec::new()), Ok(()));
}

#[test]
fn validation_layer_rejects_provider_file_records_for_rust_rows() {
    let manifest = || {
        parse_manifest(r#"{"name": "pkg", "host": {"providers": [{"kind": "rust", "abi": 1}]}}"#)
            .unwrap()
    };
    // a file record pointing at the (artifact-less) rust row
    let err = pkg_build_error(
        manifest(),
        vec![rut_driver::ProviderFileRecord {
            path: String::new(),
            bytes: Vec::new(),
        }],
    )
    .unwrap_err();
    assert!(
        err.contains("package `pkg`: provider file '' is not declared in manifest host.providers"),
        "{err}"
    );
    // an extra artifact file beside a rust declaration
    let err = pkg_build_error(
        manifest(),
        vec![rut_driver::ProviderFileRecord {
            path: "host/rust/extra.wasm".into(),
            bytes: vec![0],
        }],
    )
    .unwrap_err();
    assert!(
        err.contains("package `pkg`: provider file 'host/rust/extra.wasm' is not declared"),
        "{err}"
    );
    // even a channel artifact file is undeclared beside a rust-only manifest
    let err = pkg_build_error(
        manifest(),
        vec![rut_driver::ProviderFileRecord {
            path: "host/web-wasm/extra.wasm".into(),
            bytes: vec![0],
        }],
    )
    .unwrap_err();
    assert!(
        err.contains("package `pkg`: provider file 'host/web-wasm/extra.wasm' is not declared"),
        "{err}"
    );
}

#[test]
fn validation_layer_rejects_duplicate_rust_declaration() {
    let mut m =
        parse_manifest(r#"{"name": "pkg", "host": {"providers": [{"kind": "rust", "abi": 1}]}}"#)
            .unwrap();
    m.host.providers.push(rut_driver::ProviderDecl::rust());
    let err = pkg_build_error(m, Vec::new()).unwrap_err();
    assert!(
        err.contains("package `pkg`: duplicate row for kind 'rust'"),
        "{err}"
    );
}

#[test]
fn validation_layer_rejects_rust_with_wasi_or_native_declaration() {
    let mut m =
        parse_manifest(r#"{"name": "pkg", "host": {"providers": [{"kind": "rust", "abi": 1}]}}"#)
            .unwrap();
    m.host.providers.push(rut_driver::ProviderDecl {
        kind: rut_driver::ProviderKind::Wasi,
        target: "wasm32-wasip3".into(),
        artifact: "host/wasi/wasm32-wasip3/p.wasm".into(),
        abi: 1,
        imports: Vec::new(),
    });
    let err = pkg_build_error(m, Vec::new()).unwrap_err();
    assert!(
        err.contains(
            "package `pkg`: provider row host.providers[0] kind 'rust' cannot coexist with host.providers[1] kind 'wasi'"
        ),
        "{err}"
    );
}

#[test]
fn manifest_schema_pins_the_rust_provider_exact_shape() {
    let schema: serde_json::Value = serde_json::from_str(include_str!(
        "../../../integrations/vscode-extension/schemas/rut.manifest.schema.json"
    ))
    .expect("manifest schema is valid JSON");
    let one_of = schema["properties"]["host"]["properties"]["providers"]["items"]["oneOf"]
        .as_array()
        .expect("provider items oneOf");
    let rust = one_of
        .iter()
        .find(|branch| branch["properties"]["kind"]["const"] == "rust")
        .expect("schema accepts kind rust");
    assert_eq!(rust["additionalProperties"], false);
    assert_eq!(rust["required"], serde_json::json!(["kind", "abi"]));
    assert_eq!(rust["properties"]["abi"]["const"], 1);
    assert_eq!(
        rust["properties"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        vec!["abi", "kind"]
    );
    assert_eq!(one_of.len(), 4);
    let branch = |kind: &str| {
        one_of
            .iter()
            .find(|branch| branch["properties"]["kind"]["const"] == kind)
            .unwrap_or_else(|| panic!("schema accepts kind {kind}"))
    };
    let wasi = branch("wasi");
    assert_eq!(wasi["properties"]["kind"]["const"], "wasi");
    assert_eq!(wasi["properties"]["target"]["const"], "wasm32-wasip3");
    assert_eq!(
        wasi["properties"]["artifact"]["pattern"],
        "^host/wasi/wasm32-wasip3/.+"
    );
    assert_eq!(
        wasi["properties"]["imports"]["items"]["enum"],
        serde_json::json!([
            "wasi:cli",
            "wasi:clocks",
            "wasi:random",
            "wasi:filesystem",
            "wasi:sockets",
            "wasi:http"
        ])
    );
    assert_eq!(wasi["additionalProperties"], false);
    assert_eq!(
        wasi["required"],
        serde_json::json!(["kind", "target", "artifact", "abi"])
    );
    let web = branch("web-wasm");
    assert_eq!(
        web["properties"]["target"]["const"],
        "wasm32-unknown-unknown"
    );
    assert_eq!(
        web["properties"]["artifact"]["pattern"],
        "^host/web-wasm/.+"
    );
    assert_eq!(
        web["properties"]["imports"]["items"]["enum"],
        serde_json::json!(["browser:console", "browser:fetch"])
    );
    let native = branch("native");
    assert!(native["properties"]["target"]["pattern"].is_string());
    assert!(native["properties"]["artifact"]["pattern"].is_string());
    assert!(native["properties"].get("imports").is_none());
    assert_eq!(native["additionalProperties"], false);
    // no preview1 target/channel/capability spelling may survive in the schema
    let schema_text = schema.to_string();
    for retired in ["wasm32-wasip1", "wasi:stdio", "wasi:proc", "wasi:fs"] {
        assert!(
            !schema_text.contains(retired),
            "retired preview1 spelling {retired} leaked into the manifest schema"
        );
    }
    assert_eq!(
        schema["properties"]["host"]["properties"]["providers"]["items"]
            .get("additionalProperties"),
        None,
        "the artifact/rust split is strict through each branch"
    );
}

#[test]
fn provider_kind_refuses_alias_spellings_at_the_one_parser() {
    use rut_driver::ProviderKind;
    assert_eq!(ProviderKind::from_name("rust"), Some(ProviderKind::Rust));
    assert_eq!(ProviderKind::Rust.name(), "rust");
    for alias in [
        "rs",
        "in-process",
        "host",
        "Rust",
        "RUST",
        "rust ",
        "rust_host",
        "wasm",
    ] {
        assert_eq!(
            ProviderKind::from_name(alias),
            None,
            "kind alias `{alias}` must not be accepted"
        );
    }
    assert!(!ProviderKind::Rust.accepts_target("x86_64-unknown-linux-gnu"));
}

#[test]
fn rust_host_fixture_compiles_no_artifact_and_reports_the_exact_target() {
    use rut_driver::pkg_fp;

    let fixture = rut_testkit::fixture_package("rust-host");
    let host = fixture
        .pkgs()
        .iter()
        .find(|p| p.name() == "rust_host")
        .expect("fixture package rust_host");
    let spec_hash = host.spec().hash();
    assert!(
        host.providers().is_empty(),
        "the rust-host fixture carries no provider artifact file records"
    );
    let decls = &host.manifest().host.providers;
    assert_eq!(decls.len(), 1);
    assert_eq!(decls[0].kind, rut_driver::ProviderKind::Rust);
    assert_eq!(decls[0].abi, 1);
    assert!(decls[0].target.is_empty());
    assert!(decls[0].artifact.is_empty());
    assert!(decls[0].imports.is_empty());

    // The committed fixture packs and round-trips as source with no host/ entry.
    let dir = rut_testkit::fixture_package_dir("rust-host");
    let bytes = rut_native::pack_dir(&dir).expect("pack the rust-host fixture");
    let entries = rut_driver::bundle::read_srczip(&bytes).expect("read the fixture source zip");
    let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
    assert!(
        names.iter().all(|name| !name.starts_with("host/")),
        "a rust provider row adds no artifact file to the source zip: {names:?}"
    );
    assert!(names.contains(&"rut.jsonc"));
    assert!(names.contains(&"src/index.rut"));
    let manifest_bytes = std::fs::read(dir.join("rut.jsonc")).expect("read fixture manifest");
    let src = vec![(
        "src/index.rut".to_string(),
        std::fs::read(dir.join("src/index.rut")).expect("read fixture source"),
    )];
    let rust_fp = pkg_fp(&manifest_bytes, &src);
    let plain_fp = pkg_fp(br#"{"name": "rust_host", "version": "0.2.0"}"#, &src);
    assert_ne!(
        rust_fp, plain_fp,
        "the manifest rust row bytes enter the package Spec"
    );

    // Compile an app over the fixture through the normal Session path.
    let app = rut_driver::Pkg::builder(
        "app",
        "import { ping } from \"rust_host\";\n\
         offer function main(x: i32) -> i32 { return ping(x); }\n",
    )
    .manifest(rut_driver::Manifest::lib("app", &["rust_host"]))
    .build();
    let mut builder = rut_driver::Bundle::builder().root("app");
    for pkg in fixture.pkgs() {
        builder = builder.pkg(pkg.clone());
    }
    let bundle = builder.pkg(app).build();
    let compiled = rut_driver::Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .expect("fixture program compiles");
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    let targets = compiled.rust_provider_targets();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].package_name, "rust_host");
    assert_eq!(targets[0].package_hash, spec_hash);
    assert_eq!(targets[0].row_count, 4);
    assert!(
        compiled.provider_targets().is_empty(),
        "a rust declaration has no artifact ProviderTarget"
    );
    let input = compiled.into_engine_input().expect("engine input");
    assert!(
        input.providers.is_empty(),
        "a rust declaration carries no artifact bytes"
    );
    assert_eq!(input.rust_declarations.len(), 1);
    assert_eq!(input.rust_declarations[0].package_name, "rust_host");
    assert_eq!(input.rust_declarations[0].package_hash, spec_hash);
    assert_eq!(input.rust_declarations[0].abi, 1);
    assert_eq!(input.demands.len(), 4);
    assert!(input
        .demands
        .iter()
        .all(|d| d.package_hash == spec_hash && d.package_name == "rust_host"));
    input
        .validate_rust_declarations()
        .expect("clean rust declarations");
}
