//! Host-row lowering — the ONE row-lowering every lane shares. A
//! `host fn` / `host async fn` row is an ordinary decl of any
//! package's module tree: a bodiless signature whose body the
//! embedding Rust binds under the package-name scope, path-qualified
//! (`pkg::path::name`). The rows are NOT lowered at load time — the
//! pkg's own compile collects them (`collect`) beside its ordinary
//! source, and the demand side (the embedder's expected-fns table)
//! re-derives them from the same source through
//! [`Compiler::host_rows`](crate::Compiler::host_rows). The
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
use rut_ir::types::{TypeId, TY_NIL, TY_OPAQUE, TY_OPT_BYTES, TY_OPT_OPAQUE, TY_OPT_STR, TY_U32};
use rut_ir::Interner;

use crate::module_tree::ModuleTree;
use crate::session::{HostRow, Mounted};

/// A crossing-set type annotation's resolved id → its boot `TypeId`:
/// the primitives, `str`/`bytes`, and `opaque`. Everything else a host
/// signature may spell is a row error.
fn crossing_ty_id(id: rut_ir::sym::IdentId) -> Option<TypeId> {
    if id == rut_ir::sym::OPAQUE {
        Some(TY_OPAQUE)
    } else {
        rut_ir::sym::primitive_ty(id)
    }
}

fn annotation_crossing(ast: &Ast, t: TyRef) -> Option<TypeId> {
    match t {
        TyRef::Path(h) => {
            let segs = &h.get(ast).segs;
            if segs.len() == 1 && segs[0].generics.is_empty() {
                crossing_ty_id(segs[0].name.ident)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn annotation_crossing_ret(ast: &Ast, t: TyRef) -> Option<TypeId> {
    match t {
        TyRef::Opt(h) => match h.get(ast).inner {
            TyRef::Path(ph) => {
                let segs = &ph.get(ast).segs;
                if segs.len() == 1 && segs[0].generics.is_empty() {
                    let id = segs[0].name.ident;
                    if id == rut_ir::sym::STR {
                        Some(TY_OPT_STR)
                    } else if id == rut_ir::sym::BYTES {
                        Some(TY_OPT_BYTES)
                    } else if id == rut_ir::sym::OPAQUE {
                        Some(TY_OPT_OPAQUE)
                    } else {
                        None
                    }
                } else {
                    None
                }
            }
            _ => None,
        },
        _ => annotation_crossing(ast, t),
    }
}

/// the span×src join over the unit's text — a host row's name is its
/// span's slice (the source door), never an interner read-back
fn span_text(text: &str, sp: Span) -> &str {
    &text[sp.lo as usize..sp.hi as usize]
}

/// Render a host signature's type node as text for diagnostics — a
/// host signature is bare names over the crossing set; a nested shape
/// reports as such. `?T` renders as `?` + its inner's text (the answer
/// optionals are the one legal nesting).
fn ty_text(text: &str, ast: &Ast, t: TyRef) -> String {
    match t {
        TyRef::Path(h) => {
            let segs = &h.get(ast).segs;
            if segs.len() == 1 && segs[0].generics.is_empty() {
                span_text(text, segs[0].name.span).to_string()
            } else {
                segs.iter()
                    .map(|s| span_text(text, s.name.span))
                    .collect::<Vec<_>>()
                    .join("::")
            }
        }
        TyRef::Opt(h) => format!("?{}", ty_text(text, ast, h.get(ast).inner)),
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
    text: &str,
    ast: &Ast,
    path: &str,
    fh: Handle<rut_ast::FnNode>,
) -> Result<HostRow, (Span, String)> {
    let sf = fh.get(ast);
    let sp = fh.span(ast);
    let fname = span_text(text, sf.name.span).to_string();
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
        let tyname = ty_text(text, ast, th);
        let Some(t) = annotation_crossing(ast, th) else {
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
            let tyname = ty_text(text, ast, r);
            annotation_crossing_ret(ast, r).ok_or_else(|| {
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
/// [`ModuleTree::file_of`]'s answer for the item span (`""` at the
/// root), the same attribution the whole compile's diagnostics carry.
/// Answers the rows beside their spanned diagnostics (a non-crossing
/// signature is the row's own refusal, never a guess-around).
pub(crate) fn collect(ast: &Ast, text: &str, mods: &ModuleTree) -> (Vec<HostRow>, Vec<Diag>) {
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
        match row_of(text, ast, &path, *fh) {
            Ok(row) => rows.push(row),
            Err((sp, msg)) => diags.push(Diag::new(sp, msg)),
        }
    }
    (rows, diags)
}

/// The demand side's helper: the host rows of a MOUNTED pkg — the
/// root module's source and the mounted children, parsed and lowered
/// through `row_of` (the one row-lowering); [`crate::Compiler::host_rows`]
/// is the public door. The expected-fns table spells its registrations
/// through it; a file that fails to parse contributes no rows (the
/// compile's diagnostics are the loud half), and a non-crossing row is
/// skipped for the same reason.
pub(crate) fn rows_of_pkg(pkg: &Mounted) -> Vec<HostRow> {
    // the demand side's ids never compare with a unit's (the rows
    // carry text names; the signatures resolve to the well-known
    // primitive rows), so one local table rides the whole pkg walk
    let mut names = Interner::new();
    let mut rows = Vec::new();
    rows_of_file(&pkg.body, "", &mut rows, &mut names);
    for (path, m) in &pkg.mods {
        rows_of_file(&m.text, path, &mut rows, &mut names);
    }
    rows
}

/// One file's rows, appended to `rows` — the `row_of` walk over one
/// parsed module root. The parse interns into `names` (the caller's
/// table — the session's when the compile lane calls).
fn rows_of_file(src: &str, path: &str, rows: &mut Vec<HostRow>, names: &mut Interner) {
    let p = parse_with_recover(src.to_string(), names);
    if !p.ast().is_clean() {
        return; // a broken file's rows are the compile's diagnostics
    }
    let ast = p.ast();
    let text = p.text(p.span());
    for it in ast.root().items(ast) {
        let ItemRef::Fn(fh) = it else {
            continue;
        };
        if !matches!(fh.get(ast).linkage(), Linkage::Host) {
            continue;
        }
        if let Ok(row) = row_of(text, ast, path, *fh) {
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
