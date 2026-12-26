//! Host-row lowering — the ONE row-lowering every lane shares. A
//! `host function` / `host async function` row is an ordinary decl of any
//! package's module tree: a bodiless signature whose body the
//! embedding Rust binds under the package-name scope, path-qualified
//! (`pkg::path::name`). The rows are NOT lowered at load time — the
//! pkg's own compile collects them (`collect`) beside its ordinary
//! source, and the demand side (the embedder's expected-fns table)
//! re-reads them off the same module-file map through
//! [`Compiler::host_rows`](crate::Compiler::host_rows) — the load paid
//! the parse once (the parsed-once law). The
//! compiler-limitation rule holds at the row: every signature must be
//! concrete over the crossing set, or the row refuses at its own span.
//!
//! An async row lowers like any other row (its `is_async` flag rides
//! the row); the compiler lowers its call sites to `Op::Call __start`
//! plus `Op::HostFuture`, and the embedder registers the row family
//! with `rut_vm::register_async!`.

use crate::filed::InFile;
use crate::pkg::build::Build;

use crate::pkg::state::{FnKey, Inst, TcResult, Types};
use crate::session::files::{ModuleFileSpan, PkgFiles};
use rut_ast::lexer::diag::Diag;
use rut_ast::{Ast, Handle, ItemRef, Linkage, ParamRef, TyRef, Vis};
use rut_ir::types::{Shape, TypeId, TY_NIL, TY_OPAQUE, TY_U32};
use rut_ir::IdentId;

use crate::module_tree::{ModuleId, ModuleTree};
use crate::session::HostRow;

/// A crossing-set type annotation's resolved id → its boot `TypeId`:
/// the primitives, `str`/`bytes`, and `opaque`. A qualified/generic
/// name is `None` — everything else a host signature may spell as a
/// leaf is a row error.
fn crossing_ty_id(id: rut_ir::sym::IdentId) -> Option<TypeId> {
    if id == rut_ir::sym::OPAQUE {
        Some(TY_OPAQUE)
    } else {
        rut_ir::sym::primitive_ty(id)
    }
}

/// The spelled type's node count — a path is 1, `?inner` 1 + inner, a
/// tuple 1 + the sum of its elements (L5b's budget, counted before any
/// [`Shape`] constructor runs). A leaf the crossing rule refuses
/// counts as its one node; the flat refusal fires first either way.
fn shape_nodes(ast: &Ast, t: TyRef) -> usize {
    match t {
        TyRef::Opt(h) => 1 + shape_nodes(ast, h.get(ast).inner),
        TyRef::Tuple(h) => {
            1 + h
                .get(ast)
                .elems
                .iter()
                .map(|&e| shape_nodes(ast, e))
                .sum::<usize>()
        }
        _ => 1,
    }
}

/// A host signature's type node → its [`Shape`] (the shaped host
/// contract, L5): a bare crossing path is `Shape::elem`; `?T` is
/// `Shape::opt` of its inner (one level deep, never over `nil`); a
/// tuple is `Shape::tuple` of its elements' shapes (1..=8 elements).
/// A `nil` leaf crosses as `Shape::elem` (the plain `-> nil` row) —
/// `opt`'s const panic never sees it, because a `nil` inner refuses
/// here at its span first. Anything else refuses with the offending
/// type's text.
fn annotation_shape(fname: &str, tyname: &str, ast: &Ast, t: TyRef) -> Result<Shape, String> {
    let flat = || crossing_refusal(fname, tyname);
    // the node budget is a REFUSAL, not a const-eval abort: the spelled
    // type is counted before any `Shape` constructor runs (L5b — the
    // rut-side half of the cap, the same reason the one-level law is
    // checked below; `Shape::opt`/`tuple`'s const panics are the
    // binding-side mirror). Nested tuples are spellable, so the cap is
    // reachable from source.
    if shape_nodes(ast, t) > rut_ir::types::SHAPE_CAP {
        return Err(format!(
            "host function `{fname}`: `{tyname}` — a host signature's shape is at most 16 nodes"
        ));
    }
    match t {
        TyRef::Path(h) => {
            let segs = &h.get(ast).segs;
            if segs.len() == 1 && segs[0].generics.is_empty() {
                crossing_ty_id(segs[0].name.ident)
                    .map(Shape::elem)
                    .ok_or_else(flat)
            } else {
                Err(flat())
            }
        }
        TyRef::Opt(h) => {
            let inner = h.get(ast).inner;
            // the one-level law is checked HERE as well as in
            // `Shape::opt`'s const panic: a `?` over a `?` (or over
            // `nil`) is the spanned refusal, never a const-eval abort
            // mid-compile
            if matches!(inner, TyRef::Opt(_)) {
                return Err(format!(
                    "host function `{fname}`: `{tyname}` — the `?` in a host signature is one level deep"
                ));
            }
            if let TyRef::Path(ph) = inner {
                let segs = &ph.get(ast).segs;
                if segs.len() == 1
                    && segs[0].generics.is_empty()
                    && segs[0].name.ident == rut_ir::sym::NIL
                {
                    return Err(format!(
                        "host function `{fname}`: `{tyname}` — `?nil` has no lane; a host \
                         signature never options nil"
                    ));
                }
            }
            let s = annotation_shape(fname, tyname, ast, inner)?;
            Ok(Shape::opt(s))
        }
        TyRef::Tuple(h) => {
            let elems = h.get(ast).elems.clone();
            if elems.len() > 8 {
                return Err(format!(
                    "host function `{fname}`: `{tyname}` — a tuple in a host signature has at most 8 elements"
                ));
            }
            let mut parts = Vec::with_capacity(elems.len());
            for e in elems {
                parts.push(annotation_shape(fname, tyname, ast, e)?);
            }
            if parts.is_empty() {
                // `()` spells `nil` in rut's grammar — not a tuple; a
                // host signature never says it
                return Err(flat());
            }
            Ok(Shape::tuple(&parts))
        }
        _ => Err(flat()),
    }
}

/// The one crossing refusal, both positions — the row's spanned
/// message names the offending type's text.
fn crossing_refusal(fname: &str, tyname: &str) -> String {
    format!(
        "host function `{fname}`: `{tyname}` is not a crossing type — host signatures are concrete \
         over primitives, `str`, `bytes`, `opaque`, `?T` over those, and tuples of them"
    )
}

/// Render a host signature's type node as text for diagnostics — a
/// host signature is bare names over the crossing set; a nested shape
/// reports as such. `?T` renders as `?` + its inner's text (the answer
/// optionals are the one legal nesting). Every name is a node of `ast`
/// — the file `file` names — and spells through its own span.
fn ty_text(files: &PkgFiles, file: ModuleId, ast: &Ast, t: TyRef) -> String {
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
        TyRef::Tuple(h) => format!(
            "({})",
            h.get(ast)
                .elems
                .iter()
                .map(|&e| ty_text(files, file, ast, e))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        _ => "<a nested type>".to_string(),
    }
}

/// One module's `host function` rows, off the module's OWN items — the
/// row-lowering every lane shares. `module` is the mod segment chain the
/// row lives under (empty = the root surface — `ModuleTree::segments`'s
/// answer for the item's node). The function node is a node of `ast` — the
/// file `file` names; its name and positions spell filed under that
/// file. A non-crossing signature is the spanned
/// `(span, message)` refusal; the row is the compile's diagnostic,
/// never a silent guess.
pub(crate) fn row_of(
    files: &PkgFiles,
    file: ModuleId,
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
                format!(
                    "host function `{fname}`: a `self` receiver cannot cross the host boundary"
                ),
            ));
        };
        let Some(th) = pd.get(ast).ty else {
            return Err((
                sp,
                format!(
                    "host function `{fname}`: a host signature is concrete — every parameter is typed"
                ),
            ));
        };
        let tyname = ty_text(files, file, ast, th);
        let t = annotation_shape(&fname, &tyname, ast, th).map_err(|m| (sp, m))?;
        ptys_value.push(t);
    }
    let rty = match sf.ret {
        Some(r) => {
            let tyname = ty_text(files, file, ast, r);
            annotation_shape(&fname, &tyname, ast, r).map_err(|m| (sp, m))?
        }
        None => Shape::elem(TY_NIL),
    };
    // the type parameters are the compiler's own lane: each one
    // crosses as its linked type id, PREPENDED to the argv — the
    // wire row leads with one `u32` per parameter (the value
    // signature stays concrete; the engine binding's Rust shape is
    // unchanged). A type parameter named in the value signature is
    // the ordinary non-crossing refusal above.
    let type_params = sf.generics.len();
    let mut ptys = vec![Shape::elem(TY_U32); type_params];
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
    files: &PkgFiles,
    modules: &ModuleTree,
) -> (Vec<(HostRow, ModuleId)>, Vec<Diag>) {
    let mut rows = Vec::new();
    let mut diags = Vec::new();
    for m in files.modules() {
        let ast = files.ast(m);
        for it in files.items(m) {
            let ItemRef::Fn(fh) = it else {
                continue;
            };
            // the crossing `host function` row IS an FnNode — the linkage
            // (modifier chain) keys the arm, never a node split
            if !matches!(fh.get(ast).linkage(), Linkage::Host) {
                continue;
            }
            let segments = modules.segments(m);
            match row_of(files, m, ast, &segments, *fh) {
                Ok(row) => rows.push((row, m)),
                Err((sp, msg)) => diags.push(files.diag(sp, msg)),
            }
        }
    }
    (rows, diags)
}

/// The demand side's read: the host rows of a LOADED pkg, off its
/// module-file map and through the one row-lowering (`row_of`) —
/// [`crate::Compiler::host_rows`]'s body. A file that did not parse
/// contributes no rows (the compile's diagnostics are the loud half),
/// and a non-crossing row is skipped for the same reason.
pub(crate) fn rows_of(files: &PkgFiles, modules: &ModuleTree) -> Vec<HostRow> {
    let broken: std::collections::HashSet<ModuleId> =
        files.modules().filter(|&m| files.is_broken(m)).collect();
    collect(files, modules)
        .0
        .into_iter()
        .filter_map(|(row, module)| (!broken.contains(&module)).then_some(row))
        .collect()
}

/// The unit's own host rows, laid. The stages below read the ids and
/// never a shape.
pub(crate) struct HostRows {
    pub(crate) rows: Vec<HostRowEntry>,
}

/// One laid host row: the row, its RESOLVED `(params, ret)` type ids
/// (the shapes answered through `shape_ty` once per row), its module,
/// the host fn's own name, the thunk's fid. (`name` — the registration
/// name's id — names the thunk's Inst key here in `lay`; the plan's
/// final entry carries it once a reader asks for it — the workspace
/// denies a field no one reads.)
pub(crate) struct HostRowEntry {
    pub(crate) row: HostRow,
    pub(crate) sig: (Vec<TypeId>, TypeId),
    pub(crate) module: ModuleId,
    /// the host fn's own name, looked up once beside the lay
    /// (`Interner::lookup`: the parser interned every source identifier)
    pub(crate) leaf: IdentId,
    pub(crate) fid: u32,
}

/// The unit's own host rows: the thunks lay FIRST (the unit's first
/// fids). THE COMPILE LAW: the rows collect from the same AST the
/// ordinary decls compile from (the one parse, one grammar). Each row
/// lays its bodyless thunk (the `HostThunk` inst, `compile_host_thunk`
/// filling it from the scope's `host_sig` records at the drain) and registers the
/// wire signature under the interned registration name — the row's own
/// `full_name`, the scope the bare half of the package key spells. A
/// non-crossing signature refuses at the row's own span; the pub rows'
/// export rows lay beside the ordinary export loop in the exports
/// build.
pub(crate) fn lay(
    pkg: &crate::session::Pkg,
    names: &mut rut_ir::Interner,
    types: &mut Types,
    build: &mut Build,
) -> TcResult<HostRows> {
    let (host_rows, host_diags) = collect(&pkg.files, &pkg.modules);
    // a host refusal extends the ONE list and stops the unit
    if !host_diags.is_empty() {
        build.extend_diags(host_diags);
        return Err(());
    }
    // THE ENGINE SCOPE IS THE ENGINE'S: a unit registers its host rows under its own name, and the
    // reserved name is the engine's registration scope — an unmarked unit bearing it lays no row
    // there. (The compose door refuses such a tree before any compile; this is the pure compiler's
    // own half of the law — its marker is the host's assertion.)
    if !pkg.engine_builtin && !host_rows.is_empty() && crate::session::is_reserved(pkg.spec.pkg()) {
        build.err(
            pkg.files.module_file_span(ModuleId::ROOT),
            crate::pkg::ENGINE_SCOPE_MSG,
        );
        return Err(());
    }
    let host_scope = pkg.spec.pkg().to_string();
    let mut rows: Vec<HostRowEntry> = Vec::new();
    for (row, module) in host_rows {
        let reg_name: Box<str> = row.full_name(&host_scope).into();
        // the row resolves ONCE: the shapes answer their type
        // ids here — idempotent interning, so the call lane's
        // second resolve lands on the same rows — and the ids are
        // what the scope's `host_sig` records and every stage below hold
        let sig = (
            row.params
                .iter()
                .map(|s| types.shape_ty(s, names))
                .collect(),
            types.shape_ty(&row.ret, names),
        );
        // the sig record rides the emit sink beside the lambda tables:
        // `compile_host_thunk` (a body-lane compile) reads it, and the
        // scope is a shared borrow there
        build.record_host_sig(reg_name.clone(), sig.clone());
        let id = crate::pkg::state::intern(names, &reg_name); // the host fn's own name: a source identifier, interned by the
                                                              // parse — a lookup, never a second intern
        let leaf = crate::pkg::state::lookup_name(names, &row.name)
            .expect("a host row's function name is a source identifier — the parse interned it");
        let inst = Inst::plain(FnKey::HostThunk(rut_ir::Name::new(id, reg_name.clone())));
        // the machine label: the thunk key's registration string (the
        // host lay runs before a scope exists — the label needs no
        // scope, the HostThunk key is its own spelling)
        let name = format!("host@{}", reg_name);
        // no body-index row: a host thunk keys by its registration
        // string and is never referenced across a package (L4's clause)
        let fid = build.reserve(inst.clone(), &name);
        rows.push(HostRowEntry {
            row,
            sig,
            module,
            leaf,
            fid,
        });
    }
    Ok(HostRows { rows })
}

/// One const row as the fold reads it: the f64 bits of a float
/// literal (or its negation) — `None` when the shape is not one. The
/// LIB module-const lane's read side (`pkg/exports.rs`'s surface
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
