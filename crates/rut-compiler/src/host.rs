//! Host-row lowering — the ONE row-lowering every lane shares. A
//! `host fn` / `host async fn` row is an ordinary decl of any
//! package's module tree: a bodiless signature whose body the
//! embedding Rust binds under the package-name scope, path-qualified
//! (`pkg::path::name`). The rows are NOT lowered at load time — the
//! pkg's own compile collects them (`collect`) beside its ordinary
//! source, and the demand side (the embedder's expected-fns table)
//! re-reads them off the same module-file map through
//! [`Compiler::host_rows`](crate::Compiler::host_rows) — the mount paid
//! the parse once (the mounted-doc law). The
//! compiler-limitation rule holds at the row: every signature must be
//! concrete over the crossing set, or the row refuses at its own span.
//!
//! An async row lowers like any other row (its `is_async` flag rides
//! the row); the compiler weaves its call sites into the host future
//! and the embedder registers the row family with
//! `rut_vm::register_async!`.

use crate::filed::InFile;
use crate::session::files::{ModuleFileSpan, ModuleFiles};
use rut_ast::lexer::diag::Diag;
use rut_ast::{Ast, Handle, ItemRef, Linkage, ParamRef, TyRef, Vis};
use rut_ir::types::{TypeId, TY_NIL, TY_OPAQUE, TY_OPT_BYTES, TY_OPT_OPAQUE, TY_OPT_STR, TY_U32};

use crate::module_tree::{ModId, ModuleTree};
use crate::session::HostRow;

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

/// Render a host signature's type node as text for diagnostics — a
/// host signature is bare names over the crossing set; a nested shape
/// reports as such. `?T` renders as `?` + its inner's text (the answer
/// optionals are the one legal nesting). Every name is a node of `ast`
/// — the file `file` names — and spells through its own span.
fn ty_text(
    files: &ModuleFiles,
    file: crate::session::files::ModuleFileId,
    ast: &Ast,
    t: TyRef,
) -> String {
    let spell = |n: rut_ast::Name| files.text(InFile::new(file, n.span)).to_string();
    match t {
        TyRef::Path(h) => {
            let segs = &h.get(ast).segs;
            if segs.len() == 1 && segs[0].generics.is_empty() {
                spell(segs[0].name)
            } else {
                segs.iter()
                    .map(|s| spell(s.name))
                    .collect::<Vec<_>>()
                    .join("::")
            }
        }
        TyRef::Opt(h) => format!("?{}", ty_text(files, file, ast, h.get(ast).inner)),
        _ => "<a nested type>".to_string(),
    }
}

/// One module's `host fn` rows, off the module's OWN items — the
/// row-lowering every lane shares. `module` is the mod segment chain the
/// row lives under (empty = the root surface — `ModuleTree::segments`'s
/// answer for the item's node). The fn node is a node of `ast` — the
/// file `file` names; its name and positions spell filed under that
/// file. A non-crossing signature is the spanned
/// `(span, message)` refusal; the row is the compile's diagnostic,
/// never a silent guess.
pub(crate) fn row_of(
    files: &ModuleFiles,
    file: crate::session::files::ModuleFileId,
    ast: &Ast,
    module: &[&str],
    fh: Handle<rut_ast::FnNode>,
) -> Result<HostRow, (ModuleFileSpan, String)> {
    let sf = fh.get(ast);
    let sp = InFile::new(file, fh.span(ast));
    // a host row's name is its span's slice (the source door — the
    // span×src join over the file it was written in), never an
    // interner read-back
    let fname = files.text(InFile::new(file, sf.name.span)).to_string();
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
        let tyname = ty_text(files, file, ast, th);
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
            let tyname = ty_text(files, file, ast, r);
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
        module: module.iter().map(|s| Box::from(*s)).collect(),
        name: fname,
        params: ptys,
        ret: rty,
        is_async: sf.is_async(),
        type_params,
        is_pub: sf.vis() == Vis::Pub,
    })
}

/// One package's host rows: every `Linkage::Host` `FnNode` among the
/// package's files' root items, walked one file at a time — the row's
/// `module` is the item's module node's segments (`ModuleTree::segments`;
/// empty at the root), the same attribution the whole compile's
/// diagnostics carry. Answers the rows beside their nodes and spanned
/// diagnostics (a non-crossing signature is the row's own refusal,
/// never a guess-around). The compile lane's read.
pub(crate) fn collect(
    files: &ModuleFiles,
    layout: &ModuleTree,
) -> (Vec<(HostRow, ModId)>, Vec<Diag>) {
    let mut rows = Vec::new();
    let mut diags = Vec::new();
    for (i, _) in files.keys().enumerate() {
        let file = crate::session::files::ModuleFileId(i as u32);
        let ast = files.ast(file);
        for it in ast.root().items(ast) {
            let ItemRef::Fn(fh) = it else {
                continue;
            };
            // the crossing `host fn` row IS an FnNode — the linkage
            // (modifier chain) keys the arm, never a node split
            if !matches!(fh.get(ast).linkage(), Linkage::Host) {
                continue;
            }
            let module = layout
                .at_file(file)
                .expect("every module file of the package is a mounted row of its tree");
            let segments = layout.segments(module);
            match row_of(files, file, ast, &segments, *fh) {
                Ok(row) => rows.push((row, module)),
                Err((sp, msg)) => diags.push(files.diag(sp, msg)),
            }
        }
    }
    (rows, diags)
}

/// The demand side's read: the host rows of a MOUNTED pkg, off its
/// module-file map and through the one row-lowering (`row_of`) —
/// [`crate::Compiler::host_rows`]'s body. A file that did not parse
/// contributes no rows (the compile's diagnostics are the loud half),
/// and a non-crossing row is skipped for the same reason.
pub(crate) fn rows_of(files: &ModuleFiles, layout: &ModuleTree) -> Vec<HostRow> {
    let broken: std::collections::HashSet<&str> = files.broken_files().collect();
    collect(files, layout)
        .0
        .into_iter()
        .filter_map(|(row, module)| {
            let key = layout.key(module);
            (!broken.contains(key.as_str())).then_some(row)
        })
        .collect()
}

/// One const row as the fold reads it: the f64 bits of a float
/// literal (or its negation) — `None` when the shape is not one. The
/// LIB module-const lane's read side (`compile/exports.rs`'s surface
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
