use rut_compiler::{Compiler, Manifest, Mounted, Spec};

/// The acceptance pkg: a `pub host fn` row beside an ordinary fn
/// that calls it — the one-package law's whole story in one unit.
const SRC: &str = "pub host fn f(x: i64) -> i64;\n\npub fn g() -> i64 {\n    return f(1);\n}\n";

fn key(name: &str) -> Spec {
    Spec::of(name, 0).expect("a package name")
}

fn mounted(name: &str, body: &str) -> Mounted {
    Mounted {
        spec: key(name),
        body: body.to_string(),
        mods: Default::default(),
        manifest: Manifest::lib(name, &[]),
        mounted_by: None,
        engine_builtin: false,
    }
}

/// The rows re-derive from the mounted module-file map: the crossing row's
/// relative name, signature, and async flag answer through
/// `Compiler::host_rows` (the session's door — the mount parsed the
/// package once); the export gate and type-parameter count answer
/// through the compiled program.
#[test]
fn host_rows_lower_the_mounted_rows() {
    let mut compiler = Compiler::new();
    compiler.mount(mounted("pkg", SRC));
    let rows = compiler.host_rows(&key("pkg"));
    assert_eq!(rows.len(), 1, "one declared row: {rows:?}");
    let row = &rows[0];
    assert_eq!(row.rel_name(), "f");
    assert!(!row.is_async());
    assert_eq!(
        row.params(),
        &[rut_ir::types::Shape::elem(rut_ir::types::TY_I64)][..]
    );
    assert_eq!(row.ret(), rut_ir::types::Shape::elem(rut_ir::types::TY_I64));

    let out = compiler.compile(&key("pkg"));
    assert!(
        out.diags.is_empty(),
        "the acceptance pkg compiles clean: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let prog = out.program.as_ref().expect("a program");
    let export = prog
        .exports
        .funcs
        .iter()
        .find(|f| f.host.as_deref() == Some("pkg::f"))
        .expect("`pub host fn` lays the export row");
    assert_eq!(export.type_params, 0);
    assert_eq!(export.params, vec![rut_ir::types::TY_I64]);
    assert_eq!(export.ret, rut_ir::types::TY_I64);
}

/// A non-crossing signature refuses through the public compile door
/// AT ITS SPAN: no program, no row, one diag naming the type and
/// carrying the row's position.
#[test]
fn a_non_crossing_signature_is_a_spanned_diag() {
    let src = "pub host fn bad(x: widget) -> i64;\n";
    let mut compiler = Compiler::new();
    compiler.mount(mounted("pkg", src));
    let out = compiler.compile(&key("pkg"));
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
    let rows = compiler.host_rows(&key("pkg"));
    assert!(rows.is_empty(), "no row lands: {rows:?}");
}

/// The acceptance compile: the scratch pkg compiles; the export
/// row carries `host = "pkg::f"` + `linkage: Host`; the thunk's
/// `host` equals it; the local call in `g` lowers to the same
/// thunk.
#[test]
fn a_host_row_compiles_beside_ordinary_source() {
    let mut compiler = Compiler::new();
    compiler.mount(mounted("pkg", SRC));
    let out = compiler.compile(&key("pkg"));
    assert!(
        out.diags.is_empty(),
        "the acceptance pkg compiles clean: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let prog = out.program.as_ref().expect("a program");
    // the export row
    let row = prog
        .exports
        .funcs
        .iter()
        .find(|f| f.host.is_some())
        .expect("the pub host row lays an export row");
    assert_eq!(row.host.as_deref(), Some("pkg::f"));
    assert_eq!(row.name.text.as_ref(), "f");
    assert_eq!(row.linkage, rut_ir::program::Linkage::Host);
    assert_eq!(row.params, vec![rut_ir::types::TY_I64]);
    assert_eq!(row.ret, rut_ir::types::TY_I64);
    assert!(!row.is_async);
    assert_eq!(row.type_params, 0);
    let host_key: Box<str> = row.host.clone().expect("checked");
    // the thunk: bodyless, `host` names the registration
    let thunk = prog
        .funcs
        .iter()
        .find(|f| f.host.as_deref() == Some(host_key.as_ref()))
        .expect("the bodyless thunk rides the program");
    assert!(thunk.code.is_empty(), "a host thunk is bodyless");
    assert_eq!(thunk.params, vec![rut_ir::types::TY_I64]);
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
    compiler.mount(mounted("pkg", SRC));
    let mut app = mounted(
        "app",
        "use pkg::{ f };\n\noffer fn main() -> i64 {\n    return f(1);\n}\n",
    );
    app.manifest = Manifest::lib("app", &["pkg"]);
    compiler.mount(app);
    let out = compiler.compile(&key("app"));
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

/// The async mint names no package: a host `__sleep` row declared
/// in `<p>` mints `<p>::__sleep_yield` (the bodyless thunk,
/// `host` set) + `<p>::__sleep_yield.wrap` (the sealing wrapper
/// the vtable fill binds) — derived from the CALLED row's own
/// registration name.
#[test]
fn an_async_host_call_mints_the_rows_own_yield_pair() {
    let src = "pub host fn __sleep(ms: u32) -> opaque;\n\npub fn s(ms: u32) -> opaque {\n    \
                   return __sleep(ms);\n}\n";
    let mut compiler = Compiler::new();
    compiler.mount(mounted("p", src));
    let out = compiler.compile(&key("p"));
    assert!(
        out.diags.is_empty(),
        "the sleep pkg compiles clean: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let prog = out.program.as_ref().expect("a program");
    let thunk = prog
        .funcs
        .iter()
        .find(|f| f.host.as_deref() == Some("p::__sleep_yield"))
        .expect("the minted yield thunk");
    assert!(thunk.code.is_empty(), "the thunk is bodyless");
    let wrap = prog
        .funcs
        .iter()
        .find(|f| f.name.as_ref() == "p::__sleep_yield.wrap")
        .expect("the minted sealing wrapper");
    assert!(wrap.host.is_none(), "the wrapper is compiler-owned");
    assert!(
        wrap.code
            .iter()
            .any(|op| matches!(op, rut_ir::ops::Op::Box { .. })),
        "the wrapper seals the frame"
    );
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
    compiler.mount(mounted("p", "pub host fn c<T>(x: i64) -> i64;\n"));
    let mut app = mounted(
        "app",
        "use p::{ c };\n\npub fn g() -> i64 {\n    let f = c;\n    return f(1);\n}\n",
    );
    app.manifest = Manifest::lib("app", &["p"]);
    compiler.mount(app);
    let out = compiler.compile(&key("app"));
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
    let src = "host fn f(x: i64) -> i64;\n\npub fn g() -> i64 {\n    return f(1);\n}\n";
    let mut compiler = Compiler::new();
    compiler.mount(mounted("pkg", src));
    let out = compiler.compile(&key("pkg"));
    assert!(
        out.diags.is_empty(),
        "the private row still compiles: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let prog = out.program.as_ref().expect("a program");
    assert!(
        prog.exports.funcs.iter().all(|f| f.host.is_none()),
        "no host export row: {:?}",
        prog.exports
            .funcs
            .iter()
            .map(|f| f.name.text.to_string())
            .collect::<Vec<_>>()
    );
    assert!(
        prog.funcs
            .iter()
            .any(|f| f.host.as_deref() == Some("pkg::f")),
        "the thunk still exists (the embedder binds it)"
    );
}
