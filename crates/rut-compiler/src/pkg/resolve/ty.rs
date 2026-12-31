//! The engine's async-handle rows and the foreign trait mints: the
//! `Future<T>` protocol contract, the await shell, and the carried
//! descriptor's instantiation — the type rows' engine-side half.

use super::*;
use crate::keyed::{IfaceKey, TypeKey};
use crate::pkg::state::Types;
use crate::pkg::Compile;

impl Types {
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

impl Compile<'_> {
    /// The mint core, keyed by the BASE DESCRIPTOR's id (not a
    /// name): the use-both gate leaves interfaces the consumer never
    /// NAMED unbound — a signature's interface-typed param still
    /// carries the descriptor id, and the substitution re-mints from
    /// it directly. The key names the base descriptor (L7), never a
    /// spelling.
    pub(crate) fn mint_iface_inst_from_desc(
        &mut self,
        base_id: u32,
        base_ident: &crate::vocab::Name,
        args: Vec<TypeId>,
    ) -> u32 {
        if let Some(id) = self.types.find_iface_inst(base_id, &args) {
            return id;
        }
        let base_label = base_ident.text.to_string();
        let tname = if args.is_empty() {
            base_label.clone()
        } else {
            format!(
                "{}<{}>",
                base_label,
                args.iter()
                    .map(|a| self.types.table().type_at(*a).name.text.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let row_name = crate::vocab::Name::new(base_ident.id, tname);
        let id = self.types.push_iface(IfaceDesc {
            name: row_name,
            base: base_ident.clone(),
            args: args.clone(),
            generics: 0,
            methods: vec![],
        });
        self.types.record_iface_inst(base_id, args.clone(), id);
        if self.types.iface_key(id).is_none() {
            let base_key = self.types.iface_key(base_id).cloned().or_else(|| {
                self.scope
                    .find_foreign_trait(base_ident.id)
                    .map(|f| f.key.clone())
            });
            if let Some(IfaceKey::Decl { decl, .. }) = base_key {
                let type_args: Vec<TypeKey> = args.iter().map(|&a| self.types.key_of(a)).collect();
                self.types
                    .record_iface_key(id, IfaceKey::Decl { decl, type_args });
            }
        }
        let Some(base) = (base_id != u32::MAX)
            .then(|| self.types.ifaces().get(base_id as usize).cloned())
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
                .map(|&p| self.subst_carried_sig(p, base_ident, id, &env))
                .collect();
            let ret = self.subst_carried_sig(tm.ret, base_ident, id, &env);
            methods.push(crate::keyed::IfaceMethod {
                name: tm.name.clone(),
                params,
                ret,
            });
        }
        self.types.set_iface_methods(id, methods);
        id
    }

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
        name: &crate::vocab::Name,
        args: Vec<TypeId>,
    ) -> u32 {
        // the base descriptor is the DECLARATION's own row — the owner's
        // descriptor id, final at its mint (L7: the key names it)
        let base_id = self
            .scope
            .find_foreign_trait(name.id)
            .map(|e| e.id)
            .unwrap_or(u32::MAX);
        if let Some(id) = self.types.find_iface_inst(base_id, &args) {
            return id;
        }
        self.mint_iface_inst_from_desc(base_id, name, args)
    }
}
