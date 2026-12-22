//! Type resolution: primitives, builtins (Array/Option/Result), user types
//! (including generic structs), interface objects, fn types;
//! naming-position resolution.

use super::*;

impl<'a> Ctx<'a> {
    /// The FOREIGN generic trait's mint half: one descriptor per
    /// type-argument list, built out of the CARRIED placeholder
    /// descriptor (the declaration arrived with the used module's
    /// exports, its signatures spelling the trait's parameters as `#<param>`
    /// placeholder rows). The substitution maps the placeholder leaves
    /// to the arguments by the crossing template law — the k-th DISTINCT
    /// leaf in signature walk order is the trait's k-th generic, the
    /// same first-appearance reading the dispatch sites run
    /// (`descriptor_leaf_env`) — and the trait's own object leaves
    /// (`?Self`-spelled parameters) re-spell to the NEW instantiation's
    /// object. Cached in `iface_inst` alongside the local mints, so a
    /// spelling and an impl head land on one descriptor.
    pub(crate) fn mint_foreign_iface_inst(&mut self, name: IdentId, args: Vec<TypeId>) -> u32 {
        if let Some(&id) = self.iface_inst.get(&(name, args.clone())) {
            return id;
        }
        let base_id = self.foreign_trait(name).map(|e| e.id).unwrap_or(u32::MAX);
        self.mint_iface_inst_from_desc(base_id, name, args)
    }

    /// The mint core, keyed by the BASE DESCRIPTOR's table row (not a
    /// name): the use-both gate leaves interfaces the consumer never
    /// NAMED registered namelessly (`add_foreign_iface_decl`'s `None`
    /// binding) — a signature's interface-typed param still carries the
    /// descriptor id, and the substitution re-mints from it directly.
    pub(crate) fn mint_iface_inst_from_desc(
        &mut self,
        base_id: u32,
        base_ident: IdentId,
        args: Vec<TypeId>,
    ) -> u32 {
        if let Some(&id) = self.iface_inst.get(&(base_ident, args.clone())) {
            return id;
        }
        let id = self.ifaces.len() as u32;
        let base_label = self.iface_base_label(base_ident).unwrap_or_default();
        let tname = if args.is_empty() {
            base_label.clone()
        } else {
            format!(
                "{}<{}>",
                base_label,
                args.iter()
                    .map(|a| self.type_name(*a).to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let row_name = rut_ir::Name::new(base_ident, tname);
        self.ifaces.push(IfaceDesc {
            name: row_name,
            base: base_ident,
            args: args.clone(),
            generics: 0,
            methods: vec![],
        });
        self.iface_inst.insert((base_ident, args.clone()), id);
        let Some(base) = (base_id != u32::MAX)
            .then(|| self.ifaces.get(base_id as usize).cloned())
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
            methods.push(rut_ir::program::IfaceMethod {
                name: tm.name.clone(),
                params,
                ret,
                is_async: tm.is_async,
            });
        }
        self.ifaces[id as usize].methods = methods;
        id
    }

    /// The `Future<T>` protocol contract: one
    /// trait per type-argument list, its single member `yield(frame)`.
    /// The engine weaves impls for async fn frames; user impls register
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
        if let Some(&id) = self.iface_inst.get(&(name, vec![arg])) {
            return id;
        }
        let id = self.ifaces.len() as u32;
        let label = format!("Future<{}>", self.type_name(arg));
        let row_name = rut_ir::Name::new(name, label);
        let yield_name = rut_ir::Name::new(sym::YIELD, "yield");
        self.ifaces.push(IfaceDesc {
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
        self.iface_inst.insert((name, vec![arg]), id);
        id
    }

    /// The canonical engine-frame view an `await` reads after unwrapping
    /// the prelude `Future` struct's hidden slot box. Its fields are the
    /// frame's fixed prefix, in the engine's order; the answer lane
    /// carries the element (`state` is the fn's checkpoint enum at
    /// runtime — both are ref cells, so the repr law agrees).
    pub(crate) fn mk_future_frame(&mut self, elem: TypeId) -> TypeId {
        if let Some(t) = self.future_frames.get(&elem) {
            return *t;
        }
        let field = |_ctx: &mut Self, n: &str, ty: TypeId| rut_ir::types::FieldInfo {
            name: rut_ir::Name::new(sym::FRAME, n),
            ty,
            vis: rut_ir::types::FieldVis::Pub,
            is_const: false,
        };
        let fields = vec![
            field(self, "#state", TY_OPAQUE),
            field(self, "#cancelled", TY_BOOL),
            field(self, "#awaiter", TY_OPAQUE),
            field(self, "#pending", TY_OPAQUE),
            field(self, "#answer", elem),
        ];
        let row_name = rut_ir::Name::new(
            sym::FRAME,
            format!("#future_frame<{}>", self.type_name(elem)),
        );
        let ty = self.types.push(RutType {
            name: row_name,
            inst: None,
            kind: TyKind::AsyncFrame {
                fields,
                host: false,
            },
        });
        self.future_frames.insert(elem, ty);
        ty
    }

    /// The `Future<T>` handle: the ONE surface spelling of every async
    /// producer's answer (`async fn` calls, `async { }` blocks, `sleep`,
    /// the select/completer mints). It is the prelude's intrinsic
    /// generic struct
    /// instantiated at `elem` — the struct cell carries the engine's
    /// frame in its hidden slot 0. The internal `Future<elem>` vtable row
    /// (the frame ABI) is minted FIRST so every frame's yield slot
    /// exists.
    pub(crate) fn mk_future(&mut self, elem: TypeId) -> TypeId {
        self.mk_future_inst(sym::FUTURE, elem);
        let ty = match self.future_generic.clone() {
            Some(g) => self.mk_foreign_data_inst(sym::FUTURE, &g, vec![elem]),
            None => {
                // no prelude exports bound (a bare lir unit test): the
                // shape is still the struct's one private field
                let name = format!("Future<{}>", self.type_name(elem));
                let row_name = rut_ir::Name::new(sym::FUTURE, name);
                let h = self.mint("h");
                self.types.intern(RutType {
                    name: row_name,
                    inst: Some(rut_ir::types::Inst {
                        base: TY_ERR,
                        args: vec![elem],
                    }),
                    kind: TyKind::Struct {
                        fields: vec![rut_ir::types::FieldInfo {
                            name: h,
                            ty: TY_OPAQUE,
                            vis: rut_ir::types::FieldVis::Private,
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
                "`Disposal` is gone — mark the member: `struct T { [disposal] fn dispose_db(self, cx: DisposalContext) { .. } }` (the engine calls it at refcount zero; the name is free, the bracket designates)".to_string(),
            );
        }
        None
    }

    /// Resolve a type AST node into the type table. `env` binds generic
    /// params of the enclosing instantiation.
    pub(crate) fn resolve_type(&mut self, node: TyRef, env: &[(rut_ir::Name, TypeId)]) -> TypeId {
        let sp = self.at_any(node.any());
        match node {
            TyRef::Fn(h) => {
                let (params, ret) = {
                    let n = h.get(self.ast());
                    (n.params.clone(), n.ret)
                };
                let mut ptys = Vec::new();
                for p in params {
                    ptys.push(self.resolve_type(p, env));
                }
                // an omitted return is STRUCTURE (`None`) — the nil row,
                // exactly what the parse's synthesized path spelled
                let rty = match ret {
                    Some(r) => self.resolve_type(r, env),
                    None => TY_NIL,
                };
                self.mk_fn_ty(ptys, rty)
            }
            TyRef::Opt(h) => {
                let elem = self.resolve_type(h.get(self.ast()).inner, env);
                self.mk_opt(elem)
            }
            TyRef::Array(h) => {
                // `[T]` — the array type: grammar-spelled,
                // resolved directly, no export row behind it
                let elem = self.resolve_type(h.get(self.ast()).elem, env);
                self.mk_array(elem)
            }
            TyRef::Tuple(h) => {
                let mut etys = Vec::new();
                for e in h.get(self.ast()).elems.clone() {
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
                let segs = h.get(self.ast()).segs.clone();
                if segs.len() > 1 {
                    return self.resolve_qualified_ty(&segs, sp, env);
                }
                let seg = &segs[0];
                let name = seg.name.ident;
                // generic param?
                if seg.generics.is_empty() {
                    if let Some((_, t)) = env.iter().find(|(p, _)| p.id == name) {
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
                        self.err(
                            sp,
                            format!("`{}` takes no type arguments", self.spelling(seg.name)),
                        );
                    }
                    return p;
                }
                // `Weak<T>` resolves like every prelude struct now —
                // the pre-weak M5 stub ("not supported in this build") that
                // pre-reserved the name is gone; the gated prelude structs
                // (`Weak`, `StackTrace`, `DisposalContext`, …) bind under
                // the ordinary used-exports path: only once the unit's
                // `use` bound the name (the primitives — `opaque`, `[T]`'s
                // `TyArray` — bind in every unit without it).
                // A used prelude struct is action, never ambient: it binds in
                // the module whose file used it (the per-file binding law),
                // while the name prelude (the primitive items) binds
                // everywhere.
                // `opaque` is the erasure primitive — ambient by kind,
                // a boot row (a declared/used type of the same name
                // shadows it, RFC 0005)
                if name == sym::OPAQUE
                    && self.find_data(name).is_none()
                    && self.foreign_type(name).is_none()
                {
                    if !seg.generics.is_empty() {
                        self.err(sp, "`opaque` takes no type arguments");
                        return TY_ERR;
                    }
                    return TY_OPAQUE;
                }
                // `Future<T>` is the prelude's intrinsic struct for the
                // engine's
                // async handle: bound through `use builtin::{ Future }`, the
                // resolver instantiates the struct at the element (the
                // weave's ABI). Exactly one parameter.
                if name == sym::FUTURE
                    && (self.foreign_type(name).is_some()
                        || self.foreign_generics.contains_key(&name))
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
                                format!(
                                    "enum `{}` takes no type arguments",
                                    self.spelling(seg.name)
                                ),
                            );
                        }
                        return e.ty;
                    }
                    if let Some(d) = self.data_here(name) {
                        if d.generics.is_empty() {
                            if !seg.generics.is_empty() {
                                self.err(
                                    sp,
                                    format!(
                                        "`{}` takes no type arguments",
                                        self.spelling(seg.name)
                                    ),
                                );
                            }
                            return d.ty;
                        }
                        if seg.generics.len() != d.generics.len() {
                            self.err(
                                sp,
                                format!(
                                    "`{}` takes {} type argument(s), {} given",
                                    self.spelling(seg.name),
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
                        let from = self.cur_mod;
                        return self.resolve_qualified_leaf_ty(from, target, &leaf, sp, env);
                    }
                    // the removed engine-contract names (v20): a spelled
                    // `Disposal` in type position names its marker; a
                    // spelled `Iterable` reads the sequence hint.
                    // (`Future` resolves through the native-type match
                    // above when bound; unbound it falls to the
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
                                        self.spelling(seg.name),
                                        self.spelling(seg.name)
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
                                    self.spelling(seg.name),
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
                    // arrives with the exports, so the spelling dispatches
                    // by the existing law (single concrete origin ⇒
                    // static, merged origins ⇒ vtable). The NAME
                    // gate is per file (the per-file binding law):
                    // the trait table itself stays unit-global (an
                    // impl may live in another module), so the
                    // strict per-file use check arms the rung.
                    if self.use_bound_in_file(name) {
                        if let Some(ext) = self.foreign_trait(name).cloned() {
                            if seg.generics.is_empty() && ext.generics == 0 {
                                return self.mk_iface_obj(ext.id);
                            }
                            if seg.generics.is_empty() {
                                self.err(
                                    sp,
                                    format!(
                                    "generic interface `{}` needs type arguments (e.g. `{}<i32>`)",
                                    self.spelling(seg.name),
                                    self.spelling(seg.name)
                                ),
                                );
                                return TY_ERR;
                            }
                            if seg.generics.len() != ext.generics {
                                self.err(
                                    sp,
                                    format!(
                                        "`{}` takes {} type argument(s), {} given",
                                        self.spelling(seg.name),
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
                            let id = self.mint_foreign_iface_inst(name, args);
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
                        if let Some(g) = self.foreign_generics.get(&name).cloned() {
                            // a linked generic: the consumer spells the
                            // instantiation, the declaring package owns
                            // it — lay the mirror row out of the
                            // template and request the bodies
                            if seg.generics.len() != g.params.len() {
                                self.err(
                                    sp,
                                    format!(
                                        "`{}` takes {} type argument(s), {} given",
                                        self.spelling(seg.name),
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
                    if let Some(t) = self.foreign_type(name) {
                        if !seg.generics.is_empty() {
                            self.err(
                                sp,
                                format!(
                                    "used type `{}` takes no type arguments",
                                    self.spelling(seg.name)
                                ),
                            );
                        }
                        return t;
                    }
                    // a local type alias: transparent — the
                    // name binds the target's id. A union alias errors
                    // here: unions are bound-only.
                    if self.alias_here(name).is_some() {
                        self.validate_alias(name);
                        let idx = self.aliases.iter().position(|x| x.name.id == name).unwrap();
                        if !seg.generics.is_empty() {
                            self.err(
                                sp,
                                format!(
                                    "alias `{}` takes no type arguments — aliases are non-generic",
                                    self.spelling(seg.name)
                                ),
                            );
                        }
                        return match self.aliases[idx].resolved {
                            Some(AliasTarget::Ty(t)) => t,
                            Some(AliasTarget::Union) => {
                                self.err(sp, format!(
                                        "`{}` is a union alias — unions are bound-only, legal only in `requires` bounds",
                                        self.spelling(seg.name)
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
                        .builtin_spelling_err(seg.name)
                        .or_else(|| self.not_in_prelude_scope(seg.name))
                        .or_else(|| self.use_elsewhere_hint(seg.name))
                        .or_else(|| self.elsewhere_hint(seg.name))
                        .unwrap_or_else(|| format!("unknown type `{}`", self.spelling(seg.name)));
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
        sp: ModuleFileSpan,
        env: &[(rut_ir::Name, TypeId)],
    ) -> TypeId {
        let head_sp = segs[0].name;
        if segs[..segs.len() - 1]
            .iter()
            .any(|s| !s.generics.is_empty())
        {
            self.err(sp, "type arguments are not valid on a module segment");
            return TY_ERR;
        }
        let from = self.cur_mod;
        if let Some(head_mod) = self.resolve_mod_head(from, head_sp) {
            let leaf = segs.last().expect("path has segments");
            let interior = &segs[1..segs.len() - 1];
            match self.walk_mod_path(head_mod, interior) {
                Ok(m) => return self.resolve_qualified_leaf_ty(from, m, leaf, sp, env),
                Err((bad, walked)) => {
                    let at = if walked == ModuleId::ROOT {
                        self.spelling(head_sp).to_string()
                    } else {
                        self.mods.key(walked)
                    };
                    let bad_label = self.spelling(bad).to_string();
                    self.err(
                        sp,
                        format!(
                            "`{bad_label}` is not a module under `{at}` — only `mod` children extend a qualified path"
                        ),
                    );
                    return TY_ERR;
                }
            }
        }
        // a used package's name as the head: the cross-package spelling
        // positions refuse — uses are the only cross-package door
        let head_label = self.spelling(head_sp);
        if self.used_pkgs.contains(head_label) {
            let mut fix = String::new();
            for s in &segs[..segs.len() - 1] {
                fix.push_str(self.spelling(s.name));
                fix.push_str("::");
            }
            let leaf = self
                .spelling(segs.last().expect("path has segments").name)
                .to_string();
            let head_label = head_label.to_string();
            self.err(
                sp,
                format!(
                    "`{head_label}` is a package, not a module — uses are the only cross-package door: `use {fix}{{ {leaf} }}` first"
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
        from: ModuleId,
        m: ModuleId,
        leaf: &PathSeg,
        sp: ModuleFileSpan,
        env: &[(rut_ir::Name, TypeId)],
    ) -> TypeId {
        let name = leaf.name.ident;
        let name_sp = leaf.name;
        let generics = &leaf.generics;
        let m_key = self.mods.key(m);
        // the decl must live in `m` — else the leaf-not-found error
        // naming the module (and where the name does live, if anywhere)
        let found = self.enum_in(m, name).is_some()
            || self.data_in(m, name).is_some()
            || self.iface_in(m, name).is_some()
            || self.alias_in(m, name).is_some();
        if !found {
            let msg = match self.type_home(name) {
                Some(home) => {
                    let home_key = self.mods.key(home);
                    let q = home_key.replace('/', "::");
                    format!(
                        "`{}` is not declared in module `{}` ({}) — it lives in module `{}` — bind it with `use {q}::{{ {} }}`",
                        self.spelling(name_sp),
                        m_key,
                        self.mods.display(m),
                        home_key,
                        self.spelling(name_sp)
                    )
                }
                None => format!(
                    "`{}` is not declared in module `{}` ({})",
                    self.spelling(name_sp),
                    m_key,
                    self.mods.display(m)
                ),
            };
            self.err(sp, msg);
            return TY_ERR;
        }
        // the crossing predicate: the decl's tier vs the requester
        let (vis, home) = if let Some(e) = self.enum_in(m, name) {
            (e.vis, m)
        } else if let Some(d) = self.data_in(m, name) {
            (d.vis, m)
        } else if let Some(i) = self.iface_in(m, name) {
            (i.vis, m)
        } else {
            (self.alias_in(m, name).expect("found above").vis, m)
        };
        if !self.vis_crosses(from, home, vis) {
            let n = self.spelling(name_sp);
            let hint = self.vis_hint(n, from, home, vis);
            self.err(sp, format!("`{m_key}::{n}` — {hint}"));
            return TY_ERR;
        }
        // resolve per kind — the same arms the bare ladder runs
        if let Some(e) = self.enum_in(m, name) {
            if !generics.is_empty() {
                self.err(
                    sp,
                    format!("enum `{}` takes no type arguments", self.spelling(name_sp)),
                );
            }
            return e.ty;
        }
        if let Some(d) = self.data_in(m, name) {
            if d.generics.is_empty() {
                if !generics.is_empty() {
                    self.err(
                        sp,
                        format!("`{}` takes no type arguments", self.spelling(name_sp)),
                    );
                }
                return d.ty;
            }
            if generics.len() != d.generics.len() {
                self.err(
                    sp,
                    format!(
                        "`{}` takes {} type argument(s), {} given",
                        self.spelling(name_sp),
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
                            self.spelling(name_sp),
                            self.spelling(name_sp)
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
                        self.spelling(name_sp),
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
            // the trait's signatures re-resolve from ITS module's AST —
            // the filed decl's own file (the find's predicate keys the
            // module the node's file names; a re-export row lands on the
            // DECLARING module)
            let saved_mod = self.cur_mod;
            self.enter(t.node.file);
            let id = self.mk_iface_inst(name, args);
            self.cur_mod = saved_mod;
            return self.mk_iface_obj(id);
        }
        if self.alias_in(m, name).is_some() {
            self.validate_alias(name);
            let idx = self.aliases.iter().position(|a| a.name.id == name).unwrap();
            if !generics.is_empty() {
                self.err(
                    sp,
                    format!(
                        "alias `{}` takes no type arguments — aliases are non-generic",
                        self.spelling(name_sp)
                    ),
                );
            }
            return match self.aliases[idx].resolved {
                Some(AliasTarget::Ty(t)) => t,
                Some(AliasTarget::Union) => {
                    self.err(sp, format!(
                        "`{}` is a union alias — unions are bound-only, legal only in `requires` bounds",
                        self.spelling(name_sp)
                    ));
                    TY_ERR
                }
                _ => TY_ERR,
            };
        }
        unreachable!("leaf found above but no arm took it")
    }

    /// Settle an alias's target (pass 1b): each member must
    /// resolve as a type or trait — located early errors; forward refs
    /// are legal, a cycle (`type A = B; type B = A;`) diagnoses at the
    /// re-entered alias. The target resolves HERE, at the declaration —
    /// used or not (`type Foo = NotAType;` diagnoses even in a dead
    /// program); there is no deferring alias path.
    pub(crate) fn validate_alias(&mut self, name: IdentId) {
        let Some(idx) = self.aliases.iter().position(|a| a.name.id == name) else {
            return;
        };
        match self.aliases[idx].resolved {
            Some(AliasTarget::Pending) => {
                let sp = self.aliases[idx].node.span(self.files);
                let n = self.aliases[idx].name.text.clone();
                self.err(
                    sp,
                    format!("recursive type alias `{n}` — an alias chain must end at a real type"),
                );
                self.aliases[idx].resolved = Some(AliasTarget::Error);
                return;
            }
            Some(_) => return,
            None => {}
        }
        self.aliases[idx].resolved = Some(AliasTarget::Pending);
        let target = self.aliases[idx].target;
        // the target resolves in the ALIAS's own file — the declaration's
        // scope (a qualified leaf may validate an alias of another
        // module; the filed target never rides the walk's tree)
        let saved_mod = self.cur_mod;
        self.enter(target.file);
        match target.value {
            TyRef::Union(h) => {
                // a union alias: every member must resolve (as a type or
                // trait); the union itself never becomes a value type
                for e in h.get(self.ast()).elems.clone() {
                    self.resolve_type(e, &[]);
                }
                if matches!(self.aliases[idx].resolved, Some(AliasTarget::Pending)) {
                    self.aliases[idx].resolved = Some(AliasTarget::Union);
                }
            }
            _ => {
                let t = self.resolve_type(target.value, &[]);
                if matches!(self.aliases[idx].resolved, Some(AliasTarget::Pending)) {
                    self.aliases[idx].resolved = Some(AliasTarget::Ty(t));
                }
            }
        }
        self.cur_mod = saved_mod;
    }
}

pub(crate) fn seg_str(ctx: &Ctx, segs: &[PathSeg]) -> String {
    segs.iter()
        .map(|s| ctx.spelling(s.name).to_string())
        .collect::<Vec<_>>()
        .join("::")
}
