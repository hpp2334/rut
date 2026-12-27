//! Host-row lowering — the ONE row-lowering every lane shares. A
//! `host function` / `host async function` row is an ordinary decl of any
//! package's module tree: a bodiless signature whose body the
//! embedding Rust binds under the package-name scope, path-qualified
//! (`pkg::path::name`). The rows are NOT lowered at load time — the
//! pkg's own compile collects them (`collect`) beside its ordinary
//! source, and the demand side (the embedder's expected-fns table)
//! re-reads them off the same module-file map through
//! [`LoadedPackages::host_rows`](crate::LoadedPackages::host_rows) — the
//! compile (or the `host_rows` demand query) paid the parse once (the
//! parsed-once law). The
//! compiler-limitation rule holds at the row: every signature must be
//! concrete over the crossing set, or the row refuses at its own span.
//!
//! An async row is one row whose return shape is `Shape::future(answer)`
//! (`host async function` is sugar over a signature returning
//! `Future<T>`): the call site is an ordinary host call, the laid
//! thunk answers `Future<T>`, and the embedder registers one `async`
//! handler with `rut_vm::register_async!`.

use crate::filed::InFile;
use crate::pkg::Compile;

use crate::pkg::state::TcResult;
use crate::session::files::{ModuleFileSpan, PkgFiles};
use rut_ast::lexer::diag::Diag;
use rut_ast::{Ast, Handle, ItemRef, Linkage, ParamRef, TyRef, Vis};
use rut_ir::types::{Shape, TypeId, TY_NIL, TY_OPAQUE, TY_U32};
use rut_ir::IdentId;

use crate::keyed::{BodyKey, HostRowRecord, NodeId, NodeKey, TypeKey};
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
/// row-lowering every lane shares. `module` is the module name segment
/// chain the row lives under (empty = the root surface —
/// `ModuleTree::name`'s `/`-split segments for the item's node). The function node is a node of `ast` — the
/// file `file` names; its name and positions spell filed under that
/// file. A non-crossing signature is the spanned
/// `(span, message)` refusal; the row is the compile's diagnostic,
/// never a silent guess.
pub(crate) fn row_of(
    files: &PkgFiles,
    file: ModuleId,
    ast: &Ast,
    module: &[String],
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
            let shape = annotation_shape(&fname, &tyname, ast, r).map_err(|m| (sp, m))?;
            if sf.is_async() {
                // a host future answers one crossing shape, never a
                // tuple — refuse at the row's span before Shape::future
                // would panic in const evaluation
                if shape
                    .nodes()
                    .iter()
                    .any(|n| matches!(n, rut_ir::types::Node::Tuple(_)))
                {
                    return Err((
                        sp,
                        format!(
                            "host function `{fname}`: `{tyname}` — an async host function's answer is one crossing shape, never a tuple"
                        ),
                    ));
                }
                if shape.nodes().len() >= rut_ir::types::SHAPE_CAP {
                    return Err((
                        sp,
                        format!(
                            "host function `{fname}`: `{tyname}` — a host signature's shape is at most 16 nodes"
                        ),
                    ));
                }
            }
            shape
        }
        None => Shape::elem(TY_NIL),
    };
    // `async` is sugar over `Future<T>`: the row's ret shape carries the
    // future wrapper, exactly as its declared `DeclSpec` ret key does
    let rty = if sf.is_async() {
        Shape::future(rty)
    } else {
        rty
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
        module: module.iter().map(|s| Box::from(s.as_str())).collect(),
        name: fname,
        params: ptys,
        ret: rty,
        type_params,
        is_pub: sf.vis() == Vis::Pub,
    })
}

/// One package's host rows: every `Linkage::Host` `FnNode` among the
/// package's files' root items, walked one file at a time — the row's
/// `module` is the item's module name segments
/// (`ModuleTree::name` split on `/`; empty at the root), the same attribution
/// the whole compile's diagnostics carry. Answers the rows beside their nodes and spanned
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
            // the crossing host row IS an FnNode — plain `host function`
            // rows plus `reflect_*` intrinsic declarations (the table's
            // InlineLowered rows are not host rows)
            let fd = fh.get(ast);
            let is_host = matches!(fd.linkage(), Linkage::Host);
            let is_reflect = matches!(fd.linkage(), Linkage::Intrinsic)
                && files
                    .text(InFile::new(m, fd.name.span))
                    .starts_with("reflect_")
                && crate::keyed::NativeTable::get()
                    .lookup(None, fd.name.ident)
                    .is_none();
            if !is_host && !is_reflect {
                continue;
            }
            let segments: Vec<String> = modules
                .name(m)
                .split('/')
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            match row_of(files, m, ast, &segments, *fh) {
                Ok(row) => rows.push((row, m)),
                Err((sp, msg)) => diags.push(files.diag(sp, msg)),
            }
        }
    }
    (rows, diags)
}

/// The demand side's read: the host rows of a parsed pkg, off its
/// module-file map and through the one row-lowering (`row_of`) —
/// [`crate::LoadedPackages::host_rows`]'s body. A file that did not parse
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

/// The unit's own host rows, laid.
#[derive(Default)]
pub(crate) struct HostRows {
    entries: Vec<HostRowEntry>,
}

/// One laid host row: the declared row, its module, its leaf name and
/// its keyed record.
pub(crate) struct HostRowEntry {
    pub(crate) row: HostRow,
    pub(crate) module: ModuleId,
    pub(crate) leaf: IdentId,
    pub(crate) record: HostRowRecord,
}

impl HostRows {
    /// Every declared free row's record.
    pub(crate) fn records(&self) -> impl Iterator<Item = &HostRowRecord> {
        self.entries.iter().map(|e| &e.record)
    }

    /// The declared own rows (the exports' read).
    pub(crate) fn entries(&self) -> &[HostRowEntry] {
        &self.entries
    }
}

impl Compile<'_> {
    /// Lay the unit's own host rows: every declared free host/intrinsic
    /// (`reflect_*`) row gets a HostRowRecord and a base-thunk body at
    /// `BodyKey::Node { node: decl, type_args: [] }`; its wire shapes are
    /// resolved once into local type ids.
    pub(crate) fn lay_hosts(&mut self) -> TcResult<()> {
        let pkg = self.scope.pkg();
        let (host_rows, host_diags) = collect(&pkg.files, &pkg.modules);
        if !host_diags.is_empty() {
            self.build.extend_diags(host_diags);
            return Err(());
        }
        if !pkg.engine_builtin
            && !host_rows.is_empty()
            && crate::session::is_reserved(pkg.spec.pkg())
        {
            self.build.err(
                pkg.files.module_file_span(ModuleId(0)),
                crate::pkg::ENGINE_SCOPE_MSG,
            );
            return Err(());
        }
        let host_scope = pkg.spec.pkg().to_string();
        let mut entries: Vec<HostRowEntry> = Vec::new();
        for m in pkg.files.modules() {
            let ast = pkg.files.ast(m);
            for it in pkg.files.items(m) {
                let ItemRef::Fn(fh) = it else {
                    continue;
                };
                let fd = fh.get(ast);
                let is_host = matches!(fd.linkage(), Linkage::Host);
                let is_reflect = matches!(fd.linkage(), Linkage::Intrinsic)
                    && pkg
                        .files
                        .text(InFile::new(m, fd.name.span))
                        .starts_with("reflect_")
                    && crate::keyed::NativeTable::get()
                        .lookup(None, fd.name.ident)
                        .is_none();
                if !is_host && !is_reflect {
                    continue;
                }
                let segments: Vec<String> = pkg
                    .modules
                    .name(m)
                    .split('/')
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
                let Ok(row) = row_of(&pkg.files, m, ast, &segments, *fh) else {
                    continue;
                };
                let reg_name: Box<str> = if is_reflect {
                    format!("builtin::{}", row.name).into()
                } else {
                    row.full_name(&host_scope).into()
                };
                let params_ids: Vec<TypeId> = row
                    .params
                    .iter()
                    .map(|s| self.types.shape_ty(s, &mut self.names))
                    .collect();
                let ret_id = self.types.shape_ty(&row.ret, &mut self.names);
                let params_keys: Vec<TypeKey> =
                    params_ids.iter().map(|t| self.types.key_of(*t)).collect();
                let ret_key = self.types.key_of(ret_id);
                let leaf = crate::pkg::state::lookup_name(&self.names, &row.name)
                    .expect("a host row's function name is a source identifier");
                let node_key = NodeKey {
                    pkg: pkg.spec.clone(),
                    module: m,
                    node: NodeId {
                        kind: rut_ast::NodeKindId::Fn,
                        idx: fh.any().idx,
                    },
                };
                let key = BodyKey::Node {
                    node: node_key.clone(),
                    type_args: Vec::new(),
                };
                let record = HostRowRecord {
                    key: key.clone(),
                    decl: node_key,
                    params: params_keys,
                    ret: ret_key,
                    type_params: row.type_params,
                };
                self.build
                    .record_host_sig(reg_name.clone(), (params_ids.clone(), ret_id));
                let code = rut_ir::program::FuncCode {
                    name: reg_name.clone(),
                    params: params_ids,
                    ret: ret_id,
                    regs: vec![],
                    n_captures: 0,
                    argv: vec![],
                    labels: vec![],
                    code: vec![],
                    spans: vec![],
                    pos: vec![],
                    host: Some(reg_name),
                };
                self.build.define_body(key, code);
                entries.push(HostRowEntry {
                    row,
                    module: m,
                    leaf,
                    record,
                });
            }
        }
        self.hosts = HostRows { entries };
        Ok(())
    }
}
