use rut_abi::shape::{self, Shape};
use rut_compiler::{
    Compilation, Compiler, Emitted, HostDemandRow, HostRow, LoadedPackages, Manifest, ModuleSource,
    Spec, StagedPkg,
};

/// The acceptance pkg: a `pub host fn` row beside an ordinary fn
/// that calls it — the one-package law's whole story in one unit.
const SRC: &str =
    "export host function f(x: i64) -> i64;\n\nexport function g() -> i64 {\n    return f(1);\n}\n";

fn key(name: &str) -> Spec {
    Spec::of(name, 0).expect("a package name")
}

fn rows_of(packages: &LoadedPackages, pkg: &str) -> Vec<HostRow> {
    packages
        .host_rows()
        .into_iter()
        .find(|(spec, _)| spec.pkg() == pkg)
        .map(|(_, rows)| rows)
        .expect("the loaded package answers rows")
}

fn staged(name: &str, body: &str) -> StagedPkg {
    StagedPkg {
        spec: key(name),
        files: vec![ModuleSource::root(body.to_string())],
        manifest: Manifest::lib(name, &[]),
        declared_by: None,
        engine_builtin: false,
    }
}

fn staged_children(name: &str, root: &str, children: &[(&str, &str)]) -> StagedPkg {
    let mut files = vec![ModuleSource::root(root.to_string())];
    files.extend(children.iter().map(|(module_path, text)| ModuleSource {
        text: text.to_string(),
        module_path: module_path.to_string(),
    }));
    StagedPkg {
        spec: key(name),
        files,
        manifest: Manifest::lib(name, &[]),
        declared_by: None,
        engine_builtin: false,
    }
}

fn compile(pkg: StagedPkg) -> Compilation {
    let spec = pkg.spec.clone();
    let mut compiler = Compiler::new();
    compiler.add_pkg(pkg);
    compiler.compile(&spec)
}

fn compile_all(pkgs: Vec<StagedPkg>, root: &str) -> Compilation {
    let mut compiler = Compiler::new();
    for pkg in pkgs {
        compiler.add_pkg(pkg);
    }
    compiler.compile(&key(root))
}

fn assert_no_internal_l1(compiled: &Compilation) {
    let rendered = compiled.render_diags();
    assert!(
        !rendered.contains("(L1)"),
        "no internal (L1) tag in a rendered diagnostic:\n{rendered}"
    );
    assert!(
        compiled.diags().iter().all(|d| !d.msg.contains("(L1)")),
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

/// The rows re-derive from the loaded module-file map: the crossing row's
/// relative name, signature, and async flag answer through
/// `LoadedPackages::host_rows` (the parsed-view door), and the emitted
/// demand carries the same signature.
#[test]
fn host_rows_lower_the_loaded_rows() {
    let pkg = staged("pkg", SRC);
    let loaded = LoadedPackages::from_staged(vec![pkg.clone()]);
    let rows = rows_of(&loaded, "pkg");
    assert_eq!(rows.len(), 1, "one declared row: {rows:?}");
    let row = &rows[0];
    assert_eq!(row.name(), "f");
    assert_eq!(row.key().spec().pkg(), "pkg");
    assert_eq!(row.params(), &[Shape::elem(shape::TY_I64)][..]);
    assert_eq!(row.ret(), Shape::elem(shape::TY_I64));

    let compiled = compile(pkg);
    assert!(
        compiled.diags().is_empty(),
        "the acceptance pkg compiles clean: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
    );
    let emitted = compiled.emit_wasm().expect("the acceptance pkg emits");
    let d = demand(&emitted, "f");
    assert_eq!(d.package_name, "pkg");
    assert_eq!(d.module_path, "index.rut");
    assert_eq!(d.params, vec![Shape::elem(shape::TY_I64)]);
    assert_eq!(d.ret, Shape::elem(shape::TY_I64));
    assert!(!d.is_async);
    assert_eq!(emitted.host_demands.len(), 1);
    let binding = compiled
        .host_bindings()
        .id(row.key())
        .expect("the public binding table answers the same row");
    assert_eq!(
        binding.as_bits(),
        d.binding_id,
        "HostBindings and Emitted.host_demands share the computed HostBindingId law"
    );
    assert_eq!(compiled.host_bindings().key(binding), Some(row.key()));
}

/// An async host row is one row whose ret shape is `Future<answer>`.
#[test]
fn an_async_host_row_answers_future_in_the_loaded_rows() {
    let pkg = staged("pkg", "export host async function f(u: str) -> str;\n");
    let loaded = LoadedPackages::from_staged(vec![pkg.clone()]);
    let rows = rows_of(&loaded, "pkg");
    assert_eq!(rows.len(), 1, "one declared row: {rows:?}");
    let row = &rows[0];
    assert_eq!(row.name(), "f");
    assert_eq!(row.params(), &[Shape::elem(shape::TY_STR)][..]);
    assert_eq!(row.ret(), Shape::future(Shape::elem(shape::TY_STR)));
    let compiled = compile(pkg);
    assert!(compiled.diags().is_empty(), "{:?}", compiled.diags());
    let emitted = compiled.emit_wasm().expect("async host row emits");
    let d = demand(&emitted, "f");
    assert!(d.is_async);
    assert_eq!(d.ret, Shape::elem(shape::TY_STR));
}

/// An async host row's answer is one crossing shape — a tuple refuses
/// at the row's span, never panicking inside Shape::future.
#[test]
fn an_async_host_row_refuses_a_tuple_answer_at_its_span() {
    let pkg = staged("pkg", "export host async function bad() -> (i64, i64);\n");
    let loaded = LoadedPackages::from_staged(vec![pkg.clone()]);
    let compiled = compile(pkg);
    let out = &compiled;
    assert!(
        out.emit_wasm().is_err(),
        "no program lands: {:?}",
        out.diags()
    );
    let diag = out
        .diags()
        .iter()
        .find(|d| d.msg.contains("tuple"))
        .expect("the tuple refusal is the diag");
    assert!(diag.end > diag.start, "the refusal names the row's region");
    let rows = rows_of(&loaded, "pkg");
    assert!(rows.is_empty(), "no row lands: {rows:?}");
}

/// Child module files attributing rows to their module segments: the
/// file-first and barrel module paths both derive `net/tls`, so the
/// rows spell `net::tls::…` through the production host-row path.
#[test]
fn child_module_host_rows_spell_their_module_segments() {
    let loaded = LoadedPackages::from_staged(vec![staged_children(
        "pkg",
        "",
        &[
            ("net/tls.rut", "export host function f(x: i64) -> i64;\n"),
            (
                "net/tls/index.rut",
                "export host function g(x: i64) -> i64;\n",
            ),
        ],
    )]);
    let mut names: Vec<String> = Vec::new();
    for (spec, rows) in loaded.host_rows() {
        for row in rows {
            let path = loaded
                .module_path(&spec, row.key().module())
                .expect("the row's module path");
            names.push(row.key().display(path).to_string());
        }
    }
    names.sort();
    assert_eq!(names, vec!["pkg:net/tls:f", "pkg:net/tls:g"]);
}

/// A non-crossing signature refuses through the public compile door
/// AT ITS SPAN: no program, no row, one diag naming the type and
/// carrying the row's position.
#[test]
fn a_non_crossing_signature_is_a_spanned_diag() {
    let pkg = staged(
        "pkg",
        "struct Widget { x: i32; }\nexport host function bad(x: Widget) -> i64;\n",
    );
    let loaded = LoadedPackages::from_staged(vec![pkg.clone()]);
    let compiled = compile(pkg);
    let out = &compiled;
    assert!(
        out.emit_wasm().is_err(),
        "no program lands: {:?}",
        out.diags()
    );
    let diag = out
        .diags()
        .iter()
        .find(|d| d.msg.contains("not a crossing type"))
        .expect("the refusal is the diag");
    assert_eq!(
        out.diags()
            .iter()
            .filter(|d| d.msg.contains("not a crossing type"))
            .count(),
        1,
        "one refusal diag: {:?}",
        out.diags()
    );
    assert!(
        diag.msg.contains("[T]") && diag.msg.contains("map<K, V>"),
        "the refusal names the whole crossing set: {}",
        diag.msg
    );
    assert!(diag.end > diag.start, "the refusal names the row's region");
    let rows = rows_of(&loaded, "pkg");
    assert!(rows.is_empty(), "no row lands: {rows:?}");
}

/// The crossing set includes `[T]`, `map<K, V>`, nested and optional
/// forms, and async array/map answers: the rows lower, the demands carry
/// the shapes, and the shapes display in source spelling.
#[test]
fn arrays_maps_and_nested_shapes_cross_the_host_boundary() {
    let src = "\
export host function arr(xs: [i32]) -> [i32];
export host function strs(xs: [str]) -> [str];
export host function maprow(m: map<str, i32>) -> map<str, i32>;
export host function nested(m: map<str, [bytes]>) -> map<str, [bytes]>;
export host function opt(x: ?[str]) -> ?[str];
export host async function async_str() -> [str];
export host async function async_map() -> map<str, i32>;
offer function main() -> i32 { return 0; }
";
    let pkg = staged("pkg", src);
    let loaded = LoadedPackages::from_staged(vec![pkg.clone()]);
    let rows = rows_of(&loaded, "pkg");
    let find = |name: &str| {
        rows.iter()
            .find(|r| r.name() == name)
            .unwrap_or_else(|| panic!("row `{name}` in {rows:?}"))
    };
    let arr = Shape::array(Shape::elem(shape::TY_I32));
    let strs = Shape::array(Shape::elem(shape::TY_STR));
    let map = Shape::map(Shape::elem(shape::TY_STR), Shape::elem(shape::TY_I32));
    let nested = Shape::map(
        Shape::elem(shape::TY_STR),
        Shape::array(Shape::elem(shape::TY_BYTES)),
    );
    let opt = Shape::opt(Shape::array(Shape::elem(shape::TY_STR)));
    assert_eq!(find("arr").params(), &[arr][..]);
    assert_eq!(find("arr").ret(), arr);
    assert_eq!(find("strs").params(), &[strs][..]);
    assert_eq!(find("strs").ret(), strs);
    assert_eq!(find("maprow").params(), &[map][..]);
    assert_eq!(find("maprow").ret(), map);
    assert_eq!(find("nested").params(), &[nested][..]);
    assert_eq!(find("nested").ret(), nested);
    assert_eq!(find("opt").params(), &[opt][..]);
    assert_eq!(find("opt").ret(), opt);
    assert_eq!(find("async_str").ret(), Shape::future(strs));
    assert_eq!(find("async_map").ret(), Shape::future(map));

    assert_eq!(arr.to_string(), "[i32]");
    assert_eq!(strs.to_string(), "[str]");
    assert_eq!(map.to_string(), "map<str, i32>");
    assert_eq!(nested.to_string(), "map<str, [bytes]>");
    assert_eq!(opt.to_string(), "?[str]");

    let compiled = compile(pkg);
    assert!(
        compiled.diags().is_empty(),
        "the array/map host rows compile clean: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.msg.clone())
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
    for key in ["f64", "[i32]"] {
        let pkg = staged(
            "pkg",
            &format!("export host function bad(m: map<{key}, i32>) -> i64;\n"),
        );
        let loaded = LoadedPackages::from_staged(vec![pkg.clone()]);
        let compiled = compile(pkg);
        let out = &compiled;
        assert!(
            out.emit_wasm().is_err(),
            "no program lands for `map<{key}, i32>`: {:?}",
            out.diags()
        );
        let diag = out
            .diags()
            .iter()
            .find(|d| d.msg.contains("map keys are the integer primitives"))
            .unwrap_or_else(|| {
                panic!(
                    "the map-key refusal for `{key}` is the diag: {:?}",
                    out.diags().iter().map(|d| &d.msg).collect::<Vec<_>>()
                )
            });
        assert!(
            diag.msg.contains(&format!("`{key}`")),
            "the refusal names the offending key: {}",
            diag.msg
        );
        assert!(diag.end > diag.start, "the refusal names the row's region");
        let rows = rows_of(&loaded, "pkg");
        assert!(rows.is_empty(), "no row lands: {rows:?}");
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
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
    );
    let emitted = compiled.emit_wasm().expect("the host pkg emits");
    let d = demand(&emitted, "f");
    assert_eq!(d.package, key("pkg"));
    assert_eq!(d.params, vec![Shape::elem(shape::TY_I64)]);
    assert_eq!(d.ret, Shape::elem(shape::TY_I64));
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
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged("pkg", SRC));
    let mut app = staged(
        "app",
        "import { f } from \"pkg\";\n\noffer function main() -> i64 {\n    return f(1);\n}\n",
    );
    app.manifest = Manifest::lib("app", &["pkg"]);
    compiler.add_pkg(app);
    let compiled = compiler.compile(&key("app"));
    assert!(
        compiled.diags().is_empty(),
        "the consumer compiles clean: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.msg.clone())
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

/// A GENERIC host row used as a VALUE refuses at the value's own span.
#[test]
fn a_generic_host_row_used_as_a_value_refuses() {
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged("p", "export host function c<T>(x: i64) -> i64;\n"));
    let mut app = staged(
        "app",
        "import { c } from \"p\";\n\nexport function g() -> i64 {\n    let f = c;\n    return f(1);\n}\n",
    );
    app.manifest = Manifest::lib("app", &["p"]);
    compiler.add_pkg(app);
    let compiled = compiler.compile(&key("app"));
    let diag = compiled
        .diags()
        .iter()
        .find(|d| d.msg.contains("is generic"))
        .unwrap_or_else(|| {
            panic!(
                "the generic refusal fires at the value: {:?}",
                compiled
                    .diags()
                    .iter()
                    .map(|d| d.msg.clone())
                    .collect::<Vec<_>>()
            )
        });
    assert!(diag.end > diag.start, "source-located: {diag:?}");
    assert!(!diag.file.is_empty(), "file-labelled: {diag:?}");
    assert_no_internal_l1(&compiled);
}

/// A cross-package generic sync host row binds into the host lane: one
/// body key with empty type_args, and the emitted demand carries one
/// leading `u32` type parameter.
#[test]
fn a_cross_package_generic_host_row_routes_to_the_host_lane() {
    let mut app = staged(
        "app",
        "import { load } from \"p\";\n\noffer function main() -> i64 {\n    return load<i64>(7);\n}\n",
    );
    app.manifest = Manifest::lib("app", &["p"]);
    let compiled = compile_all(
        vec![
            staged("p", "export host function load<T>(x: i64) -> i64;\n"),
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
            .map(|d| d.msg.clone())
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
        vec![Shape::elem(shape::TY_U32), Shape::elem(shape::TY_I64)],
        "the wire signature leads with one u32 type id per parameter"
    );
    assert_eq!(d.ret, Shape::elem(shape::TY_I64));
    assert!(!d.is_async);
}

/// The namespace form of a cross-package generic host row rides the same
/// host lane (and the same empty-type_args body key).
#[test]
fn a_cross_package_namespace_generic_host_row_routes_to_the_host_lane() {
    let mut app = staged(
        "app",
        "import { net } from \"p\";\n\noffer function main() -> i64 {\n    return net::load<i64>(7);\n}\n",
    );
    app.manifest = Manifest::lib("app", &["p"]);
    let compiled = compile_all(
        vec![
            staged_children(
                "p",
                "export * as net from \"./net\";\n",
                &[(
                    "net/index.rut",
                    "export host function load<T>(x: i64) -> i64;\n",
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
            .map(|d| d.msg.clone())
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
        vec![Shape::elem(shape::TY_U32), Shape::elem(shape::TY_I64)],
        "the wire signature leads with one u32 type id per parameter"
    );
    assert_eq!(d.ret, Shape::elem(shape::TY_I64));
    assert!(!d.is_async);
}

/// A cross-package generic ASYNC host row compiles and emits one async
/// demand with the leading type-parameter u32 shape.
#[test]
fn a_cross_package_async_generic_host_row_compiles_and_emits() {
    let mut app = staged(
        "app",
        "import { wait } from \"p\";\n\nexport async function job() -> i64 {\n    return await wait<i64>(7);\n}\n",
    );
    app.manifest = Manifest::lib("app", &["p"]);
    let compiled = compile_all(
        vec![
            staged("p", "export host async function wait<T>(x: i64) -> i64;\n"),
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
            .map(|d| d.msg.clone())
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
        vec![Shape::elem(shape::TY_U32), Shape::elem(shape::TY_I64)],
        "the wire signature leads with one u32 type id per parameter"
    );
    assert_eq!(d.ret, Shape::elem(shape::TY_I64));
    assert!(d.is_async);
}

/// Wrong type-argument counts on generic host calls stay source-located
/// (both named and namespace import forms).
#[test]
fn a_cross_package_generic_host_row_checks_its_type_argument_count() {
    let cases = [
        (
            "import { load } from \"p\";\n\noffer function main() -> i64 {\n    return load<i64, i64>(7);\n}\n",
            "takes 1 type argument, 2 given",
        ),
        (
            "import { net } from \"p\";\n\noffer function main() -> i64 {\n    return net::load(7);\n}\n",
            "takes 1 type argument, 0 given",
        ),
    ];
    for (src, expected) in cases {
        let mut app = staged("app", src);
        app.manifest = Manifest::lib("app", &["p"]);
        let compiled = compile_all(
            vec![
                staged_children(
                    "p",
                    "export * as net from \"./net\";\nexport { load } from \"@/net\";\n",
                    &[(
                        "net/index.rut",
                        "export host function load<T>(x: i64) -> i64;\n",
                    )],
                ),
                app,
            ],
            "app",
        );
        let diag = compiled
            .diags()
            .iter()
            .find(|d| d.msg.contains(expected))
            .unwrap_or_else(|| {
                panic!(
                    "the type-argument count refusal fires: {:?}",
                    compiled
                        .diags()
                        .iter()
                        .map(|d| d.msg.clone())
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
host function local(x: i64) -> i64;
export host function pub_row(x: i64) -> i64;

export function g() -> i64 {
    return local(1) + pub_row(2);
}
";
    let pkg = staged("pkg", src);
    let loaded = LoadedPackages::from_staged(vec![pkg.clone()]);
    let rows = rows_of(&loaded, "pkg");
    let mut names: Vec<&str> = rows.iter().map(|r| r.name()).collect();
    names.sort();
    assert_eq!(names, vec!["local", "pub_row"], "both rows load: {rows:?}");

    let compiled = compile(pkg);
    assert!(
        compiled.diags().is_empty(),
        "both rows compile clean: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
    );
    let emitted = compiled.emit_wasm().expect("the package emits");
    assert_eq!(demand(&emitted, "local").package_name, "pkg");
    assert_eq!(
        demand(&emitted, "local").params,
        vec![Shape::elem(shape::TY_I64)]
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
        "host function f(x: i64) -> i64;\n\nexport function g() -> i64 {\n    return f(1);\n}\n";
    let compiled = compile(staged("pkg", src));
    assert!(
        compiled.diags().is_empty(),
        "the private row still compiles: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.msg.clone())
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
    let src = "export host function load<T>(x: i64) -> i64;\n\nexport function g() -> i64 {\n    return load<i64>(7);\n}\n";
    let compiled = compile(staged("pkg", src));
    assert!(
        compiled.diags().is_empty(),
        "the generic host call compiles: {:?}",
        compiled
            .diags()
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
    );
    let emitted = compiled.emit_wasm().expect("the generic host call emits");
    let d = demand(&emitted, "load");
    assert_eq!(d.type_params, 1);
    assert_eq!(
        d.params,
        vec![Shape::elem(shape::TY_U32), Shape::elem(shape::TY_I64)],
        "the wire signature leads with one u32 type id per parameter"
    );
    assert_eq!(d.ret, Shape::elem(shape::TY_I64));
}

/// `HostKey` equality is the full triple: spec, module row and leaf
/// each distinguish a key; a repeated lookup of one locator answers an
/// equal key.
#[test]
fn host_key_equality_covers_spec_module_and_leaf() {
    use rut_compiler::{HostKey, Spec};
    let child = staged_children(
        "a",
        "export host function f() -> i64;\n",
        &[("net/index.rut", "export host function f() -> i64;\n")],
    );
    let other = staged("b", "export host function f() -> i64;\n");
    let loaded = LoadedPackages::from_staged(vec![child, other]);
    let spec_a = Spec::of("a", 0).expect("a package name");
    let spec_b = Spec::of("b", 0).expect("a package name");

    let root = loaded
        .host_key_in(&spec_a, "index.rut", "f")
        .expect("a's root row");
    let child = loaded
        .host_key_in(&spec_a, "net/index.rut", "f")
        .expect("a's child row");
    let b = loaded
        .host_key_in(&spec_b, "index.rut", "f")
        .expect("b's root row");
    assert_eq!(root, loaded.host_key_in(&spec_a, "index.rut", "f").unwrap());
    assert_ne!(root, child, "different module rows are different keys");
    assert_ne!(root, b, "different specs are different keys");
    assert_ne!(child, b, "both fields differ");

    let new_leaf = HostKey::new(spec_a.clone(), root.module(), "g");
    assert_ne!(root, new_leaf, "different leaves are different keys");
    assert_eq!(root, HostKey::new(spec_a.clone(), root.module(), "f"));
    assert_eq!(child, HostKey::new(spec_a.clone(), child.module(), "f"));

    let mut distinct = std::collections::BTreeSet::new();
    distinct.insert(root.clone());
    distinct.insert(child.clone());
    distinct.insert(b.clone());
    distinct.insert(new_leaf);
    assert_eq!(distinct.len(), 4);
    let bindings = loaded.host_bindings();
    assert_eq!(bindings.id(&root), Some(bindings.id(&root).unwrap()));
    assert_ne!(bindings.id(&root), bindings.id(&child));
    assert_ne!(bindings.id(&root), bindings.id(&b));
}

/// The marked engine prelude forces `ModuleId(0)` for every host row
/// (the flat builtin namespace); an ordinary user package merely named
/// `builtin` keeps its declaring module row.
#[test]
fn builtin_key_forces_module_zero_and_a_user_builtin_keeps_its_module() {
    use rut_compiler::{HostKey, Spec};
    let spec = Spec::of("builtin", 0).expect("a package name");

    let mut engine_tree = staged_children(
        "builtin",
        "",
        &[("net/index.rut", "export host function f() -> i64;\n")],
    );
    engine_tree.engine_builtin = true;
    let loaded_engine = LoadedPackages::from_staged(vec![engine_tree]);
    let engine_key = loaded_engine
        .host_key_in(&spec, "net/index.rut", "f")
        .expect("the engine row");
    assert_eq!(engine_key, HostKey::builtin(&spec, "f"));
    assert_eq!(
        engine_key.module(),
        HostKey::builtin(&spec, "f").module(),
        "the engine row's module is the forced ModuleId(0)"
    );
    assert_eq!(
        loaded_engine
            .module_path(&spec, engine_key.module())
            .unwrap(),
        "index.rut",
        "the forced module addresses the flat root row"
    );

    let mut user_tree = staged_children(
        "builtin",
        "",
        &[("net/index.rut", "export host function f() -> i64;\n")],
    );
    user_tree.engine_builtin = false;
    let loaded_user = LoadedPackages::from_staged(vec![user_tree]);
    let user_key = loaded_user
        .host_key_in(&spec, "net/index.rut", "f")
        .expect("the user row");
    assert_ne!(user_key, HostKey::builtin(&spec, "f"));
    assert_eq!(
        loaded_user.module_path(&spec, user_key.module()).unwrap(),
        "net/index.rut",
        "a non-engine package named builtin keeps its declaring module"
    );
    assert_eq!(
        loaded_user
            .module_path(&spec, user_key.module())
            .map(|p| user_key.display(p).to_string()),
        Some("builtin:net:f".to_string())
    );
    assert_eq!(
        loaded_engine
            .module_path(&spec, engine_key.module())
            .map(|p| engine_key.display(p).to_string()),
        Some("builtin:f".to_string())
    );
}

/// Two package keys claiming the same name keep separate bindings; the
/// bare-name locator refuses the ambiguity and only the keyed locator
/// resolves each row.
#[test]
fn two_same_name_specs_keep_separate_bindings() {
    use rut_compiler::Spec;
    let spec1 = Spec::of("duo", 1).expect("a package name");
    let spec2 = Spec::of("duo", 2).expect("a package name");
    let mut one = staged("duo", "export host function f() -> i64;\n");
    one.spec = spec1.clone();
    let mut two = staged("duo", "export host function f() -> i64;\n");
    two.spec = spec2.clone();
    let loaded = LoadedPackages::from_staged(vec![one, two]);
    assert_eq!(loaded.specs_named("duo").len(), 2);
    assert!(
        loaded.host_locator("duo", "index.rut", "f").is_none(),
        "a bare name naming two keys is not a locator"
    );
    let k1 = loaded
        .host_key_in(&spec1, "index.rut", "f")
        .expect("first key");
    let k2 = loaded
        .host_key_in(&spec2, "index.rut", "f")
        .expect("second key");
    assert_ne!(k1, k2);
    let bindings = loaded.host_bindings();
    let id1 = bindings.id(&k1).expect("first binding");
    let id2 = bindings.id(&k2).expect("second binding");
    assert_ne!(id1, id2, "same-name specs keep separate binding ids");
    assert_eq!(bindings.key(id1), Some(&k1));
    assert_eq!(bindings.key(id2), Some(&k2));
    assert_eq!(bindings.len(), 2);
}
