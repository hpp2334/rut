//! The unit's export rows, laid in one fixed order: `lay_exports` is
//! the SNAPSHOT — the seam; every stage above its type-block read is
//! seed-independent and mints the positional ids other units bind —
//! beside the unit's own `pub use` re-exports laid over the finished
//! rows.
use rut_ir::program::ModuleExports;
use rut_ir::types::{TypeId, TY_F64, TY_I32, TY_NIL};
use rut_ir::{sym, IdentId};

use crate::module_tree::ModuleId;
use crate::pkg::state::{Ctx, FnKey, Inst};
use crate::pkg::uses::UseIndex;

use super::imports::Bound;
use super::pipeline::HostRows;
use super::PkgCompiler;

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

impl<'a> PkgCompiler<'a> {
    /// THE SNAPSHOT — the unit's export rows, laid in one fixed order.
    /// Every stage above the type-block read is seed-independent and
    /// mints ids other units bind (four of the seven intern rows), so
    /// none may move or swap; the read of `ctx.types.blocks` closes
    /// the minting half and the last three lay what the block carries.
    pub(super) fn lay_exports(&mut self, bound: &Bound, hosts: &HostRows) -> ModuleExports {
        let mut exports = ModuleExports::default();
        self.lay_exported_fns(&mut exports);
        self.lay_host_export_rows(hosts, &mut exports);
        // the binding's `pub use` re-export rows, laid by kind — the
        // record's vectors, sorted and deduped below
        self.lay_reexport_consts(bound.reexports.consts.clone(), &mut exports);
        self.lay_reexport_rows(
            bound.reexports.fns.clone(),
            |ctx, (f, n, _)| (ctx.mods.key(*f), ctx.any_text(*n).to_string()),
            |a, b| a.0 == b.0 && a.1 == b.1,
            |uc, (file, leaf, mut row)| {
                row.name = uc.ctx.any_label(leaf);
                row.module = uc.module_path(file);
                exports.funcs.push(row);
            },
        );
        self.lay_reexport_rows(
            bound.reexports.generic_fns.clone(),
            |ctx, (f, n, _)| (ctx.mods.key(*f), ctx.any_text(*n).to_string()),
            |a, b| a.0 == b.0 && a.1 == b.1,
            |uc, (file, leaf, mut row)| {
                row.name = uc.ctx.any_label(leaf);
                row.module = uc.module_path(file);
                exports.fn_generics.push(row);
            },
        );
        self.lay_reexport_rows(
            bound.reexports.types.clone(),
            |ctx, (f, n, _)| (ctx.mods.key(*f), ctx.any_text(*n).to_string()),
            |a, b| a.0 == b.0 && a.1 == b.1,
            |uc, (file, leaf, mut row)| {
                row.name = uc.ctx.any_label(leaf);
                row.module = uc.module_path(file);
                exports.type_exports.push(row);
            },
        );
        // the inherents' three-key sort: (file, leaf text, target) — the
        // rows carry the declaring unit's identity and lay verbatim
        self.lay_reexport_rows(
            bound.reexports.inherents.clone(),
            |ctx, (f, n, ih)| (*f, ctx.any_text(*n).to_string(), ih.target),
            |a, b| a.0 == b.0 && a.1 == b.1 && a.2.target == b.2.target,
            |_, (_, _, row)| exports.inherents.push(row),
        );
        self.lay_inherent_rows(&mut exports);
        self.lay_generic_fns(&mut exports);
        let generic_trait_rows = self.lay_generic_traits();
        self.snapshot_type_blocks(&mut exports);
        self.lay_carried_ifaces(&mut exports);
        self.lay_type_exports(&mut exports);
        self.lay_iface_rows(&mut exports, generic_trait_rows);
        exports
    }

    /// Exports: every `pub` fn + its signature, for using modules.
    /// The async rows carry the REAL `is_async` (plan10 phase 3): the
    /// woven body's ABI is the frame alone, so the row's signature
    /// re-resolves off the DECL in the fn's own module — the ANSWER
    /// type on the row (the host-row convention) — and `local` names
    /// the start wrapper the importer's call aims at (an async export
    /// mints its wrapper HERE). A sync row keeps reading the compiled
    /// FuncCode verbatim.
    fn lay_exported_fns(&mut self, exports: &mut ModuleExports) {
        let pub_exports = self.ctx.exports.clone();
        for (name, _) in &pub_exports {
            if let Some(&fid) = self
                .ctx
                .inst_map
                .get(&Inst::plain(FnKey::Free(name.clone())))
            {
                if let Some(f) = self.ctx.funcs.get(fid as usize).cloned() {
                    let node = self
                        .ctx
                        .fn_nodes
                        .iter()
                        .find(|(n, _)| n == name)
                        .map(|(_, n)| *n);
                    let is_async = node
                        .map(|n| n.get(self.ctx.files).is_async())
                        .unwrap_or(false);
                    // a module's fn rides the exports MOD-QUALIFIED
                    // (`math::sqrt`, the host rows' `net::connect`
                    // convention): the consumer's qualified uses and
                    // dep-module paths match the composed spelling; a
                    // root fn stays bare (flat pkgs byte-identical)
                    let mod_id = node
                        .map(|n| self.ctx.mod_of(n.span(self.ctx.files)))
                        .unwrap_or(ModuleId::ROOT);
                    let row_name = name.clone();
                    let (params, ret, local) = if is_async {
                        let n = node.expect("an async export has its decl node");
                        let fd = n.get(self.ctx.files);
                        let (ps, r) = self.ctx.in_mod(mod_id, |ctx| {
                            let mut ps = Vec::new();
                            for &p in &fd.params {
                                let t = match p {
                                    rut_ast::ParamRef::Param(ph) => ph.get(ctx.ast()).ty,
                                    _ => None,
                                };
                                match t {
                                    Some(t) => ps.push(ctx.resolve_type(t, &[])),
                                    None => ps.push(TY_I32),
                                }
                            }
                            let r = fd.ret.map(|r| ctx.resolve_type(r, &[])).unwrap_or(TY_NIL);
                            (ps, r)
                        });
                        let start = self.ctx.ensure_async_start(name.id, fid, ps.clone(), r);
                        (ps, r, start)
                    } else {
                        (f.params.clone(), f.ret, fid)
                    };
                    let linkage = node
                        .map(|n| ir_linkage(n.get(self.ctx.files).linkage()))
                        .unwrap_or(rut_ir::program::Linkage::Plain);
                    let gated = self.ctx.capability(mod_id);
                    exports.funcs.push(rut_ir::program::ExportedFn {
                        name: row_name,
                        module: self.module_path(mod_id),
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
        }
    }

    /// The unit's own host rows: the PUB rows lay their export rows —
    /// `host` carries the registration name (`pkg::path::name`), the
    /// linkage flags the row family, and the checker-facing `params`
    /// are the VALUE signature (the declared type parameters ride
    /// `type_params`; the call site prepends one linked type id per
    /// parameter — the host-row convention). A narrower vis stays
    /// intra-package: the thunk exists, the export row does not.
    fn lay_host_export_rows(&mut self, hosts: &HostRows, exports: &mut ModuleExports) {
        for (row, sig, module, _id, fid) in &hosts.rows {
            if !row.is_pub {
                continue;
            }
            let (params, ret) = sig;
            let value_params = params[row.type_params..].to_vec();
            // the usable NAME is the leaf; `module` is the row's path and
            // `host` is the FULL registration key (`pkg::path::name`) —
            // the embedder's binding name
            let leaf_id = self
                .ctx
                .lookup_name(&row.name)
                .unwrap_or_else(|| self.ctx.intern(&row.name));
            let leaf_name = self.ctx.any_label(leaf_id);
            let reg_name = row.full_name(self.ctx.own_spec.pkg());
            let gated = self.ctx.capability(*module);
            exports.funcs.push(rut_ir::program::ExportedFn {
                name: leaf_name,
                module: self.module_path(*module),
                params: value_params,
                ret: *ret,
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
        &mut self,
        consts: Vec<(ModuleId, rut_ir::Name, TypeId, u64)>,
        exports: &mut ModuleExports,
    ) {
        for (file, row_name, ty, bits) in consts {
            exports.consts.push(rut_ir::program::ExportedConst {
                name: row_name,
                module: self.module_path(file),
                ty,
                bits,
            });
        }
    }

    /// One `pub use` re-export list (v27): the same lay as the consts,
    /// one row per (importing file's mod path, bound leaf), sorted so
    /// the pack's bytes never depend on the dep iteration order.
    /// `scope` / `owner` ride the row verbatim: the DECLARING unit's
    /// identity. The sort key and the dedup predicate are today's,
    /// verbatim; `lay` spells the kind's row onto the exports.
    fn lay_reexport_rows<T, K: Ord>(
        &mut self,
        mut rows: Vec<(ModuleId, IdentId, T)>,
        mut key: impl FnMut(&Ctx<'a>, &(ModuleId, IdentId, T)) -> K,
        mut dedup: impl FnMut(&(ModuleId, IdentId, T), &(ModuleId, IdentId, T)) -> bool,
        mut lay: impl FnMut(&mut Self, (ModuleId, IdentId, T)),
    ) {
        let ctx: &Ctx<'a> = &self.ctx;
        rows.sort_by_cached_key(|row| key(ctx, row));
        rows.dedup_by(|a, b| dedup(a, b));
        for row in rows {
            lay(self, row);
        }
    }

    /// Inherent-method rows (the linkable-structs phase): one row
    /// per struct with exported methods — a plain struct's row binds
    /// the compiled fn ids; a generic struct's row spells the
    /// TEMPLATE (placeholder `#<param>` signatures, fn local zero),
    /// and the consumer substitutes per instantiation and requests
    /// the bodies. Method visibility is the pub law — `pub fn` crosses,
    /// plain `fn` is module-private; async and generic METHODS cross in
    /// no export row (call-site shapes).
    fn lay_inherent_rows(&mut self, exports: &mut ModuleExports) {
        for (dname, d) in self.ctx.datas.clone() {
            if d.methods.is_empty() {
                continue;
            }
            // the exports' signatures resolve in the TYPE's module; the
            // window closes only when the row lays — today's shape,
            // kept for the byte law (a struct whose methods all stay
            // private leaves the window open)
            let saved_mod = self.ctx.cur_mod;
            self.ctx.enter(d.node.file);
            // the struct's template substitution: each generic parameter
            // spells its `#<param>` placeholder row, `Self` — for a
            // GENERIC struct — its own `#Self` placeholder (the
            // consumer's receiver instantiation substitutes it; a
            // plain struct's `Self` is the struct's own row, which
            // resolves through the carried block). `resolve_sig_ty`
            // binds `Self` at any structural depth.
            let generic = !d.generics.is_empty();
            let self_ph = if generic {
                Some(
                    self.ctx
                        .param_placeholder(rut_ir::Name::new(sym::SELF_TY, "Self")),
                )
            } else {
                None
            };
            let env: Vec<(rut_ir::Name, TypeId)> = d
                .generics
                .iter()
                .cloned()
                .map(|p| (p.clone(), self.ctx.param_placeholder(p)))
                .collect();
            let mut methods = Vec::new();
            for (mname, mnode) in &d.methods {
                let md = mnode.get(self.ctx.files);
                let exported = md.vis() == Some(rut_ast::Vis::Pub);
                // GENERIC methods cross too: the row carries the method's
                // own generic parameters, the call site substitutes, and
                // the bodies ride the request machinery
                if !exported || md.is_async() {
                    continue;
                }
                let method_generic = !md.generics.is_empty();
                // a generic method's signature resolves under ITS OWN
                // placeholder env layered on the struct's (the struct env for
                // the receiver's `Self`, the method env for its parameters)
                let mut menv = env.clone();
                menv.extend(md.generics.iter().map(|p| {
                    (
                        self.ctx.ir_name(*p),
                        self.ctx.param_placeholder(self.ctx.ir_name(*p)),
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
                        rut_ast::ParamRef::Param(ph) => match ph.get(self.ctx.ast()).ty {
                            Some(t) => {
                                params.push(self.ctx.resolve_sig_ty(t, &menv, Some(self_ty)))
                            }
                            None => params.push(TY_I32),
                        },
                        _ => params.push(TY_I32),
                    }
                }
                let ret = md
                    .ret
                    .map(|r| self.ctx.resolve_sig_ty(r, &menv, Some(self_ty)))
                    .unwrap_or(TY_NIL);
                // a plain non-generic method's fn id: the eager struct-method
                // roots compiled it; a generic struct's or generic method's
                // body is per instantiation — zero, the request machinery
                // carries it
                let local = if generic || method_generic {
                    0
                } else {
                    self.ctx
                        .inst_map
                        .get(&Inst::plain(FnKey::Method {
                            data: self.ctx.any_label(dname),
                            name: mname.clone(),
                        }))
                        .copied()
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
                            .map(|g| rut_ir::Name::new(g.ident, self.ctx.spelling(*g)))
                            .collect()
                    } else {
                        vec![]
                    },
                });
            }
            if methods.is_empty() {
                continue;
            }
            exports.inherents.push(rut_ir::program::ExportedInherent {
                target: d.ty,
                methods,
            });
            self.ctx.cur_mod = saved_mod;
        }
    }

    /// Exported GENERIC fns (the linkable-structs phase): names +
    /// placeholder signatures — the bodies exist per argument list, so
    /// nothing compiles here; the consumer mints the mirror
    /// instantiation and requests the body from this pkg. A module's
    /// generic rides MOD-QUALIFIED like every module fn.
    fn lay_generic_fns(&mut self, exports: &mut ModuleExports) {
        for (name, node) in self.ctx.fn_nodes.clone() {
            let is_pub = self.ctx.exports.iter().any(|(n, _)| *n == name);
            if !is_pub {
                continue;
            }
            let fd = node.get(self.ctx.files);
            // a host row crosses through its own export row (the host lay
            // above) — never this lane
            if matches!(fd.linkage(), rut_ast::Linkage::Host) {
                continue;
            }
            if fd.generics.is_empty() || fd.is_async() {
                continue;
            }
            // the placeholder signature resolves in the fn's module
            let mod_id = self.ctx.mod_of(node.span(self.ctx.files));
            let module = self.module_path(mod_id);
            self.ctx.in_mod(mod_id, |ctx| {
                // the placeholder substitution: each generic parameter spells
                // its `#<param>` row (interned BEFORE the type snapshot below
                // carries it)
                let env: Vec<(rut_ir::Name, TypeId)> = fd
                    .generics
                    .iter()
                    .map(|p| (ctx.ir_name(*p), ctx.param_placeholder(ctx.ir_name(*p))))
                    .collect();
                let args: Vec<TypeId> = fd
                    .params
                    .iter()
                    .map(|&p| match p {
                        rut_ast::ParamRef::Param(ph) => match ph.get(ctx.ast()).ty {
                            Some(t) => ctx.resolve_sig_ty(t, &env, None),
                            None => TY_I32,
                        },
                        _ => TY_I32,
                    })
                    .collect();
                let ret = fd
                    .ret
                    .map(|r| ctx.resolve_sig_ty(r, &env, None))
                    .unwrap_or(TY_NIL);
                let row_name = name.clone();
                let gated = ctx.capability(mod_id);
                exports
                    .fn_generics
                    .push(rut_ir::program::ExportedGenericFn {
                        name: row_name,
                        module,
                        params: fd
                            .generics
                            .iter()
                            .map(|g| rut_ir::Name::new(g.ident, ctx.spelling(*g)))
                            .collect(),
                        args,
                        ret,
                        owner: None,
                        // the fns lay's twin: the capability, laid by the
                        // declaring side
                        gated,
                    });
            });
        }
    }

    /// The GENERIC ifaces' declaration descriptors: the placeholder
    /// instantiation of each (`IntoFlow<#E>`-shaped) — minted BEFORE the
    /// type snapshot so the descriptor's structural rows (`Flow<#E>`,
    /// the fn-typed field spellings) ride the carried block. The trait
    /// rows read these ids.
    fn lay_generic_traits(&mut self) -> Vec<(IdentId, u32, usize)> {
        let mut generic_trait_rows: Vec<(IdentId, u32, usize)> = Vec::new();
        let decls: Vec<(
            IdentId,
            u32,
            Vec<rut_ir::Name>,
            crate::filed::InFile<rut_ast::ItemRef>,
        )> = self
            .ctx
            .iface_decls
            .iter()
            .map(|(n, i)| (*n, i.id, i.generics.clone(), i.node))
            .collect();
        for (name, id, generics, inode) in decls {
            if id != u32::MAX {
                continue;
            }
            // the trait's signatures resolve in ITS module
            let module = self.ctx.mod_of(inode.span(self.ctx.files));
            let ph_id = self.ctx.in_mod(module, |ctx| {
                let ph_args: Vec<TypeId> = generics
                    .iter()
                    .cloned()
                    .map(|g| ctx.param_placeholder(g))
                    .collect();
                ctx.mk_iface_inst(name, ph_args)
            });
            generic_trait_rows.push((name, ph_id, generics.len()));
        }
        generic_trait_rows
    }

    /// The carried types: every mounted non-boot block, rows verbatim
    /// (so `(scope, local)` ids and field layouts resolve in a using
    /// module) + the exported names. The inherent rows above ran FIRST:
    /// its template signature rows (`#<param>`, `#Self`, their structural
    /// spellings) are interned before this snapshot carries them. Used
    /// blocks ride in scope order, the unit's OWN block closes the list
    /// — the consumer reads the own scope off the last row.
    fn snapshot_type_blocks(&self, exports: &mut ModuleExports) {
        let mut blocks: Vec<(rut_ir::ScopeId, Vec<rut_ir::types::RutType>)> = self
            .ctx
            .types
            .blocks
            .iter()
            .enumerate()
            .filter(|&(s, _)| s != rut_ir::BOOT_SCOPE as usize && s != self.scope as usize)
            .filter_map(|(s, b)| b.as_ref().map(|b| (s as rut_ir::ScopeId, b.rows.clone())))
            .collect();
        // the unit's OWN block closes the list — `own_scope` reads it
        // back as the last row, which stays unambiguous even when blocks
        // are empty (a pkg with no own types ties the list at the used
        // blocks)
        if let Some(own) = self
            .ctx
            .types
            .blocks
            .get(self.scope as usize)
            .and_then(|b| b.as_ref())
        {
            blocks.push((self.scope, own.rows.clone()));
        }
        exports.type_blocks = blocks;
    }

    /// The type block's interface-object references: each carried
    /// `[interface] ..` row names an interface-table index the consumer's
    /// `use_types` remaps through the interface map. EVERY referenced
    /// id must ride — the per-argument-list INST DESCRIPTORS of
    /// generic ifaces AND bare base declarations alike: a carried row
    /// crosses with ids in THIS unit's private numbering (this unit's
    /// own `use_types` already remapped the original exporter's ids
    /// into it), so a referenced id the exports do not re-declare
    /// lands in the consumer unmapped — a stale index that names
    /// whatever interface sits at that position in the consumer's
    /// table, silently mistyping every signature that mentions it.
    /// (Re-declared base rows are safe at link: the global iface
    /// table dedups by name and only checks member agreement.)
    fn lay_carried_ifaces(&self, exports: &mut ModuleExports) {
        let mut inst_traits: Vec<u32> = Vec::new();
        for d in exports.type_blocks.iter().flat_map(|(_, rows)| rows) {
            if let rut_ir::types::TyKind::IfaceObj { iface_id, .. } = d.kind {
                if iface_id == u32::MAX || inst_traits.contains(&iface_id) {
                    continue;
                }
                if self.ctx.ifaces.get(iface_id as usize).is_none() {
                    continue;
                }
                // this unit's OWN declarations export through the decl
                // lane below (with their true generics count) —
                // re-exporting them here would double-declare the local
                // and the two registrations would split the consumer's
                // identity for one interface
                if self
                    .ctx
                    .iface_decls
                    .iter()
                    .any(|(_, info)| info.id == iface_id)
                {
                    continue;
                }
                inst_traits.push(iface_id);
            }
        }
        for tid in inst_traits {
            let Some(row) = self.ctx.ifaces.get(tid as usize) else {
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
    fn lay_type_exports(&self, exports: &mut ModuleExports) {
        for (name, d) in &self.ctx.datas {
            exports.type_exports.push(rut_ir::program::ExportedType {
                name: self.ctx.any_label(*name),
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
                gated: self
                    .ctx
                    .capability(self.ctx.mod_of(d.node.span(self.ctx.files))),
                linkage: ir_linkage(d.linkage),
            });
        }
        for (name, e) in &self.ctx.enums {
            exports.type_exports.push(rut_ir::program::ExportedType {
                name: self.ctx.any_label(*name),
                module: Box::default(),
                local: e.ty.local_id(),
                is_generic: false,
                params: Vec::new(),
                scope: None,
                owner: None,
                impls: Vec::new(),
                // the struct lay's twin (the enum's own module)
                gated: self
                    .ctx
                    .capability(self.ctx.mod_of(e.node.span(self.ctx.files))),
                linkage: rut_ir::program::Linkage::Plain,
            });
        }
        for (name, ty) in self.ctx.alias_exports() {
            let scope = ty.scope_id();
            let mod_id = self
                .ctx
                .aliases
                .iter()
                .find(|a| a.name.id == name)
                .map(|a| self.ctx.mod_of(a.node.span(self.ctx.files)))
                .unwrap_or(ModuleId::ROOT);
            exports.type_exports.push(rut_ir::program::ExportedType {
                name: self.ctx.any_label(name),
                module: Box::default(),
                local: ty.local_id(),
                is_generic: false,
                params: Vec::new(),
                scope: (scope == rut_ir::BOOT_SCOPE).then_some(scope),
                owner: None,
                impls: Vec::new(),
                // the struct lay's twin (the alias decl's own module)
                gated: self.ctx.capability(mod_id),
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
        &self,
        exports: &mut ModuleExports,
        generic_trait_rows: Vec<(IdentId, u32, usize)>,
    ) {
        let trait_decls_snapshot: Vec<(IdentId, u32, Vec<rut_ir::Name>)> = self
            .ctx
            .iface_decls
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
                // binds the shape its dispatch and mirror requests need.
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
                    name: self.ctx.any_label(*name),
                    base: *name,
                    args: self.ctx.ifaces[ph_id as usize].args.clone(),
                    generics: generics_len,
                    methods: self.ctx.ifaces[ph_id as usize].methods.clone(),
                });
                continue;
            }
            if *id as usize >= self.ctx.ifaces.len() {
                continue;
            }
            exports.ifaces.push(rut_ir::program::ExportedIface {
                local: *id,
                name: self.ctx.any_label(*name),
                base: *name,
                args: self.ctx.ifaces[*id as usize].args.clone(),
                generics: generics.len(),
                methods: self.ctx.ifaces[*id as usize].methods.clone(),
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
    pub(super) fn lay_own_reexports(&mut self, uses: &UseIndex, exports: &mut ModuleExports) {
        // First, a `pub const` whose initializer folds to an f64 literal
        // is an export const (the export-const law: literals only).
        self.lay_const_literals(exports);
        // the own-use re-export rows: one per (importing file, leaf) a
        // `pub use` wrote, keyed by the own-use ledger the graph validated
        for (file, leaf, target) in uses.own_pub_uses() {
            let leaf_name = self.ctx.any_label(leaf);
            let file_module = self.module_path(file);
            let target_module = self.module_path(target);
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
                let ty_id = TypeId::pack(row.scope.unwrap_or(self.scope), row.local);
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
    }

    /// A `pub const` whose initializer folds to an f64 literal is an
    /// export const (the export-const law: literals only) — the root
    /// spelling on the same exports.
    fn lay_const_literals(&mut self, exports: &mut ModuleExports) {
        for (name, ty, init, vis) in self.ctx.module_consts.clone() {
            if vis != rut_ast::Vis::Pub {
                continue;
            }
            let mod_id = self.ctx.mod_of(init.span(self.ctx.files));
            let mod_module = self.module_path(mod_id);
            let ty_id = self.ctx.in_mod(mod_id, |ctx| {
                ty.map(|t| ctx.resolve_sig_ty(t.value, &[], None))
                    .unwrap_or(TY_F64)
            });
            if ty_id != TY_F64 {
                continue;
            }
            // the FILED read: the init rides its own file's tree, wherever
            // this lane's cur_mod points
            let Some(bits) = crate::host::const_lit_bits(self.ctx.files.ast(init.file), init.value)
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
    fn module_path(&self, m: ModuleId) -> Box<[Box<str>]> {
        self.ctx
            .mods
            .segments(m)
            .into_iter()
            .map(Box::from)
            .collect()
    }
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
