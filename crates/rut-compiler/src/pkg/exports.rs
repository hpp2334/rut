//! The package's export rows, laid in one fixed order: `mint_rows` is
//! the seam's minting half (the four resolvers, in today's order) and
//! `snapshot` its read half — every stage above the type-block read is
//! positionally stable and mints the ids other packages bind —
//! beside the package's own `pub use` re-exports laid over the finished
//! rows by `finish`.
use rut_ir::program::ModuleExports;
use rut_ir::types::{TypeId, TY_F64, TY_I32, TY_NIL};
use rut_ir::Interner;
use rut_ir::{sym, IdentId};

use crate::filed::InFile;
use crate::graph::Emitter;
use crate::host::{HostRowEntry, HostRows};
use crate::module_tree::ModuleId;
use crate::pkg::build::Build;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{FnKey, Inst, Types};
use crate::session::Pkg;
use rut_ast::{Handle, ItemRef};

use super::bind::Bound;

/// The marker's wire code (v20; the closed set shrank to `[disposal]`
/// at v31): the checker validates the set at collect, so an unknown
/// word never reaches the exports build.
fn marker_code(m: Option<rut_ir::IdentId>) -> u8 {
    match m {
        None => rut_ir::program::MARKER_NONE,
        Some(w) if w == rut_ir::sym::DISPOSAL_MARKER => rut_ir::program::MARKER_DISPOSAL,
        Some(_) => rut_ir::program::MARKER_NONE,
    }
}

/// The declaration's AST linkage → its crossing flag (v36). `Plain` and
/// `Host` are the embedder's ordinary lanes; `Intrinsic` marks the
/// engine's rows (the consumer lowers them from the table).
fn ir_linkage(l: rut_ast::Linkage) -> rut_ir::program::Linkage {
    match l {
        rut_ast::Linkage::Plain => rut_ir::program::Linkage::Plain,
        rut_ast::Linkage::Host => rut_ir::program::Linkage::Host,
        rut_ast::Linkage::Intrinsic => rut_ir::program::Linkage::Intrinsic,
    }
}

/// What `mint_rows` resolved — the async exports' `(params, ret, start
/// fid)`, each struct's inherent row (its method signatures), each
/// generic fn's placeholder row, each generic trait's placeholder
/// descriptor: one answer per export row `snapshot` lays.
pub(crate) struct MintedExports {
    /// the async exports' resolved signature + the start wrapper's fid,
    /// keyed by the export's name id
    async_sigs: std::collections::HashMap<IdentId, (Vec<TypeId>, TypeId, u32)>,
    /// each struct's inherent row, in the minting order
    inherents: Vec<rut_ir::program::ExportedInherent>,
    /// each generic fn's placeholder row, in the minting order
    generic_fns: Vec<rut_ir::program::ExportedGenericFn>,
    /// each generic trait's placeholder descriptor
    generic_traits: Vec<(IdentId, u32, usize)>,
}

/// The seam's minting half: the four resolvers run in today's order —
/// the async exports' signatures (each start wrapper minted HERE), the
/// inherents' method signatures, the generic fns' placeholder rows,
/// the generic traits' placeholder descriptors — and answer what they
/// resolved. The rows `snapshot` lays read this; nothing mints past
/// the seam.
pub(crate) fn mint_rows(
    _pkg: &Pkg,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    scope: &PkgScope,
    types: &mut Types,
    build: &mut Build,
) -> MintedExports {
    let async_sigs = lay_exported_fns(scope, names, emit, types, build);
    let inherents = lay_inherent_rows(scope, names, emit, types, build);
    let generic_fns = lay_generic_fns(scope, names, emit, types, build);
    let generic_traits = lay_generic_traits(scope, names, emit, types, build);
    MintedExports {
        async_sigs,
        inherents,
        generic_fns,
        generic_traits,
    }
}

/// The seam's read half: the package's export rows, laid in one fixed
/// order off `minted` and what exists — the fn rows, the host rows
/// (reading the entry's `leaf`), the binding's re-export rows, the
/// type blocks, the carried ifaces, the type and interface rows.
/// Touches neither `Types`' tables nor the name table.
pub(crate) fn snapshot(
    _pkg: &Pkg,
    scope: &PkgScope,
    types: &Types,
    build: &Build,
    minted: &MintedExports,
    bound: &Bound,
    hosts: &HostRows,
) -> ModuleExports {
    let mut exports = ModuleExports::default();
    lay_fn_rows(scope, build, minted, &mut exports);
    lay_host_export_rows(scope, types, hosts, &mut exports);
    // the binding's `pub use` re-export rows, laid by kind — the
    // record's vectors, sorted and deduped below
    lay_reexport_consts(scope, bound.reexports.consts.clone(), &mut exports);
    lay_reexport_rows(
        scope,
        types,
        bound.reexports.fns.clone(),
        |scope, types, (f, n, _)| {
            (
                scope.modules().key(*f),
                scope.any_text(types, *n).to_string(),
            )
        },
        |a, b| a.0 == b.0 && a.1 == b.1,
        |scope, types, (file, leaf, mut row)| {
            row.name = scope.any_label(types, leaf);
            row.module = module_path(scope, file);
            exports.funcs.push(row);
        },
    );
    lay_reexport_rows(
        scope,
        types,
        bound.reexports.generic_fns.clone(),
        |scope, types, (f, n, _)| {
            (
                scope.modules().key(*f),
                scope.any_text(types, *n).to_string(),
            )
        },
        |a, b| a.0 == b.0 && a.1 == b.1,
        |scope, types, (file, leaf, mut row)| {
            row.name = scope.any_label(types, leaf);
            row.module = module_path(scope, file);
            exports.fn_generics.push(row);
        },
    );
    lay_reexport_rows(
        scope,
        types,
        bound.reexports.types.clone(),
        |scope, types, (f, n, _)| {
            (
                scope.modules().key(*f),
                scope.any_text(types, *n).to_string(),
            )
        },
        |a, b| a.0 == b.0 && a.1 == b.1,
        |scope, types, (file, leaf, mut row)| {
            row.name = scope.any_label(types, leaf);
            row.module = module_path(scope, file);
            exports.type_exports.push(row);
        },
    );
    // the inherents' three-key sort: (file, leaf text, target) — the
    // rows carry the declaring package's identity and lay verbatim
    lay_reexport_rows(
        scope,
        types,
        bound.reexports.inherents.clone(),
        |scope, types, (f, n, ih)| (*f, scope.any_text(types, *n).to_string(), ih.target),
        |a, b| a.0 == b.0 && a.1 == b.1 && a.2.target == b.2.target,
        |_, _, (_, _, row)| exports.inherents.push(row),
    );
    for row in &minted.inherents {
        exports.inherents.push(row.clone());
    }
    for row in &minted.generic_fns {
        exports.fn_generics.push(row.clone());
    }
    snapshot_type_blocks(types.table().scope, types, &mut exports);
    lay_carried_ifaces(scope, types, &mut exports);
    lay_type_exports(scope, types, &mut exports);
    lay_iface_rows(scope, types, &mut exports, minted.generic_traits.clone());
    exports
}

/// The minting half of the fn rows: the async exports' signatures
/// resolve in the fn's own module and each start wrapper mints HERE —
/// the seam's mint. A sync row keeps reading the compiled `FuncCode`
/// verbatim (`snapshot`'s lay). The async rows carry the REAL
/// `is_async` (plan10 phase 3): the woven body's ABI is the frame
/// alone, so the row's signature re-resolves off the DECL in the fn's
/// own module — the ANSWER type on the row (the host-row convention) —
/// and `local` names the start wrapper the importer's call aims at.
fn lay_exported_fns(
    scope: &PkgScope,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
) -> std::collections::HashMap<IdentId, (Vec<TypeId>, TypeId, u32)> {
    let mut async_sigs = std::collections::HashMap::new();
    let nodes: Vec<(rut_ir::Name, crate::filed::InFile<Handle<rut_ast::FnNode>>)> =
        scope.fn_nodes_iter().collect();
    for (name, node) in nodes {
        if !exported_pub_fn(scope, node) {
            continue;
        }
        let fid = match build.fid_of(&Inst::plain(FnKey::Free(name.clone()))) {
            Some(f) => f,
            None => continue,
        };
        let is_async = node.get(scope.files()).is_async();
        if !is_async {
            continue;
        }
        // a module's fn rides the exports MOD-QUALIFIED
        // (`math::sqrt`, the host rows' `net::connect`
        // convention): the consumer's qualified uses and
        // dep-module paths match the spelled path; a
        // root fn stays bare (flat pkgs byte-identical)
        let mod_id = scope.mod_of(node.span(scope.files()));
        let n = node;
        let fd = n.get(scope.files());
        // the async row's signature re-resolves in the fn's OWN
        // module — the filed node's file, an explicit argument now
        let m = mod_id;
        let mut ps = Vec::new();
        for &p in &fd.params {
            let t = match p {
                rut_ast::ParamRef::Param(ph) => ph.get(scope.ast(m)).ty,
                _ => None,
            };
            match t {
                Some(t) => {
                    ps.push(types.resolve_sig_ty_deep(build, scope, names, emit, m, t, &[], None))
                }
                None => ps.push(TY_I32),
            }
        }
        let r = fd
            .ret
            .map(|r| types.resolve_sig_ty_deep(build, scope, names, emit, m, r, &[], None))
            .unwrap_or(TY_NIL);
        let start = crate::pkg::body::asyncfn::start::ensure_async_start(
            scope,
            names,
            emit,
            types,
            build,
            name.id,
            fid,
            ps.clone(),
            r,
        );
        async_sigs.insert(name.id, (ps, r, start));
    }
    async_sigs
}

/// Is `fn node`'s decl an exported fn — `pub`, not a host row (a host
/// row crosses through its own export row — the host lay above — never
/// this lane).
fn exported_pub_fn(scope: &PkgScope, node: crate::filed::InFile<Handle<rut_ast::FnNode>>) -> bool {
    let fd = node.get(scope.files());
    fd.vis() == rut_ast::Vis::Pub && !matches!(fd.linkage(), rut_ast::Linkage::Host)
}

/// The fn rows' lay: every `pub` fn + its signature, for using modules,
/// in declaration order — the async rows off `minted`, the sync rows
/// off the compiled `FuncCode`.
fn lay_fn_rows(
    scope: &PkgScope,
    build: &Build,
    minted: &MintedExports,
    exports: &mut ModuleExports,
) {
    let nodes: Vec<(rut_ir::Name, crate::filed::InFile<Handle<rut_ast::FnNode>>)> =
        scope.fn_nodes_iter().collect();
    for (name, node) in nodes {
        if !exported_pub_fn(scope, node) {
            continue;
        }
        let Some(fid) = build.fid_of(&Inst::plain(FnKey::Free(name.clone()))) else {
            continue;
        };
        let fd = node.get(scope.files());
        let is_async = fd.is_async();
        // a module's fn rides the exports MOD-QUALIFIED
        // (`math::sqrt`, the host rows' `net::connect`
        // convention): the consumer's qualified uses and
        // dep-module paths match the spelled path; a
        // root fn stays bare (flat pkgs byte-identical)
        let mod_id = scope.mod_of(node.span(scope.files()));
        let (params, ret, local) = if is_async {
            let (ps, r, start) = minted
                .async_sigs
                .get(&name.id)
                .expect("an async export minted its signature at the seam")
                .clone();
            (ps, r, start)
        } else {
            let f = &build.funcs()[fid as usize];
            (f.params.clone(), f.ret, fid)
        };
        let linkage = ir_linkage(fd.linkage());
        let gated = scope.capability(mod_id);
        exports.funcs.push(rut_ir::program::ExportedFn {
            name: name.clone(),
            module: module_path(scope, mod_id),
            params,
            ret,
            local,
            scope: None,
            is_async,
            host: None,
            type_params: 0,
            // the capability, laid by the declaring side: the
            // engine tree's own rows of a module its manifest
            // declares a key for (the gated surface)
            gated,
            linkage,
        });
    }
}

/// The package's own host rows: the PUB rows lay their export rows —
/// `host` carries the registration name (`pkg::path::name`), the
/// linkage flags the row family, and the checker-facing `params`
/// are the VALUE signature (the declared type parameters ride
/// `type_params`; the call site prepends one linked type id per
/// parameter — the host-row convention). A narrower vis stays
/// intra-package: the thunk exists, the export row does not.
fn lay_host_export_rows(
    scope: &PkgScope,
    types: &Types,
    hosts: &HostRows,
    exports: &mut ModuleExports,
) {
    for HostRowEntry {
        row,
        sig,
        module,
        leaf,
        fid,
        ..
    } in &hosts.rows
    {
        if !row.is_pub {
            continue;
        }
        let (params, ret) = sig.clone();
        let value_params = params[row.type_params..].to_vec();
        // the usable NAME is the leaf (`leaf` — looked up once in
        // `host::lay`); `module` is the row's path and
        // `host` is the FULL registration key (`pkg::path::name`) —
        // the embedder's binding name
        let leaf_name = scope.any_label(types, *leaf);
        let reg_name = row.full_name(scope.own_spec().pkg());
        let gated = scope.capability(*module);
        exports.funcs.push(rut_ir::program::ExportedFn {
            name: leaf_name,
            module: module_path(scope, *module),
            params: value_params,
            ret,
            local: *fid,
            scope: None,
            is_async: row.is_async,
            type_params: row.type_params as u32,
            gated,
            host: Some(reg_name.into_boxed_str()),
            linkage: rut_ir::program::Linkage::Host,
        });
    }
}

/// The `pub use` const re-exports, laid as export rows spelled by
/// the importing file's mod path — the re-exported const's own
/// spelling on this pkg's exports (the consumer's `math::PI` and
/// the dep-module tree both read it).
fn lay_reexport_consts(
    scope: &PkgScope,
    consts: Vec<(ModuleId, rut_ir::Name, TypeId, u64)>,
    exports: &mut ModuleExports,
) {
    for (file, row_name, ty, bits) in consts {
        exports.consts.push(rut_ir::program::ExportedConst {
            name: row_name,
            module: module_path(scope, file),
            ty,
            bits,
        });
    }
}

/// One `pub use` re-export list (v27): the same lay as the consts,
/// one row per (importing file's mod path, bound leaf), sorted so
/// the pack's bytes never depend on the dep iteration order.
/// `scope` / `owner` ride the row verbatim: the DECLARING package's
/// identity. The sort key and the dedup predicate are today's,
/// verbatim; `lay` spells the kind's row onto the exports.
fn lay_reexport_rows<T, K: Ord>(
    scope: &PkgScope,
    types: &Types,
    mut rows: Vec<(ModuleId, IdentId, T)>,
    mut key: impl FnMut(&PkgScope, &Types, &(ModuleId, IdentId, T)) -> K,
    mut dedup: impl FnMut(&(ModuleId, IdentId, T), &(ModuleId, IdentId, T)) -> bool,
    mut lay: impl FnMut(&PkgScope, &Types, (ModuleId, IdentId, T)),
) {
    rows.sort_by_cached_key(|row| key(scope, types, row));
    rows.dedup_by(|a, b| dedup(a, b));
    for row in rows {
        lay(scope, types, row);
    }
}

/// Inherent-method rows: one row
/// per struct with exported methods — a plain struct's row binds
/// the compiled fn ids; a generic struct's row spells the
/// TEMPLATE (placeholder `#<param>` signatures, fn local zero),
/// and the consumer substitutes per instantiation and the emitter
/// emits the bodies beside the owner. Method visibility is the pub law — `pub fn` crosses,
/// plain `fn` is module-private; async and generic METHODS cross in
/// no export row (call-site shapes).
fn lay_inherent_rows(
    scope: &PkgScope,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
) -> Vec<rut_ir::program::ExportedInherent> {
    let mut rows = Vec::new();
    let decls: Vec<(IdentId, crate::pkg::scope::DataDecl)> = scope.datas_iter().collect();
    for (dname, d) in decls {
        if d.methods.is_empty() {
            continue;
        }
        // the exports' signatures resolve in the TYPE's module — the
        // filed decl's own file, an explicit argument to every
        // question below
        let m = d.node.file;
        // the struct's template substitution: each generic parameter
        // spells its `#<param>` placeholder row, `Self` — for a
        // GENERIC struct — its own `#Self` placeholder (the
        // consumer's receiver instantiation substitutes it; a
        // plain struct's `Self` is the struct's own row, which
        // resolves through the carried block). `resolve_sig_ty`
        // binds `Self` at any structural depth.
        let generic = !d.generics.is_empty();
        let self_ph = if generic {
            Some(types.param_placeholder(
                d.node.map(|r| r.any()),
                rut_ir::Name::new(sym::SELF_TY, "Self"),
            ))
        } else {
            None
        };
        let env: Vec<(rut_ir::Name, TypeId)> = d
            .generics
            .iter()
            .cloned()
            .map(|p| {
                (
                    p.clone(),
                    types.param_placeholder(d.node.map(|r| r.any()), p),
                )
            })
            .collect();
        let mut methods = Vec::new();
        for (mname, mnode) in &d.methods {
            let md = mnode.get(scope.files());
            let exported = md.vis() == Some(rut_ast::Vis::Pub);
            // GENERIC methods cross too: the row carries the method's
            // own generic parameters, and the call site substitutes
            // before the emitter emits the bodies
            if !exported || md.is_async() {
                continue;
            }
            let method_generic = !md.generics.is_empty();
            // a generic method's signature resolves under ITS OWN
            // placeholder env layered on the struct's (the struct env for
            // the receiver's `Self`, the method env for its parameters)
            let mut menv = env.clone();
            menv.extend(md.generics.iter().map(|p| {
                let name = scope.ir_name(m, *p);
                (
                    name.clone(),
                    types.param_placeholder(mnode.map(|h| h.any()), name),
                )
            }));
            let self_ty = self_ph.unwrap_or(d.ty);
            // the FULL signature — the receiver IS params[0] (the
            // one-signature law): spelled as the struct's self row (the
            // struct's own row for a plain struct, the `#Self`
            // placeholder for a generic — the same spelling `Self`
            // resolves to everywhere else in the row)
            let mut params = Vec::new();
            for &p in md.params.iter() {
                match p {
                    rut_ast::ParamRef::SelfParam(_) => params.push(self_ty),
                    rut_ast::ParamRef::Param(ph) => match ph.get(scope.ast(m)).ty {
                        Some(t) => params.push(types.resolve(
                            build,
                            scope,
                            names,
                            emit,
                            m,
                            t,
                            &menv,
                            Some(self_ty),
                        )),
                        None => params.push(TY_I32),
                    },
                    _ => params.push(TY_I32),
                }
            }
            let ret = md
                .ret
                .map(|r| types.resolve(build, scope, names, emit, m, r, &menv, Some(self_ty)))
                .unwrap_or(TY_NIL);
            // a plain non-generic method's fn id: the eager struct-method
            // roots compiled it; a generic struct's or generic method's
            // body is per instantiation — zero, the emitter carries it
            let local = if generic || method_generic {
                0
            } else {
                build
                    .fid_of(&Inst::plain(FnKey::Method {
                        data: scope.any_label(types, dname),
                        name: mname.clone(),
                    }))
                    .unwrap_or(0)
            };
            methods.push(rut_ir::program::ExportedMethod {
                name: mname.clone(),
                params,
                ret,
                local,
                // the designated-slot marker crosses with the exports (the
                // consumer's disposal path reads it): the checker
                // validated the closed set at collect
                marker: marker_code(md.marker().map(|w| w.ident)),
                generics: if method_generic {
                    md.generics
                        .iter()
                        .map(|g| rut_ir::Name::new(g.ident, scope.spelling(m, *g)))
                        .collect()
                } else {
                    vec![]
                },
            });
        }
        if methods.is_empty() {
            continue;
        }
        rows.push(rut_ir::program::ExportedInherent {
            target: d.ty,
            methods,
        });
    }
    rows
}

/// Exported GENERIC fns: names +
/// placeholder signatures — the bodies exist per argument list, so
/// nothing compiles here; the consumer asks the emitter and the body
/// is emitted beside its owner. A module's generic rides
/// MOD-QUALIFIED like every module fn.
fn lay_generic_fns(
    scope: &PkgScope,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
) -> Vec<rut_ir::program::ExportedGenericFn> {
    let mut rows = Vec::new();
    let nodes: Vec<(rut_ir::Name, crate::filed::InFile<Handle<rut_ast::FnNode>>)> =
        scope.fn_nodes_iter().collect();
    for (name, node) in nodes {
        if !exported_pub_fn(scope, node) {
            continue;
        }
        let fd = node.get(scope.files());
        // a host row crosses through its own export row (the host lay
        // above) — never this lane
        if matches!(fd.linkage(), rut_ast::Linkage::Host) {
            continue;
        }
        if fd.generics.is_empty() || fd.is_async() {
            continue;
        }
        // the placeholder signature resolves in the fn's module
        let mod_id = scope.mod_of(node.span(scope.files()));
        let module = module_path(scope, mod_id);
        // the placeholder substitution: each generic parameter spells
        // its `#<param>` row (interned BEFORE the type snapshot below
        // carries it)
        let env: Vec<(rut_ir::Name, TypeId)> = fd
            .generics
            .iter()
            .map(|p| {
                let name = scope.ir_name(mod_id, *p);
                (
                    name.clone(),
                    types.param_placeholder(node.map(|h| h.any()), name),
                )
            })
            .collect();
        let args: Vec<TypeId> = fd
            .params
            .iter()
            .map(|&p| match p {
                rut_ast::ParamRef::Param(ph) => match ph.get(scope.ast(mod_id)).ty {
                    Some(t) => types.resolve(build, scope, names, emit, mod_id, t, &env, None),
                    None => TY_I32,
                },
                _ => TY_I32,
            })
            .collect();
        let ret = fd
            .ret
            .map(|r| types.resolve(build, scope, names, emit, mod_id, r, &env, None))
            .unwrap_or(TY_NIL);
        let row_name = name.clone();
        let gated = scope.capability(mod_id);
        rows.push(rut_ir::program::ExportedGenericFn {
            name: row_name,
            module,
            params: fd
                .generics
                .iter()
                .map(|g| rut_ir::Name::new(g.ident, scope.spelling(mod_id, *g)))
                .collect(),
            args,
            ret,
            owner: None,
            // the fns lay's twin: the capability, laid by the
            // declaring side
            gated,
        });
    }
    rows
}

/// The GENERIC ifaces' declaration descriptors: the placeholder
/// instantiation of each (`IntoFlow<#E>`-shaped) — minted BEFORE the
/// type snapshot so the descriptor's structural rows (`Flow<#E>`,
/// the fn-typed field spellings) ride the carried block. The trait
/// rows read these ids.
fn lay_generic_traits(
    scope: &PkgScope,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
) -> Vec<(IdentId, u32, usize)> {
    let mut generic_trait_rows: Vec<(IdentId, u32, usize)> = Vec::new();
    let decls: Vec<(IdentId, u32, Vec<rut_ir::Name>, InFile<ItemRef>)> = scope
        .iface_decls_of()
        .iter()
        .map(|(n, i)| (*n, i.id, i.generics.clone(), i.node))
        .collect();
    for (name, id, generics, node) in decls {
        if id != u32::MAX {
            continue;
        }
        // the trait's signatures resolve in ITS module — the mint
        // derives the file from the filed decl itself; the placeholder
        // arguments are ids, so the ask is file-free at this call
        let ph_args: Vec<TypeId> = generics
            .iter()
            .cloned()
            .map(|g| types.param_placeholder(node.map(|r| r.any()), g))
            .collect();
        let ph_id = types.mk_iface_inst(build, scope, names, emit, name, ph_args);
        generic_trait_rows.push((name, ph_id, generics.len()));
    }
    generic_trait_rows
}

/// The carried types: every loaded non-boot block, rows verbatim
/// (so `(scope, local)` ids and field layouts resolve in a using
/// module) + the exported names. The inherent rows above ran FIRST:
/// its template signature rows (`#<param>`, `#Self`, their structural
/// spellings) are interned before this snapshot carries them. Used
/// blocks ride in scope order, the package's OWN block closes the list
/// — the consumer reads the own scope off the last row.
fn snapshot_type_blocks(scope_id: rut_ir::ScopeId, types: &Types, exports: &mut ModuleExports) {
    let mut blocks: Vec<(rut_ir::ScopeId, Vec<rut_ir::types::RutType>)> = types
        .table()
        .blocks
        .iter()
        .enumerate()
        .filter(|&(s, _)| s != rut_ir::BOOT_SCOPE as usize && s != scope_id as usize)
        .filter_map(|(s, b)| b.as_ref().map(|b| (s as rut_ir::ScopeId, b.rows.clone())))
        .collect();
    // the package's OWN block closes the list — `own_scope` reads it
    // back as the last row, which stays unambiguous even when blocks
    // are empty (a pkg with no own types ties the list at the used
    // blocks)
    if let Some(own) = types
        .table()
        .blocks
        .get(scope_id as usize)
        .and_then(|b| b.as_ref())
    {
        blocks.push((scope_id, own.rows.clone()));
    }
    exports.type_blocks = blocks;
}

/// The type block's interface-object references: each carried
/// `[interface] ..` row names an interface-table index the consumer's
/// `use_types` remaps through the interface map. EVERY referenced
/// id must ride — the per-argument-list INST DESCRIPTORS of
/// generic ifaces AND bare base declarations alike: a carried row
/// crosses with ids in THIS package's private numbering (this package's
/// own `use_types` already remapped the original exporter's ids
/// into it), so a referenced id the exports do not re-declare
/// lands in the consumer unmapped — a stale index that names
/// whatever interface sits at that position in the consumer's
/// table, silently mistyping every signature that mentions it.
/// (Re-declared base rows are safe at link: the global iface
/// table dedups by name and only checks member agreement.)
fn lay_carried_ifaces(scope: &PkgScope, types: &Types, exports: &mut ModuleExports) {
    let mut inst_traits: Vec<u32> = Vec::new();
    for d in exports.type_blocks.iter().flat_map(|(_, rows)| rows) {
        if let rut_ir::types::TyKind::IfaceObj { iface_id, .. } = d.kind {
            if iface_id == u32::MAX || inst_traits.contains(&iface_id) {
                continue;
            }
            if types.ifaces().get(iface_id as usize).is_none() {
                continue;
            }
            // this package's OWN declarations export through the decl
            // lane below (with their true generics count) —
            // re-exporting them here would double-declare the local
            // and the two registrations would split the consumer's
            // identity for one interface
            if scope
                .iface_decls_of()
                .iter()
                .any(|(_, info)| info.id == iface_id)
            {
                continue;
            }
            inst_traits.push(iface_id);
        }
    }
    for tid in inst_traits {
        let Some(row) = types.ifaces().get(tid as usize) else {
            continue;
        };
        if exports.ifaces.iter().any(|t| t.local == tid) {
            continue;
        }
        // a re-declared BARE base row carries the base's true
        // generics count (the distinct `#`-leaves across its
        // placeholder signatures — the crossing template law): a
        // consumer that binds THIS row (the declaring record not
        // yet seen, or never — the transitive shape) type-checks
        // `Base<args>` spellings against it. Inst descriptors keep
        // the historical 0 (they never bind a name).
        exports.ifaces.push(rut_ir::program::ExportedIface {
            local: tid,
            name: row.name.clone(),
            base: row.base,
            args: row.args.clone(),
            generics: row.generics,
            methods: row.methods.clone(),
        });
    }
}

/// The exported types: every declared struct, enum and alias as a
/// row keyed by the exporter's `(scope, local)` — a single-target
/// alias adds a row keyed by the TARGET's id (importers need zero
/// changes, cross-module transparency by construction); union
/// aliases stay module-local. A boot target (`pub type Meters =
/// i64;`) keeps the shared boot scope — its id needs no rebase.
fn lay_type_exports(scope: &PkgScope, types: &Types, exports: &mut ModuleExports) {
    for (name, d) in scope.datas_iter() {
        exports.type_exports.push(rut_ir::program::ExportedType {
            name: scope.any_label(types, name),
            module: Box::default(),
            local: d.ty.local_id(),
            is_generic: !d.generics.is_empty(),
            params: if d.generics.is_empty() {
                Vec::new()
            } else {
                d.generics.clone()
            },
            scope: None,
            owner: None,
            impls: d.impls_cross.clone(),
            // the capability, laid by the declaring side (the
            // struct's own module)
            gated: scope.capability(scope.mod_of(d.node.span(scope.files()))),
            linkage: ir_linkage(d.linkage),
        });
    }
    for (name, e) in scope.enums_iter() {
        exports.type_exports.push(rut_ir::program::ExportedType {
            name: scope.any_label(types, name),
            module: Box::default(),
            local: e.ty.local_id(),
            is_generic: false,
            params: Vec::new(),
            scope: None,
            owner: None,
            impls: Vec::new(),
            // the struct lay's twin (the enum's own module)
            gated: scope.capability(scope.mod_of(e.node.span(scope.files()))),
            linkage: rut_ir::program::Linkage::Plain,
        });
    }
    for (name, ty) in scope.alias_exports(types) {
        let ty_scope = ty.scope_id();
        let mod_id = scope
            .alias_row(name)
            .map(|a| scope.mod_of(a.node.span(scope.files())))
            .unwrap_or(ModuleId::ROOT);
        exports.type_exports.push(rut_ir::program::ExportedType {
            name: scope.any_label(types, name),
            module: Box::default(),
            local: ty.local_id(),
            is_generic: false,
            params: Vec::new(),
            scope: (ty_scope == rut_ir::BOOT_SCOPE).then_some(ty_scope),
            owner: None,
            impls: Vec::new(),
            // the struct lay's twin (the alias decl's own module)
            gated: scope.capability(mod_id),
            linkage: rut_ir::program::Linkage::Plain,
        });
    }
}

/// The iface rows: declared ifaces with their
/// resolved signatures, keyed by the exporter's interface-table
/// index (`local`) — the key the carried `[interface] ..` descriptors
/// reference. Generic ifaces instantiate per argument list where
/// they are declared (their methods are per-inst, so the base
/// row carries none) but the DECLARATION itself crosses: a
/// consumer binds the trait's parameterized impls (`impl
/// Readable<T> for Source<T>`) through it.
fn lay_iface_rows(
    scope: &PkgScope,
    types: &Types,
    exports: &mut ModuleExports,
    generic_trait_rows: Vec<(IdentId, u32, usize)>,
) {
    let trait_decls_snapshot: Vec<(IdentId, u32, Vec<rut_ir::Name>)> = scope
        .iface_decls_of()
        .iter()
        .map(|(n, i)| (*n, i.id, i.generics.clone()))
        .collect();
    for (name, id, generics) in &trait_decls_snapshot {
        if *id == u32::MAX {
            // a GENERIC trait's declaration row: the placeholder
            // instantiation's descriptor is the row that crosses —
            // `local` names a real trait-table entry (the reader
            // validates it) whose method signatures spell the
            // trait's `#<param>` placeholder leaves, so the consumer
            // binds the shape its dispatch and emission need.
            // The name stays the clean trait name — the consumer's
            // use-gate binding, not a nameless inst-descriptor row.
            // (The mint itself ran BEFORE the type snapshot — the
            // `generic_trait_rows` pass above.)
            let Some(&(_, ph_id, generics_len)) =
                generic_trait_rows.iter().find(|(n, _, _)| n == name)
            else {
                continue;
            };
            exports.ifaces.push(rut_ir::program::ExportedIface {
                local: ph_id,
                name: scope.any_label(types, *name),
                base: *name,
                args: types.ifaces()[ph_id as usize].args.clone(),
                generics: generics_len,
                methods: types.ifaces()[ph_id as usize].methods.clone(),
            });
            continue;
        }
        if *id as usize >= types.ifaces().len() {
            continue;
        }
        exports.ifaces.push(rut_ir::program::ExportedIface {
            local: *id,
            name: scope.any_label(types, *name),
            base: *name,
            args: types.ifaces()[*id as usize].args.clone(),
            generics: generics.len(),
            methods: types.ifaces()[*id as usize].methods.clone(),
        });
    }
}

/// ---- the package's own `pub use` re-exports ----------------------
/// A module's `pub` decl crosses on the exports MOD-QUALIFIED
/// (`codec::panic`, `stacktrace::StackTrace`). A root `pub use
/// stacktrace::{ StackTrace }` lays the ROOT spelling on the same
/// exports — the name a consumer's `use builtin::{ StackTrace }`
/// binds. The rows are clones of the declaring module's rows, never
/// re-compiled. The rows walk the use index's own-package `pub use`
/// bindings — the ONE walk of the use items, the `run` local handed
/// in; no stage re-walks the `use` items.
pub(crate) fn finish(
    mut exports: ModuleExports,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    scope: &PkgScope,
    types: &mut Types,
    build: &mut Build,
) -> ModuleExports {
    let scope_id = types.table().scope;
    let uses = scope.use_index();
    // First, a `pub const` whose initializer folds to an f64 literal
    // is an export const (the export-const law: literals only).
    lay_const_literals(scope, names, emit, types, build, &mut exports);
    // the own-use re-export rows: one per (importing file, leaf) a
    // `pub use` wrote, keyed by the own-use ledger the graph validated
    for (file, leaf, target) in uses.own_pub_uses(scope.files()) {
        let leaf_name = scope.any_label(types, leaf);
        let file_module = module_path(scope, file);
        let target_module = module_path(scope, target);
        // fns
        if let Some(mut row) = lay_own_reexport_rows(
            &exports.funcs,
            leaf,
            leaf_name.clone(),
            &target_module,
            &file_module,
            |f, leaf, module| f.name.id == leaf && &*f.module == module,
            |f, leaf_name, module| f.name == *leaf_name && &*f.module == module,
        ) {
            row.name = leaf_name.clone();
            row.module = file_module.clone();
            exports.funcs.push(row);
        }
        // generic fns
        if let Some(mut row) = lay_own_reexport_rows(
            &exports.fn_generics,
            leaf,
            leaf_name.clone(),
            &target_module,
            &file_module,
            |f, leaf, module| f.name.id == leaf && &*f.module == module,
            |f, leaf_name, module| f.name == *leaf_name && &*f.module == module,
        ) {
            row.name = leaf_name.clone();
            row.module = file_module.clone();
            exports.fn_generics.push(row);
        }
        // consts
        if let Some(mut row) = lay_own_reexport_rows(
            &exports.consts,
            leaf,
            leaf_name.clone(),
            &target_module,
            &file_module,
            |c, leaf, module| c.name.id == leaf && &*c.module == module,
            |c, leaf_name, module| c.name == *leaf_name && &*c.module == module,
        ) {
            row.name = leaf_name.clone();
            row.module = file_module.clone();
            exports.consts.push(row);
        }
        // types (+ their inherent rows)
        if let Some(mut row) = lay_own_reexport_rows(
            &exports.type_exports,
            leaf,
            leaf_name.clone(),
            &target_module,
            &file_module,
            |t, leaf, module| t.name.id == leaf && &*t.module == module,
            |t, leaf_name, module| t.name == *leaf_name && &*t.module == module,
        ) {
            let ty_id = TypeId::pack(row.scope.unwrap_or(scope_id), row.local);
            row.name = leaf_name;
            row.module = file_module;
            exports.type_exports.push(row);
            for ih in exports
                .inherents
                .iter()
                .filter(|ih| ih.target == ty_id)
                .cloned()
                .collect::<Vec<_>>()
            {
                exports.inherents.push(ih);
            }
        }
    }
    exports
}

/// A `pub const` whose initializer folds to an f64 literal is an
/// export const (the export-const law: literals only) — the root
/// spelling on the same exports.
fn lay_const_literals(
    scope: &PkgScope,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    exports: &mut ModuleExports,
) {
    for (name, ty, init, vis) in scope.module_consts_of().to_vec() {
        if vis != rut_ast::Vis::Pub {
            continue;
        }
        let mod_id = scope.mod_of(init.span(scope.files()));
        let mod_module = module_path(scope, mod_id);
        // the annotation is the const's own file's node — resolved there
        let ty_id = ty
            .map(|t| types.resolve(build, scope, names, emit, t.file, t.value, &[], None))
            .unwrap_or(TY_F64);
        if ty_id != TY_F64 {
            continue;
        }
        // the FILED read: the init rides its own file's tree
        let Some(bits) = crate::host::const_lit_bits(scope.files().ast(init.file), init.value)
        else {
            continue;
        };
        let row_name = name.clone();
        if exports
            .consts
            .iter()
            .any(|c| c.name == row_name && c.module == mod_module)
        {
            continue;
        }
        exports.consts.push(rut_ir::program::ExportedConst {
            name: row_name,
            module: mod_module,
            ty: TY_F64,
            bits,
        });
    }
}

/// A module's export path — the segments as the exports spell them.
fn module_path(scope: &PkgScope, m: ModuleId) -> Box<[Box<str>]> {
    scope
        .modules()
        .segments(m)
        .into_iter()
        .map(Box::from)
        .collect()
}

/// One own `pub use` re-export lay: the declaring row found by today's
/// `find` pair, answered cloned when today's `any` pair finds no row
/// already carrying the re-export's own spelling — both predicates
/// today's, verbatim; the row's own rewrite is the caller's.
fn lay_own_reexport_rows<T: Clone>(
    rows: &[T],
    leaf: IdentId,
    leaf_name: rut_ir::Name,
    target_module: &[Box<str>],
    file_module: &[Box<str>],
    find: impl Fn(&T, IdentId, &[Box<str>]) -> bool,
    laid: impl Fn(&T, &rut_ir::Name, &[Box<str>]) -> bool,
) -> Option<T> {
    let row = rows.iter().find(|f| find(f, leaf, target_module))?;
    if rows.iter().any(|f| laid(f, &leaf_name, file_module)) {
        return None;
    }
    Some(row.clone())
}
