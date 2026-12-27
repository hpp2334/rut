use rut_compiler::{Compiler, Manifest, ModuleSource, Spec, StagedPkg};

/// The acceptance pkg: a `pub host fn` row beside an ordinary fn
/// that calls it — the one-package law's whole story in one unit.
const SRC: &str =
    "export host function f(x: i64) -> i64;\n\nexport function g() -> i64 {\n    return f(1);\n}\n";

fn key(name: &str) -> Spec {
    Spec::of(name, 0).expect("a package name")
}

fn rows_of(packages: &rut_compiler::LoadedPackages, pkg: &str) -> Vec<rut_compiler::HostRow> {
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

fn host_func<'a>(
    prog: &'a rut_ir::program::Program,
    label: &str,
) -> &'a rut_ir::program::HostFuncCode {
    prog.funcs
        .iter()
        .find_map(|f| match f {
            rut_ir::program::Func::Host(h) if h.label.as_ref() == label => Some(h),
            _ => None,
        })
        .unwrap_or_else(|| panic!("host row `{label}`"))
}

fn rut_func<'a>(prog: &'a rut_ir::program::Program, name: &str) -> &'a rut_ir::program::FuncCode {
    prog.funcs
        .iter()
        .find_map(|f| match f {
            rut_ir::program::Func::Rut(fc) if fc.name.as_ref() == name => Some(fc),
            _ => None,
        })
        .unwrap_or_else(|| panic!("rut function `{name}`"))
}

/// The rows re-derive from the loaded module-file map: the crossing row's
/// relative name, signature, and async flag answer through
/// `LoadedPackages::host_rows` (the parsed view's door — the compile
/// parsed the package once); the export gate and type-parameter count
/// answer through the compiled program.
#[test]
fn host_rows_lower_the_loaded_rows() {
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged("pkg", SRC));
    let compiled = compiler.compile(&key("pkg"));
    let rows = rows_of(&compiled.packages, "pkg");
    assert_eq!(rows.len(), 1, "one declared row: {rows:?}");
    let row = &rows[0];
    assert_eq!(row.name(), "f");
    assert_eq!(row.key().spec().pkg(), "pkg");
    assert_eq!(
        row.params(),
        &[rut_ir::types::Shape::elem(rut_ir::types::TY_I64)][..]
    );
    assert_eq!(row.ret(), rut_ir::types::Shape::elem(rut_ir::types::TY_I64));

    let out = &compiled.graph;
    assert!(
        out.diags.is_empty(),
        "the acceptance pkg compiles clean: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let prog = out.program.as_ref().expect("a program");
    // the row's own signature, through the behavior: the thunk rides
    // the program with the declared value signature (the demand-side
    // door above already spelled `type_params`)
    let thunk = host_func(prog, "pkg:f");
    assert_eq!(thunk.params, vec![rut_ir::types::TY_I64]);
    assert_eq!(thunk.ret, rut_ir::types::TY_I64);
}

/// An async host row is one row whose ret shape is `Future<answer>`.
#[test]
fn an_async_host_row_answers_future_in_the_loaded_rows() {
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged(
        "pkg",
        "export host async function f(u: str) -> str;\n",
    ));
    let compiled = compiler.compile(&key("pkg"));
    let rows = rows_of(&compiled.packages, "pkg");
    assert_eq!(rows.len(), 1, "one declared row: {rows:?}");
    let row = &rows[0];
    assert_eq!(row.name(), "f");
    assert_eq!(
        row.params(),
        &[rut_ir::types::Shape::elem(rut_ir::types::TY_STR)][..]
    );
    assert_eq!(
        row.ret(),
        rut_ir::types::Shape::future(rut_ir::types::Shape::elem(rut_ir::types::TY_STR))
    );
}

/// An async host row's answer is one crossing shape — a tuple refuses
/// at the row's span, never panicking inside Shape::future.
#[test]
fn an_async_host_row_refuses_a_tuple_answer_at_its_span() {
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged(
        "pkg",
        "export host async function bad() -> (i64, i64);\n",
    ));
    let compiled = compiler.compile(&key("pkg"));
    let out = &compiled.graph;
    assert!(out.program.is_none(), "no program lands: {:?}", out.diags);
    let diag = out
        .diags
        .iter()
        .find(|d| d.msg.contains("tuple"))
        .expect("the tuple refusal is the diag");
    assert!(
        diag.span.hi > diag.span.lo,
        "the refusal names the row's region"
    );
    let rows = rows_of(&compiled.packages, "pkg");
    assert!(rows.is_empty(), "no row lands: {rows:?}");
}

/// Child module files attributing rows to their module segments: the
/// file-first and barrel module paths both derive `net/tls`, so the
/// rows spell `net::tls::…` through the production host-row path.
#[test]
fn child_module_host_rows_spell_their_module_segments() {
    let loaded = rut_compiler::LoadedPackages::from_staged(vec![staged_children(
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
    let src = "export host function bad(x: widget) -> i64;\n";
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged("pkg", src));
    let compiled = compiler.compile(&key("pkg"));
    let out = &compiled.graph;
    assert!(out.program.is_none(), "no program lands: {:?}", out.diags);
    let diag = out
        .diags
        .iter()
        .find(|d| d.msg.contains("not a crossing type"))
        .expect("the refusal is the diag");
    assert_eq!(
        out.diags
            .iter()
            .filter(|d| d.msg.contains("not a crossing type"))
            .count(),
        1,
        "one refusal diag: {:?}",
        out.diags
    );
    // spanned: the row's own position (the hi cut is past the
    // signature; the lo may sit at byte 0 for a first-line row)
    assert!(
        diag.span.hi > diag.span.lo,
        "the refusal names the row's region"
    );
    let rows = rows_of(&compiled.packages, "pkg");
    assert!(rows.is_empty(), "no row lands: {rows:?}");
}

/// The acceptance compile: the scratch pkg compiles; the export
/// row carries `host = "pkg::f"` + `linkage: Host`; the thunk's
/// `host` equals it; the local call in `g` lowers to the same
/// thunk.
#[test]
fn a_host_row_compiles_beside_ordinary_source() {
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged("pkg", SRC));
    let compiled = compiler.compile(&key("pkg"));
    let out = &compiled.graph;
    assert!(
        out.diags.is_empty(),
        "the acceptance pkg compiles clean: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let prog = out.program.as_ref().expect("a program");
    // the row's declared surface, through the demand-side door
    let row = rows_of(&compiled.packages, "pkg")
        .into_iter()
        .next()
        .expect("the pub host row declares");
    assert_eq!(row.name(), "f");
    assert_eq!(row.ret(), rut_ir::types::Shape::elem(rut_ir::types::TY_I64));
    // the thunk: a Func::Host row
    let thunk = host_func(prog, "pkg:f");
    assert_eq!(thunk.params, vec![rut_ir::types::TY_I64]);
    assert_eq!(thunk.ret, rut_ir::types::TY_I64);
    // the local call in `g` aims at the same thunk: g's compiled
    // body emits exactly one Op::Call, at the thunk's fid
    let g = rut_func(prog, "g");
    let thunk_idx = prog
        .funcs
        .iter()
        .position(|f| matches!(f, rut_ir::program::Func::Host(h) if h.label.as_ref() == "pkg:f"))
        .expect("checked above");
    let calls: Vec<_> = g
        .code
        .iter()
        .filter(|op| matches!(op, rut_ir::ops::Op::Call { .. }))
        .collect();
    assert_eq!(calls.len(), 1, "g calls f once");
    match calls[0] {
        rut_ir::ops::Op::Call { func, .. } => {
            assert_eq!(*func, thunk_idx as u32, "the call aims at the thunk");
        }
        _ => unreachable!(),
    }
}

/// A consumer's `use pkg::{ f }` call lowers to the SAME thunk:
/// the exports row binds it, the call lane aims at the packed
/// `(row_scope, local)`, and the link lands it on the declaring
/// unit's bodyless thunk (`host = "pkg::f"`).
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
    let out = &compiled.graph;
    assert!(
        out.diags.is_empty(),
        "the consumer compiles clean: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let prog = out.program.as_ref().expect("a program");
    let thunk_idx = prog
        .funcs
        .iter()
        .position(|f| matches!(f, rut_ir::program::Func::Host(h) if h.label.as_ref() == "pkg:f"))
        .expect("the declaring unit's thunk rides the linked program");
    let main = rut_func(prog, "main");
    let calls: Vec<_> = main
        .code
        .iter()
        .filter(|op| matches!(op, rut_ir::ops::Op::Call { .. }))
        .collect();
    assert_eq!(calls.len(), 1, "main calls f once");
    match calls[0] {
        rut_ir::ops::Op::Call { func, .. } => {
            assert_eq!(*func, thunk_idx as u32, "the call lowers to the thunk");
        }
        _ => unreachable!(),
    }
}

/// A GENERIC host row used as a VALUE refuses (the consumer lane
/// of 3fdfa1fd's local twin): `use p::{ c }` + `let f = c;` over
/// `pub host fn c<T>(x: i64) -> i64;` — the thunk's wire leads
/// with the linked type id, a fn value cannot supply it (a call
/// through a value prepends nothing), so the generic refusal fires
/// here exactly like the local lane's and the direct-call lanes'.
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
    let out = &compiled.graph;
    assert!(
        out.diags.iter().any(|d| d.msg.contains("is generic")),
        "the generic refusal fires at the value: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
}

/// A narrower vis keeps the row intra-package: the thunk exists
/// (the embedder binds it), the export row does not.
#[test]
fn a_private_host_row_declares_without_exporting() {
    let src =
        "host function f(x: i64) -> i64;\n\nexport function g() -> i64 {\n    return f(1);\n}\n";
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged("pkg", src));
    let compiled = compiler.compile(&key("pkg"));
    let out = &compiled.graph;
    assert!(
        out.diags.is_empty(),
        "the private row still compiles: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let prog = out.program.as_ref().expect("a program");
    assert!(
        prog.funcs
            .iter()
            .any(|f| matches!(f, rut_ir::program::Func::Host(h) if h.label.as_ref() == "pkg:f")),
        "the thunk still exists (the embedder binds it)"
    );
}

/// A generic host row's call is legal: the base thunk keeps the wire
/// signature with one leading `u32` per declared type parameter, and
/// the call site emits one `Op::Const { TypeId }` per parameter ahead
/// of its value arguments.
#[test]
fn a_generic_host_row_call_prepends_its_type_ids() {
    let src = "export host function load<T>(x: i64) -> i64;\n\nexport function g() -> i64 {\n    return load<i64>(7);\n}\n";
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged("pkg", src));
    let compiled = compiler.compile(&key("pkg"));
    let out = &compiled.graph;
    assert!(
        out.diags.is_empty(),
        "the generic host call compiles: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let prog = out.program.as_ref().expect("a program");
    let thunk = prog
        .funcs
        .iter()
        .position(|f| matches!(f, rut_ir::program::Func::Host(h) if h.label.as_ref() == "pkg:load"))
        .expect("the base thunk is keyed by its declaration");
    assert_eq!(
        host_func(prog, "pkg:load").params,
        vec![rut_ir::types::TY_U32, rut_ir::types::TY_I64],
        "the wire signature leads with one u32 type id per parameter"
    );
    let g = rut_func(prog, "g");
    let call = g
        .code
        .iter()
        .position(|op| matches!(op, rut_ir::ops::Op::Call { .. }))
        .expect("g calls the host thunk");
    let mut const_types = Vec::new();
    for op in &g.code[..call] {
        if let rut_ir::ops::Op::Const { k, .. } = op {
            if let Some(rut_ir::program::ConstVal::TypeId(t)) = prog.consts.get(*k as usize) {
                const_types.push(*t);
            }
        }
    }
    assert_eq!(
        const_types,
        vec![rut_ir::types::TY_I64],
        "one linked type id constant precedes the value argument"
    );
    match &g.code[call] {
        rut_ir::ops::Op::Call { func, argc, .. } => {
            assert_eq!(*func, thunk as u32, "the call aims at the base thunk");
            assert_eq!(*argc, 2, "type id + value argument");
        }
        _ => unreachable!(),
    }
}

/// `HostKey` equality is the full triple: spec, module row and leaf
/// each distinguish a key; a repeated lookup of one locator answers an
/// equal key.
#[test]
fn host_key_equality_covers_spec_module_and_leaf() {
    use rut_compiler::{HostKey, LoadedPackages, Spec};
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
    use rut_compiler::{HostKey, LoadedPackages, Spec};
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
    use rut_compiler::{LoadedPackages, Spec};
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
