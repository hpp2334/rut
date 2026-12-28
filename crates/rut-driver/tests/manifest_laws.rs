//! The manifest grammar's laws — `src/bundle/manifest/mod.rs`'s test
//! module, moved (the JSONC front stage, the strict-keys law, the
//! retired-key refusals, the dep tables, the `.zip` url law).

use rut_driver::bundle::{parse_manifest, Manifest};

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
    assert_eq!(m.deps.get("core").unwrap().get("path").unwrap(), "rut/core");
}

#[test]
fn version_is_optional_and_strict_canonical_x_y_z() {
    let m = parse_manifest(r#"{"name": "flow"}"#).unwrap();
    assert_eq!(m.version, None);
    for version in ["0.0.0", "1.2.3", "4294967295.4294967295.4294967295"] {
        let text = format!(r#"{{"name": "flow", "version": "{version}"}}"#);
        let m = parse_manifest(&text).unwrap();
        assert_eq!(m.version.as_deref(), Some(version));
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
        "{\n  // the header\n  /* multi\n     line */\n  \"name\": \"x\",\n  \"style\": {\"indent\": six},\n}",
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
    let m = parse_manifest(r#"{"name": "g\u0065n"}"#).unwrap();
    assert_eq!(m.name.as_deref(), Some("gen"));
    let m = parse_manifest(r#"{"name": "x", "style": {"indent": "2"}}"#).unwrap();
    assert_eq!(m.style.get("indent").map(String::as_str), Some("2"));
}

#[test]
fn duplicate_keys_are_last_wins() {
    // standard JSON semantics — serde_json keeps the last spelling,
    // the grammar adds no machinery (the TOML duplicate-key refusal
    // retired with the syntax)
    let m = parse_manifest(r#"{"name": "a", "name": "b"}"#).unwrap();
    assert_eq!(m.name.as_deref(), Some("b"));
    let m =
        parse_manifest(r#"{"deps": {"p": {"url": "https://x/a.zip", "url": "https://x/b.zip"}}}"#)
            .unwrap();
    assert_eq!(
        m.deps.get("p").unwrap().get("url").unwrap(),
        "https://x/b.zip"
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
    assert_eq!(
        m.dev_deps.get("gen").unwrap().get("path").unwrap(),
        "../gen"
    );
    // the dev descriptor is `path`-only: no `optional` bool, no
    // `lib` group key — dev presence is name-based at the root
    assert_eq!(m.dev_deps.get("gen").unwrap().len(), 1);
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
    assert_eq!(d.get("url").unwrap(), "https://example.com/gen.zip");
    assert!(
        d.get("sha256").is_none(),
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
        m.deps.get("gen").unwrap().get("url").unwrap(),
        "https://x/p.zip?v=1"
    );
    // and it is ASCII-case-insensitive on the extension
    let m = parse_manifest(r#"{"deps": {"gen": {"url": "https://x/p.ZIP"}}}"#).unwrap();
    assert_eq!(
        m.deps.get("gen").unwrap().get("url").unwrap(),
        "https://x/p.ZIP"
    );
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
            .get("version")
            .map(String::as_str),
        Some("1.2")
    );
    assert_eq!(
        m.deps
            .get("json")
            .unwrap()
            .get("version")
            .map(String::as_str),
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
      { "kind": "wasi", "target": "wasm32-wasip1",
        "artifact": "host/wasi/wasm32-wasip1/p.wasi.wasm", "abi": 1,
        "imports": ["wasi:stdio", "wasi:clocks"] },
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
    assert_eq!(rows[1].imports, vec!["wasi:stdio", "wasi:clocks"]);
    assert_eq!(rows[2].kind.name(), "web-wasm");
    assert_eq!(rows[2].imports, vec!["browser:console", "browser:fetch"]);
}

#[test]
fn host_providers_refuse_bad_kind_target_channel_imports_and_duplicates() {
    let one = |body: &str| format!(r#"{{"name": "pkg", "host": {{"providers": [{body}]}}}}"#);
    let cases: Vec<(String, &str)> = vec![
        (
            one(r#"{"kind": "gpu", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu/p.so", "abi": 1}"#),
            "kind must be \"wasi\", \"native\", or \"web-wasm\", found 'gpu'",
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
            one(r#"{"kind": "wasi", "target": "wasm32-unknown-unknown", "artifact": "host/wasi/wasm32-wasip1/p.wasm", "abi": 1}"#),
            "target 'wasm32-unknown-unknown' is not accepted for kind 'wasi' — expected wasm32-wasip1",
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
            one(r#"{"kind": "wasi", "target": "wasm32-wasip1", "artifact": "host/wasi/wasm32-wasip1/p.wasm", "abi": 1, "imports": ["browser:console"]}"#),
            "a wasi provider declares wasi capabilities only",
        ),
        (
            one(r#"{"kind": "web-wasm", "target": "wasm32-unknown-unknown", "artifact": "host/web-wasm/p.wasm", "abi": 1, "imports": ["wasi:stdio"]}"#),
            "a web-wasm provider declares browser capabilities only",
        ),
        (
            one(r#"{"kind": "native", "target": "x86_64-unknown-linux-gnu", "artifact": "host/native/x86_64-unknown-linux-gnu/p.so", "abi": 1, "imports": ["browser:console"]}"#),
            "native providers must not declare imports",
        ),
        (
            one(r#"{"kind": "wasi", "target": "wasm32-wasip1", "artifact": "host/wasi/wasm32-wasip1/p.wasm", "abi": 1, "imports": ["browser:gpu"]}"#),
            "unknown capability 'browser:gpu' (catalog v1)",
        ),
        (
            one(r#"{"kind": "wasi", "target": "wasm32-wasip1", "artifact": "host/wasi/wasm32-wasip1/p.wasm", "abi": 1, "imports": ["wasi:stdio", "wasi:stdio"]}"#),
            "duplicate capability 'wasi:stdio'",
        ),
        (
            one(r#"{"kind": "wasi", "target": "wasm32-wasip1", "artifact": "host/wasi/wasm32-wasip1/p.wasm", "abi": 1, "imports": "wasi:stdio"}"#),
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
