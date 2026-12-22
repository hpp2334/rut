//! The foreign-binding registry: `use`d fns, consts, types, ifaces, impls and namespaces, plus the primitive-impl table — the export bindings the use-both gate speaks through.

use super::*;

/// An foreign enum row: the minted ty plus `(variant name, discriminant)`.
pub(crate) type ForeignEnumRow = (TypeId, Vec<(rut_ir::Name, i64)>);
/// An inherent-method lookup hit: `(fn row, param list offset, params)`.
pub(crate) type InherentRow = (usize, usize, Vec<(rut_ir::Name, TypeId)>);
// ---- the per-file binding law ----

/// One binding site: a module of the unit's tree, or the ambient layer
/// every module resolves through (the prelude's primitive rows by kind).
/// The eight per-file binding tables key on `(Site, name)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Site {
    Module(ModuleId),
    Ambient,
}
/// A generic type bound from a used module's exports: the declaring
/// package owns every instantiation of it. The consumer holds the
/// TEMPLATE (its field descriptors, with `#<param>` placeholder leaves)
/// so it can lay a concrete instantiation out — the bodies compile in
/// the owner, which the consumer's instantiation requests name.
#[derive(Clone, Debug)]
pub(crate) struct ForeignGeneric {
    /// the declaring pkg's spec
    pub(crate) owner: Spec,
    /// the generic parameters, in declaration order
    pub(crate) params: Vec<rut_ir::Name>,
    /// the template row's id in THIS module's table (registered from the
    /// exporter's carried block; its field descriptors carry the
    /// `#<param>` placeholder leaves)
    pub(crate) template: TypeId,
}
/// A used function: the exporter's scope-qualified id and signature.
/// `is_async`/`host` are the host future lane's fields (a decl/native
/// exporter's `host async fn`): the call site weaves into the minted
/// frame whose rows register under `host`.
#[derive(Clone, Debug)]
pub(crate) struct ForeignFn {
    pub(crate) name: rut_ir::Name,
    pub(crate) func: u32,
    pub(crate) params: Vec<TypeId>,
    pub(crate) ret: TypeId,
    pub(crate) is_async: bool,
    pub(crate) host: Option<String>,
    /// the row's declared TYPE parameters (`pub host fn f<T>()`): the
    /// call spelling validates their count and the argv leads with one
    /// linked type id per parameter. `params` are the VALUE signature.
    pub(crate) type_params: u32,
    /// the declaring row's v36 linkage flag — an `intrinsic` free fn is
    /// lowered at the call site from the compiler's table
    pub(crate) is_intrinsic: bool,
}
/// A dep module bound by a use — the module's exported member rows,
/// composed off the dep's surface (whose module rows spell their path
/// qualified: `math::sqrt`, the host rows' `net::connect` convention).
/// The qualified forms resolve through it: `math::sqrt(x)` and
/// `math::PI` after `use calc::{ math }`, and the pkg-rooted
/// `calc::math::sqrt(x)` through the ambient site
/// binding of the dep's name.
#[derive(Clone, Debug, Default)]
pub(crate) struct DepMod {
    /// the module's exported concrete fns: member name → row
    pub(crate) fns: std::collections::HashMap<IdentId, ForeignFn>,
    /// the module's exported GENERIC fns (the mirror-instantiation
    /// lane): member name → placeholder signature + owner
    pub(crate) generic_fns: std::collections::HashMap<IdentId, ForeignGenericFn>,
    /// the module's exported constants (manifest consts, a `pub use`
    /// re-export): member name → (type, raw bits)
    pub(crate) consts: std::collections::HashMap<IdentId, (TypeId, u64)>,
    /// the `pub mod` children, for deeper walks (`calc::math::deep::f()`)
    pub(crate) children: std::collections::HashMap<IdentId, DepMod>,
    /// the GATED TOMBSTONE: the module is a capability surface
    /// (`builtin::reflect`) whose key this unit's own manifest never
    /// declared, so its member rows never composed — the child carries
    /// that key and answers the module-leaf binding and the
    /// qualified-head walks with the gate message (rendered from it)
    /// instead of a walk miss
    pub(crate) gated: Option<&'static str>,
}
/// A trait exported by a used module's surface: the id of
/// the descriptor registered in THIS module's trait table, and the
/// trait's generic parameter count. The NAME resolves only when the
/// module used it — the gate is the use-both rule's enforcement point,
/// so an impl whose trait was never `use`d stays
/// invisible to dispatch but visible to the "use `I` .." diagnostic.
#[derive(Clone, Debug)]
pub(crate) struct ForeignIface {
    pub(crate) id: u32,
    pub(crate) generics: usize,
}
/// One used struct's inherent method surface (the linkable-structs
/// phase): the exporter's struct row and its method signatures + fn
/// ids. `target` is packed with the exporter's scope — a plain
/// struct's own row, a generic struct's TEMPLATE row (signatures spell
/// the `#<param>` placeholder rows a call site substitutes per
/// instantiation; `local` is zero — the bodies ride the owner-side
/// request machinery, keyed by the struct name via
/// [`Ctx::foreign_generics`]).
#[derive(Clone, Debug)]
pub(crate) struct ForeignInherent {
    pub(crate) target: TypeId,
    /// (name, argument types with the receiver excluded, return, fn
    /// local, instance-vs-struct, the method's own generic parameters)
    pub(crate) methods: Vec<rut_ir::program::ExportedMethod>,
    /// the type row's v36 linkage flag — an `intrinsic` type's members
    /// lower at the call site from the compiler's table
    pub(crate) is_intrinsic: bool,
}
/// A used module's exported GENERIC fn: the owner pkg, the parameter
/// names in order, and the `#<param>`-spelled signature the call site
/// typechecks (and infers) against.
#[derive(Clone, Debug)]
pub(crate) struct ForeignGenericFn {
    pub(crate) name: rut_ir::Name,
    pub(crate) owner: Spec,
    pub(crate) params: Vec<rut_ir::Name>,
    pub(crate) args: Vec<TypeId>,
    pub(crate) ret: TypeId,
}

impl<'a> Ctx<'a> {
    /// Bind a used function before body compilation. `site` is the
    /// importing module (or the ambient layer) — the per-file binding
    /// law: the row resolves only in files whose own `use` wrote the
    /// name (ambient prelude rows pass [`Site::Ambient`]).
    /// `is_async` marks the host future lane (`host async fn`);
    /// `host` carries the row's registration name (`<scope>::<name>`)
    /// when the exporter is a decl/native module — the minted row
    /// family's host ids derive from it. `is_intrinsic` is the
    /// declaring row's v36 linkage flag (the call site lowers it from
    /// the compiler's table).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn add_foreign_fn(
        &mut self,
        site: Site,
        name: rut_ir::Name,
        func: u32,
        params: Vec<TypeId>,
        ret: TypeId,
        is_async: bool,
        host: Option<String>,
        type_params: u32,
        is_intrinsic: bool,
    ) {
        self.foreign_fns.insert(
            (site, name.id),
            ForeignFn {
                name: name.clone(),
                func,
                params,
                ret,
                is_async,
                host,
                type_params,
                is_intrinsic,
            },
        );
    }

    /// Bind a numeric method of a primitive (core only): the methods
    /// the primitive's own `primitive` body declares —
    /// `(method name → receiver prim, lowering id)`.
    /// AMBIENT — primitive receivers resolve their methods without a
    /// `use`; the body compiler expands the call inline.
    pub(crate) fn add_builtin_impl(
        &mut self,
        name: IdentId,
        prim: TypeId,
        intrinsic: rut_ir::ops::Intrinsic,
    ) {
        self.builtin_impls
            .entry(name)
            .or_default()
            .push((prim, intrinsic));
    }

    /// The lowering of `name` on a receiver of primitive type `recv`, if
    /// core's numeric-method table declares it (the methods the
    /// primitive's own body spells).
    pub(crate) fn builtin_impl(
        &self,
        name: IdentId,
        recv: TypeId,
    ) -> Option<rut_ir::ops::Intrinsic> {
        self.builtin_impls
            .get(&name)?
            .iter()
            .find(|(p, _)| *p == recv)
            .map(|(_, i)| *i)
    }

    /// The used fn bound in the CURRENT file (the per-file binding
    /// law), with the ambient rows as the fallback: an ambient row
    /// resolves in every file, a use-bound row only where its `use` was
    /// written. Core's fns are all use-gated, so a fn miss falls through
    /// to the ordinary unknown-name diagnostic.
    pub(crate) fn foreign_fn(&self, name: IdentId) -> Option<&ForeignFn> {
        self.foreign_fns
            .get(&(Site::Module(self.cur_mod), name))
            .or_else(|| self.foreign_fns.get(&(Site::Ambient, name)))
    }

    /// Bind a used constant (native modules: `calc::PI`) in `site`.
    pub(crate) fn add_foreign_const(&mut self, site: Site, name: IdentId, ty: TypeId, bits: u64) {
        self.foreign_consts.insert((site, name), (ty, bits));
    }

    /// The used constant bound in the CURRENT file (ambient fallback
    /// included — none of today's const rows are ambient, but the
    /// shape is the one law).
    pub(crate) fn foreign_const(&self, name: IdentId) -> Option<(TypeId, u64)> {
        self.foreign_consts
            .get(&(Site::Module(self.cur_mod), name))
            .or_else(|| self.foreign_consts.get(&(Site::Ambient, name)))
            .copied()
    }

    /// Bind a used type name to the exporter's scope-qualified id, in
    /// `site` (the per-file binding law).
    pub(crate) fn add_foreign_type(&mut self, site: Site, name: IdentId, ty: TypeId) {
        self.foreign_types.insert((site, name), ty);
    }

    /// The used type bound in the CURRENT file — the bare-name type
    /// ladder's per-file answer.
    pub(crate) fn foreign_type(&self, name: IdentId) -> Option<TypeId> {
        self.foreign_types
            .get(&(Site::Module(self.cur_mod), name))
            .or_else(|| self.foreign_types.get(&(Site::Ambient, name)))
            .copied()
    }

    /// Bind a linked generic: the template row (registered from the
    /// exporter's carried block), its parameter names in order, and the
    /// declaring pkg — the owner every instantiation of it is requested
    /// from. The name still rides `foreign_generics` (the bare template
    /// spells the owner's own row, e.g. in a `typeid T` probe);
    /// the template-table itself is unit-global by law (an impl may
    /// live in a different module than its type).
    pub(crate) fn add_foreign_generic(
        &mut self,
        name: IdentId,
        owner: Spec,
        params: Vec<rut_ir::Name>,
        template: TypeId,
    ) {
        self.decl_owner.insert(name, owner.clone());
        self.foreign_generics.insert(
            name,
            ForeignGeneric {
                owner,
                params,
                template,
            },
        );
    }

    /// Bind a trait from a used module's exports: the
    /// descriptor joins THIS module's trait table (so slot numbering,
    /// widening and vtables treat it like a declared trait). The name
    /// resolves only when the module used it — the use-both gate's
    /// enforcement point. The rows mount with their ids — one session
    /// interner interned every unit, nothing re-interns. Parameter/ret
    /// ids pass through verbatim — they are packed with the scopes the
    /// exports' type blocks were registered under (`use_types`).
    ///
    /// `name` is the consumer-side name (already looked up); `None`
    /// registers the descriptor without a name binding (an impl's trait
    /// the module never named — visible to the use-gate diagnostic,
    /// invisible to resolution).
    pub(crate) fn add_foreign_iface_decl(
        &mut self,
        name: Option<IdentId>,
        desc: &rut_ir::program::ExportedIface,
    ) -> u32 {
        let tname = desc.name.clone();
        let mut methods = Vec::with_capacity(desc.methods.len());
        for m in &desc.methods {
            methods.push(rut_ir::program::IfaceMethod {
                name: m.name.clone(),
                params: m.params.clone(),
                ret: m.ret,
                is_async: m.is_async,
            });
        }
        let id = self.ifaces.len() as u32;
        self.ifaces.push(IfaceDesc {
            name: tname,
            base: desc.base,
            args: desc.args.clone(),
            generics: desc.generics,
            methods,
        });
        self.iface_inst.insert((desc.base, desc.args.clone()), id);
        if let Some(n) = name {
            self.foreign_iface_decls.insert(
                n,
                ForeignIface {
                    id,
                    generics: desc.generics,
                },
            );
        }
        id
    }

    /// Bind a trait impl registered by a used module's exports
    /// (the impl may live in any module). `methods` pair
    /// each trait method with the exporter's scope-qualified fn id
    /// (slot ABI); `methods_concrete` the concrete-ABI twin.
    /// The carried mirror rows join the instantiation maps: a field's
    /// type (`Mutation<str, Req>`) arrives through a used struct's type
    /// block, never through this unit's own resolution, so the
    /// method-call route's `inst_data` lookup — and a later spelling of
    /// the same instantiation, which must dedup onto the very row the
    /// field carries — needs the maps filled. Rows this unit resolved
    /// itself are already registered; a row whose base is not a used
    /// generic struct passes through.
    pub(crate) fn register_carried_insts(&mut self) {
        let rows: Vec<(TypeId, RutType)> = self
            .types
            .blocks
            .iter()
            .enumerate()
            .flat_map(|(s, b)| {
                let rows = b.as_ref().map(|b| b.rows.as_slice()).unwrap_or(&[]);
                rows.iter()
                    .enumerate()
                    .map(move |(l, row)| {
                        (TypeId::pack(s as rut_ir::ScopeId, l as u32), row.clone())
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        for (ty, row) in rows {
            if self.inst_data.contains_key(&ty) {
                continue;
            }
            let Some(inst) = row.inst.clone() else {
                continue;
            };
            let base = self
                .types
                .try_type_at(inst.base)
                .map(|b| b.name.id)
                .unwrap_or(row.name.id);
            let (param_len, owner) = if let Some(g) = self.foreign_generics.get(&base) {
                (g.params.len(), Some(g.owner.clone()))
            } else if let Some(params) = self.foreign_generic_impl_params.get(&base) {
                (params.len(), self.decl_owner.get(&base).cloned())
            } else {
                continue;
            };
            if inst.args.len() != param_len {
                continue;
            }
            // NO type_inst entry: a later spelling of the same
            // instantiation must mint its OWN row (this unit's substitute
            // of the template's fields — ids this unit can resolve). The
            // carried row's internal ids name the EXPORTER's world (its
            // deps, its seed region); deduping onto it would hand the
            // speller a type whose fields resolve only in the exporter.
            // `inst_data` stays: the method/dispatch route reads the
            // carried row where it sits, and the link unifies mirrors of
            // one owner-anchored instantiation at the canonical key.
            self.inst_data.insert(ty, (base, inst.args.clone()));
            let owner_row: Box<str> = owner
                .as_ref()
                .map(Spec::to_string)
                .unwrap_or_default()
                .into();
            let decl_name = self
                .type_label(base)
                .unwrap_or_else(|| rut_ir::Name::new(base, ""));
            self.ledger_types.push(rut_ir::program::InstTy {
                owner: owner_row,
                decl: decl_name,
                args: inst.args.clone(),
                ty,
            });
            if let Some(owner) = owner {
                self.request_inst(owner, base, inst.args);
            }
        }
    }

    /// Bind a used enum (the linkable-structs phase) in `site`: the
    /// member paths (`EncodeErrorKind.Depth`) resolve through this
    /// registry; the descriptor row itself rides the carried type block.
    pub(crate) fn add_foreign_enum(
        &mut self,
        site: Site,
        name: IdentId,
        ty: TypeId,
        members: Vec<(rut_ir::Name, i64)>,
    ) {
        self.foreign_enums.insert((site, name), (ty, members));
    }

    /// The used enum bound in the CURRENT file (the per-file law).
    pub(crate) fn foreign_enum(&self, name: IdentId) -> Option<(TypeId, Vec<(IdentId, i64)>)> {
        self.foreign_enums
            .get(&(Site::Module(self.cur_mod), name))
            .map(|(ty, members)| (*ty, members.iter().map(|(n, v)| (n.id, *v)).collect()))
    }

    /// The element of a `Future<E>` handle: the core struct
    /// instantiation's closed-vocabulary map, with the generic
    /// instantiation ledger as the structural fallback (a foreign row).
    pub(crate) fn future_elem(&self, ty: TypeId) -> Option<TypeId> {
        if let Some(e) = self.future_elems.get(&ty) {
            return Some(*e);
        }
        if let Some((decl, args)) = self.inst_data.get(&ty) {
            if *decl == sym::FUTURE && args.len() == 1 {
                return Some(args[0]);
            }
        }
        let row = self.types.try_type_at(ty)?;
        if row.name.id != sym::FUTURE {
            return None;
        }
        let inst = row.inst.as_ref()?;
        (inst.args.len() == 1).then(|| inst.args[0])
    }

    /// The async futures re-spell at the binding: a linked
    /// pkg's `Future<Response>` ret is ITS unit's instantiation row
    /// (exporter-packed ids); the importing unit re-mints the row over
    /// THIS unit's element. The element resolves structurally through
    /// the binding's own type exports first, then the carried/boot rows.
    pub(crate) fn respell_future_ret(
        &mut self,
        ret: TypeId,
        exported_types: &[(IdentId, TypeId)],
    ) -> TypeId {
        let Some(elem) = self.future_elem(ret) else {
            return ret;
        };
        let Some(elem2) = self.respell_elem_ty(elem, exported_types) else {
            return ret;
        };
        self.mk_future(elem2)
    }

    fn respell_elem_ty(
        &mut self,
        elem: TypeId,
        exported_types: &[(IdentId, TypeId)],
    ) -> Option<TypeId> {
        let row = self.types.try_type_at(elem)?.clone();
        if let Some(inst) = row.inst.clone() {
            let base = self
                .types
                .try_type_at(inst.base)
                .map(|b| b.name.id)
                .unwrap_or(row.name.id);
            let args: Vec<TypeId> = inst
                .args
                .iter()
                .map(|&a| self.respell_elem_ty(a, exported_types))
                .collect::<Option<Vec<_>>>()?;
            if base == sym::FUTURE && args.len() == 1 {
                return Some(self.mk_future(args[0]));
            }
            if let Some(g) = self.foreign_generics.get(&base).cloned() {
                if g.params.len() == args.len() {
                    return Some(self.mk_foreign_data_inst(base, &g, args));
                }
            }
            if let Some(d) = self.find_data(base).cloned() {
                if !d.generics.is_empty() && d.generics.len() == args.len() {
                    let sp = self.files.module_file_span(ModuleFileId(0));
                    return Some(self.mk_data_inst(base, args, sp));
                }
            }
            return None;
        }
        if let Some((_, ty)) = exported_types.iter().find(|(n, _)| *n == row.name.id) {
            return Some(*ty);
        }
        match &row.kind {
            TyKind::Opt { elem: inner } => {
                let e = self.respell_elem_ty(*inner, exported_types)?;
                Some(self.mk_opt(e))
            }
            TyKind::Struct { fields } if row.name.id == sym::TUPLE && !fields.is_empty() => {
                let fties: Vec<TypeId> = fields.iter().map(|f| f.ty).collect();
                let mut tys = Vec::with_capacity(fties.len());
                for t in fties {
                    tys.push(self.respell_elem_ty(t, exported_types)?);
                }
                Some(self.mk_tuple(tys))
            }
            _ => Some(elem),
        }
    }

    /// Bind a used struct's inherent-method rows (the
    /// linkable-structs phase): `methods` ride the exports verbatim,
    /// each fn id scope-qualified with the exporter's scope. (The
    /// rows' marker byte rides along for the consumer's own reads;
    /// since v31 the closed set is `{none, [disposal]}`.)
    pub(crate) fn add_foreign_inherent(
        &mut self,
        target: TypeId,
        methods: Vec<rut_ir::program::ExportedMethod>,
        is_intrinsic: bool,
    ) {
        if methods.is_empty() {
            return;
        }
        self.foreign_inherents.push(ForeignInherent {
            target,
            methods,
            is_intrinsic,
        });
    }

    /// Bind a used module's exported generic fn (the linkable-structs
    /// phase) in `site`: the placeholder signature the call site
    /// checks against, and the declaring pkg the body requests route to.
    pub(crate) fn add_foreign_generic_fn(
        &mut self,
        site: Site,
        name: rut_ir::Name,
        owner: Spec,
        params: Vec<rut_ir::Name>,
        args: Vec<TypeId>,
        ret: TypeId,
    ) {
        self.foreign_generic_fns.insert(
            (site, name.id),
            ForeignGenericFn {
                name: name.clone(),
                owner,
                params,
                args,
                ret,
            },
        );
    }

    /// The used generic fn bound in the CURRENT file (the per-file law).
    pub(crate) fn foreign_generic_fn(&self, name: IdentId) -> Option<&ForeignGenericFn> {
        self.foreign_generic_fns
            .get(&(Site::Module(self.cur_mod), name))
            .or_else(|| self.foreign_generic_fns.get(&(Site::Ambient, name)))
    }

    /// The used struct whose inherent surface answers `name` on
    /// receiver `rt`, with the receiver's struct substitution: the
    /// row's target matches either the receiver's own id (a plain
    /// struct's foreign row) or the receiver's instantiation's TEMPLATE
    /// (a mirror instantiation of a used generic — `inst_data` names
    /// the struct, `foreign_generics` its template). The substitution
    /// pairs the template's parameter names with the receiver's
    /// concrete arguments, in the row's own order.
    pub(crate) fn find_foreign_method(&self, rt: TypeId, name: IdentId) -> Option<InherentRow> {
        for (i, ih) in self.foreign_inherents.iter().enumerate() {
            // the receiver names the struct: either directly (the plain
            // foreign row) or through its instantiation's decl name
            let (dname, cargs) = match self.inst_data.get(&rt) {
                Some((d, args)) => (Some(*d), args.clone()),
                None => (None, vec![]),
            };
            let template = dname
                .and_then(|d| self.foreign_generic_templates.get(&d).copied())
                .or_else(|| {
                    dname
                        .and_then(|d| self.foreign_generics.get(&d))
                        .map(|g| g.template)
                });
            let hit = ih.target == rt || template.is_some_and(|t| t == ih.target);
            if !hit {
                continue;
            }
            if let Some(midx) = ih.methods.iter().position(|m| m.name.id == name) {
                let params = dname.and_then(|d| {
                    self.foreign_generics
                        .get(&d)
                        .map(|g| g.params.clone())
                        .or_else(|| self.foreign_generic_impl_params.get(&d).cloned())
                });
                let subst = params
                    .unwrap_or_default()
                    .iter()
                    .cloned()
                    .zip(cargs.iter().cloned())
                    .collect();
                return Some((i, midx, subst));
            }
        }
        None
    }

    /// Does the used struct surface provide `name` at all (the
    /// capability probe for union bounds and diagnostics)?
    pub(crate) fn has_foreign_method(&self, rt: TypeId, name: IdentId) -> bool {
        self.find_foreign_method(rt, name).is_some()
    }

    /// The id of a used module's exported trait, if the module used the
    /// name (the use-both gate).
    pub(crate) fn foreign_trait(&self, name: IdentId) -> Option<&ForeignIface> {
        self.foreign_iface_decls.get(&name)
    }

    /// Bind a dep module (`use calc::{ math }`) in `site`: the
    /// module's member rows, composed off the dep's exports.
    pub(crate) fn add_foreign_mod(&mut self, site: Site, name: IdentId, module: DepMod) {
        self.foreign_mods.insert((site, name), module);
    }

    /// The dep module `name` resolves against in the CURRENT file: a
    /// module the file's own `use` bound first, then the ambient
    /// pkg-name roots (a declared dep's tree names the whole unit).
    /// Cloned — the caller compiles against the rows while owning the
    /// context. `None` = the head names no dep module (the caller's
    /// ladder carries on).
    pub(crate) fn foreign_mod(&self, name: IdentId) -> Option<DepMod> {
        self.foreign_mods
            .get(&(Site::Module(self.cur_mod), name))
            .or_else(|| self.foreign_mods.get(&(Site::Ambient, name)))
            .cloned()
    }

    /// Does an exported inherent row's `params[0]` spell the receiver?
    /// The one-signature law: the wire carries no flag — a receiver
    /// member's first parameter IS the receiver, spelled as the
    /// struct's self row (the struct's own row, or the `#Self`
    /// placeholder for a generic). A static member spells a plain
    /// parameter there.
    pub(crate) fn exported_method_takes_self(
        &self,
        target: TypeId,
        m: &rut_ir::program::ExportedMethod,
    ) -> bool {
        let Some(&p0) = m.params.first() else {
            return false;
        };
        if p0 == target {
            return true;
        }
        // the generic struct's `#Self` placeholder row
        matches!(
            self.types.kind(p0),
            TyKind::Param { name } if name.id == sym::SELF_TY
        )
    }

    /// this unit's own pkg spec. Every definition in the unit is the
    /// unit's own — the orphan rule's locality input, trivial since
    /// splicing retired.
    /// The pkg that owns `decl`'s instantiations: instantiation happens
    /// where the body lives. Every own decl's bodies live in this unit,
    /// a linked generic's in its exporter — the ledger key's owner
    /// anchor.
    pub(crate) fn owner_of_data(&self, decl: IdentId) -> Spec {
        self.decl_owner
            .get(&decl)
            .cloned()
            .unwrap_or_else(|| self.own_spec.clone())
    }

    /// The carried type's HOME unit spec (the mirror ledger's owner
    /// anchor): recorded per carried row canonical key at the seed attach.
    pub(crate) fn carried_home(&self, concrete: TypeId) -> Option<Spec> {
        self.carried_names
            .get(&canon(&self.types, concrete))
            .cloned()
    }

    /// Mark a type id bound from a used surface as intrinsic (v36) — the
    /// literal ban and the hidden-slot law read it. A generic template
    /// propagates the mark to its instantiations in `mk_foreign_data_inst`.
    pub(crate) fn add_intrinsic_type(&mut self, ty: TypeId) {
        self.intrinsic_types.insert(ty);
    }

    /// Is `ty` an intrinsic (engine-minted) type? A local decl answers
    /// through its `DataDecl::linkage`; a used type answers through the
    /// bound export row's flag (generic instantiations inherit the
    /// template's mark).
    pub(crate) fn type_is_intrinsic(&self, ty: TypeId) -> bool {
        if self.intrinsic_types.contains(&ty) {
            return true;
        }
        if let Some((data, _)) = self.inst_data.get(&ty) {
            if let Some((_, d)) = self.datas.iter().find(|(n, _)| n == data) {
                if d.linkage == Linkage::Intrinsic {
                    return true;
                }
            }
        }
        self.datas
            .iter()
            .any(|(_, d)| d.ty == ty && d.linkage == Linkage::Intrinsic)
    }
}
