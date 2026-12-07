//! Collection: pass 1 declares types (enums, structs,
//! structs, ifaces), pass 2 members/fns/consts. Record payloads are slot
//! arrays; body methods enter the instantiation queue eagerly.

use super::*;
use rut_core::binary::IfaceDesc;

impl<'a> Ctx<'a> {
    // ---- collection ----

    pub fn collect(&mut self) {
        let items = self.ast.root().items(self.ast).to_vec();
        // pass 0: the use rows — `used`, `use_sites`, and the ONE-NAME
        // REGISTRY's use claims — recorded BEFORE anything resolves (a
        // pass-1b field type may name a used generic, and the per-file
        // gate reads these rows). Each row is keyed by the file whose
        // `use` wrote it.
        for it in &items {
            let ItemRef::Use(uh) = *it else {
                continue;
            };
            let d = uh.get(self.ast);
            let (path, names) = (d.path.clone(), d.names.clone());
            self.cur_mod = self.mod_of(it.span(self.ast)).to_string();
            // THE ONE-NAME LAW: the use leaf claims its file-scope
            // name in the one registry — a SECOND spelling of the
            // same name in the SAME file (a decl of any kind, or
            // another use leaf, regardless of head or package,
            // including twice within one list) errors at the second
            // registration, citing the first. `use a::{x}; use
            // a::{y}` is fine: the NAME is the rule, not the package.
            let sp = it.span(self.ast);
            let head = path
                .first()
                .map(|h| self.name(h.ident).to_string())
                .unwrap_or_default();
            for n in &names {
                self.claim_one_name(n.ident, NameKind::Use, sp, Some(head.clone()));
            }
            // record what the module wrote — the binding gate for
            // used surfaces (used, never ambient). The binding is per
            // FILE — each name records the module whose file bound it
            // (a flat package records one module, `""`, and gates
            // exactly as before).
            for n in &names {
                self.used.insert(n.ident);
                let sites = self.use_sites.entry(n.ident).or_default();
                if !sites.contains(&self.cur_mod) {
                    sites.push(self.cur_mod.clone());
                }
            }
            // module loading is resolved by the driver before body
            // compilation; without it, use statements
            // are a compile error only when the names are used
            if !self.allow_uses {
                for n in &names {
                    self.err(
                        sp,
                        format!(
                            "module loading is not available in this build — cannot use `{}`",
                            self.name(n.ident)
                        ),
                    );
                }
            }
        }
        // pass 1a: declare types (enums, structs, ifaces,
        // aliases) and the `mod NAME;` file edges, so every name is in
        // scope before any field/signature is resolved. Each arm
        // claims its file-scope name in the one-name registry first.
        for it in &items {
            // each file's decls resolve in THEIR module (phase 3): the
            // item's span names its file
            self.cur_mod = self.mod_of(it.span(self.ast)).to_string();
            match *it {
                ItemRef::ModDecl(h) => {
                    // the `mod NAME;` file edge binds a file-scope name
                    // like any decl (the loader mounts the body; the
                    // name is the edge's)
                    let d = h.get(self.ast);
                    self.claim_one_name(d.name.ident, NameKind::Mod, it.span(self.ast), None);
                }
                ItemRef::Enum(h) => {
                    let d = h.get(self.ast);
                    let members: Vec<IdentId> = d
                        .members
                        .iter()
                        .filter_map(|m| match m {
                            MemberRef::Member(mh) => Some(mh.get(self.ast).name.ident),
                            MemberRef::Error(_) => None,
                        })
                        .collect();
                    self.collect_enum(*it, d.vis(), d.name.ident, &members)
                }
                ItemRef::Struct(h) => {
                    let d = h.get(self.ast).clone();
                    // THE INTRINSIC PACKAGE GATE — a struct the engine
                    // implements is legal only in the engine package.
                    if d.linkage() == Linkage::Intrinsic {
                        self.gate_intrinsic_pkg(it.span(self.ast));
                    }
                    self.declare_data(
                        *it,
                        d.vis(),
                        d.name.ident,
                        &d.generics,
                        &d.requires,
                        &d.impls,
                        &d.methods,
                    );
                }
                ItemRef::Interface(h) => {
                    let d = h.get(self.ast).clone();
                    self.declare_iface(*it, d.vis(), d.name.ident, &d.generics, &d.methods)
                }
                ItemRef::Alias(h) => self.declare_alias(*it, h.get(self.ast)),
                ItemRef::Primitive(h) => {
                    let d = h.get(self.ast);
                    let pname = d.name.ident;
                    // THE INTRINSIC PACKAGE GATE — a boot primitive is
                    // the engine's; the grammar's one spelling is
                    // `intrinsic primitive`.
                    if self.gate_intrinsic_pkg(it.span(self.ast)) {
                        if !rut_core::binary::is_boot_primitive(pname) {
                            self.err(
                                d.name.span,
                                format!(
                                    "`{}` is not a boot primitive — the primitive set is `str`/`bytes`/`opaque`/`map` and the numeric widths",
                                    self.name(pname)
                                ),
                            );
                        } else {
                            // arity law: `map` takes exactly two type
                            // parameters; every other boot primitive takes
                            // none (a primitive's generics are language
                            // vocabulary, never a user knob)
                            if pname == sym::MAP {
                                if d.generics.len() != 2 {
                                    self.err(
                                        it.span(self.ast),
                                        "`map` takes exactly two type parameters (`map<K, V>`)",
                                    );
                                }
                            } else if !d.generics.is_empty() {
                                self.err(
                                    it.span(self.ast),
                                    format!("`{}` takes no type parameters", self.name(pname)),
                                );
                            }
                            for m in &d.members {
                                let MethodRef::Method(mh) = *m else {
                                    continue;
                                };
                                let mname = mh.get(self.ast).name.ident;
                                if !rut_core::binary::is_lowered_prim_member(pname, mname) {
                                    self.err(
                                        mh.span(self.ast),
                                        format!(
                                            "`{}::{}(..)` has no lowering — a primitive member must be one the compiler implements",
                                            self.name(pname),
                                            self.name(mname)
                                        ),
                                    );
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        // pass 1b: validate alias targets first (each member resolves as
        // type or trait — forward refs legal, cycles error), then resolve
        // field types & trait signatures — with the names declared,
        // self/forward/mutual references are legal (recursive
        // shapes)
        for it in &items {
            if let ItemRef::Alias(h) = *it {
                self.cur_mod = self.mod_of(it.span(self.ast)).to_string();
                self.validate_alias(h.get(self.ast).name.ident);
            }
        }
        for it in &items {
            self.cur_mod = self.mod_of(it.span(self.ast)).to_string();
            let data_decl: Option<(IdentId, Vec<FieldRef>)> = match *it {
                ItemRef::Struct(h) => {
                    let d = h.get(self.ast);
                    Some((d.name.ident, d.fields.clone()))
                }
                _ => None,
            };
            if let Some((name, fields)) = data_decl {
                // generic records instantiate on use (mk_data_inst), so
                // their field types resolve under the PARAMETER
                // PLACEHOLDERS here — the template row crosses the
                // surface complete, and a consumer lays a concrete
                // instantiation out by substituting the placeholders
                let is_generic = self
                    .find_data(name)
                    .map(|d| !d.generics.is_empty())
                    .unwrap_or(false);
                if is_generic {
                    self.resolve_template_fields(name, &fields);
                } else {
                    self.resolve_data_fields(name, &fields);
                }
            }
            if let ItemRef::Interface(h) = *it {
                let (name, methods) = {
                    let d = h.get(self.ast);
                    (d.name.ident, d.methods.clone())
                };
                self.resolve_iface_sigs(*it, name, &methods)
            }
        }
        // pass 2: data-body members, fns, consts — each decl's
        // member signatures resolve in ITS module (same as the
        // pre-member-home per-item impl walk)
        for (name, d) in self.datas.clone() {
            self.cur_mod = self.mod_of(d.node.span(self.ast)).to_string();
            self.validate_data_members(name, &d);
        }
        for it in &items {
            self.cur_mod = self.mod_of(it.span(self.ast)).to_string();
            match *it {
                ItemRef::Fn(fh) => {
                    let f = fh.get(self.ast).clone();
                    let is_pub = f.vis() == Vis::Pub;
                    // THE EXPLICIT LANE: a bodyless fn is legal iff it
                    // is the engine's `intrinsic` declaration. A `host
                    // fn` keeps its own declaration-file lane (Decl mode
                    // spells the bodyless signature). A plain bodyless
                    // fn is neither — the old implicit "bodyless in core"
                    // lane is gone.
                    match f.linkage() {
                        Linkage::Intrinsic => {
                            self.gate_intrinsic_pkg(fh.span(self.ast));
                        }
                        Linkage::Host => {}
                        Linkage::Plain if f.body.is_none() => {
                            self.err(
                                fh.span(self.ast),
                                "a bodyless fn is the engine's — declare it `intrinsic`, or spell a body",
                            );
                        }
                        Linkage::Plain => {}
                    }
                    // THE DECLARATION-LEVEL REFUSALS (the weave carried
                    // them; a dead fn never reached it): an async fn's
                    // two legality laws fire at the declaration, call or
                    // no call — the marker refusal's shape. The weave's
                    // one-refusal-per-fn order is kept: generics first,
                    // then the first spelled-`cx` parameter.
                    if f.is_async() {
                        if !f.generics.is_empty() {
                            self.err(
                                fh.span(self.ast),
                                "generic async fns are not woven in this build (v1: monomorphic async fns)",
                            );
                        } else {
                            for p in &f.params {
                                let ParamRef::Param(ph) = *p else {
                                    continue;
                                };
                                let (name, t) = {
                                    let n = ph.get(self.ast);
                                    (n.name.ident, n.ty)
                                };
                                if let Some(t) = t {
                                    let spells_cx = name == sym::CX
                                        || matches!(t, TyRef::Path(ref th)
                                            if th.get(self.ast).segs.len() == 1
                                                && th.get(self.ast).segs[0].name.ident == sym::RUN_CONTEXT);
                                    if spells_cx {
                                        self.err(p.span(self.ast), format!(
                                            "`{}`: an async fn's parameters are ordinary values — the resume context is injected as `cx`, never spelled",
                                            self.name(name)
                                        ));
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    // THE ONE-NAME LAW, same file: the fn claims its
                    // file-scope name (the flat fn↔fn duplicate law's
                    // same-file half is the registry now).
                    if self.claim_one_name(f.name.ident, NameKind::Fn, it.span(self.ast), None) {
                        // THE CONSERVATIVE CROSS-MODULE GATE: two fns
                        // of one name in DIFFERENT modules still
                        // refuse — the compile keys (`FnKey::Free`,
                        // the instantiation map, the link ledger's
                        // `Free { name }` row) are name-keyed within
                        // the owner package; a same-named pair would
                        // share one compiled body. Same-file pairs
                        // never reach here (the claim above reported
                        // them).
                        if self.fn_index.contains(&f.name.ident) {
                            let msg = match self.fn_nodes.iter().find(|(n, _)| *n == f.name.ident) {
                                Some((_, node))
                                    if self.mod_of(node.span(self.ast)) != self.cur_mod =>
                                {
                                    let home = self.mod_of(node.span(self.ast)).to_string();
                                    format!(
                                        "duplicate fn `{}` — already declared in module `{}` ({})",
                                        self.name(f.name.ident),
                                        home,
                                        self.mods.display(&home)
                                    )
                                }
                                _ => {
                                    format!("duplicate fn `{}`", self.name(f.name.ident))
                                }
                            };
                            self.err(it.span(self.ast), msg);
                        }
                    }
                    self.fn_index.push(f.name.ident);
                    self.fn_nodes.push((f.name.ident, fh));
                    // `entry fn` — the host-callable surface;
                    // signature checked against the crossing rule below
                    if f.entry() {
                        self.entries.push(f.name.ident);
                        self.entry_nodes.push((f.name.ident, fh));
                    }
                    if is_pub {
                        // name recorded; the func id binds at finalize
                        self.exports.push((f.name.ident, u32::MAX));
                    }
                }
                ItemRef::ModuleConst(h) => {
                    let d = h.get(self.ast);
                    // THE ONE-NAME LAW: the module const claims its
                    // file-scope name. Cross-module const↔let needs no
                    // gate: the const lane resolves per file (`const_in`).
                    self.claim_one_name(
                        d.name.ident,
                        NameKind::ModuleConst,
                        it.span(self.ast),
                        None,
                    );
                    self.module_consts
                        .push((d.name.ident, d.ty, d.init, d.vis()));
                }
                _ => {}
            }
        }
    }

    /// THE INTRINSIC PACKAGE GATE: `intrinsic` is the engine package's
    /// linkage — only [`sym::ENGINE_PKG`] may spell it. The message uses
    /// the constant, so it reads `core` until Phase 5 flips the value.
    /// `true` = the spelling is legal here.
    fn gate_intrinsic_pkg(&mut self, sp: Span) -> bool {
        if self.own_spec == sym::ENGINE_PKG {
            return true;
        }
        self.err(
            sp,
            format!(
                "`intrinsic` is the engine package's linkage — only `{}` may spell it",
                sym::ENGINE_PKG
            ),
        );
        false
    }

    /// THE ONE-NAME LAW (per file): claim `(cur_mod, name)` for
    /// `kind`. The FIRST spelling claims; the SECOND registration
    /// errors at its own span, citing the first — the use-citation
    /// shape when the first binder is a `use` leaf (`` `use
    /// head::{ x }` already binds it in this file ``), the decl shape
    /// otherwise (`the <kind> already declares it in this file`).
    /// Uses register in pass 0, types/`mod` edges in 1a, fns/consts in
    /// 2 — so a fn↔type collision always errors AT the fn citing the
    /// type, and any use-involved pair cites the use. `false` = the
    /// name was taken; the caller skips its decl.
    fn claim_one_name(
        &mut self,
        name: IdentId,
        kind: NameKind,
        sp: Span,
        head: Option<String>,
    ) -> bool {
        // the `__builtin_*` namespace law first: a compiler-internal
        // word never claims a surface name outside core/core_host
        if let Some(msg) = self.builtin_spelling_err(name) {
            self.err(sp, msg);
            return false;
        }
        // the core_host reflect family's namespace law (the twin): the
        // raw engine rows spell only inside core/core_host — a use of
        // `core_host::{ reflect_* }` never claims the name
        if let Some(msg) = self.core_host_reflect_spelling_err(head.as_deref(), name) {
            self.err(sp, msg);
            return false;
        }
        let key = (self.cur_mod.clone(), name);
        if let Some((prev_kind, _, prev_head)) = self.one_name.get(&key).cloned() {
            let msg = match prev_kind {
                NameKind::Use => {
                    let head = prev_head.unwrap_or_default();
                    format!(
                        "duplicate name `{}` — `use {}::{{ {} }}` ({}) already binds it in this file",
                        self.name(name),
                        head,
                        self.name(name),
                        self.mods.display(&self.cur_mod),
                    )
                }
                prev => format!(
                    "duplicate name `{}` — the {} already declares it in this file",
                    self.name(name),
                    prev.word(),
                ),
            };
            self.err(sp, msg);
            return false;
        }
        self.one_name.insert(key, (kind, sp, head));
        true
    }

    /// The type declare sites' one-name sequence: the same-file law
    /// FIRST (a second same-file spelling errors at its own span,
    /// citing the first — a `use`-bound name cites the use), then the
    /// conservative cross-module gate ([`Ctx::type_declared_elsewhere`]
    /// — the name-keyed type tables keep the retired program-wide
    /// refusal), and only then the registry claim, so a conservatively
    /// refused decl never claims the name (a later same-file spelling
    /// cites what actually exists). `false` = the caller skips its
    /// decl.
    fn claim_type_name(&mut self, name: IdentId, kind: NameKind, sp: Span) -> bool {
        let key = (self.cur_mod.clone(), name);
        if self.one_name.contains_key(&key) {
            self.claim_one_name(name, kind, sp, None);
            return false;
        }
        if self.type_declared_elsewhere(name) {
            self.err(sp, self.dup_type_msg(name));
            return false;
        }
        self.claim_one_name(name, kind, sp, None)
    }

    pub(crate) fn collect_enum(
        &mut self,
        node: ItemRef,
        _vis: Vis,
        name: IdentId,
        members: &[IdentId],
    ) {
        let sp = node.span(self.ast);
        if !self.claim_type_name(name, NameKind::Enum, sp) {
            return;
        }
        // member values: sequential from 0
        let vals: Vec<(IdentId, i64)> = members
            .iter()
            .enumerate()
            .map(|(i, m)| (*m, i as i64))
            .collect();
        let ty = self.types.intern(RutType {
            name,
            kind: TyKind::Enum { members: vals },
        });
        let member_ids: Vec<IdentId> = members.to_vec();
        self.enums.push((
            name,
            EnumDecl {
                ty,
                members: member_ids,
                node,
                vis: _vis,
            },
        ));
    }

    /// Pass 1a — intern a struct placeholder and register its name.
    /// Fields are resolved later (pass 1b), so a field may name this type or
    /// any type declared later in the module (recursive shapes).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn declare_data(
        &mut self,
        node: ItemRef,
        _vis: Vis,
        name: IdentId,
        generics: &[IdentId],
        requires: &[(IdentId, TyRef)],
        impls: &[TyRef],
        methods: &[MethodRef],
    ) {
        let sp = node.span(self.ast);
        if !self.claim_type_name(name, NameKind::Struct, sp) {
            return;
        }
        // the instantiation ledger's owner anchor: this decl's bodies
        // live in this unit — every decl's origin IS its module (no
        // source crosses a boundary)
        self.decl_owner.insert(name, self.own_spec.clone());
        // generic records stay a template (empty fields) until instantiated;
        // `Box<T>` and monomorphization enter at `mk_data_inst`
        let placeholder = self.types.intern(RutType {
            name,
            kind: TyKind::Data { fields: vec![] },
        });
        let mut mths: Vec<(IdentId, Handle<MethodDeclNode>)> = Vec::new();
        for m in methods {
            let MethodRef::Method(mh) = *m else {
                continue;
            };
            mths.push((mh.get(self.ast).name.ident, mh));
        }
        let linkage = self.data_linkage(node);
        self.datas.push((
            name,
            DataDecl {
                ty: placeholder,
                node,
                fields: vec![],
                methods: mths,
                generics: generics.to_vec(),
                requires: requires.to_vec(),
                impls: Vec::new(),
                impls_cross: Vec::new(),
                impl_nodes: impls.to_vec(),
                vis: _vis,
                linkage,
            },
        ));
    }

    /// The declaration's linkage, read off its AST slot — a host struct
    /// stamps every field `Pub` (`Linkage::forces_pub`).
    fn data_linkage(&self, node: ItemRef) -> Linkage {
        match node {
            ItemRef::Struct(h) => h.get(self.ast).linkage(),
            _ => Linkage::Plain,
        }
    }

    /// The hidden-layout law's one synthesized field: an intrinsic
    /// struct carries exactly one private `opaque` slot at index 0; the
    /// AST and the source show no field (the engine mints by type name +
    /// this slot).
    fn intrinsic_hidden_field(&mut self) -> FieldInfo {
        FieldInfo {
            name: self.intern("h"),
            ty: TY_OPAQUE,
            vis: FieldVis::Private,
            is_const: false,
        }
    }

    /// Mark a type id bound from a used surface as intrinsic (v36) — the
    /// literal ban and the hidden-slot law read it. A generic template
    /// propagates the mark to its instantiations in `mk_extern_data_inst`.
    pub fn add_intrinsic_type(&mut self, ty: TypeId) {
        self.intrinsic_types.insert(ty);
    }

    /// Is `ty` an intrinsic (engine-minted) type? A local decl answers
    /// through its `DataDecl::linkage`; a used type answers through the
    /// bound surface's flag (generic instantiations inherit the
    /// template's mark).
    pub fn type_is_intrinsic(&self, ty: TypeId) -> bool {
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

    /// The AST member dial → the descriptor row's spelling
    /// ([`rut_core::types::FieldVis`]; rut-core has no AST dep, so the
    /// row carries this enum and the conversion lives at this
    /// boundary). A host struct crosses by construction
    /// ([`Linkage::forces_pub`]): its fields stamp `Pub` regardless of
    /// the dial; a plain struct member keeps the dial and defaults
    /// `Private`.
    fn field_vis_of(linkage: Linkage, fvis: Option<Vis>) -> FieldVis {
        if linkage.forces_pub() {
            return FieldVis::Pub;
        }
        match fvis {
            Some(Vis::Pub) => FieldVis::Pub,
            Some(Vis::Pkg) => FieldVis::Pkg,
            Some(Vis::Super) => FieldVis::Super,
            Some(Vis::Self_) | None => FieldVis::Private,
        }
    }

    /// Pass 1b, generic templates — resolve a generic record's field types
    /// under the PARAMETER PLACEHOLDERS (`param_placeholder`'s `#T` rows)
    /// and stamp them on the template row. The template then crosses the
    /// surface complete: a consumer lays `Vec<i64>` out by substituting
    /// the placeholders, without the declaring body in sight. The
    /// concrete instantiations still enter at `mk_data_inst`, which
    /// re-reads the declaration under the caller's substitution.
    pub(crate) fn resolve_template_fields(&mut self, name: IdentId, fields: &[FieldRef]) {
        let Some(idx) = self.datas.iter().position(|(n, _)| *n == name) else {
            return;
        };
        let ty = self.datas[idx].1.ty;
        let linkage = self.data_linkage(self.datas[idx].1.node);
        let generics = self.datas[idx].1.generics.clone();
        let env: Vec<(IdentId, TypeId)> = generics
            .iter()
            .map(|&p| (p, self.param_placeholder(p)))
            .collect();
        let mut resolved: Vec<FieldInfo> = Vec::new();
        for f in fields {
            let FieldRef::Field(fh) = *f else {
                continue;
            };
            let fd = fh.get(self.ast);
            let fty = self.resolve_sig_ty(fd.ty, &env, Some(ty));
            resolved.push(FieldInfo {
                name: fd.name.ident,
                ty: fty,
                vis: Self::field_vis_of(linkage, fd.vis()),
                is_const: fd.is_const(),
            });
        }
        if linkage == Linkage::Intrinsic {
            resolved.push(self.intrinsic_hidden_field());
        }
        let pi = self.types.dense(ty) as usize;
        self.types.types[pi].kind = TyKind::Data { fields: resolved };
    }

    /// Pass 1b — resolve a declared record's field types, stamp the payload
    /// layout, and fill the `DataDecl`'s field list.
    pub(crate) fn resolve_data_fields(&mut self, name: IdentId, fields: &[FieldRef]) {
        let Some(idx) = self.datas.iter().position(|(n, _)| *n == name) else {
            return;
        };
        let placeholder = self.datas[idx].1.ty;
        let linkage = self.data_linkage(self.datas[idx].1.node);
        let mut resolved: Vec<FieldInfo> = Vec::new();
        for f in fields {
            let FieldRef::Field(fh) = *f else {
                continue;
            };
            let fd = fh.get(self.ast);
            if fd.is_static() {
                self.err(
                    fh.span(self.ast),
                    "`static` fields do not exist — there is no mutable module state; thread state explicitly or hold it in an `opaque` container the host passes back",
                );
            }
            let fty = self.resolve_sig_ty(fd.ty, &[], Some(placeholder));
            resolved.push(FieldInfo {
                name: fd.name.ident,
                ty: fty,
                vis: Self::field_vis_of(linkage, fd.vis()),
                is_const: fd.is_const(),
            });
        }
        if linkage == Linkage::Intrinsic {
            resolved.push(self.intrinsic_hidden_field());
        }
        // publish the resolved field table on the descriptor (the literal
        // gate reads field visibility, never a kind)
        let pi = self.types.dense(placeholder) as usize;
        self.types.types[pi].kind = TyKind::Data {
            fields: resolved.clone(),
        };

        // collect fields with initializers + methods for the compiler
        let mut flds: Vec<FieldRow> = Vec::new();
        for f in fields {
            let FieldRef::Field(fh) = *f else {
                continue;
            };
            let fd = fh.get(self.ast);
            let fty = resolved
                .iter()
                .find(|x| x.name == fd.name.ident)
                .map(|x| x.ty)
                .unwrap_or(TY_I32);
            flds.push((fd.name.ident, fty, fd.init, fd.vis()));
        }
        if linkage == Linkage::Intrinsic {
            flds.push((self.intern("h"), TY_OPAQUE, None, None));
        }
        self.datas[idx].1.fields = flds;
    }

    /// Pass 1a — register a `type X = A;` / `type X = A | B;` alias,
    /// plain and union forms — one name, one decl: the
    /// alias head admits no members (a generic head is a parse error)
    /// and the name gate is the one-name sequence (same-file law,
    /// then the conservative cross-module gate) exactly like the
    /// enum/data/trait declare sites. The
    /// target validates in pass 1b (`validate_alias`), so forward
    /// references are legal.
    pub(crate) fn declare_alias(&mut self, node: ItemRef, h: &AliasNode) {
        let d = h;
        let sp = node.span(self.ast);
        if !self.claim_type_name(d.name.ident, NameKind::Alias, sp) {
            return;
        }
        self.aliases.push(AliasDecl {
            name: d.name.ident,
            node,
            target: d.target,
            resolved: None,
            vis: d.vis(),
        });
    }

    /// Pass 1a — reserve the trait's id and register its name; signatures
    /// are resolved in pass 1b, once every type name is in scope.
    pub(crate) fn declare_iface(
        &mut self,
        node: ItemRef,
        vis: Vis,
        name: IdentId,
        generics: &[NodeId2],
        _methods: &[MethodRef],
    ) {
        let sp = node.span(self.ast);
        if !self.claim_type_name(name, NameKind::Interface, sp) {
            return;
        }
        let id = if generics.is_empty() {
            let id = self.ifaces.len() as u32;
            self.ifaces.push(IfaceDesc {
                name,
                methods: vec![],
            });
            id
        } else {
            // a generic trait has no single id — `mk_iface_inst` allocates
            // one per type-argument list
            u32::MAX
        };
        self.iface_decls.push((
            name,
            IfaceDeclInfo {
                id,
                node,
                generics: generics.to_vec(),
                vis,
            },
        ));
    }

    /// Pass 1b — resolve a declared trait's method signatures.
    pub(crate) fn resolve_iface_sigs(
        &mut self,
        _node: ItemRef,
        name: IdentId,
        methods: &[MethodRef],
    ) {
        let Some(id) = self.iface_id_of(name) else {
            return;
        };
        let mut tms = Vec::new();
        for m in methods {
            let MethodRef::Method(mh) = *m else {
                continue;
            };
            let md = mh.get(self.ast);
            let mut ptys = Vec::new();
            for (i, p) in md.params.iter().enumerate() {
                match *p {
                    ParamRef::SelfParam(_) if i == 0 => {
                        // the receiver IS params[0] (the one-signature
                        // law): an interface member's receiver is the
                        // interface's own object type
                        ptys.push(self.mk_iface_obj(id));
                    }
                    ParamRef::SelfParam(_) => {
                        self.err(p.span(self.ast), "`self` must be the first parameter");
                    }
                    ParamRef::Param(ph) if ph.get(self.ast).ty.is_some() => {
                        ptys.push(self.resolve_iface_sig_ty(
                            ph.get(self.ast).ty.expect("checked"),
                            id,
                            &[],
                        ));
                    }
                    ParamRef::Param(_) => {
                        self.err(p.span(self.ast), "interface method parameters need types");
                        ptys.push(TY_I32);
                    }
                    ParamRef::Error(_) => ptys.push(TY_I32),
                }
            }
            let rty = md.ret.map(|r| self.resolve_iface_sig_ty(r, id, &[]));
            tms.push((md.name.ident, ptys, rty, md.is_async()));
        }
        // trait methods take `self` — except engine-contract
        // members, which may spell plain parameters only (`fn yield(cx: ..)`).
        // Either way the binary desc's params ARE the full signature: a
        // receiver member's params[0] is the interface's object type, the
        // one shape every call site lowers (the receiver is argv[0]).
        let mut desc = IfaceDesc {
            name,
            methods: vec![],
        };
        for (mname, ptys, rty, is_async) in tms {
            desc.methods.push(rut_core::binary::IfaceMethod {
                name: mname,
                params: ptys,
                ret: rty.unwrap_or(TY_NIL),
                is_async,
            });
        }
        self.ifaces[id as usize] = desc;
    }

    /// Resolve a trait-method signature type under `env`: a bare
    /// `Self` is the trait's object type.
    fn resolve_iface_sig_ty(
        &mut self,
        node: TyRef,
        iface_id: u32,
        env: &[(IdentId, TypeId)],
    ) -> TypeId {
        // a trait declaration's `Self` is the trait object at any
        // structural depth (`(?Self, ?E)` — the rut-json batch phase 1,
        // gap 2's signature half); the impl side resolves against its
        // concrete target through resolve_sig_ty
        let tobj = self.mk_iface_obj(iface_id);
        self.resolve_sig_ty_deep(node, env, Some(tobj))
    }

    /// Instantiate a generic trait for concrete type arguments:
    /// one `IfaceDesc` (and trait id) per type-argument list, cached.
    /// An IMPORTED generic interface routes to the carried-descriptor
    /// mint (`mint_extern_iface_inst`) at this choke point — a local
    /// `mk_iface_inst` run against an imported name would find no local
    /// decl, allocate, and CACHE AN EMPTY DESCRIPTOR under the same
    /// `(name, args)` key every later legit mint (an annotation, a
    /// signature substitution) fetches — the emptiness then leaks into
    /// the link's cross-module member check.
    pub fn mk_iface_inst(&mut self, name: IdentId, args: Vec<TypeId>) -> u32 {
        if self.extern_trait(name).is_some() {
            return self.mint_extern_iface_inst(name, args);
        }
        if let Some(&id) = self.iface_inst.get(&(name, args.clone())) {
            return id;
        }
        let tname = if args.is_empty() {
            self.interner.name(name).to_string()
        } else {
            format!(
                "{}<{}>",
                self.interner.name(name),
                args.iter()
                    .map(|a| {
                        if name == sym::FUTURE {
                            self.elem_spelling(*a)
                        } else {
                            self.type_name(*a).to_string()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        // the applied-NAME dedup: the substituted-impl lane
        // (`mint_iface_inst_from_desc` — the declaration's impl rows)
        // and this spelling lane must land on ONE descriptor, or the
        // declared pair's fill answers empty through the other
        // spelling. One applied name, one descriptor row.
        if let Some(existing) = self
            .ifaces
            .iter()
            .enumerate()
            .find(|(_, d)| self.interner.name(d.name) == tname)
            .map(|(i, _)| i as u32)
        {
            self.iface_inst.insert((name, args.clone()), existing);
            return existing;
        }
        let id = self.ifaces.len() as u32;
        let tname = self.intern(&tname);
        self.ifaces.push(IfaceDesc {
            name: tname,
            methods: vec![],
        });
        self.iface_inst.insert((name, args.clone()), id);
        let Some(info) = self.find_iface(name).cloned() else {
            return id;
        };
        let subst: Vec<(IdentId, TypeId)> = info
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        let methods: Vec<MethodRef> = match info.node {
            ItemRef::Interface(h) => h.get(self.ast).methods.clone(),
            _ => Vec::new(),
        };
        let mut desc = IfaceDesc {
            name: tname,
            methods: vec![],
        };
        for m in &methods {
            let MethodRef::Method(mh) = *m else {
                continue;
            };
            let md = mh.get(self.ast);
            let mut ptys = Vec::new();
            for (i, p) in md.params.iter().enumerate() {
                match *p {
                    ParamRef::SelfParam(_) if i == 0 => {
                        // the receiver IS params[0]: the interface's own
                        // object type (the minted instantiation's)
                        ptys.push(self.mk_iface_obj(id));
                    }
                    ParamRef::SelfParam(_) => {}
                    ParamRef::Param(ph) => {
                        if let Some(t) = ph.get(self.ast).ty {
                            ptys.push(self.resolve_iface_sig_ty(t, id, &subst));
                        }
                    }
                    _ => {}
                }
            }
            let rty = md.ret.map(|r| self.resolve_iface_sig_ty(r, id, &subst));
            desc.methods.push(rut_core::binary::IfaceMethod {
                name: md.name.ident,
                params: ptys,
                ret: rty.unwrap_or(TY_NIL),
                is_async: md.is_async(),
            });
        }
        self.ifaces[id as usize] = desc;
        id
    }

    /// A template-level placeholder type for a generic target's parameter
    /// (the `impl Readable<T> for Source<T>` form): a synthetic interned
    /// type named `#<param>`. `#` is no identifier character, so the name
    /// cannot collide with a user-spelled type, and structural interning
    /// (`TypeTable::intern` dedups on `(name, kind)`) gives one stable id
    /// per parameter name — which is what lands exact template duplicates
    /// on the same (trait, type) pair. The placeholder exists so trait-ref
    /// resolution and the coverage check can proceed; it is a
    /// template-level type, never a runtime one — the phase-2 dispatch
    /// half substitutes the struct's concrete argument per instantiation.
    pub fn param_placeholder(&mut self, p: IdentId) -> TypeId {
        let name = self.intern(&format!("#{}", self.name(p)));
        // reuse before mint: an existing `#<param>` empty-record row of
        // this spelling is THE placeholder (the surface build mints the
        // struct templates' leaves pre-attribution; a later mint — the
        // template window's, a hint's — must land on the SAME row or
        // the struct template splits from its own bodies). Seed-staged
        // rows are never reused: a carried `#<param>` spelling belongs
        // to the requester's world, never this unit's placeholders.
        if let Some(id) = self.types.dense_id_of_name(name) {
            let d = self.types.dense(id);
            let in_seed = self.carried_dense.iter().any(|(s, l)| d >= *s && d < s + l);
            if !in_seed {
                if let Some(row) = self.types.types.get(d as usize) {
                    if matches!(&row.kind, TyKind::Data { fields } if fields.is_empty()) {
                        return id;
                    }
                }
            }
        }
        self.types.intern_own(RutType {
            name,
            kind: TyKind::Data { fields: vec![] },
        })
    }

    /// Instantiate a generic record for concrete type arguments (monomorphization). The id is interned and cached before fields resolve
    /// so recursive shapes (`Node<T> { next: Option<Node<T>> }`) terminate.
    /// The struct's inline bounds gate the substitution here (admission-only) — once per concrete argument list, at the spelling
    /// that created it.
    /// Mint a type from its source spelling (the erasure fields' text is
    /// the only carrier across a scope block for a placeholder-spelled
    /// instantiation). Handles boot names, `?T`, tuples, and nested
    /// generic applications (`Either2<str, str>`) through the same
    /// instantiations the annotation path mints.
    pub fn type_from_text(&mut self, text: &str) -> Option<TypeId> {
        let text = text.trim();
        if let Some(inner) = text.strip_prefix('?') {
            let e = self.type_from_text(inner)?;
            return Some(self.mk_opt(e));
        }
        if text.starts_with('(') && text.ends_with(')') {
            let inner = &text[1..text.len() - 1];
            let parts = split_top_commas(inner);
            let mut tys = Vec::with_capacity(parts.len());
            for p in &parts {
                tys.push(self.type_from_text(p)?);
            }
            return Some(self.mk_tuple(tys));
        }
        if let Some((base, rest)) = text.split_once('<') {
            let args_text = rest.strip_suffix('>')?;
            let base_id = self.intern(base);
            let parts = split_top_commas(args_text);
            let mut args = Vec::with_capacity(parts.len());
            for p in &parts {
                args.push(self.type_from_text(p)?);
            }
            // the keyed primitive's carried spelling: re-mint through the
            // one constructor (the map row is structural, no decl)
            if base_id == sym::MAP {
                return match args.as_slice() {
                    [key, val] if self.map_key_ok(*key) => Some(self.mk_map(*key, *val)),
                    _ => None,
                };
            }
            if let Some(g) = self.extern_generics.get(&base_id).cloned() {
                if g.params.len() == args.len() {
                    return Some(self.mk_extern_data_inst(base_id, &g, args));
                }
            }
            if self.find_data(base_id).is_some() {
                let sp = self.ast.root().span(self.ast);
                return Some(self.mk_data_inst(base_id, args, sp));
            }
            return None;
        }
        let id = self.intern(text);
        if let Some(t) = sym::primitive_ty(id) {
            return Some(t);
        }
        self.types.dense_id_of_name(id)
    }

    pub fn mk_data_inst(&mut self, data: IdentId, args: Vec<TypeId>, sp: Span) -> TypeId {
        if let Some(&t) = self.type_inst.get(&(data, args.clone())) {
            return t;
        }
        // a generic bound from a used module's surface: the DECLARING
        // package owns the instantiation. The consumer lays the concrete
        // row out of the template's placeholder fields and routes the
        // bodies request to the owner — it never compiles them itself.
        if self.find_data(data).is_none() {
            if let Some(g) = self.extern_generics.get(&data).cloned() {
                let t = self.mk_extern_data_inst(data, &g, args);
                // key admission rides the instantiation: a template
                // field substituted to `map<f64, ..>` diagnoses here
                let fields = match self.types.kind(t) {
                    TyKind::Data { fields } => fields.clone(),
                    _ => Vec::new(),
                };
                self.check_map_field_keys(&fields, sp);
                return t;
            }
            return TY_ERR;
        }
        let Some(decl) = self.find_data(data).cloned() else {
            return TY_ERR;
        };
        let name = self.intern(&format!(
            "{}<{}>",
            self.name(data),
            args.iter()
                .map(|a| {
                    if data == sym::FUTURE {
                        self.elem_spelling(*a)
                    } else {
                        self.type_name(*a).to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        ));
        let ty = self.types.intern(RutType {
            name,
            kind: TyKind::Data { fields: vec![] },
        });
        self.type_inst.insert((data, args.clone()), ty);
        self.inst_data.insert(ty, (data, args.clone()));
        // the declaration's impl rows substitute per instantiation — the
        // same eager record `mk_extern_data_inst` lays. The declared-fill
        // walk reads this table wholesale, so the pair must exist even
        // when no site ever crosses the boundary. (A TEMPLATE mint — the
        // decl's own validation instantiating under the placeholders —
        // arrives with `decl.impls` still empty, and `record_type_impl`
        // excludes the template row anyway.)
        let env = self.impl_env(&decl.generics, &args);
        for id in self.subst_impl_rows(&decl.impls, &env) {
            self.record_type_impl(ty, id);
        }
        let env: Vec<(IdentId, TypeId)> = decl
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        // inline bounds gate the completed substitution —
        // the cache insert above keeps a bound-triggering instantiation of
        // the same record from recursing. The decl's fields and bounds
        // resolve in the DECL's module (phase 3) — a call site in any
        // other module substitutes into the declaration's own scope.
        let saved_mod = self.cur_mod.clone();
        self.cur_mod = self.mod_of(decl.node.span(self.ast)).to_string();
        self.admit_bounds(&decl.requires, &env, sp);
        let field_nodes: Vec<FieldRef> = match decl.node {
            ItemRef::Struct(h) => h.get(self.ast).fields.clone(),
            _ => Vec::new(),
        };

        let mut resolved: Vec<FieldInfo> = Vec::new();
        // the key-admission deferral: a concrete `map<bad-key, V>` field
        // resolves now without diagnosing; the one report is at `sp`
        // (this instantiation), never at the field declaration
        let saved_map_key = self.map_key_instantiation.replace(sp);
        for f in &field_nodes {
            let FieldRef::Field(fh) = *f else {
                continue;
            };
            let fd = fh.get(self.ast);
            if fd.is_static() {
                self.err(
                    fh.span(self.ast),
                    "`static` fields do not exist — there is no mutable module state; thread state explicitly or hold it in an `opaque` container the host passes back",
                );
            }
            let fty = self.resolve_sig_ty(fd.ty, &env, Some(ty));
            resolved.push(FieldInfo {
                name: fd.name.ident,
                ty: fty,
                vis: Self::field_vis_of(self.data_linkage(decl.node), fd.vis()),
                is_const: fd.is_const(),
            });
        }
        if decl.linkage == Linkage::Intrinsic {
            resolved.push(self.intrinsic_hidden_field());
        }
        self.map_key_instantiation = saved_map_key;
        self.cur_mod = saved_mod;
        let pi = self.types.dense(ty) as usize;
        self.types.types[pi].kind = TyKind::Data { fields: resolved };
        // key admission at the instantiation (the template laid the
        // placeholder rows; a concrete `Bag<f64>` names the site here)
        let resolved_fields = match &self.types.types[pi].kind {
            TyKind::Data { fields } => fields.clone(),
            _ => Vec::new(),
        };
        self.check_map_field_keys(&resolved_fields, sp);
        // the owner-anchored ledger row: wherever this unit's copy of the
        // instantiation travels, the key says whose it is — link unifies
        // rows sharing it into ONE program-wide instantiation
        let owner = self.intern(&self.owner_of_data(data));
        self.ledger_types.push(rut_core::binary::InstTy {
            owner,
            decl: data,
            args: args.clone(),
            ty,
        });
        ty
    }

    /// The foreign-generic instantiation path: substitute the template's
    /// placeholder fields with the concrete arguments, intern the mirror
    /// row, and route the request. `Placeholder` leaves match by their
    /// `#<param>` name text; structural wrappers (`[?T]`, `?T`, `Weak<T>`,
    /// `fn(..)`) rebuild through the structural interning, so equal shapes
    /// land on the rows the unit already uses. A row-kinded field
    /// (`Node<#T>` spelled inside the template) keeps the template's row —
    /// the mirror law covers the direct-argument shapes.
    pub fn mk_extern_data_inst(
        &mut self,
        data: IdentId,
        g: &ExternGeneric,
        args: Vec<TypeId>,
    ) -> TypeId {
        if let Some(&t) = self.type_inst.get(&(data, args.clone())) {
            return t;
        }
        let name = self.intern(&format!(
            "{}<{}>",
            self.name(data),
            args.iter()
                .map(|a| {
                    if data == sym::FUTURE {
                        self.elem_spelling(*a)
                    } else {
                        self.type_name(*a).to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        ));
        let mut env: std::collections::HashMap<String, TypeId> = std::collections::HashMap::new();
        for (p, &a) in g.params.iter().zip(args.iter()) {
            // the template's placeholder leaves spell `#<param>` — the
            // same convention `param_placeholder` mints with (the `#`
            // is no identifier character, so no user type collides)
            env.insert(format!("#{}", self.name(*p)), a);
        }
        let TyKind::Data { fields: template } = self.types.kind(g.template) else {
            return TY_ERR;
        };
        let template = template.clone();
        let fields: Vec<FieldInfo> = template
            .into_iter()
            .map(|mut f| {
                f.ty = self.subst_template_ty(f.ty, &env);
                f
            })
            .collect();
        let ty = self.types.intern(RutType {
            name,
            kind: TyKind::Data { fields },
        });
        self.type_inst.insert((data, args.clone()), ty);
        self.inst_data.insert(ty, (data, args.clone()));
        if self.intrinsic_types.contains(&g.template) {
            self.intrinsic_types.insert(ty);
        }
        // the template's declared impls substitute per instantiation —
        // the mirror row records the concrete ids and the emitted pairs
        if let Some(rows) = self.extern_generic_impls.get(&data).cloned() {
            let ids = self.subst_impl_rows(&rows, &env);
            for &id in &ids {
                self.record_type_impl(ty, id);
            }
            self.extern_type_impls.insert(ty, ids);
        }
        // a `class` has no outside literal — the gate names the mirror row

        let owner = self.intern(&g.owner);
        self.ledger_types.push(rut_core::binary::InstTy {
            owner,
            decl: data,
            args: args.clone(),
            ty,
        });
        self.request_inst(g.owner.clone(), data, args);
        ty
    }

    /// Run the key-admission predicate over a laid-out record's map
    /// fields (at any structural depth) at the instantiation's span.
    /// The template-substitution lane has no per-field span, so a
    /// concrete `Bag<f64>` reports at the spelling that created it. A
    /// placeholder key passes [`Ctx::map_key_ok`] silently.
    fn check_map_field_keys(&mut self, fields: &[FieldInfo], sp: Span) {
        let mut seen = std::collections::HashSet::new();
        for f in fields {
            self.check_map_key_in(f.ty, sp, 0, &mut seen);
        }
    }

    /// The recursive half: walk `Opt`/`Array`/`Map`/`Fn`/`Data` looking
    /// for a concrete `map` row whose key the admission law refuses.
    /// `seen` keeps one report per row and bounds a cyclic record.
    fn check_map_key_in(
        &mut self,
        t: TypeId,
        sp: Span,
        depth: u32,
        seen: &mut std::collections::HashSet<TypeId>,
    ) {
        if depth > 32 || !seen.insert(t) {
            return;
        }
        let Some(kind) = self
            .types
            .types
            .get(self.types.dense(t) as usize)
            .map(|r| r.kind.clone())
        else {
            return;
        };
        match kind {
            TyKind::Map { key, val } => {
                if !self.map_key_ok(key) {
                    let msg = self.map_key_err(key);
                    self.err(sp, msg);
                }
                self.check_map_key_in(key, sp, depth + 1, seen);
                self.check_map_key_in(val, sp, depth + 1, seen);
            }
            TyKind::Opt { elem } | TyKind::Array { elem } => {
                self.check_map_key_in(elem, sp, depth + 1, seen)
            }
            TyKind::Fn { params, ret } => {
                for p in params {
                    self.check_map_key_in(p, sp, depth + 1, seen);
                }
                self.check_map_key_in(ret, sp, depth + 1, seen);
            }
            TyKind::Data { fields } => {
                for f in fields {
                    self.check_map_key_in(f.ty, sp, depth + 1, seen);
                }
            }
            _ => {}
        }
    }

    /// Substitute one template type: a placeholder leaf (`#<param>`,
    /// matched by name text) becomes its argument; structural wrappers
    /// rebuild per element; everything else (boot rows, registered
    /// block rows) passes through — the consumer-side law for the
    /// carried surface signatures of generic structs.
    /// The interface-object row's substitution half — NAMELESS-SAFE:
    /// the row's own descriptor id is the base (the use-both gate
    /// leaves interfaces the consumer never named registered without a
    /// name binding; the param row still carries the id). Two shapes:
    /// — an APPLIED row spelling placeholder args (`Base<#T>`) re-mints
    ///   at the substituted arguments (the row's descriptor carries the
    ///   placeholder method sigs);
    /// — a BARE base row for a generic interface mints the applied inst
    ///   when the descriptor's placeholder leaves are ALL bound in
    ///   `env` (a well-formed signature's interface args are exactly
    ///   the method's generics by name — the crossing template law).
    /// `None` — the pass-through — when nothing mints.
    pub(crate) fn subst_iface_obj_row(
        &mut self,
        iface_id: u32,
        row_text: &str,
        env: &std::collections::HashMap<String, TypeId>,
    ) -> Option<TypeId> {
        let (base_text, leaves) = if let Some((base_text, rest)) = row_text.split_once('<') {
            let args_text = rest.strip_suffix('>')?;
            if !args_text.contains('#') {
                return None;
            }
            (base_text.to_string(), split_top_commas(args_text))
        } else {
            let base = self.iface_by_id(iface_id).clone();
            (row_text.to_string(), self.carried_trait_leaves(&base))
        };
        if leaves.is_empty() {
            return None;
        }
        let mut args = Vec::with_capacity(leaves.len());
        for leaf in &leaves {
            if let Some(&t) = env.get(leaf.as_str()) {
                args.push(t);
                continue;
            }
            {
                let t = self
                    .interner
                    .lookup(leaf.as_str())
                    .and_then(|iid| self.types.dense_id_of_name(iid))?;
                args.push(t)
            }
        }
        let iid = self.mint_iface_inst_from_desc(iface_id, &base_text, args, None);
        Some(self.mk_iface_obj(iid))
    }

    pub(crate) fn subst_template_ty(
        &mut self,
        id: TypeId,
        env: &std::collections::HashMap<String, TypeId>,
    ) -> TypeId {
        let text = self.types.type_at(id).name;
        let text = self.interner.name(text).to_string();
        if let Some(&arg) = env.get(&text) {
            return arg;
        }
        // a BARE method-generic leaf (`fn(E) -> nil` spells the
        // parameter without the `#` — the method-generic placeholder
        // materializes both spellings across a signature): the env keys
        // are the `#name` placeholders, so match the stripped text
        if !text.starts_with('#') && !text.contains('<') {
            if let Some(&arg) = env.get(&format!("#{text}")) {
                return arg;
            }
        }
        // the async handle's element is erased from the struct row's
        // fields; a placeholder-spelled inner (`Future<Either2<#T,#U>>`)
        // substitutes through the name text, then re-mints the struct
        if let Some(inner) = text
            .strip_prefix("Future<")
            .and_then(|s| s.strip_suffix('>'))
        {
            if inner.contains('#') {
                let mut sub = inner.to_string();
                for (k, v) in env.iter() {
                    let name = self.elem_spelling(*v);
                    sub = sub.replace(k, &name);
                }
                if !sub.contains('#') {
                    if let Some(e) = self.type_from_text(&sub) {
                        return self.mk_future(e);
                    }
                }
            }
        }
        // the async handle: its element rides the instantiation ledger
        // (the struct row's hidden slot erases it), so substitution must
        // re-mint the struct over the substituted element
        if let Some((decl, args)) = self.inst_data.get(&id).cloned() {
            if decl == sym::FUTURE && args.len() == 1 {
                let a = self.subst_template_ty(args[0], env);
                return if a == args[0] { id } else { self.mk_future(a) };
            }
        }
        let kind = self.types.kind(id).clone();
        let rebuilt = match kind {
            // a carried NAME-ONLY row (the field lists did not cross —
            // the surface's carried layout skipped it) whose text
            // mentions a placeholder: re-mint from the spelling. A
            // TUPLE (`fn((i32, #E)) -> nil`'s element pair) rebuilds at
            // the substituted elements; the nominal `Base<..>` shapes
            // fall through to the mirror re-mint below.
            TyKind::Data { fields }
                if fields.is_empty() && text.contains('#') && text.starts_with('(') =>
            {
                let inner = text.trim_start_matches('(').trim_end_matches(')');
                let mut parts: Vec<String> = Vec::new();
                let mut depth = 0usize;
                let mut cur = String::new();
                for ch in inner.chars() {
                    match ch {
                        '<' | '(' => {
                            depth += 1;
                            cur.push(ch);
                        }
                        '>' | ')' => {
                            depth = depth.saturating_sub(1);
                            cur.push(ch);
                        }
                        ',' if depth == 0 => {
                            parts.push(cur.trim().to_string());
                            cur = String::new();
                        }
                        _ => cur.push(ch),
                    }
                }
                if !cur.trim().is_empty() {
                    parts.push(cur.trim().to_string());
                }
                let mut ok = true;
                let mut etys: Vec<TypeId> = Vec::new();
                for (i, pt) in parts.iter().enumerate() {
                    let t = if let Some(&a) = env.get(pt.as_str()) {
                        a
                    } else if let Some(bare) = pt.strip_prefix('?') {
                        match env.get(bare).copied().or_else(|| {
                            self.interner
                                .lookup(bare)
                                .and_then(|bid| self.types.dense_id_of_name(bid))
                        }) {
                            Some(t) => self.mk_opt(t),
                            None => {
                                ok = false;
                                break;
                            }
                        }
                    } else {
                        match env.get(pt.as_str()).copied().or_else(|| {
                            self.interner
                                .lookup(pt)
                                .and_then(|iid| self.types.dense_id_of_name(iid))
                        }) {
                            Some(t) => t,
                            None => {
                                ok = false;
                                break;
                            }
                        }
                    };
                    let _ = i;
                    etys.push(t);
                }
                if ok && !etys.is_empty() {
                    let fs: Vec<FieldInfo> = etys
                        .iter()
                        .enumerate()
                        .map(|(i, &t)| FieldInfo {
                            name: self.intern(&i.to_string()),
                            ty: t,
                            vis: FieldVis::Pub,
                            is_const: false,
                        })
                        .collect();
                    let name = self.intern(&format!(
                        "({})",
                        etys.iter()
                            .map(|t| self.type_name(*t).to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                    Some(self.types.intern(RutType {
                        name,
                        kind: TyKind::Data { fields: fs },
                    }))
                } else {
                    None
                }
            }
            TyKind::Array { elem } => {
                let e = self.subst_template_ty(elem, env);
                Some(self.mk_array(e))
            }
            TyKind::Opt { elem } => {
                let e = self.subst_template_ty(elem, env);
                Some(self.mk_opt(e))
            }
            TyKind::Map { key, val } => {
                let k = self.subst_template_ty(key, env);
                let v = self.subst_template_ty(val, env);
                Some(self.mk_map(k, v))
            }
            TyKind::Fn { params, ret } => {
                let r = self.subst_template_ty(ret, env);
                let ps = params
                    .iter()
                    .map(|&p| self.subst_template_ty(p, env))
                    .collect();
                Some(self.mk_fn_ty(ps, r))
            }
            // a user trait object: the kind holds a unit-local
            // trait-table index with no structural element to
            // substitute — passes through... UNLESS the descriptor
            // spells APPLIED PLACEHOLDER args (`[interface]
            // Readable<#T>` — an extern method's signature param): the
            // un-minted row would leak the `#leaf` into the call's
            // expected types, and a cross-module method-generic call
            // would fail satisfaction against the dangling placeholder.
            // Re-mint at the substituted args — the same extern
            // instantiation the annotation path mints (the `iface_inst`
            // cache dedups a spelling and an annotation onto one row).
            TyKind::IfaceObj { iface_id } => {
                let row_name = self.ifaces[iface_id as usize].name;
                let row_text = self.interner.name(row_name).to_string();
                self.subst_iface_obj_row(iface_id, &row_text, env)
            }
            // a TUPLE (record with numeric fields) mentioning a
            // placeholder (`(?#T, ?DecodeJsonError)` — the generic fns'
            // return shapes): rebuild with the substituted fields. A
            // NOMINAL row whose name parses as `Base<..>` with a bound
            // foreign generic re-mints at the substituted arguments (the
            // mirror law — the owner request rides along). A row whose
            // fields substitute to themselves (a used struct's own row,
            // say) passes through unchanged.
            TyKind::Data { fields } if !fields.is_empty() => {
                if text.starts_with('(') {
                    let fs: Vec<FieldInfo> = fields
                        .iter()
                        .map(|f| FieldInfo {
                            name: f.name,
                            ty: self.subst_template_ty(f.ty, env),
                            vis: f.vis,
                            is_const: f.is_const,
                        })
                        .collect();
                    let changed = fs.iter().zip(fields.iter()).any(|(n, o)| n.ty != o.ty);
                    if changed {
                        let name = self.intern(&format!(
                            "({})",
                            fs.iter()
                                .map(|f| self.type_name(f.ty).to_string())
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                        Some(self.types.intern(RutType {
                            name,
                            kind: TyKind::Data { fields: fs },
                        }))
                    } else {
                        None
                    }
                } else if let Some((base_text, rest)) = text.split_once('<') {
                    let Some(args_text) = rest.strip_suffix('>') else {
                        return id;
                    };
                    let base_id = self.intern(base_text);
                    let Some(g) = self.extern_generics.get(&base_id).cloned() else {
                        return id;
                    };
                    let arg_texts = split_top_commas(args_text);
                    if arg_texts.len() != g.params.len() {
                        return id;
                    }
                    let mut args = Vec::with_capacity(arg_texts.len());
                    for a in &arg_texts {
                        if let Some(&t) = env.get(a.as_str()) {
                            args.push(t);
                            continue;
                        }
                        // a tuple ARGUMENT spelling (`Flow<(i32, #E)>`'s
                        // `(i32, #E)`) resolves STRUCTURALLY — each
                        // element substitutes (or resolves), and the
                        // tuple re-mints — never a dense hit on the
                        // carried placeholder spelling, which would pin
                        // the `#leaf` into the re-minted instantiation
                        if a.starts_with('(') && a.ends_with(')') {
                            let inner = &a[1..a.len() - 1];
                            let parts = split_top_commas(inner);
                            let mut etys = Vec::with_capacity(parts.len());
                            let mut ok = true;
                            for p in &parts {
                                let et = if let Some(&t) = env.get(p.as_str()) {
                                    t
                                } else if let Some(bare) = p.strip_prefix('?') {
                                    match env.get(bare).copied().or_else(|| {
                                        self.interner
                                            .lookup(bare)
                                            .and_then(|bid| self.types.dense_id_of_name(bid))
                                    }) {
                                        Some(t) => self.mk_opt(t),
                                        None => {
                                            ok = false;
                                            break;
                                        }
                                    }
                                } else {
                                    match env.get(p.as_str()).copied().or_else(|| {
                                        self.interner
                                            .lookup(p)
                                            .and_then(|iid| self.types.dense_id_of_name(iid))
                                    }) {
                                        Some(t) => t,
                                        None => {
                                            ok = false;
                                            break;
                                        }
                                    }
                                };
                                etys.push(et);
                            }
                            if ok && !etys.is_empty() {
                                args.push(self.mk_tuple(etys));
                                continue;
                            }
                            return id;
                        }
                        let aid = self.intern(a);
                        match self.types.dense_id_of_name(aid) {
                            Some(t) => args.push(t),
                            None => return id,
                        }
                    }
                    Some(self.mk_extern_data_inst(base_id, &g, args))
                } else {
                    None
                }
            }
            _ => None,
        };
        rebuilt.unwrap_or(id)
    }
}

/// Split a type-argument list at top-level commas (`Vec<Vec<i64>>, str`
/// → two arguments); nesting depth tracks `<`/`>` and `( )` (a tuple
/// argument's comma is not a separator).
pub fn split_top_commas(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut paren = 0usize;
    let mut cur = String::new();
    for ch in s.chars() {
        match ch {
            '<' => {
                depth += 1;
                cur.push(ch);
            }
            '>' => {
                depth = depth.saturating_sub(1);
                cur.push(ch);
            }
            '(' => {
                paren += 1;
                cur.push(ch);
            }
            ')' => {
                paren = paren.saturating_sub(1);
                cur.push(ch);
            }
            ',' if depth == 0 && paren == 0 => {
                out.push(cur.trim().to_string());
                cur = String::new();
            }
            _ => cur.push(ch),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}
