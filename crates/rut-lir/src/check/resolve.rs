//! Type resolution: primitives, builtins (Array/Option/Result), user types
//! (including generic structs), interface objects, fn types;
//! naming-position resolution.

use super::*;

impl<'a> Ctx<'a> {
    /// The FOREIGN generic trait's mint half: one descriptor per
    /// type-argument list, built out of the CARRIED placeholder
    /// descriptor (the declaration crossed the used module's surface
    /// with its signatures spelling the trait's parameters as `#<param>`
    /// placeholder rows). The substitution maps the placeholder leaves
    /// to the arguments by the crossing template law — the k-th DISTINCT
    /// leaf in signature walk order is the trait's k-th generic, the
    /// same first-appearance reading the dispatch sites run
    /// (`descriptor_leaf_env`) — and the trait's own object leaves
    /// (`?Self`-spelled parameters) re-spell to the NEW instantiation's
    /// object. Cached in `iface_inst` alongside the local mints, so a
    /// spelling and an impl head land on one descriptor.
    pub fn mint_extern_iface_inst(&mut self, name: IdentId, args: Vec<TypeId>) -> u32 {
        if let Some(&id) = self.iface_inst.get(&(name, args.clone())) {
            return id;
        }
        let base_id = self.extern_trait(name).map(|e| e.id).unwrap_or(u32::MAX);
        let base_text = self.interner.name(name).to_string();
        self.mint_iface_inst_from_desc(base_id, &base_text, args, Some(name))
    }

    /// The mint core, keyed by the BASE DESCRIPTOR's table row (not a
    /// name): the use-both gate leaves interfaces the consumer never
    /// NAMED registered namelessly (`add_extern_iface_decl`'s `None`
    /// binding) — a signature's interface-typed param still carries the
    /// descriptor id, and the substitution re-mints from it directly.
    /// `base_text` formats the applied name; `cache_name` (when the
    /// name IS bound) keys the `iface_inst` dedup cache.
    pub(crate) fn mint_iface_inst_from_desc(
        &mut self,
        base_id: u32,
        base_text: &str,
        args: Vec<TypeId>,
        cache_name: Option<IdentId>,
    ) -> u32 {
        let id = self.ifaces.len() as u32;
        let tname = if args.is_empty() {
            base_text.to_string()
        } else {
            format!(
                "{}<{}>",
                base_text,
                args.iter()
                    .map(|a| self.type_name(*a).to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        // the applied-NAME dedup runs FIRST for EVERY caller: the
        // nameless lane (the use-both gate — the consumer never bound
        // the interface's name) and the name-keyed lane must land on
        // ONE descriptor, or a fill demanded through one spelling
        // dispatches empty through the other
        {
            let wanted = &tname;
            if let Some(existing) = self
                .ifaces
                .iter()
                .enumerate()
                .find(|(_, d)| self.interner.name(d.name) == wanted)
                .map(|(i, _)| i as u32)
            {
                return existing;
            }
        }
        if let Some(name) = cache_name {
            if let Some(&id) = self.iface_inst.get(&(name, args.clone())) {
                return id;
            }
        }
        let tname = self.intern(&tname);
        self.ifaces.push(IfaceDesc {
            name: tname,
            methods: vec![],
        });
        if let Some(name) = cache_name {
            self.iface_inst.insert((name, args.clone()), id);
        }
        let Some(base) = (base_id != u32::MAX)
            .then(|| self.ifaces.get(base_id as usize).cloned())
            .flatten()
        else {
            return id;
        };
        let leaves = self.carried_trait_leaves(&base);
        let mut env: std::collections::HashMap<String, TypeId> = std::collections::HashMap::new();
        for (i, leaf) in leaves.iter().enumerate() {
            if let Some(&a) = args.get(i) {
                env.insert(leaf.clone(), a);
            }
        }
        let mut methods = Vec::with_capacity(base.methods.len());
        for tm in &base.methods {
            let params = tm
                .params
                .iter()
                .map(|&p| self.subst_carried_sig(p, base_id, id, &env))
                .collect();
            let ret = self.subst_carried_sig(tm.ret, base_id, id, &env);
            methods.push(rut_core::binary::IfaceMethod {
                name: tm.name,
                params,
                ret,
                is_async: tm.is_async,
            });
        }
        self.ifaces[id as usize].methods = methods;
        id
    }

    /// One carried signature under the mint's substitution: the
    /// placeholder leaves rebuild structurally (`subst_template_ty` —
    /// the shared crossing substitute), and a `?Self` leaf (the BASE
    /// placeholder descriptor's object type, at any depth) re-spells to
    /// the minted instantiation's object — the impl-side law's mint
    /// twin (`resolve_iface_sig_ty` spells `Self` the same way for a
    /// local trait).
    fn subst_carried_sig(
        &mut self,
        t: TypeId,
        base_id: u32,
        minted: u32,
        env: &std::collections::HashMap<String, TypeId>,
    ) -> TypeId {
        let s = self.subst_template_ty(t, env);
        if matches!(self.types.kind(s), TyKind::IfaceObj { iface_id } if *iface_id == base_id) {
            return self.mk_iface_obj(minted);
        }
        s
    }

    /// The element spelling inside a trait-inst NAME: boot optionals'
    /// rows ride the shell convention (the `?bytes` row is named
    /// "bytes"), and the name is the element's only carrier across a
    /// binding — an optional element must spell the `?` or the
    /// optionality is lost.
    pub(crate) fn elem_spelling(&self, arg: TypeId) -> String {
        let n = self.type_name(arg).to_string();
        if matches!(self.types.kind(arg), TyKind::Opt { .. }) && !n.starts_with('?') {
            return format!("?{n}");
        }
        n
    }

    /// The `Future<T>` protocol contract: one
    /// trait per type-argument list, its single member `yield(cx)`. The
    /// engine weaves impls for async fn frames; user impls register
    /// through the same trait (launcher-drivable). Mirrors
    /// `mk_iterator_inst` — the descriptor spells the full signature
    /// (no receiver: `yield` is a static contract member; the engine's
    /// vtable ABI supplies the receiver as argv\[0\] where one applies).
    ///
    /// v20: NOT a user-visible trait anymore — the row is the internal
    /// designated-slot allocation for the closed `Future<T>` struct (the
    /// "struct layout binding"): every `Future<elem>` instantiation owns
    /// ONE global yield slot, and every engine-minted frame over that
    /// elem fills it (`extra_vtable_fills`). No surface row exists;
    /// nothing in source can name or implement it.
    pub fn mk_future_inst(&mut self, name: IdentId, arg: TypeId) -> u32 {
        if let Some(&id) = self.iface_inst.get(&(name, vec![arg])) {
            return id;
        }
        let id = self.ifaces.len() as u32;
        let tname = self.intern(&format!("Future<{}>", self.elem_spelling(arg)));
        let cx = self.run_context_ty();
        self.ifaces.push(IfaceDesc {
            name: tname,
            methods: vec![rut_core::binary::IfaceMethod {
                name: sym::YIELD,
                params: vec![cx],
                ret: TY_NIL,
                is_async: false,
            }],
        });
        self.iface_inst.insert((name, vec![arg]), id);
        id
    }

    /// The canonical engine-frame view an `await` reads after unwrapping
    /// the core `Future` struct's private `h` box. Its fields are the
    /// frame's fixed prefix, in the engine's order; the answer lane
    /// carries the element (`state` is the fn's checkpoint enum at
    /// runtime — both are ref cells, so the repr law agrees).
    pub fn mk_future_frame(&mut self, elem: TypeId) -> TypeId {
        if let Some(t) = self.future_frames.get(&elem) {
            return *t;
        }
        let name = self.intern(&format!("#future_frame<{}>", self.elem_spelling(elem)));
        let state = self.intern("#state");
        let cancelled = self.intern("#cancelled");
        let awaiter = self.intern("#awaiter");
        let pending = self.intern("#pending");
        let answer = self.intern("#answer");
        let fields = vec![
            rut_core::types::FieldInfo {
                name: state,
                ty: TY_OPAQUE,
                vis: rut_core::types::FieldVis::Pub,
                is_const: false,
            },
            rut_core::types::FieldInfo {
                name: cancelled,
                ty: TY_BOOL,
                vis: rut_core::types::FieldVis::Pub,
                is_const: false,
            },
            rut_core::types::FieldInfo {
                name: awaiter,
                ty: TY_OPAQUE,
                vis: rut_core::types::FieldVis::Pub,
                is_const: false,
            },
            rut_core::types::FieldInfo {
                name: pending,
                ty: TY_OPAQUE,
                vis: rut_core::types::FieldVis::Pub,
                is_const: false,
            },
            rut_core::types::FieldInfo {
                name: answer,
                ty: elem,
                vis: rut_core::types::FieldVis::Pub,
                is_const: false,
            },
        ];
        let ty = self.types.intern(RutType {
            name,
            kind: TyKind::Data { fields },
        });
        self.future_frames.insert(elem, ty);
        ty
    }

    /// The `Future<T>` handle: the ONE surface spelling of every async
    /// producer's answer (`async fn` calls, `async { }` blocks, `sleep`,
    /// the select/completer mints). It is core's ordinary generic struct
    /// (`Future { h: opaque }`) instantiated at `elem` — the struct cell
    /// carries the engine's frame in its private `h` box. The internal
    /// `Future<elem>` vtable row (the frame ABI) is minted FIRST so
    /// every frame's yield slot exists.
    pub fn mk_future(&mut self, elem: TypeId) -> TypeId {
        self.mk_future_inst(sym::FUTURE, elem);
        let ty = match self.future_generic.clone() {
            Some(g) => self.mk_extern_data_inst(sym::FUTURE, &g, vec![elem]),
            None => {
                // no core surface bound (a bare lir unit test): the
                // shape is still the struct's one private field
                let name = self.intern(&format!("Future<{}>", self.elem_spelling(elem)));
                let h = self.intern("h");
                self.types.intern(RutType {
                    name,
                    kind: TyKind::Data {
                        fields: vec![rut_core::types::FieldInfo {
                            name: h,
                            ty: TY_OPAQUE,
                            vis: rut_core::types::FieldVis::Private,
                            is_const: false,
                        }],
                    },
                })
            }
        };
        self.future_elems.insert(ty, elem);
        ty
    }

    /// The impl-head / naming-position diagnostic for a spelled engine
    /// contract: the old trait row kind is gone, and each of the two
    /// gated names has exactly one replacement. `Future` and
    /// `RunContext` are ordinary `core` source structs, not traits — an
    /// unbound spelling of either falls to the ordinary use-gate.
    pub fn engine_contract_head_error(&self, name: IdentId) -> Option<String> {
        if name == sym::ITERABLE {
            return Some(
                "`Iterable` is gone — `for..of` takes a sequence (`[T]`, `map<K, V>`, `str`, `bytes`); a user type drives its own iteration through ordinary member calls".to_string(),
            );
        }
        if name == sym::DISPOSAL {
            return Some(
                "`Disposal` is gone — mark the member: `struct T { [disposal] fn dispose_db(self, cx: DisposalContext) { .. } }` (the engine calls it at refcount zero; the name is free, the bracket designates)".to_string(),
            );
        }
        None
    }

    /// The engine-minted `RunContext` cx record: one field —
    /// the frame edge — laid out per `rut_core::async_frame`. The NAME
    /// is core's source-struct spelling (`rut/core/src/run_context.rut`),
    /// so the weave's injected `cx` binding and the struct's members all
    /// land on this one type; its members
    /// inline as field ops in the weave and in user bodies alike.
    pub fn run_context_ty(&mut self) -> TypeId {
        if let Some(t) = self.run_context_ty {
            return t;
        }
        let name = self.intern(rut_core::async_frame::RUN_CONTEXT_TYPE);
        let fname = self.intern(rut_core::async_frame::RUN_CONTEXT_FRAME_FIELD);
        // the cx singleton is THIS unit's own engine row — interned into
        // the own block, never deduplicating against a used block's
        // carried copy (a linked pkg's surface carries its own minting;
        // the crossing re-spells at the binding instead)
        let ty = self.types.intern_own(RutType {
            name,
            kind: TyKind::Data {
                fields: vec![FieldInfo {
                    name: fname,
                    ty: TY_OPAQUE,
                    vis: FieldVis::Pub,
                    is_const: false,
                }],
            },
        });
        self.run_context_ty = Some(ty);
        ty
    }

    /// Resolve a type AST node into the type table. `env` binds generic
    /// params of the enclosing instantiation.
    pub fn resolve_type(&mut self, node: TyRef, env: &[(IdentId, TypeId)]) -> TypeId {
        let sp = node.span(self.ast);
        match node {
            TyRef::Fn(h) => {
                let (params, ret) = {
                    let n = h.get(self.ast);
                    (n.params.clone(), n.ret)
                };
                let mut ptys = Vec::new();
                for p in params {
                    ptys.push(self.resolve_type(p, env));
                }
                let rty = self.resolve_type(ret, env);
                self.mk_fn_ty(ptys, rty)
            }
            TyRef::Opt(h) => {
                let elem = self.resolve_type(h.get(self.ast).inner, env);
                self.mk_opt(elem)
            }
            TyRef::Array(h) => {
                // `[T]` — the array type: grammar-spelled,
                // resolved directly, no surface name behind it
                let elem = self.resolve_type(h.get(self.ast).elem, env);
                self.mk_array(elem)
            }
            TyRef::Tuple(h) => {
                let mut etys = Vec::new();
                for e in h.get(self.ast).elems.clone() {
                    etys.push(self.resolve_type(e, env));
                }
                self.mk_tuple(etys)
            }
            TyRef::Union { .. } => {
                // a union in a value position (bound-only)
                self.err(
                    sp,
                    "a union type is bound-only — unions are legal only in `requires` bounds and union aliases",
                );
                // the poison law: TY_ERR beside its diag — quiet in
                // every lane, never checked as a real type (the
                // TcResult law's in-table half)
                TY_ERR
            }
            TyRef::Typeof(h) => {
                // the direct resolver's door (the sig funnel answers
                // first): the same one answer, the operand named
                let (e, esp) = {
                    let n = h.get(self.ast);
                    (n.expr, n.span)
                };
                self.typeof_operand_ty(e, env, esp)
            }
            TyRef::Self_(_) => {
                // the sig lane binds `Self` (resolve_sig_ty_deep); reaching
                // the ordinary resolver means no enclosing type — the
                // old SELF_TY-path diagnostic stands
                self.err(sp, "`Self` is only valid inside a type body");
                TY_ERR
            }
            TyRef::Error(_) => {
                // a broken tree never lowers — the compile lanes refuse
                // on !ast.is_clean() first; unreachable in practice
                self.err(sp, "malformed type");
                TY_ERR
            }
            TyRef::Path(h) => {
                let segs = h.get(self.ast).segs.clone();
                if segs.len() > 1 {
                    return self.resolve_qualified_ty(&segs, sp, env);
                }
                let seg = &segs[0];
                let name = seg.name.ident;
                // generic param?
                if seg.generics.is_empty() {
                    if let Some((_, t)) = env.iter().find(|(p, _)| *p == name) {
                        return *t;
                    }
                }
                // the keyed primitive head — boot vocabulary, never a
                // user type (the key-admission law lands with the map
                // type lane)
                if name == sym::MAP {
                    return match seg.generics.as_slice() {
                        [k, v] => {
                            let key = self.resolve_type(*k, env);
                            let val = self.resolve_type(*v, env);
                            if !self.map_key_ok(key) {
                                if self.map_key_instantiation.is_some() {
                                    // a template field resolving under
                                    // the instantiation's concrete args:
                                    // mint the row and let
                                    // `check_map_field_keys` report at
                                    // the instantiation's own span
                                    return self.mk_map(key, val);
                                }
                                let msg = self.map_key_err(key);
                                self.err(sp, msg);
                                return TY_ERR;
                            }
                            self.mk_map(key, val)
                        }
                        _ => {
                            self.err(sp, "`map` takes two type arguments (`map<K, V>`)");
                            TY_ERR
                        }
                    };
                }
                // primitives & builtins — names compare as symbols
                let prim = sym::primitive_ty(name);
                if let Some(p) = prim {
                    if !seg.generics.is_empty() {
                        self.err(sp, format!("`{}` takes no type arguments", self.name(name)));
                    }
                    return p;
                }
                // `Weak<T>` resolves like every core struct now —
                // the pre-weak M5 stub ("not supported in this build") that
                // pre-reserved the name is gone; the gated core structs
                // (`Weak`, `StackTrace`, `DisposalContext`, …) bind under
                // the ordinary used-surface path: only once the unit's
                // `use` bound the name (the primitives — `opaque`, `[T]`'s
                // `TyArray` — bind in every unit without it).
                // A used core struct is action, never ambient: it binds in
                // the module whose file used it (the per-file binding law),
                // while the name prelude (the primitive items) binds
                // everywhere.
                // `opaque` is the erasure primitive — ambient by kind,
                // a boot row (a declared/used type of the same name
                // shadows it, RFC 0005)
                if name == sym::OPAQUE
                    && self.find_data(name).is_none()
                    && self.extern_type(name).is_none()
                {
                    if !seg.generics.is_empty() {
                        self.err(sp, "`opaque` takes no type arguments");
                        return TY_ERR;
                    }
                    return TY_OPAQUE;
                }
                // `Future<T>` is core's source struct for the engine's
                // async handle: bound through `use core::{ Future }`, the
                // resolver instantiates the struct at the element (the
                // weave's ABI). Exactly one parameter.
                if name == sym::FUTURE
                    && (self.extern_type(name).is_some()
                        || self.extern_generics.contains_key(&name))
                {
                    return match seg.generics.as_slice() {
                        [g] => {
                            let elem = self.resolve_type(*g, env);
                            self.mk_future(elem)
                        }
                        _ => {
                            self.err(
                                sp,
                                "`Future<T>` takes exactly one type parameter — the answer type",
                            );
                            TY_ERR
                        }
                    };
                }
                {
                    // user types — LOCAL decls resolve in the current
                    // module only (a bare name from another module falls
                    // through and diagnoses with the qualified spelling)
                    if let Some(e) = self.enum_here(name) {
                        if !seg.generics.is_empty() {
                            self.err(
                                sp,
                                format!("enum `{}` takes no type arguments", self.name(name)),
                            );
                        }
                        return e.ty;
                    }
                    if let Some(d) = self.data_here(name) {
                        if d.generics.is_empty() {
                            if !seg.generics.is_empty() {
                                self.err(
                                    sp,
                                    format!("`{}` takes no type arguments", self.name(name)),
                                );
                            }
                            return d.ty;
                        }
                        if seg.generics.len() != d.generics.len() {
                            self.err(
                                sp,
                                format!(
                                    "`{}` takes {} type argument(s), {} given",
                                    self.name(name),
                                    d.generics.len(),
                                    seg.generics.len()
                                ),
                            );
                            return TY_ERR;
                        }
                        let args: Vec<TypeId> = seg
                            .generics
                            .iter()
                            .map(|g| self.resolve_type(*g, env))
                            .collect();
                        return self.mk_data_inst(name, args, sp);
                    }
                    // an own-package use binding (the intra-package import):
                    // the name resolves through the TARGET module's decls —
                    // the same rungs the qualified leaf rides (generics and
                    // the crossing predicate included)
                    if let Some(target) = self.own_use_target(name) {
                        let leaf = PathSeg {
                            name: seg.name,
                            generics: seg.generics.clone(),
                        };
                        let from = self.cur_mod.clone();
                        return self.resolve_qualified_leaf_ty(&from, &target, &leaf, sp, env);
                    }
                    // the removed engine-contract names (v20): a spelled
                    // `Disposal` in type position names its marker; a
                    // spelled `Iterable` reads the sequence hint. (`Future`/
                    // `RunContext` resolve through the native-type match
                    // above when bound; unbound they fall to the
                    // use-gate's scope fix like any gated name.)
                    if name == sym::ITERABLE || name == sym::DISPOSAL {
                        if let Some(msg) = self.engine_contract_head_error(name) {
                            self.err(sp, msg);
                            return TY_ERR;
                        }
                    }
                    if let Some(t) = self.iface_here(name) {
                        // an interface name in type position IS the
                        // object type — the bare name spells it
                        if seg.generics.is_empty() {
                            if t.id == u32::MAX {
                                self.err(sp, format!(
                                        "generic interface `{}` needs type arguments (e.g. `{}<i32>`)",
                                        self.name(name),
                                        self.name(name)
                                    ));
                                return TY_ERR;
                            }
                            return self.mk_iface_obj(t.id);
                        }
                        if seg.generics.len() != t.generics.len() {
                            self.err(
                                sp,
                                format!(
                                    "`{}` takes {} type argument(s), {} given",
                                    self.name(name),
                                    t.generics.len(),
                                    seg.generics.len()
                                ),
                            );
                            return TY_ERR;
                        }
                        let args: Vec<TypeId> = seg
                            .generics
                            .iter()
                            .map(|g| self.resolve_type(*g, env))
                            .collect();
                        let id = self.mk_iface_inst(name, args);
                        return self.mk_iface_obj(id);
                    }
                    // a used module's exported interface:
                    // the object type here, exactly like a declared
                    // one. A GENERIC head instantiates the carried
                    // placeholder descriptor — the interface's shape
                    // crosses the surface, so the spelling dispatches
                    // by the existing law (single concrete origin ⇒
                    // static, merged origins ⇒ vtable). The NAME
                    // gate is per file (the per-file binding law):
                    // the trait table itself stays unit-global (an
                    // impl may live in another module), so the
                    // strict per-file use check arms the rung.
                    if self.use_bound_in_file(name) {
                        if let Some(ext) = self.extern_trait(name).cloned() {
                            if seg.generics.is_empty() && ext.generics == 0 {
                                return self.mk_iface_obj(ext.id);
                            }
                            if seg.generics.is_empty() {
                                self.err(
                                    sp,
                                    format!(
                                    "generic interface `{}` needs type arguments (e.g. `{}<i32>`)",
                                    self.name(name),
                                    self.name(name)
                                ),
                                );
                                return TY_ERR;
                            }
                            if seg.generics.len() != ext.generics {
                                self.err(
                                    sp,
                                    format!(
                                        "`{}` takes {} type argument(s), {} given",
                                        self.name(name),
                                        ext.generics,
                                        seg.generics.len()
                                    ),
                                );
                                return TY_ERR;
                            }
                            let args: Vec<TypeId> = seg
                                .generics
                                .iter()
                                .map(|g| self.resolve_type(*g, env))
                                .collect();
                            let id = self.mint_extern_iface_inst(name, args);
                            return self.mk_iface_obj(id);
                        }
                    }
                    // used type: the exporter's
                    // scope-qualified id; link rebases it
                    // used generic template: unit-global by law
                    // (the impl/inst machinery reads it across
                    // modules), so the strict per-file use check
                    // arms the rung — the template binds for the
                    // files whose `use` named it.
                    if self.use_bound_in_file(name) {
                        if let Some(g) = self.extern_generics.get(&name).cloned() {
                            // a linked generic: the consumer spells the
                            // instantiation, the declaring package owns
                            // it — lay the mirror row out of the
                            // template and request the bodies
                            if seg.generics.len() != g.params.len() {
                                self.err(
                                    sp,
                                    format!(
                                        "`{}` takes {} type argument(s), {} given",
                                        self.name(name),
                                        g.params.len(),
                                        seg.generics.len()
                                    ),
                                );
                                return TY_ERR;
                            }
                            let args: Vec<TypeId> = seg
                                .generics
                                .iter()
                                .map(|g| self.resolve_type(*g, env))
                                .collect();
                            return self.mk_data_inst(name, args, sp);
                        }
                    }
                    // used type: the exporter's scope-qualified id;
                    // link rebases it. The per-file key IS the gate —
                    // a file that wrote no `use` of the name misses
                    // here and falls through.
                    if let Some(t) = self.extern_type(name) {
                        if !seg.generics.is_empty() {
                            self.err(
                                sp,
                                format!("used type `{}` takes no type arguments", self.name(name)),
                            );
                        }
                        return t;
                    }
                    // a local type alias: transparent — the
                    // name binds the target's id. A union alias errors
                    // here: unions are bound-only.
                    if self.alias_here(name).is_some() {
                        self.validate_alias(name);
                        let idx = self.aliases.iter().position(|x| x.name == name).unwrap();
                        if !seg.generics.is_empty() {
                            self.err(
                                sp,
                                format!(
                                    "alias `{}` takes no type arguments — aliases are non-generic",
                                    self.name(name)
                                ),
                            );
                        }
                        return match self.aliases[idx].resolved {
                            Some(AliasTarget::Ty(t)) => t,
                            Some(AliasTarget::Union) => {
                                self.err(sp, format!(
                                        "`{}` is a union alias — unions are bound-only, legal only in `requires` bounds",
                                        self.name(name)
                                    ));
                                TY_ERR
                            }
                            _ => TY_ERR,
                        };
                    }
                    if name == sym::SELF_TY {
                        self.err(sp, "`Self` is only valid inside a type body");
                        return TY_ERR;
                    }
                    let msg = self
                        .not_in_core_scope(name)
                        .or_else(|| self.use_elsewhere_hint(name))
                        .or_else(|| self.elsewhere_hint(name))
                        .unwrap_or_else(|| format!("unknown type `{}`", self.name(name)));
                    self.err(sp, msg);
                    TY_ERR
                }
            }
        }
    }

    // ---- qualified type paths (file modules, phase 3) ----

    /// A multi-seg type path (`layout::Column`, `pkg::grid::Cell`):
    /// the mod walk first — the head names a child `mod` of the
    /// current module or of an ancestor (nearest scope wins; the
    /// unit's OWN pkg name names the root module), the interior
    /// segments walk child mods, and the leaf must be a decl of the
    /// resolved module, visible under the crossing predicate. The
    /// fallbacks keep today's order AFTER the walk: a head naming a
    /// used package is the cross-package spelling positions refuse
    /// (the diagnostic names the use fix); anything else is the plain
    /// unknown type.
    fn resolve_qualified_ty(
        &mut self,
        segs: &[PathSeg],
        sp: Span,
        env: &[(IdentId, TypeId)],
    ) -> TypeId {
        let head = segs[0].name.ident;
        if segs[..segs.len() - 1]
            .iter()
            .any(|s| !s.generics.is_empty())
        {
            self.err(sp, "type arguments are not valid on a module segment");
            return TY_ERR;
        }
        let from = self.cur_mod.clone();
        if let Some(head_mod) = self.resolve_mod_head(&from, head) {
            let leaf = segs.last().expect("path has segments");
            let interior = &segs[1..segs.len() - 1];
            match self.walk_mod_path(&head_mod, interior) {
                Ok(m) => return self.resolve_qualified_leaf_ty(&from, &m, leaf, sp, env),
                Err((bad, walked)) => {
                    let at = if walked.is_empty() {
                        self.name(head).to_string()
                    } else {
                        walked
                    };
                    self.err(
                        sp,
                        format!(
                            "`{}` is not a module under `{}` — only `mod` children extend a qualified path",
                            self.name(bad),
                            at
                        ),
                    );
                    return TY_ERR;
                }
            }
        }
        // a used package's name as the head: the cross-package spelling
        // positions refuse — uses are the only cross-package door
        if self.used_pkgs.contains(self.name(head)) {
            let mut fix = String::new();
            for s in &segs[..segs.len() - 1] {
                fix.push_str(self.name(s.name.ident));
                fix.push_str("::");
            }
            let leaf = self.name(segs.last().expect("path has segments").name.ident);
            self.err(
                sp,
                format!(
                    "`{}` is a package, not a module — uses are the only cross-package door: `use {}{{ {} }}` first",
                    self.name(head),
                    fix,
                    leaf
                ),
            );
            return TY_ERR;
        }
        self.err(sp, format!("unknown type `{}`", seg_str(self, segs)));
        TY_ERR
    }

    /// The leaf of a qualified type path: a decl of module `m` (the
    /// path the segments walked), visible from `from` under the
    /// crossing predicate. Resolves exactly like the same decl would
    /// bare in its own module — generics and aliases included.
    fn resolve_qualified_leaf_ty(
        &mut self,
        from: &str,
        m: &str,
        leaf: &PathSeg,
        sp: Span,
        env: &[(IdentId, TypeId)],
    ) -> TypeId {
        let name = leaf.name.ident;
        let generics = &leaf.generics;
        // the decl must live in `m` — else the leaf-not-found error
        // naming the module (and where the name does live, if anywhere)
        let found = self.enum_in(m, name).is_some()
            || self.data_in(m, name).is_some()
            || self.iface_in(m, name).is_some()
            || self.alias_in(m, name).is_some();
        if !found {
            let msg = match self.type_home(name) {
                Some(home) => {
                    let q = home.replace('/', "::");
                    format!(
                        "`{}` is not declared in module `{}` ({}) — it lives in module `{}` — bind it with `use {q}::{{ {} }}`",
                        self.name(name),
                        m,
                        self.mods.display(m),
                        home,
                        self.name(name)
                    )
                }
                None => format!(
                    "`{}` is not declared in module `{}` ({})",
                    self.name(name),
                    m,
                    self.mods.display(m)
                ),
            };
            self.err(sp, msg);
            return TY_ERR;
        }
        // the crossing predicate: the decl's tier vs the requester
        let (vis, home) = if let Some(e) = self.enum_in(m, name) {
            (e.vis, m.to_string())
        } else if let Some(d) = self.data_in(m, name) {
            (d.vis, m.to_string())
        } else if let Some(i) = self.iface_in(m, name) {
            (i.vis, m.to_string())
        } else {
            (
                self.alias_in(m, name).expect("found above").vis,
                m.to_string(),
            )
        };
        if !self.vis_crosses(from, &home, vis) {
            let n = self.name(name);
            let hint = self.vis_hint(name, from, &home, vis);
            self.err(sp, format!("`{m}::{n}` — {hint}"));
            return TY_ERR;
        }
        // resolve per kind — the same arms the bare ladder runs
        if let Some(e) = self.enum_in(m, name) {
            if !generics.is_empty() {
                self.err(
                    sp,
                    format!("enum `{}` takes no type arguments", self.name(name)),
                );
            }
            return e.ty;
        }
        if let Some(d) = self.data_in(m, name) {
            if d.generics.is_empty() {
                if !generics.is_empty() {
                    self.err(sp, format!("`{}` takes no type arguments", self.name(name)));
                }
                return d.ty;
            }
            if generics.len() != d.generics.len() {
                self.err(
                    sp,
                    format!(
                        "`{}` takes {} type argument(s), {} given",
                        self.name(name),
                        d.generics.len(),
                        generics.len()
                    ),
                );
                return TY_ERR;
            }
            let args: Vec<TypeId> = generics
                .iter()
                .map(|g| self.resolve_type(*g, env))
                .collect();
            return self.mk_data_inst(name, args, sp);
        }
        if let Some(t) = self.iface_in(m, name) {
            // an interface name in type position IS the object type
            if generics.is_empty() {
                if t.id == u32::MAX {
                    self.err(
                        sp,
                        format!(
                            "generic interface `{}` needs type arguments (e.g. `{}<i32>`)",
                            self.name(name),
                            self.name(name)
                        ),
                    );
                    return TY_ERR;
                }
                return self.mk_iface_obj(t.id);
            }
            if generics.len() != t.generics.len() {
                self.err(
                    sp,
                    format!(
                        "`{}` takes {} type argument(s), {} given",
                        self.name(name),
                        t.generics.len(),
                        generics.len()
                    ),
                );
                return TY_ERR;
            }
            let args: Vec<TypeId> = generics
                .iter()
                .map(|g| self.resolve_type(*g, env))
                .collect();
            // the trait's signatures re-resolve from ITS module's AST
            let saved_mod = self.cur_mod.clone();
            self.cur_mod = m.to_string();
            let id = self.mk_iface_inst(name, args);
            self.cur_mod = saved_mod;
            return self.mk_iface_obj(id);
        }
        if self.alias_in(m, name).is_some() {
            self.validate_alias(name);
            let idx = self.aliases.iter().position(|a| a.name == name).unwrap();
            if !generics.is_empty() {
                self.err(
                    sp,
                    format!(
                        "alias `{}` takes no type arguments — aliases are non-generic",
                        self.name(name)
                    ),
                );
            }
            return match self.aliases[idx].resolved {
                Some(AliasTarget::Ty(t)) => t,
                Some(AliasTarget::Union) => {
                    self.err(sp, format!(
                        "`{}` is a union alias — unions are bound-only, legal only in `requires` bounds",
                        self.name(name)
                    ));
                    TY_ERR
                }
                _ => TY_ERR,
            };
        }
        unreachable!("leaf found above but no arm took it")
    }
}
