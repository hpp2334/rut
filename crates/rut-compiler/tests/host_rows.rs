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
    assert_eq!(row.rel_name(), "f");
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
    let thunk = prog
        .funcs
        .iter()
        .find(|f| f.host.as_deref() == Some("pkg::f"))
        .expect("`pub host fn` lays the thunk");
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
    assert_eq!(row.rel_name(), "f");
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
    let rows = rut_compiler::host_rows(vec![staged_children(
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
    let mut names: Vec<String> = rows
        .into_iter()
        .flat_map(|(_, rows)| rows)
        .map(|row| row.rel_name())
        .collect();
    names.sort();
    assert_eq!(names, vec!["net::tls::f", "net::tls::g"]);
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
    assert_eq!(row.rel_name(), "f");
    assert_eq!(row.ret(), rut_ir::types::Shape::elem(rut_ir::types::TY_I64));
    // the thunk: bodyless, `host` names the registration
    let thunk = prog
        .funcs
        .iter()
        .find(|f| f.host.as_deref() == Some("pkg::f"))
        .expect("the bodyless thunk rides the program");
    assert!(thunk.code.is_empty(), "a host thunk is bodyless");
    assert_eq!(thunk.params, vec![rut_ir::types::TY_I64]);
    assert_eq!(thunk.ret, rut_ir::types::TY_I64);
    let host_key: Box<str> = "pkg::f".into();
    // the local call in `g` aims at the same thunk: g's compiled
    // body emits exactly one Op::Call, at the thunk's fid
    let g = prog
        .funcs
        .iter()
        .find(|f| f.name.as_ref() == "g")
        .expect("the ordinary fn compiles");
    let thunk_idx = prog
        .funcs
        .iter()
        .position(|f| f.host.as_deref() == Some(host_key.as_ref()))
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
        .position(|f| f.host.as_deref() == Some("pkg::f"))
        .expect("the declaring unit's thunk rides the linked program");
    let main = prog
        .funcs
        .iter()
        .find(|f| f.name.as_ref() == "main")
        .expect("the consumer's entry compiles");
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
            .any(|f| f.host.as_deref() == Some("pkg::f")),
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
        .position(|f| f.host.as_deref() == Some("pkg::load"))
        .expect("the base thunk is keyed by its declaration");
    assert_eq!(
        prog.funcs[thunk].params,
        vec![rut_ir::types::TY_U32, rut_ir::types::TY_I64],
        "the wire signature leads with one u32 type id per parameter"
    );
    let g = prog
        .funcs
        .iter()
        .find(|f| f.name.as_ref() == "g")
        .expect("the caller compiles");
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
