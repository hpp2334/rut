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
//! thunk answers `Future<T>`, and the embedder registers one async host
//! row under its planned `HostBindingId` through the host-binding driver.

use crate::filed::InFile;
use crate::pkg::Compile;

use crate::keyed::{BodyCode, HostBodyCode};
use crate::pkg::state::TcResult;
use crate::session::files::{ModuleFileSpan, PkgFiles};
use crate::vocab::primitives::primitive_ty;
use crate::vocab::types::TypeId;
use rut_abi::shape::{self, Node, Shape};
use rut_ast::lexer::diag::Diag;
use rut_ast::{Ast, Handle, ItemRef, Linkage, ParamRef, TyRef, Vis};

use crate::identity::Spec;
use crate::keyed::{BodyKey, HostRowRecord, NodeId, NodeKey, TypeKey};
use crate::module_tree::ModuleId;
use crate::session::{HostBindingId, HostBindings, HostKey, HostRow, PackageTable};

/// A crossing-set type annotation's resolved id → its boot `TypeId`:
/// the primitives, `str`/`bytes`, and `opaque`. A qualified/generic
/// name is `None` — everything else a host signature may spell as a
/// leaf is a row error.
fn crossing_ty_id(id: rut_ast::sym::IdentId) -> Option<shape::TypeId> {
    if id == rut_ast::sym::OPAQUE {
        Some(shape::TY_OPAQUE)
    } else {
        primitive_ty(id).map(|t| shape::TypeId::from_bits(t.as_bits()))
    }
}

/// True when the identifier names an admitted map key — the same set
/// `Shape::map` const-enforces and the compiler's `Types::map_key_ok`
/// admits: the integer primitives, `bool`, `str`, and `bytes`.
fn admitted_map_key(id: rut_ast::sym::IdentId) -> bool {
    if id == rut_ast::sym::STR || id == rut_ast::sym::BYTES {
        return true;
    }
    matches!(
        primitive_ty(id),
        Some(t)
            if t == crate::vocab::types::TY_I8
                || t == crate::vocab::types::TY_I16
                || t == crate::vocab::types::TY_I32
                || t == crate::vocab::types::TY_I64
                || t == crate::vocab::types::TY_U8
                || t == crate::vocab::types::TY_U16
                || t == crate::vocab::types::TY_U32
                || t == crate::vocab::types::TY_U64
                || t == crate::vocab::types::TY_BOOL
    )
}

/// The spelled type's node count — a path is 1, `?inner` 1 + inner, a
/// `[elem]` 1 + elem, a `map<K, V>` 1 + key + value, a tuple 1 + the
/// sum of its elements (L5b's budget, counted before any [`Shape`]
/// constructor runs). A leaf the crossing rule refuses counts as its
/// one node; the flat refusal fires first either way.
fn shape_nodes(ast: &Ast, t: TyRef) -> usize {
    match t {
        TyRef::Opt(h) => 1 + shape_nodes(ast, h.get(ast).inner),
        TyRef::Array(h) => 1 + shape_nodes(ast, h.get(ast).elem),
        TyRef::Tuple(h) => {
            1 + h
                .get(ast)
                .elems
                .iter()
                .map(|&e| shape_nodes(ast, e))
                .sum::<usize>()
        }
        TyRef::Path(h) => {
            let segs = &h.get(ast).segs;
            if segs.len() == 1 && segs[0].name.ident == rut_ast::sym::MAP {
                if let [k, v] = segs[0].generics.as_slice() {
                    return 1 + shape_nodes(ast, *k) + shape_nodes(ast, *v);
                }
            }
            1
        }
        _ => 1,
    }
}

/// A host signature's type node → its [`Shape`] (the shaped host
/// contract, L5): a bare crossing path is `Shape::elem`; `?T` is
/// `Shape::opt` of its inner (one level deep, never over `nil`); a
/// `[T]` is `Shape::array`; a `map<K, V>` is `Shape::map` over an
/// admitted key leaf and the value's shape; a tuple is `Shape::tuple`
/// of its elements' shapes (1..=8 elements). A `nil` leaf crosses as
/// `Shape::elem` (the plain `-> nil` row) — `opt`'s const panic never
/// sees it, because a `nil` inner refuses here at its span first.
/// Anything else refuses with the offending type's text.
fn annotation_shape(
    files: &PkgFiles,
    file: ModuleId,
    fname: &str,
    tyname: &str,
    ast: &Ast,
    t: TyRef,
) -> Result<Shape, String> {
    let flat = || crossing_refusal(fname, tyname);
    // the node budget is a REFUSAL, not a const-eval abort: the spelled
    // type is counted before any `Shape` constructor runs (L5b — the
    // rut-side half of the cap, the same reason the one-level law is
    // checked below; `Shape::opt`/`tuple`'s const panics are the
    // binding-side mirror). Nested tuples are spellable, so the cap is
    // reachable from source.
    if shape_nodes(ast, t) > shape::SHAPE_CAP {
        return Err(format!(
            "host function `{fname}`: `{tyname}` — a host signature's shape is at most 16 nodes"
        ));
    }
    match t {
        TyRef::Path(h) => {
            let segs = &h.get(ast).segs;
            if segs.len() == 1 && segs[0].name.ident == rut_ast::sym::MAP {
                let generics = &segs[0].generics;
                if generics.len() != 2 {
                    return Err(format!(
                        "host function `{fname}`: `{tyname}` — `map` takes two type arguments (`map<K, V>`)"
                    ));
                }
                let keyt = generics[0];
                let keyname = ty_text(files, file, ast, keyt);
                let key_admitted = match keyt {
                    TyRef::Path(kh) => {
                        let ksegs = &kh.get(ast).segs;
                        ksegs.len() == 1
                            && ksegs[0].generics.is_empty()
                            && admitted_map_key(ksegs[0].name.ident)
                    }
                    _ => false,
                };
                if !key_admitted {
                    return Err(format!(
                        "host function `{fname}`: `{tyname}` — map keys are the integer primitives, \
                         `bool`, `str`, and `bytes` — `{keyname}` has no stable equality contract; \
                         encode a custom key canonically to `bytes`."
                    ));
                }
                let key_shape = annotation_shape(files, file, fname, tyname, ast, keyt)?;
                let val_shape = annotation_shape(files, file, fname, tyname, ast, generics[1])?;
                Ok(Shape::map(key_shape, val_shape))
            } else if segs.len() == 1 && segs[0].generics.is_empty() {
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
                    && segs[0].name.ident == rut_ast::sym::NIL
                {
                    return Err(format!(
                        "host function `{fname}`: `{tyname}` — `?nil` has no lane; a host \
                         signature never options nil"
                    ));
                }
            }
            let s = annotation_shape(files, file, fname, tyname, ast, inner)?;
            Ok(Shape::opt(s))
        }
        TyRef::Array(h) => {
            let s = annotation_shape(files, file, fname, tyname, ast, h.get(ast).elem)?;
            Ok(Shape::array(s))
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
                parts.push(annotation_shape(files, file, fname, tyname, ast, e)?);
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
         over primitives, `str`, `bytes`, `opaque`, `[T]`, `map<K, V>`, `?T` over those, and \
         tuples of them"
    )
}

/// Render a host signature's type node as text for diagnostics — a
/// host signature is bare names over the crossing set; a nested shape
/// reports as such. `?T` renders as `?` + its inner's text, `[T]` as
/// `[T]`, and `map<K, V>` as its source spelling (the answer optionals
/// are the one legal nesting). Every name is a node of `ast` — the file
/// `file` names — and spells through its own span.
fn ty_text(files: &PkgFiles, file: ModuleId, ast: &Ast, t: TyRef) -> String {
    let spell = |n: rut_ast::Name| files.text(InFile::new(file, n.span)).to_string();
    match t {
        TyRef::Path(h) => {
            let segs = &h.get(ast).segs;
            if segs.len() == 1 && segs[0].name.ident == rut_ast::sym::MAP {
                if let [k, v] = segs[0].generics.as_slice() {
                    return format!(
                        "map<{}, {}>",
                        ty_text(files, file, ast, *k),
                        ty_text(files, file, ast, *v)
                    );
                }
            }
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
        TyRef::Array(h) => format!("[{}]", ty_text(files, file, ast, h.get(ast).elem)),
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
/// row-lowering every lane shares. The function node is a node of `ast`
/// — the file `file` names; its name and positions spell filed under
/// that file. The compiler host identity is `HostKey::for_decl`: the
/// engine prelude's flat host namespace forces `ModuleId(0)`, every
/// other package keeps its declaring module row. A non-crossing
/// signature is the spanned `(span, message)` refusal; the row is the
/// compile's diagnostic, never a silent guess.
pub(crate) fn row_of(
    files: &PkgFiles,
    file: ModuleId,
    ast: &Ast,
    spec: &Spec,
    engine_builtin: bool,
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
        let t = annotation_shape(files, file, &fname, &tyname, ast, th).map_err(|m| (sp, m))?;
        ptys_value.push(t);
    }
    let rty = match sf.ret {
        Some(r) => {
            let tyname = ty_text(files, file, ast, r);
            let shape =
                annotation_shape(files, file, &fname, &tyname, ast, r).map_err(|m| (sp, m))?;
            if sf.is_async() {
                // a host future answers one crossing shape, never a
                // tuple — refuse at the row's span before Shape::future
                // would panic in const evaluation
                if shape.nodes().iter().any(|n| matches!(n, Node::Tuple(_))) {
                    return Err((
                        sp,
                        format!(
                            "host function `{fname}`: `{tyname}` — an async host function's answer is one crossing shape, never a tuple"
                        ),
                    ));
                }
                if shape.nodes().len() >= shape::SHAPE_CAP {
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
        None => Shape::elem(shape::TY_NIL),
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
    let mut ptys = vec![Shape::elem(shape::TY_U32); type_params];
    ptys.extend(ptys_value);
    Ok(HostRow {
        key: HostKey::for_decl(spec, file, &fname, engine_builtin),
        params: ptys,
        ret: rty,
        type_params,
        is_pub: sf.vis() == Vis::Pub,
    })
}

/// Rebuild a shape from prefix nodes starting at `at`.
fn shape_from_nodes(nodes: &[Node], at: &mut usize) -> Shape {
    let node = nodes[*at];
    *at += 1;
    match node {
        Node::Elem(id) => Shape::elem(id),
        Node::Opt => {
            let inner = shape_from_nodes(nodes, at);
            Shape::opt(inner)
        }
        Node::Future => {
            let inner = shape_from_nodes(nodes, at);
            Shape::future(inner)
        }
        Node::Array => {
            let inner = shape_from_nodes(nodes, at);
            Shape::array(inner)
        }
        Node::Map => {
            let key = shape_from_nodes(nodes, at);
            let val = shape_from_nodes(nodes, at);
            Shape::map(key, val)
        }
        Node::Tuple(n) => {
            let mut parts = Vec::with_capacity(n as usize);
            for _ in 0..n {
                parts.push(shape_from_nodes(nodes, at));
            }
            Shape::tuple(&parts)
        }
    }
}

/// The answer-only inner shape of a host row return (strips one leading
/// `Future` wrapper).
pub(crate) fn answer_shape(ret: Shape) -> (Shape, bool) {
    let nodes = ret.nodes();
    if matches!(nodes.first(), Some(Node::Future)) {
        let mut at = 1usize;
        let inner = shape_from_nodes(nodes, &mut at);
        (inner, true)
    } else {
        (ret, false)
    }
}

/// One declared host row before `lay` resolves its shapes: its demand
/// row beside the declaration's node key, leaf name and module row.
pub(crate) struct CollectedHostRow {
    pub(crate) row: HostRow,
    pub(crate) module: ModuleId,
    pub(crate) leaf: crate::vocab::Name,
    pub(crate) decl: NodeKey,
    pub(crate) body_key: BodyKey,
}

/// One package's host rows: every `Linkage::Host` `FnNode` among the
/// package's files' root items, walked one file at a time. Answers the
/// rows beside their nodes and spanned diagnostics (a non-crossing
/// signature is the row's own refusal, never a guess-around). The
/// compile lane's read.
pub(crate) fn collect(
    files: &PkgFiles,
    spec: &Spec,
    engine_builtin: bool,
) -> (Vec<CollectedHostRow>, Vec<Diag>) {
    let mut rows = Vec::new();
    let mut diags = Vec::new();
    for m in files.modules() {
        let ast = files.ast(m);
        for it in files.items(m) {
            let ItemRef::Fn(fh) = it else {
                continue;
            };
            let fd = fh.get(ast);
            if !matches!(fd.linkage(), Linkage::Host) {
                continue;
            }
            match row_of(files, m, ast, spec, engine_builtin, *fh) {
                Ok(row) => {
                    let leaf = crate::vocab::Name::new(
                        fd.name.ident,
                        files.text(InFile::new(m, fd.name.span)),
                    );
                    let decl = NodeKey {
                        pkg: spec.clone(),
                        module: m,
                        node: NodeId {
                            kind: rut_ast::NodeKindId::Fn,
                            idx: fh.any().idx,
                        },
                    };
                    let body_key = BodyKey::Node {
                        node: decl.clone(),
                        type_args: Vec::new(),
                    };
                    rows.push(CollectedHostRow {
                        row,
                        module: m,
                        leaf,
                        decl,
                        body_key,
                    });
                }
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
pub(crate) fn rows_of(files: &PkgFiles, spec: &Spec, engine_builtin: bool) -> Vec<HostRow> {
    let broken: std::collections::HashSet<ModuleId> =
        files.modules().filter(|&m| files.is_broken(m)).collect();
    collect(files, spec, engine_builtin)
        .0
        .into_iter()
        .filter_map(|r| (!broken.contains(&r.module)).then_some(r.row))
        .collect()
}

/// The one shared demand identity law: a declared host row's `RowHash`
/// and program-wide `HostBindingId = u32(hash(Spec, RowHash))`, computed
/// through `rut-abi::provider::{RowSpec, row_hash, host_binding_id}`.
/// `bindings_of` and the Linker both call this helper so the public
/// mapping, the emitted demand and the guest import field cannot drift.
#[allow(clippy::too_many_arguments)] // the RowSpec fields are the shared demand identity inputs
pub(crate) fn demand_ids(
    spec: &Spec,
    package_name: &str,
    module_path: &str,
    leaf: &str,
    type_params: u32,
    params: &[rut_abi::shape::Shape],
    ret: rut_abi::shape::Shape,
    is_async: bool,
) -> (u64, u32) {
    let row_hash = rut_abi::provider::row_hash(&rut_abi::provider::RowSpec {
        package_name,
        module_path,
        leaf,
        type_params,
        params,
        ret,
        is_async,
    });
    let binding_id = rut_abi::provider::host_binding_id(spec.hash(), row_hash);
    (row_hash, binding_id)
}

/// The pure compiler binding pass: every declared host row in the loaded
/// packages mapped by `HostKey` to its computed `HostBindingId` (the
/// shared `demand_ids` law). Intrinsic/builtin rows are lowered to
/// `rut:runtime` calls and carry no provider demand binding.
pub(crate) fn bindings_of(table: &PackageTable) -> HostBindings {
    let mut entries: Vec<(HostKey, HostBindingId)> = Vec::new();
    for (spec, pkg) in table.packages() {
        for r in collect(&pkg.files, spec, pkg.engine_builtin).0 {
            let module_path = pkg.modules.module_path(r.module);
            let row = r.row;
            let (ret_shape, is_async) = answer_shape(row.ret);
            let (_row_hash, binding_id) = demand_ids(
                spec,
                spec.pkg(),
                module_path,
                row.name(),
                row.type_params as u32,
                row.params(),
                ret_shape,
                is_async,
            );
            entries.push((row.key, HostBindingId::from_bits(binding_id)));
        }
    }
    HostBindings::from_entries(entries)
}

/// The unit's own host rows, laid.
#[derive(Default)]
pub(crate) struct HostRows {
    entries: Vec<HostRowEntry>,
}

/// One laid host row: the declared row, its module, its leaf name, its
/// keyed record and its resolved local signature.
pub(crate) struct HostRowEntry {
    pub(crate) row: HostRow,
    pub(crate) module: ModuleId,
    pub(crate) leaf: crate::vocab::Name,
    pub(crate) record: HostRowRecord,
    pub(crate) sig: (Vec<TypeId>, TypeId),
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

    /// The laid signature of one declared host row, by its compiler key
    /// (the structured lookup that replaced the string `host_sigs` map).
    pub(crate) fn sig(&self, key: &HostKey) -> Option<(Vec<TypeId>, TypeId)> {
        self.entries
            .iter()
            .find(|e| e.row.key() == key)
            .map(|e| e.sig.clone())
    }
}

impl Compile<'_> {
    /// Lay the unit's own host rows: every declared `Linkage::Host` row
    /// gets a HostRowRecord and a `BodyCode::Host` body at
    /// `BodyKey::Node { node: decl, type_args: [] }`; its wire shapes are
    /// resolved once into local type ids.
    pub(crate) fn lay_hosts(&mut self) -> TcResult<()> {
        let pkg = self.scope.pkg();
        let (host_rows, host_diags) = collect(&pkg.files, &pkg.spec, pkg.engine_builtin);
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
        let mut entries: Vec<HostRowEntry> = Vec::new();
        for collected in host_rows {
            let CollectedHostRow {
                row,
                module,
                leaf,
                decl,
                body_key,
            } = collected;
            let params_ids: Vec<TypeId> = row
                .params
                .iter()
                .map(|s| self.types.shape_ty(s, &mut self.names))
                .collect();
            let ret_id = self.types.shape_ty(&row.ret, &mut self.names);
            let params_keys: Vec<TypeKey> =
                params_ids.iter().map(|t| self.types.key_of(*t)).collect();
            let ret_key = self.types.key_of(ret_id);
            let (ret_shape, is_async) = answer_shape(row.ret);
            let module_path: Box<str> = pkg.modules.module_path(module).into();
            let leaf_text: Box<str> = leaf.text.clone();
            let record = HostRowRecord {
                key: body_key.clone(),
                decl,
                host_key: row.key.clone(),
                params: params_keys,
                ret: ret_key,
                type_params: row.type_params,
                params_shapes: row.params.clone(),
                ret_shape,
                is_async,
                module_path,
                leaf: leaf_text,
            };
            self.build.define_body(
                body_key,
                BodyCode::Host(HostBodyCode {
                    host_key: row.key.clone(),
                    params: params_ids.clone(),
                    ret: ret_id,
                }),
            );
            entries.push(HostRowEntry {
                row,
                module,
                leaf,
                record,
                sig: (params_ids, ret_id),
            });
        }
        self.hosts = HostRows { entries };
        Ok(())
    }
}
