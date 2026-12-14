//! Host-row lowering — the ONE row-lowering every lane shares. A
//! `host fn` / `host async fn` row is an ordinary decl of any
//! package's module tree: a bodiless signature whose body the
//! embedding Rust binds under the package-name scope, path-qualified
//! (`pkg::path::name`). The rows are NOT lowered at load time — the
//! pkg's own compile collects them (`collect`) beside its ordinary
//! source, and the demand side (the embedder's expected-fns table)
//! re-derives them from the same source through [`rows_of_pkg`]. The
//! compiler-limitation rule holds at the row: every signature must be
//! concrete over the crossing set, or the row refuses at its own span.
//!
//! An async row lowers like any other row (its `is_async` flag rides
//! the row); the compiler weaves its call sites into the host future
//! and the embedder registers the row family with
//! `rut_vm::register_async!`.

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::parser::parse_with_recover;
use rut_ast::{Ast, Handle, ItemRef, Linkage, ParamRef, TyRef, Vis};
use rut_ir::types::{
    TypeId, TY_BOOL, TY_BYTES, TY_F32, TY_F64, TY_I16, TY_I32, TY_I64, TY_I8, TY_NIL, TY_OPAQUE,
    TY_OPT_BYTES, TY_OPT_OPAQUE, TY_OPT_STR, TY_STR, TY_U16, TY_U32, TY_U64, TY_U8,
};

use crate::check::ModInputs;
use crate::session::{HostRow, Mounted};

/// A crossing-set type name → its boot `TypeId`: the
/// primitives, `str`/`bytes`, and `opaque`. Everything else a host
/// signature may spell is a row error.
fn crossing_ty(name: &str) -> Option<TypeId> {
    Some(match name {
        "nil" => TY_NIL,
        "bool" => TY_BOOL,
        "str" => TY_STR,
        "bytes" => TY_BYTES,
        "f32" => TY_F32,
        "f64" => TY_F64,
        "i8" => TY_I8,
        "i16" => TY_I16,
        "i32" => TY_I32,
        "i64" => TY_I64,
        "u8" => TY_U8,
        "u16" => TY_U16,
        "u32" => TY_U32,
        "u64" => TY_U64,
        "opaque" => TY_OPAQUE,
        _ => return None,
    })
}

/// The ANSWER-position crossing table (the legal-host-returns phase):
/// the plain crossing set plus the three answer optionals — `?str`,
/// `?bytes`, `?opaque` cross back nil-flattened (the
/// optionals law), each mapped to its fixed boot `Opt` row so the
/// registry's `Option<T>` SIG verifies against the same CONST (the
/// RFC 0025 join compares ids by identity). Params stay on the plain table:
/// the host side has no `Option` param impls yet, and admitting the
/// spelling there would strand the row at registration.
fn crossing_ret_ty(name: &str) -> Option<TypeId> {
    Some(match name {
        "?str" => TY_OPT_STR,
        "?bytes" => TY_OPT_BYTES,
        "?opaque" => TY_OPT_OPAQUE,
        _ => return crossing_ty(name),
    })
}

/// Render a host signature's type node as text for diagnostics — a
/// host signature is bare names over the crossing set; a nested shape
/// reports as such. `?T` renders as `?` + its inner's text (the answer
/// optionals are the one legal nesting).
fn ty_text(ast: &Ast, t: TyRef) -> String {
    match t {
        TyRef::Path(h) => {
            let segs = &h.get(ast).segs;
            if segs.len() == 1 && segs[0].generics.is_empty() {
                ast.name(segs[0].name.ident).to_string()
            } else {
                segs.iter()
                    .map(|s| ast.name(s.name.ident))
                    .collect::<Vec<_>>()
                    .join("::")
            }
        }
        TyRef::Opt(h) => format!("?{}", ty_text(ast, h.get(ast).inner)),
        _ => "<a nested type>".to_string(),
    }
}

/// One module's `host fn` rows, off the module's OWN items — the
/// row-lowering every lane shares. `path` is the mod path the row
/// lives under (`""` = the root surface — `Ctx::mod_of`'s answer for
/// the item span). A non-crossing signature is the spanned
/// `(span, message)` refusal; the row is the compile's diagnostic,
/// never a silent guess.
pub(crate) fn row_of(
    ast: &Ast,
    path: &str,
    fh: Handle<rut_ast::FnNode>,
) -> Result<HostRow, (Span, String)> {
    let sf = fh.get(ast);
    let sp = fh.span(ast);
    let fname = ast.name(sf.name.ident).to_string();
    let mut ptys_value = Vec::new();
    for &p in &sf.params {
        let ParamRef::Param(pd) = p else {
            return Err((
                sp,
                format!("host fn `{fname}`: a `self` receiver cannot cross the host boundary"),
            ));
        };
        let Some(th) = pd.get(ast).ty else {
            return Err((
                sp,
                format!(
                    "host fn `{fname}`: a host signature is concrete — every parameter is typed"
                ),
            ));
        };
        let tyname = ty_text(ast, th);
        let Some(t) = crossing_ty(&tyname) else {
            return Err((
                sp,
                format!(
                    "host fn `{fname}`: `{tyname}` is not a crossing type — host signatures are \
                     concrete over primitives, `str`, `bytes`, and `opaque`"
                ),
            ));
        };
        ptys_value.push(t);
    }
    let rty = match sf.ret {
        Some(r) => {
            let tyname = ty_text(ast, r);
            crossing_ret_ty(&tyname).ok_or_else(|| {
                (
                    sp,
                    format!(
                        "host fn `{fname}`: return `{tyname}` is not a crossing type — returns \
                         cross over primitives, `str`, `bytes`, `opaque`, and the answer \
                         optionals `?str`/`?bytes`/`?opaque`"
                    ),
                )
            })?
        }
        None => TY_NIL,
    };
    // the type parameters are the compiler's own lane: each one
    // crosses as its linked type id, PREPENDED to the argv — the
    // wire row leads with one `u32` per parameter (the value
    // signature stays concrete; the engine binding's Rust shape is
    // unchanged). A type parameter named in the value signature is
    // the ordinary non-crossing refusal above.
    let type_params = sf.generics.len();
    let mut ptys = vec![TY_U32; type_params];
    ptys.extend(ptys_value);
    Ok(HostRow {
        path: path.to_string(),
        name: fname,
        params: ptys,
        ret: rty,
        is_async: sf.is_async(),
        type_params,
        is_pub: sf.vis() == Vis::Pub,
    })
}

/// One unit's host rows: every `Linkage::Host` `FnNode` of the root
/// plus the concatenated children — the row's `path` is
/// [`ModInputs::file_of`]'s answer for the item span (`""` at the
/// root), the same attribution the whole compile's diagnostics carry.
/// Answers the rows beside their spanned diagnostics (a non-crossing
/// signature is the row's own refusal, never a guess-around).
pub(crate) fn collect(ast: &Ast, mods: &ModInputs) -> (Vec<HostRow>, Vec<Diag>) {
    let mut rows = Vec::new();
    let mut diags = Vec::new();
    for it in ast.root().items(ast) {
        let ItemRef::Fn(fh) = it else {
            continue;
        };
        // the crossing `host fn` row IS an FnNode — the linkage
        // (modifier chain) keys the arm, never a node split
        if !matches!(fh.get(ast).linkage(), Linkage::Host) {
            continue;
        }
        let path = mods.file_of(it.span(ast).lo).to_string();
        match row_of(ast, &path, *fh) {
            Ok(row) => rows.push(row),
            Err((sp, msg)) => diags.push(Diag::new(sp, msg)),
        }
    }
    (rows, diags)
}

/// The demand side's door: the host rows of a MOUNTED pkg, re-derived
/// from the same home the compile reads — the root module's source and
/// the mounted children, parsed and lowered through `row_of` (the
/// one row-lowering). The expected-fns table spells its registrations
/// through this; a file that fails to parse contributes no rows (the
/// compile's diagnostics are the loud half), and a non-crossing row is
/// skipped for the same reason.
pub fn rows_of_pkg(pkg: &Mounted) -> Vec<HostRow> {
    let mut rows = Vec::new();
    rows_of_file(&pkg.body, "", &mut rows);
    for (path, m) in &pkg.mods {
        rows_of_file(&m.text, path, &mut rows);
    }
    rows
}

/// One file's rows, appended to `rows` — the `row_of` walk over one
/// parsed module root.
fn rows_of_file(src: &str, path: &str, rows: &mut Vec<HostRow>) {
    let p = parse_with_recover(src.to_string());
    if !p.ast().is_clean() {
        return; // a broken file's rows are the compile's diagnostics
    }
    let ast = p.ast();
    for it in ast.root().items(ast) {
        let ItemRef::Fn(fh) = it else {
            continue;
        };
        if !matches!(fh.get(ast).linkage(), Linkage::Host) {
            continue;
        }
        if let Ok(row) = row_of(ast, path, *fh) {
            rows.push(row);
        }
    }
}

/// One const row as the fold reads it: the f64 bits of a float
/// literal (or its negation) — `None` when the shape is not one. The
/// LIB module-const lane's read side (`compile/program.rs`'s surface
/// fold): a float literal — or its negation, `inf`/`-inf` included —
/// is the one shape that rides; anything else computes something and
/// stays off the wire.
pub(crate) fn const_lit_bits(ast: &Ast, e: rut_ast::ExprRef) -> Option<u64> {
    use rut_ast::{Lit, UnOp};
    match e {
        rut_ast::ExprRef::Lit(h) => match &h.get(ast).lit {
            Lit::Float(bits, None)
            | Lit::Float(bits, Some(rut_ast::lexer::token::FloatSuffix::F64)) => Some(*bits),
            _ => None,
        },
        rut_ast::ExprRef::Unary(h) => {
            let n = h.get(ast);
            if n.op == UnOp::Neg {
                // the negation is exact at the bit level (the sign
                // flip), `-inf` and `-0.0` included
                const_lit_bits(ast, n.expr).map(|b| (-f64::from_bits(b)).to_bits())
            } else {
                None
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Session;

    /// The acceptance pkg: a `pub host fn` row beside an ordinary fn
    /// that calls it — the one-package law's whole story in one unit.
    const SRC: &str = "pub host fn f(x: i64) -> i64;\n\npub fn g() -> i64 {\n    return f(1);\n}\n";

    fn mounted(spec: &str, body: &str) -> crate::session::Mounted {
        crate::session::Mounted {
            spec: spec.to_string(),
            body: body.to_string(),
            manifest: crate::manifest::Manifest::lib(spec, &[]),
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
        let (rows, diags) = collect(doc.ast(), &ModInputs::flat());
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
        let out = crate::graph::compile_graph(&session, "pkg");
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
        app.manifest = crate::manifest::Manifest::lib("app", &["pkg"]);
        session.mount(app).expect("a legal mount");
        let out = crate::graph::compile_graph(&session, "app");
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
        let out = crate::graph::compile_graph(&session, "p");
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
        app.manifest = crate::manifest::Manifest::lib("app", &["p"]);
        session.mount(app).expect("a legal mount");
        let out = crate::graph::compile_graph(&session, "app");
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
        let out = crate::graph::compile_graph(&session, "pkg");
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
}
