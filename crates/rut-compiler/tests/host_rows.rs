use rut_abi::shape::{self, Shape};
mod common;
use common::TestPkg;
use rut_compiler::{Compilation, Emitted, HostDemandRow, Spec};

/// The acceptance pkg: a `pub host fn` row beside an ordinary fn
/// that calls it — the one-package law's whole story in one unit.
const SRC: &str =
    "export host function f(x: int64) -> int64;\n\nexport function g() -> int64 {\n    return f(1);\n}\n";

fn key(name: &str) -> Spec {
    Spec::new(name, 0)
}

fn staged(name: &str, body: &str) -> TestPkg {
    TestPkg::new(name, 0, body)
}

fn staged_children(name: &str, root: &str, children: &[(&str, &str)]) -> TestPkg {
    let mut pkg = TestPkg::new(name, 0, root);
    for (module_path, text) in children {
        pkg = pkg.with_file(module_path, text);
    }
    pkg
}

fn compile(pkg: TestPkg) -> Compilation {
    let spec = pkg.spec.clone();
    common::compile(&[pkg], &spec)
}

fn compile_all(pkgs: Vec<TestPkg>, root: &str) -> Compilation {
    common::compile(&pkgs, &key(root))
}

fn assert_no_internal_l1(compiled: &Compilation) {
    let rendered = common::render_diags(compiled, &[]);
    assert!(
        !rendered.contains("(L1)"),
        "no internal (L1) tag in a rendered diagnostic:\n{rendered}"
    );
    assert!(
        compiled.diags().iter().all(|d| !d.message.contains("(L1)")),
        "no internal (L1) tag in a structured diagnostic: {:?}",
        compiled.diags()
    );
}

fn demand<'a>(emitted: &'a Emitted, leaf: &str) -> &'a HostDemandRow {
    emitted
        .host_demands
        .iter()
        .find(|d| d.leaf == leaf)
        .unwrap_or_else(|| panic!("host demand `{leaf}` in {:?}", emitted.host_demands))
}

/// The crossing row lowers to its emitted demand: relative name,
/// signature, async flag and the shared `RowHash`/`HostBindingId` law.
#[test]
fn host_rows_lower_to_emitted_demands() {
    let compiled = compile(staged("pkg", SRC));
    assert!(
        compiled.diags().is_empty(),
        "the acceptance pkg compiles clean: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    );
    let emitted = compiled.emit_wasm().expect("the acceptance pkg emits");
    let d = demand(&emitted, "f");
    assert_eq!(d.package, key("pkg"));
    assert_eq!(d.package_name, "pkg");
    assert_eq!(d.module_path, "index.rut");
    assert_eq!(d.params, vec![Shape::elem(shape::TY_INT64)]);
    assert_eq!(d.ret, Shape::elem(shape::TY_INT64));
    assert_eq!(d.type_params, 0);
    assert!(!d.is_async);
    assert_eq!(emitted.host_demands.len(), 1);
    let params = [Shape::elem(shape::TY_INT64)];
    let expected_hash = rut_abi::provider::row_hash(&rut_abi::provider::RowSpec {
        package_name: "pkg",
        module_path: "index.rut",
        leaf: "f",
        type_params: 0,
        params: &params,
        ret: Shape::elem(shape::TY_INT64),
        is_async: false,
    });
    assert_eq!(d.row_hash, expected_hash, "the demand carries its RowHash");
    assert_eq!(
        d.binding_id,
        rut_abi::provider::host_binding_id(key("pkg").hash(), expected_hash),
        "the demand carries the shared HostBindingId law"
    );
}

/// An async host row answers `Future<answer>`: the demand is flagged
/// async and carries the inner answer shape only.
#[test]
fn an_async_host_row_answers_future_in_the_emitted_demand() {
    let compiled = compile(staged(
        "pkg",
        "export host async function f(u: string) -> string;\n",
    ));
    assert!(compiled.diags().is_empty(), "{:?}", compiled.diags());
    let emitted = compiled.emit_wasm().expect("async host row emits");
    let d = demand(&emitted, "f");
    assert_eq!(d.package_name, "pkg");
    assert_eq!(d.params, vec![Shape::elem(shape::TY_STRING)]);
    assert!(d.is_async);
    assert_eq!(d.ret, Shape::elem(shape::TY_STRING));
}

/// An async host row's answer is one crossing shape — a tuple refuses
/// at the row's span, never panicking inside Shape::future.
#[test]
fn an_async_host_row_refuses_a_tuple_answer_at_its_span() {
    let compiled = compile(staged(
        "pkg",
        "export host async function bad() -> (int64, int64);\n",
    ));
    let out = &compiled;
    assert!(
        out.emit_wasm().is_err(),
        "no program lands: {:?}",
        out.diags()
    );
    let diag = out
        .diags()
        .iter()
        .find(|d| d.message.contains("tuple"))
        .expect("the tuple refusal is the diag");
    assert!(diag.end > diag.start, "the refusal names the row's region");
}

/// Child module files attribute rows to their module paths: both the
/// file-first and barrel paths spell the module `net/tls`.
#[test]
fn child_module_host_rows_spell_their_module_segments() {
    for (path, leaf) in [("net/tls.rut", "f"), ("net/tls/index.rut", "g")] {
        let body = format!("export host function {leaf}(x: int64) -> int64;\n");
        let compiled = compile(staged_children("pkg", "", &[(path, &body)]));
        assert!(
            compiled.diags().is_empty(),
            "{path}: {:?}",
            compiled.diags()
        );
        let emitted = compiled.emit_wasm().expect("the child host row emits");
        let d = demand(&emitted, leaf);
        assert_eq!(d.package_name, "pkg");
        assert_eq!(d.module_path, path);
        assert_eq!(
            rut_compiler::ModuleEdges::name_of(&d.module_path),
            "net/tls"
        );
    }
}

/// A non-crossing signature refuses through the public compile door
/// AT ITS SPAN: no program, one diag naming the type and carrying the
/// row's position.
#[test]
fn a_non_crossing_signature_is_a_spanned_diag() {
    let compiled = compile(staged(
        "pkg",
        "struct Widget { x: int32; }\nexport host function bad(x: Widget) -> int64;\n",
    ));
    let out = &compiled;
    assert!(
        out.emit_wasm().is_err(),
        "no program lands: {:?}",
        out.diags()
    );
    let diag = out
        .diags()
        .iter()
        .find(|d| d.message.contains("not a crossing type"))
        .expect("the refusal is the diag");
    assert_eq!(
        out.diags()
            .iter()
            .filter(|d| d.message.contains("not a crossing type"))
            .count(),
        1,
        "one refusal diag: {:?}",
        out.diags()
    );
    assert!(
        diag.message.contains("[T]") && diag.message.contains("map<K, V>"),
        "the refusal names the whole crossing set: {}",
        diag.message
    );
    assert!(diag.end > diag.start, "the refusal names the row's region");
}

/// The crossing set includes `[T]`, `map<K, V>`, nested and optional
/// forms, and async array/map answers: the rows lower, the demands carry
/// the shapes, and the shapes display in source spelling.
#[test]
fn arrays_maps_and_nested_shapes_cross_the_host_boundary() {
    let src = "\
export host function arr(xs: [int32]) -> [int32];
export host function strs(xs: [string]) -> [string];
export host function maprow(m: map<string, int32>) -> map<string, int32>;
export host function nested(m: map<string, [bytes]>) -> map<string, [bytes]>;
export host function opt(x: ?[string]) -> ?[string];
export host async function async_str() -> [string];
export host async function async_map() -> map<string, int32>;
offer function main() -> int32 { return 0; }
";
    let pkg = staged("pkg", src);
    let arr = Shape::array(Shape::elem(shape::TY_INT32));
    let strs = Shape::array(Shape::elem(shape::TY_STRING));
    let map = Shape::map(Shape::elem(shape::TY_STRING), Shape::elem(shape::TY_INT32));
    let nested = Shape::map(
        Shape::elem(shape::TY_STRING),
        Shape::array(Shape::elem(shape::TY_BYTES)),
    );
    let opt = Shape::opt(Shape::array(Shape::elem(shape::TY_STRING)));
    assert_eq!(arr.to_string(), "[int32]");
    assert_eq!(strs.to_string(), "[string]");
    assert_eq!(map.to_string(), "map<string, int32>");
    assert_eq!(nested.to_string(), "map<string, [bytes]>");
    assert_eq!(opt.to_string(), "?[string]");

    let compiled = compile(pkg);
    assert!(
        compiled.diags().is_empty(),
        "the array/map host rows compile clean: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    );
    let emitted = compiled.emit_wasm().expect("the array/map rows emit");
    assert_eq!(demand(&emitted, "arr").params, vec![arr]);
    assert_eq!(demand(&emitted, "arr").ret, arr);
    assert_eq!(demand(&emitted, "strs").params, vec![strs]);
    assert_eq!(demand(&emitted, "strs").ret, strs);
    assert_eq!(demand(&emitted, "maprow").params, vec![map]);
    assert_eq!(demand(&emitted, "maprow").ret, map);
    assert_eq!(demand(&emitted, "nested").params, vec![nested]);
    assert_eq!(demand(&emitted, "nested").ret, nested);
    assert_eq!(demand(&emitted, "opt").params, vec![opt]);
    assert_eq!(demand(&emitted, "opt").ret, opt);
    let async_str = demand(&emitted, "async_str");
    assert!(async_str.is_async);
    assert!(async_str.params.is_empty());
    assert_eq!(async_str.ret, strs);
    let async_map = demand(&emitted, "async_map");
    assert!(async_map.is_async);
    assert!(async_map.params.is_empty());
    assert_eq!(async_map.ret, map);
}

/// A non-admitted map key refuses at the row's span with the map-key
/// admission sentence naming the offending key type.
#[test]
fn a_non_admitted_map_key_refuses_at_the_row_span_naming_the_key() {
    for key in ["float64", "[int32]"] {
        let pkg = staged(
            "pkg",
            &format!("export host function bad(m: map<{key}, int32>) -> int64;\n"),
        );
        let compiled = compile(pkg);
        let out = &compiled;
        assert!(
            out.emit_wasm().is_err(),
            "no program lands for `map<{key}, int32>`: {:?}",
            out.diags()
        );
        let diag = out
            .diags()
            .iter()
            .find(|d| d.message.contains("map keys are the integer primitives"))
            .unwrap_or_else(|| {
                panic!(
                    "the map-key refusal for `{key}` is the diag: {:?}",
                    out.diags().iter().map(|d| &d.message).collect::<Vec<_>>()
                )
            });
        assert!(
            diag.message.contains(&format!("`{key}`")),
            "the refusal names the offending key: {}",
            diag.message
        );
        assert!(diag.end > diag.start, "the refusal names the row's region");
    }
}

/// The acceptance compile: the row lowers to one host import whose field
/// is derived from the package-keyed demand binding id.
#[test]
fn a_host_row_compiles_beside_ordinary_source() {
    let compiled = compile(staged("pkg", SRC));
    assert!(
        compiled.diags().is_empty(),
        "the acceptance pkg compiles clean: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    );
    let emitted = compiled.emit_wasm().expect("the host pkg emits");
    let d = demand(&emitted, "f");
    assert_eq!(d.package, key("pkg"));
    assert_eq!(d.params, vec![Shape::elem(shape::TY_INT64)]);
    assert_eq!(d.ret, Shape::elem(shape::TY_INT64));
    assert!(emitted.host_demands.len() == 1);
    let mut field = [0u8; 9];
    let field = rut_abi::provider::write_binding_field(d.binding_id, &mut field).to_string();
    assert!(
        emitted
            .module
            .windows(field.len())
            .any(|w| w == field.as_bytes()),
        "the guest imports host field `{field}`"
    );
}

/// A consumer's `import { f } from "pkg"` call lowers onto the same
/// package-keyed host demand/import.
#[test]
fn a_consumers_use_call_lowers_to_the_thunk() {
    let pkg = staged("pkg", SRC);
    let mut app = staged(
        "app",
        "import { f } from \"pkg\";\n\noffer function main() -> int64 {\n    return f(1);\n}\n",
    );
    app = app.with_deps(&["pkg"]);
    let pkgs = vec![pkg, app];
    let compiled = common::compile(&pkgs, &key("app"));
    assert!(
        compiled.diags().is_empty(),
        "the consumer compiles clean: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    );
    let emitted = compiled.emit_wasm().expect("the consumer emits");
    let d = demand(&emitted, "f");
    assert_eq!(d.package_name, "pkg");
    let mut field = [0u8; 9];
    let field = rut_abi::provider::write_binding_field(d.binding_id, &mut field).to_string();
    assert!(
        emitted
            .module
            .windows(field.len())
            .any(|w| w == field.as_bytes()),
        "the consumer imports the declaring unit's host field `{field}`"
    );
}

/// Host rows have no first-class function value: every value spelling
/// (bare or turbofish, generic or not, local or imported) refuses at
/// compile with the call-only message, never reaching emit.
#[test]
fn host_rows_have_no_function_value() {
    let expected = "`c` is a host function row — call it; it has no function value";
    let generic = staged("p", "export host function c<T>(x: int64) -> int64;\n");
    let plain = staged("p", "export host function c(x: int64) -> int64;\n");
    let app_named = |spelling: &str| {
        staged(
            "app",
            &format!(
                "import {{ c }} from \"p\";\n\nexport function g() -> int64 {{\n    let f = {spelling};\n    let _ = f;\n    return 0;\n}}\n"
            ),
        )
        .with_deps(&["p"])
    };
    let cases = vec![
        vec![generic.clone(), app_named("c")],
        vec![generic, app_named("c::<int64>")],
        vec![staged(
            "app",
            "host function c(x: int64) -> int64;\n\nexport function g() -> int64 {\n    let f = c;\n    let _ = f;\n    return 0;\n}\n",
        )],
        vec![plain, app_named("c")],
    ];
    for pkgs in cases {
        let compiled = compile_all(pkgs, "app");
        let diag = compiled
            .diags()
            .iter()
            .find(|d| d.message == expected)
            .unwrap_or_else(|| {
                panic!(
                    "the host call-only refusal fires at the value: {:?}",
                    compiled
                        .diags()
                        .iter()
                        .map(|d| d.message.clone())
                        .collect::<Vec<_>>()
                )
            });
        assert!(diag.end > diag.start, "source-located: {diag:?}");
        assert!(!diag.file.is_empty(), "file-labelled: {diag:?}");
        assert!(
            compiled
                .diags()
                .iter()
                .all(|d| !d.message.contains("fn-value target has no direct body")),
            "refused at compile, never at emit: {:?}",
            compiled
                .diags()
                .iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>()
        );
        assert_no_internal_l1(&compiled);
        assert!(
            compiled.emit_wasm().is_err(),
            "a host row with no function value never emits"
        );
    }
}

/// A cross-package generic sync host row binds into the host lane: one
/// body key with empty type_args, and the emitted demand carries one
/// leading `u32` type parameter.
#[test]
fn a_cross_package_generic_host_row_routes_to_the_host_lane() {
    let mut app = staged(
        "app",
        "import { load } from \"p\";\n\noffer function main() -> int64 {\n    return load::<int64>(7);\n}\n",
    );
    app = app.with_deps(&["p"]);
    let compiled = compile_all(
        vec![
            staged("p", "export host function load<T>(x: int64) -> int64;\n"),
            app,
        ],
        "app",
    );
    assert!(
        compiled.diags().is_empty(),
        "the generic host call compiles: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    );
    assert_no_internal_l1(&compiled);
    let emitted = compiled.emit_wasm().expect("the generic host call emits");
    let d = demand(&emitted, "load");
    assert_eq!(d.package_name, "p");
    assert_eq!(d.module_path, "index.rut");
    assert_eq!(d.type_params, 1);
    assert_eq!(
        d.params,
        vec![Shape::elem(shape::TY_UINT32), Shape::elem(shape::TY_INT64)],
        "the wire signature leads with one uint32 type id per parameter"
    );
    assert_eq!(d.ret, Shape::elem(shape::TY_INT64));
    assert!(!d.is_async);
}

/// The namespace form of a cross-package generic host row rides the same
/// host lane (and the same empty-type_args body key).
#[test]
fn a_cross_package_namespace_generic_host_row_routes_to_the_host_lane() {
    let mut app = staged(
        "app",
        "import { net } from \"p\";\n\noffer function main() -> int64 {\n    return net::load::<int64>(7);\n}\n",
    );
    app = app.with_deps(&["p"]);
    let compiled = compile_all(
        vec![
            staged_children(
                "p",
                "export * as net from \"./net\";\n",
                &[(
                    "net/index.rut",
                    "export host function load<T>(x: int64) -> int64;\n",
                )],
            ),
            app,
        ],
        "app",
    );
    assert!(
        compiled.diags().is_empty(),
        "the namespace generic host call compiles: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    );
    assert_no_internal_l1(&compiled);
    let emitted = compiled.emit_wasm().expect("the generic host call emits");
    let d = demand(&emitted, "load");
    assert_eq!(d.package_name, "p");
    assert_eq!(d.module_path, "net/index.rut");
    assert_eq!(d.type_params, 1);
    assert_eq!(
        d.params,
        vec![Shape::elem(shape::TY_UINT32), Shape::elem(shape::TY_INT64)],
        "the wire signature leads with one uint32 type id per parameter"
    );
    assert_eq!(d.ret, Shape::elem(shape::TY_INT64));
    assert!(!d.is_async);
}

/// A cross-package generic ASYNC host row compiles and emits one async
/// demand with the leading type-parameter u32 shape.
#[test]
fn a_cross_package_async_generic_host_row_compiles_and_emits() {
    let mut app = staged(
        "app",
        "import { wait } from \"p\";\n\nexport async function job() -> int64 {\n    return await wait::<int64>(7);\n}\n",
    );
    app = app.with_deps(&["p"]);
    let compiled = compile_all(
        vec![
            staged(
                "p",
                "export host async function wait<T>(x: int64) -> int64;\n",
            ),
            app,
        ],
        "app",
    );
    assert!(
        compiled.diags().is_empty(),
        "the async generic host call compiles: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    );
    assert_no_internal_l1(&compiled);
    let emitted = compiled
        .emit_wasm()
        .expect("the async generic host call emits");
    let d = demand(&emitted, "wait");
    assert_eq!(d.package_name, "p");
    assert_eq!(d.module_path, "index.rut");
    assert_eq!(d.type_params, 1);
    assert_eq!(
        d.params,
        vec![Shape::elem(shape::TY_UINT32), Shape::elem(shape::TY_INT64)],
        "the wire signature leads with one uint32 type id per parameter"
    );
    assert_eq!(d.ret, Shape::elem(shape::TY_INT64));
    assert!(d.is_async);
}

/// Wrong type-argument counts on generic host calls stay source-located
/// (both named and namespace import forms).
#[test]
fn a_cross_package_generic_host_row_checks_its_type_argument_count() {
    let cases = [
        (
            "import { load } from \"p\";\n\noffer function main() -> int64 {\n    return load::<int64, int64>(7);\n}\n",
            "takes 1 type argument, 2 given",
        ),
        (
            "import { net } from \"p\";\n\noffer function main() -> int64 {\n    return net::load(7);\n}\n",
            "takes 1 type argument, 0 given",
        ),
    ];
    for (src, expected) in cases {
        let mut app = staged("app", src);
        app = app.with_deps(&["p"]);
        let compiled = compile_all(
            vec![
                staged_children(
                    "p",
                    "export * as net from \"./net\";\nexport { load } from \"@/net\";\n",
                    &[(
                        "net/index.rut",
                        "export host function load<T>(x: int64) -> int64;\n",
                    )],
                ),
                app,
            ],
            "app",
        );
        let diag = compiled
            .diags()
            .iter()
            .find(|d| d.message.contains(expected))
            .unwrap_or_else(|| {
                panic!(
                    "the type-argument count refusal fires: {:?}",
                    compiled
                        .diags()
                        .iter()
                        .map(|d| d.message.clone())
                        .collect::<Vec<_>>()
                )
            });
        assert!(diag.end > diag.start, "source-located: {diag:?}");
        assert!(!diag.file.is_empty(), "file-labelled: {diag:?}");
        assert_no_internal_l1(&compiled);
    }
}

/// A non-exported host row is still a package-internal demand: the row
/// is collected, an ordinary exported function calls it, and the emitted
/// guest carries its demand; an `export` control row stays exported and
/// counted beside it.
#[test]
fn a_non_exported_host_row_lays_its_demand_and_an_export_row_counts_too() {
    let src = "\
host function local(x: int64) -> int64;
export host function pub_row(x: int64) -> int64;

export function g() -> int64 {
    return local(1) + pub_row(2);
}
";
    let compiled = compile(staged("pkg", src));
    assert!(
        compiled.diags().is_empty(),
        "both rows compile clean: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    );
    let emitted = compiled.emit_wasm().expect("the package emits");
    let mut names: Vec<&str> = emitted
        .host_demands
        .iter()
        .map(|d| d.leaf.as_str())
        .collect();
    names.sort();
    assert_eq!(names, vec!["local", "pub_row"], "both demands land");
    assert_eq!(demand(&emitted, "local").package_name, "pkg");
    assert_eq!(
        demand(&emitted, "local").params,
        vec![Shape::elem(shape::TY_INT64)]
    );
    assert_eq!(demand(&emitted, "pub_row").package_name, "pkg");
    assert_eq!(
        emitted.host_demands.len(),
        2,
        "both demands count: {:?}",
        emitted.host_demands
    );
}

/// A narrower vis keeps the row intra-package: the thunk exists
/// (the embedder binds it), the export row does not.
#[test]
fn a_private_host_row_declares_without_exporting() {
    let src =
        "host function f(x: int64) -> int64;\n\nexport function g() -> int64 {\n    return f(1);\n}\n";
    let compiled = compile(staged("pkg", src));
    assert!(
        compiled.diags().is_empty(),
        "the private row still compiles: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    );
    let emitted = compiled.emit_wasm().expect("the private row emits");
    let d = demand(&emitted, "f");
    assert_eq!(d.package_name, "pkg");
}

/// A generic host row's call is legal: the demand keeps the wire
/// signature with one leading `u32` per declared type parameter.
#[test]
fn a_generic_host_row_call_prepends_its_type_ids() {
    let src = "export host function load<T>(x: int64) -> int64;\n\nexport function g() -> int64 {\n    return load::<int64>(7);\n}\n";
    let compiled = compile(staged("pkg", src));
    assert!(
        compiled.diags().is_empty(),
        "the generic host call compiles: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
    );
    let emitted = compiled.emit_wasm().expect("the generic host call emits");
    let d = demand(&emitted, "load");
    assert_eq!(d.type_params, 1);
    assert_eq!(
        d.params,
        vec![Shape::elem(shape::TY_UINT32), Shape::elem(shape::TY_INT64)],
        "the wire signature leads with one uint32 type id per parameter"
    );
    assert_eq!(d.ret, Shape::elem(shape::TY_INT64));
}

/// A host row's identity is the full triple: package, module row and
/// leaf each distinguish emitted demands and their binding ids.
#[test]
fn host_row_identity_covers_spec_module_and_leaf() {
    let child = staged_children(
        "a",
        "export host function f() -> int64;\n",
        &[("net/index.rut", "export host function g() -> int64;\n")],
    )
    .with_deps(&["b"]);
    let other = staged("b", "export host function f() -> int64;\n");
    let compiled = common::compile(&[child, other], &key("a"));
    assert!(compiled.diags().is_empty(), "{:?}", compiled.diags());
    let emitted = compiled.emit_wasm().expect("the rows emit");
    assert_eq!(emitted.host_demands.len(), 3, "{:?}", emitted.host_demands);
    let mut triples = std::collections::BTreeSet::new();
    let mut bindings = std::collections::BTreeSet::new();
    for d in &emitted.host_demands {
        triples.insert((
            d.package_name.clone(),
            d.module_path.clone(),
            d.leaf.clone(),
        ));
        bindings.insert(d.binding_id);
    }
    assert_eq!(
        triples.len(),
        3,
        "spec, module path and leaf each distinguish a demand"
    );
    assert_eq!(bindings.len(), 3, "distinct demands carry distinct ids");
}

/// Two package keys claiming the same name keep separate bindings: each
/// compiles to its own package-keyed demand and binding id.
#[test]
fn two_same_name_specs_keep_separate_bindings() {
    let spec1 = Spec::new("duo", 1);
    let spec2 = Spec::new("duo", 2);
    let mut one = staged("duo", "export host function f() -> int64;\n");
    one.spec = spec1.clone();
    let mut two = staged("duo", "export host function f() -> int64;\n");
    two.spec = spec2.clone();
    let c1 = common::compile(std::slice::from_ref(&one), &spec1);
    let c2 = common::compile(std::slice::from_ref(&two), &spec2);
    assert!(c1.diags().is_empty(), "{:?}", c1.diags());
    assert!(c2.diags().is_empty(), "{:?}", c2.diags());
    let e1 = c1.emit_wasm().expect("first spec emits");
    let e2 = c2.emit_wasm().expect("second spec emits");
    let d1 = demand(&e1, "f");
    let d2 = demand(&e2, "f");
    assert_eq!(d1.package_name, "duo");
    assert_eq!(d2.package_name, "duo");
    assert_eq!(d1.package, spec1);
    assert_eq!(d2.package, spec2);
    assert_ne!(d1.binding_id, d2.binding_id);
}
