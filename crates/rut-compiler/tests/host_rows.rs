//! The host-row lowering's laws: the demand side re-derives the
//! mounted rows (`rows_of_pkg`), a non-crossing signature refuses at
//! its own span (`host_collect`'s diag half), the acceptance row
//! compiles beside ordinary source, a consumer's `use` call lowers to
//! the same thunk, the async mint rides the row's own registration
//! name, a generic row refuses at a value, and a narrower vis keeps
//! the row intra-package.

use rut_ast::parser::parse_with_recover;
use rut_compiler::check::ModInputs;
use rut_compiler::graph::compile_graph;
use rut_compiler::host::rows_of_pkg;
use rut_compiler::manifest::Manifest;
use rut_compiler::session::{Mounted, Session};
use rut_compiler::testing;

/// The acceptance pkg: a `pub host fn` row beside an ordinary fn
/// that calls it — the one-package law's whole story in one unit.
const SRC: &str = "pub host fn f(x: i64) -> i64;\n\npub fn g() -> i64 {\n    return f(1);\n}\n";

fn mounted(spec: &str, body: &str) -> Mounted {
    Mounted {
        spec: spec.to_string(),
        body: body.to_string(),
        manifest: Manifest::lib(spec, &[]),
        ..Default::default()
    }
}

/// The rows re-derive from the mounted body: the crossing row's
/// name, signature, and pub flag answer through `rows_of_pkg`.
#[test]
fn rows_of_pkg_lowers_the_mounted_rows() {
    let pkg = mounted("pkg", SRC);
    let rows = rows_of_pkg(&pkg);
    assert_eq!(rows.len(), 1, "one declared row: {rows:?}");
    let row = &rows[0];
    assert_eq!(row.name, "f");
    assert_eq!(row.path, "");
    assert!(row.is_pub, "`pub host fn` spells the export gate");
    assert!(!row.is_async);
    assert_eq!(row.type_params, 0);
    assert_eq!(row.params, vec![rut_ir::types::TY_I64]);
    assert_eq!(row.ret, rut_ir::types::TY_I64);
    assert_eq!(row.full_name("pkg"), "pkg::f");
}

/// A non-crossing signature refuses AT ITS SPAN: the collect's
/// diag names the type and carries the row's position.
#[test]
fn a_non_crossing_signature_is_a_spanned_diag() {
    let src = "pub host fn bad(x: widget) -> i64;\n";
    let doc = parse_with_recover(src.to_string());
    assert!(doc.ast().is_clean());
    let (rows, diags) = testing::host_collect(doc.ast(), &ModInputs::flat());
    assert!(rows.is_empty(), "no row lands: {rows:?}");
    assert_eq!(diags.len(), 1, "the refusal is the diag: {diags:?}");
    assert!(diags[0].msg.contains("`widget` is not a crossing type"));
    // spanned: the row's own position (the hi cut is past the
    // signature; the lo may sit at byte 0 for a first-line row)
    assert!(
        diags[0].span.hi > diags[0].span.lo,
        "the refusal names the row's region"
    );
}

/// The acceptance compile: the scratch pkg compiles; the export
/// row carries `host = "pkg::f"` + `linkage: Host`; the thunk's
/// `host_id` equals it; the local call in `g` lowers to the same
/// thunk.
#[test]
fn a_host_row_compiles_beside_ordinary_source() {
    let mut session = Session::new();
    session.mount(mounted("pkg", SRC)).expect("a legal mount");
    let out = compile_graph(&session, "pkg");
    assert!(
        out.diags.is_empty(),
        "the acceptance pkg compiles clean: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let prog = out.program.as_ref().expect("a program");
    // the export row
    let names = |i: rut_ir::IdentId| prog.interner.name(i).to_string();
    let row = prog
        .exports
        .funcs
        .iter()
        .find(|f| f.host.is_some())
        .expect("the pub host row lays an export row");
    assert_eq!(names(row.host.expect("checked")), "pkg::f");
    assert_eq!(names(row.name), "f");
    assert_eq!(row.linkage, rut_ir::program::Linkage::Host);
    assert_eq!(row.params, vec![rut_ir::types::TY_I64]);
    assert_eq!(row.ret, rut_ir::types::TY_I64);
    assert!(!row.is_async);
    assert_eq!(row.type_params, 0);
    // the thunk: bodyless, `host_id` names the registration
    let thunk = prog
        .funcs
        .iter()
        .find(|f| f.host_id == Some(row.host.expect("checked")))
        .expect("the bodyless thunk rides the program");
    assert!(thunk.code.is_empty(), "a host thunk is bodyless");
    assert_eq!(thunk.params, vec![rut_ir::types::TY_I64]);
    // the local call in `g` aims at the same thunk: g's compiled
    // body emits exactly one Op::Call, at the thunk's fid
    let g = prog
        .funcs
        .iter()
        .find(|f| names(f.name) == "g")
        .expect("the ordinary fn compiles");
    let thunk_idx = prog
        .funcs
        .iter()
        .position(|f| f.host_id == Some(row.host.expect("checked")))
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
/// unit's bodyless thunk (`host_id = "pkg::f"`).
#[test]
fn a_consumers_use_call_lowers_to_the_thunk() {
    let mut session = Session::new();
    session.mount(mounted("pkg", SRC)).expect("a legal mount");
    let mut app = mounted(
        "app",
        "use pkg::{ f };\n\noffer fn main() -> i64 {\n    return f(1);\n}\n",
    );
    app.manifest = Manifest::lib("app", &["pkg"]);
    session.mount(app).expect("a legal mount");
    let out = compile_graph(&session, "app");
    assert!(
        out.diags.is_empty(),
        "the consumer compiles clean: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let prog = out.program.as_ref().expect("a program");
    let names = |i: rut_ir::IdentId| prog.interner.name(i).to_string();
    let thunk_idx = prog
        .funcs
        .iter()
        .position(|f| f.host_id.is_some_and(|h| names(h) == "pkg::f"))
        .expect("the declaring unit's thunk rides the linked program");
    let main = prog
        .funcs
        .iter()
        .find(|f| names(f.name) == "main")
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
/// `host_id` set) + `<p>::__sleep_yield.wrap` (the sealing wrapper
/// the vtable fill binds) — derived from the CALLED row's own
/// registration name.
#[test]
fn an_async_host_call_mints_the_rows_own_yield_pair() {
    let src = "pub host fn __sleep(ms: u32) -> opaque;\n\npub fn s(ms: u32) -> opaque {\n    \
               return __sleep(ms);\n}\n";
    let mut session = Session::new();
    session.mount(mounted("p", src)).expect("a legal mount");
    let out = compile_graph(&session, "p");
    assert!(
        out.diags.is_empty(),
        "the sleep pkg compiles clean: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let prog = out.program.as_ref().expect("a program");
    let names = |i: rut_ir::IdentId| prog.interner.name(i).to_string();
    let thunk = prog
        .funcs
        .iter()
        .find(|f| f.host_id.is_some_and(|h| names(h) == "p::__sleep_yield"))
        .expect("the minted yield thunk");
    assert!(thunk.code.is_empty(), "the thunk is bodyless");
    let wrap = prog
        .funcs
        .iter()
        .find(|f| names(f.name) == "p::__sleep_yield.wrap")
        .expect("the minted sealing wrapper");
    assert!(wrap.host_id.is_none(), "the wrapper is compiler-owned");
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
    let mut session = Session::new();
    session
        .mount(mounted("p", "pub host fn c<T>(x: i64) -> i64;\n"))
        .expect("a legal mount");
    let mut app = mounted(
        "app",
        "use p::{ c };\n\npub fn g() -> i64 {\n    let f = c;\n    return f(1);\n}\n",
    );
    app.manifest = Manifest::lib("app", &["p"]);
    session.mount(app).expect("a legal mount");
    let out = compile_graph(&session, "app");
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
    let mut session = Session::new();
    session.mount(mounted("pkg", src)).expect("a legal mount");
    let out = compile_graph(&session, "pkg");
    assert!(
        out.diags.is_empty(),
        "the private row still compiles: {:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let prog = out.program.as_ref().expect("a program");
    let names = |i: rut_ir::IdentId| prog.interner.name(i).to_string();
    assert!(
        prog.exports.funcs.iter().all(|f| f.host.is_none()),
        "no host export row: {:?}",
        prog.exports
            .funcs
            .iter()
            .map(|f| names(f.name))
            .collect::<Vec<_>>()
    );
    assert!(
        prog.funcs
            .iter()
            .any(|f| f.host_id.is_some_and(|h| names(h) == "pkg::f")),
        "the thunk still exists (the embedder binds it)"
    );
}
