//! The engine's async-handle rows and the foreign trait mints: the
//! `Future<T>` protocol contract, the await shell, and the carried
//! descriptor's instantiation — the type rows' engine-side half.

use super::*;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{TyEmitter, Types};
use rut_ir::Interner;

impl Types {
    /// The FOREIGN generic trait's mint half: one descriptor per
    /// type-argument list, built out of the CARRIED placeholder
    /// descriptor (the declaration arrived with the imported module's
    /// exports, its signatures spelling the trait's parameters as `#<param>`
    /// placeholder rows). The substitution maps the placeholder leaves
    /// to the arguments by the crossing template law — the k-th DISTINCT
    /// leaf in signature walk order is the trait's k-th generic, the
    /// same first-appearance reading the dispatch sites run
    /// (`descriptor_leaf_env`) — and the trait's own object leaves
    /// (`?Self`-spelled parameters) re-spell to the NEW instantiation's
    /// object. Cached in `iface_inst` alongside the local mints, so a
    /// spelling and an impl head land on one descriptor.
    pub(crate) fn mint_foreign_iface_inst(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        name: IdentId,
        args: Vec<TypeId>,
    ) -> u32 {
        // the base descriptor is the DECLARATION's own row — the owner's
        // descriptor id, final at its mint (L7: the key names it)
        let base_id = scope
            .find_foreign_trait(name)
            .map(|e| e.id)
            .unwrap_or(u32::MAX);
        if let Some(id) = self.find_iface_inst(base_id, &args) {
            return id;
        }
        self.mint_iface_inst_from_desc(build, scope, names, ask, base_id, name, args)
    }

    /// The mint core, keyed by the BASE DESCRIPTOR's id (not a
    /// name): the use-both gate leaves interfaces the consumer never
    /// NAMED unbound — a signature's interface-typed param still
    /// carries the descriptor id, and the substitution re-mints from
    /// it directly. The key names the base descriptor (L7), never a
    /// spelling.
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    pub(crate) fn mint_iface_inst_from_desc(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        base_id: u32,
        base_ident: IdentId,
        args: Vec<TypeId>,
    ) -> u32 {
        if let Some(id) = self.find_iface_inst(base_id, &args) {
            return id;
        }
        let base_label = self.iface_base_label(scope, base_ident).unwrap_or_default();
        let tname = if args.is_empty() {
            base_label.clone()
        } else {
            format!(
                "{}<{}>",
                base_label,
                args.iter()
                    .map(|a| self.name(*a).to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let row_name = rut_ir::Name::new(base_ident, tname);
        let id = self.push_iface(IfaceDesc {
            name: row_name,
            base: base_ident,
            args: args.clone(),
            generics: 0,
            methods: vec![],
        });
        self.record_iface_inst(base_id, args.clone(), id);
        let Some(base) = (base_id != u32::MAX)
            .then(|| self.ifaces().get(base_id as usize).cloned())
            .flatten()
        else {
            return id;
        };
        let env: std::collections::HashMap<TypeId, TypeId> = if base.args.len() == args.len() {
            base.args
                .iter()
                .cloned()
                .zip(args.iter().cloned())
                .collect()
        } else {
            std::collections::HashMap::new()
        };
        let mut methods = Vec::with_capacity(base.methods.len());
        for tm in &base.methods {
            let params = tm
                .params
                .iter()
                .map(|&p| self.subst_carried_sig(build, scope, names, ask, p, base_ident, id, &env))
                .collect();
            let ret =
                self.subst_carried_sig(build, scope, names, ask, tm.ret, base_ident, id, &env);
            methods.push(rut_ir::program::IfaceMethod {
                name: tm.name.clone(),
                params,
                ret,
                is_async: tm.is_async,
            });
        }
        self.set_iface_methods(id, methods);
        id
    }

    /// The `Future<T>` protocol contract: one
    /// trait per type-argument list, its single member `yield(frame)`.
    /// The engine weaves impls for async function frames; user impls register
    /// through the same trait (launcher-drivable). Mirrors
    /// `mk_iterator_inst` — the descriptor spells the full signature
    /// (no receiver: `yield` is a static contract member; the engine's
    /// vtable ABI supplies the receiver as argv\[0\] where one applies).
    ///
    /// v20: NOT a user-visible trait anymore — the row is the internal
    /// designated-slot allocation for the closed `Future<T>` struct (the
    /// "struct layout binding"): every `Future<elem>` instantiation owns
    /// ONE global yield slot, and every engine-minted frame over that
    /// elem fills it (`extra_vtable_fills`). No export row exists;
    /// nothing in source can name or implement it.
    pub(crate) fn mk_future_inst(&mut self, name: IdentId, arg: TypeId) -> u32 {
        // the key names the family's base — a reserved id no descriptor
        // row can carry (L7's clause for a family with no declaration
        // descriptor)
        if let Some(id) = self.find_iface_inst(super::super::state::FUTURE_BASE, &[arg]) {
            return id;
        }
        let id = self.ifaces().len() as u32;
        let label = format!("Future<{}>", self.name(arg));
        let row_name = rut_ir::Name::new(name, label);
        let yield_name = rut_ir::Name::new(sym::YIELD, "yield");
        self.push_iface(IfaceDesc {
            name: row_name,
            base: name,
            args: vec![arg],
            generics: 0,
            methods: vec![rut_ir::program::IfaceMethod {
                name: yield_name,
                params: vec![],
                ret: TY_NIL,
                is_async: false,
            }],
        });
        self.record_iface_inst(super::super::state::FUTURE_BASE, vec![arg], id);
        id
    }

    /// The canonical engine-frame view an `await` reads after unwrapping
    /// the prelude `Future` struct's hidden slot box. Its fields are the
    /// frame's fixed prefix, in the engine's order; the answer lane
    /// carries the element (`state` is the fn's checkpoint enum at
    /// runtime — both are ref cells, so the repr law agrees).
    pub(crate) fn mk_future_frame(&mut self, elem: TypeId) -> TypeId {
        if let Some(t) = self.future_frame(elem) {
            return t;
        }
        let field = |n: &str, ty: TypeId| rut_ir::types::FieldInfo {
            name: rut_ir::Name::new(sym::FRAME, n),
            ty,
            vis: rut_ir::types::FieldVis::Pub,
            is_const: false,
        };
        let fields = vec![
            field("#state", TY_OPAQUE),
            field("#cancelled", TY_BOOL),
            field("#awaiter", TY_OPAQUE),
            field("#pending", TY_OPAQUE),
            field("#answer", elem),
        ];
        let row_name = rut_ir::Name::new(sym::FRAME, format!("#future_frame<{}>", self.name(elem)));
        let ty = self.push_row(RutType {
            name: row_name,
            inst: None,
            kind: TyKind::AsyncFrame {
                fields,
                host: false,
            },
        });
        self.record_future_frame(elem, ty);
        ty
    }

    /// The `Future<T>` handle: the ONE surface spelling of every async
    /// producer's answer (`async function` calls, `async { }` blocks, `sleep`,
    /// the select/completer mints). It is the prelude's intrinsic
    /// generic struct
    /// instantiated at `elem` — the struct cell carries the engine's
    /// frame in its hidden slot 0. The internal `Future<elem>` vtable row
    /// (the frame ABI) is minted FIRST so every frame's yield slot
    /// exists.
    pub(crate) fn mk_future(
        &mut self,
        build: &mut Build,
        scope: &PkgScope,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        elem: TypeId,
    ) -> TypeId {
        self.mk_future_inst(sym::FUTURE, elem);
        let ty = match scope.future_generic().cloned() {
            // the ask rides the ONE table and the ONE sink — the row's
            // id is final at its mint, nothing translates
            Some(g) => match ask.ask_ty(names, self, build, &g.owner, sym::FUTURE, vec![elem]) {
                Ok(ty) => {
                    // the unit row inherits the prelude template's
                    // intrinsic mark (the literal ban reads it here)
                    if self.is_intrinsic_row(g.template) {
                        self.record_intrinsic(ty);
                    }
                    ty
                }
                Err(()) => TY_ERR,
            },
            None => TY_ERR,
        };
        self.record_future_elem(ty, elem);
        ty
    }

    /// The impl-head / naming-position diagnostic for a spelled engine
    /// contract: the old trait row kind is gone, and each of the two
    /// gated names has exactly one replacement. `Future` and
    /// `DisposalContext` are ordinary prelude source structs, not
    /// traits — an unbound spelling of either falls to the ordinary
    /// use-gate.
    pub(crate) fn engine_contract_head_error(&self, name: IdentId) -> Option<String> {
        if name == sym::ITERABLE {
            return Some(
                "`Iterable` is gone — `for..of` takes a sequence (`[T]`, `map<K, V>`, `str`, `bytes`); a user type drives its own iteration through ordinary member calls".to_string(),
            );
        }
        if name == sym::DISPOSAL {
            return Some(
                "`Disposal` is gone — mark the member: `struct T { [disposal] function dispose_db(self, cx: DisposalContext) { .. } }` (the engine calls it at refcount zero; the name is free, the bracket designates)".to_string(),
            );
        }
        None
    }
}
