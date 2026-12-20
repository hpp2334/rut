//! Collection: pass 1 declares types (enums, structs,
//! structs, ifaces), pass 2 members/fns/consts. Record payloads are slot
//! arrays; body methods enter the instantiation queue eagerly.

use super::*;
use rut_ir::program::IfaceDesc;

impl<'a> Ctx<'a> {
    // ---- collection ----

    pub(crate) fn collect(&mut self, uses: &UseIndex) {
        // pass 0: the use rows — `use_sites`, and the ONE-NAME
        // REGISTRY's use claims — recorded BEFORE anything resolves (a
        // pass-1b field type may name a used generic, and the per-file
        // gate reads these rows). Each row is keyed by the file whose
        // `use` wrote it — the SAME rows, in the same order, the use
        // index bound from (`used` rides the index's own fill). The
        // rows' positions and files were minted in the ONE per-file use
        // walk (`index_uses`); collect reads the records.
        for row in uses.source_leaves() {
            self.cur_mod = row.file;
            // THE ONE-NAME LAW: the use leaf claims its file-scope
            // name in the one registry — a SECOND spelling of the
            // same name in the SAME file (a decl of any kind, or
            // another use leaf, regardless of head or package,
            // including twice within one list) errors at the second
            // registration, citing the first. `use a::{x}; use
            // a::{y}` is fine: the NAME is the rule, not the package.
            self.claim_one_name(row.name, NameKind::Use, row.span, Some(row.head.clone()));
            // record what the module wrote — the binding gate for
            // used modules' exports (used, never ambient). The binding is per
            // FILE — each name records the module whose file bound it
            // (a flat package records one module, `""`, and gates
            // exactly as before).
            let sites = self.use_sites.entry(row.name.ident).or_default();
            if !sites.contains(&self.cur_mod) {
                sites.push(self.cur_mod);
            }
        }
        // pass 1a: declare types (enums, structs, ifaces,
        // aliases) and the `mod NAME;` file edges, so every name is in
        // scope before any field/signature is resolved. Each arm
        // claims its file-scope name in the one-name registry first —
        // and each file's decls resolve in THEIR module (the walk's).
        for (i, _) in self.files.keys().enumerate() {
            self.enter(ModuleFileId(i as u32));
            let ast = self.ast();
            for it in ast.root().items(ast).to_vec() {
                match it {
                    ItemRef::ModDecl(h) => {
                        // the `mod NAME;` file edge binds a file-scope name
                        // like any decl (the loader mounts the body; the
                        // name is the edge's)
                        let d = h.get(ast);
                        self.claim_one_name(d.name, NameKind::Mod, self.at_any(it.any()), None);
                    }
                    ItemRef::Enum(h) => {
                        let d = h.get(ast);
                        let members: Vec<rut_ast::Name> = d
                            .members
                            .iter()
                            .filter_map(|m| match m {
                                MemberRef::Member(mh) => Some(mh.get(ast).name),
                                MemberRef::Error(_) => None,
                            })
                            .collect();
                        self.collect_enum(it, d.vis(), d.name, &members)
                    }
                    ItemRef::Struct(h) => {
                        let d = h.get(ast).clone();
                        // THE INTRINSIC PACKAGE GATE — a struct the engine
                        // implements is legal only in the engine package.
                        if d.linkage() == Linkage::Intrinsic {
                            self.gate_intrinsic_pkg(self.at_any(it.any()));
                        }
                        self.declare_data(
                            it,
                            d.vis(),
                            d.name,
                            &d.generics,
                            &d.requires,
                            &d.impls,
                            &d.methods,
                        );
                    }
                    ItemRef::Interface(h) => {
                        let d = h.get(ast).clone();
                        self.declare_iface(it, d.vis(), d.name, &d.generics, &d.methods)
                    }
                    ItemRef::Alias(h) => self.declare_alias(it, h.get(ast)),
                    ItemRef::Primitive(h) => {
                        let d = h.get(ast);
                        let pname = d.name.ident;
                        let plabel = self.spelling(d.name).to_string();
                        // THE INTRINSIC PACKAGE GATE — a boot primitive is
                        // the engine's; the grammar's one spelling is
                        // `intrinsic primitive`.
                        if self.gate_intrinsic_pkg(self.at_any(it.any())) {
                            if !rut_ir::primitives::is_boot_primitive(pname) {
                                self.err(
                                    self.name_at(d.name),
                                    format!(
                                        "`{plabel}` is not a boot primitive — the primitive set is `str`/`bytes`/`opaque`/`map` and the numeric widths"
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
                                            self.at_any(it.any()),
                                            "`map` takes exactly two type parameters (`map<K, V>`)",
                                        );
                                    }
                                } else if !d.generics.is_empty() {
                                    self.err(
                                        self.at_any(it.any()),
                                        format!("`{plabel}` takes no type parameters"),
                                    );
                                }
                                for m in &d.members {
                                    let MethodRef::Method(mh) = *m else {
                                        continue;
                                    };
                                    let mname = mh.get(ast).name;
                                    if !rut_ir::primitives::is_lowered_prim_member(
                                        pname,
                                        mname.ident,
                                    ) {
                                        self.err(
                                            self.at(mh),
                                            format!(
                                                "`{plabel}::{}(..)` has no lowering — a primitive member must be one the compiler implements",
                                                self.spelling(mname)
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
        }
        // pass 1b: validate alias targets first (each member resolves as
        // type or trait — forward refs legal, cycles error), then resolve
        // field types & trait signatures — with the names declared,
        // self/forward/mutual references are legal (recursive
        // shapes). One file at a time.
        for (i, _) in self.files.keys().enumerate() {
            self.enter(ModuleFileId(i as u32));
            let ast = self.ast();
            for it in ast.root().items(ast).to_vec() {
                if let ItemRef::Alias(h) = it {
                    self.validate_alias(h.get(ast).name.ident);
                }
            }
            for it in ast.root().items(ast).to_vec() {
                let data_decl: Option<(rut_ast::Name, Vec<FieldRef>)> = match it {
                    ItemRef::Struct(h) => {
                        let d = h.get(ast);
                        Some((d.name, d.fields.clone()))
                    }
                    _ => None,
                };
                if let Some((name, fields)) = data_decl {
                    let nid = name.ident;
                    // generic records instantiate on use (mk_data_inst), so
                    // their field types resolve under the PARAMETER
                    // PLACEHOLDERS here — the template row arrives complete
                    // in the exports, and a consumer lays a concrete
                    // instantiation out by substituting the placeholders
                    let is_generic = self
                        .find_data(nid)
                        .map(|d| !d.generics.is_empty())
                        .unwrap_or(false);
                    if is_generic {
                        self.resolve_template_fields(nid, &fields);
                    } else {
                        self.resolve_data_fields(nid, &fields);
                    }
                }
                if let ItemRef::Interface(h) = it {
                    let (name, methods) = {
                        let d = h.get(ast);
                        (d.name, d.methods.clone())
                    };
                    self.resolve_iface_sigs(it, name, &methods)
                }
            }
        }
        // pass 2: data-body members, fns, consts — each decl's
        // member signatures resolve in ITS module (the filed node's
        // own file, entered here)
        for (name, d) in self.datas.clone() {
            self.enter(d.node.file);
            self.validate_data_members(name, &d);
        }
        for (i, _) in self.files.keys().enumerate() {
            self.enter(ModuleFileId(i as u32));
            let ast = self.ast();
            for it in ast.root().items(ast).to_vec() {
                match it {
                    ItemRef::Fn(fh) => {
                        let f = fh.get(ast).clone();
                        let is_pub = f.vis() == Vis::Pub;
                        // THE EXPLICIT LANE: a bodyless fn is legal iff it
                        // is the engine's `intrinsic` declaration. A `host
                        // fn` row is the other bodiless decl (any package's
                        // source spells the row; its body the embedder
                        // binds). A plain bodyless fn is neither — the old
                        // implicit "bodyless in the prelude" lane is gone.
                        match f.linkage() {
                            Linkage::Intrinsic => {
                                self.gate_intrinsic_pkg(self.at(fh));
                            }
                            Linkage::Host => {}
                            Linkage::Plain if f.body.is_none() => {
                                self.err(
                                self.at(fh),
                                "a bodyless fn is the engine's — declare it `intrinsic`, or spell a body",
                            );
                            }
                            Linkage::Plain => {}
                        }
                        // THE DECLARATION-LEVEL REFUSALS (the weave carried
                        // them; a dead fn never reached it): an async fn's
                        // generic-legality law fires at the declaration,
                        // call or no call — the marker refusal's shape. The
                        // weave's one-refusal-per-fn order is kept.
                        if f.is_async() && !f.generics.is_empty() {
                            self.err(
                            self.at(fh),
                            "generic async fns are not woven in this build (v1: monomorphic async fns)",
                        );
                        }
                        // THE ONE-NAME LAW, same file: the fn claims its
                        // file-scope name (the flat fn↔fn duplicate law's
                        // same-file half is the registry now).
                        if self.claim_one_name(f.name, NameKind::Fn, self.at_any(it.any()), None) {
                            // THE CONSERVATIVE CROSS-MODULE GATE: two fns
                            // of one name in DIFFERENT modules still
                            // refuse — the compile keys (`FnKey::Free`,
                            // the instantiation map, the link ledger's
                            // `Free { name }` row) are name-keyed within
                            // the owner package; a same-named pair would
                            // share one compiled body. Same-file pairs
                            // never reach here (the claim above reported
                            // them).
                            if self.fn_index.iter().any(|n| n.id == f.name.ident) {
                                let msg = match self
                                    .fn_nodes
                                    .iter()
                                    .find(|(n, _)| n.id == f.name.ident)
                                {
                                    Some((_, node))
                                        if self.mod_of(node.span(self.files)) != self.cur_mod =>
                                    {
                                        let home = self.mod_of(node.span(self.files));
                                        format!(
                                        "duplicate fn `{}` — already declared in module `{}` ({})",
                                        self.spelling(f.name),
                                        self.mods.key(home),
                                        self.mods.display(home)
                                    )
                                    }
                                    _ => {
                                        format!("duplicate fn `{}`", self.spelling(f.name))
                                    }
                                };
                                self.err(self.at_any(it.any()), msg);
                            }
                        }
                        let fname = self.ir_name(f.name);
                        self.fn_index.push(fname.clone());
                        self.fn_nodes
                            .push((fname.clone(), InFile::new(self.cur_file(), fh)));
                        // `offer fn` — the host-callable surface;
                        // signature checked against the crossing rule below
                        if f.is_offer() {
                            self.offers.push(fname.clone());
                            self.offer_nodes
                                .push((fname, InFile::new(self.cur_file(), fh)));
                        }
                        // a host row is an ordinary DECL but never this
                        // lane's export: its own compile lays the row's
                        // export row (the compile law's host loop — `host`
                        // + `linkage: Host` + the row's registration name),
                        // so `exports` carries none
                        if is_pub && f.linkage() != Linkage::Host {
                            // name recorded; the func id binds at finalize
                            self.exports.push((self.ir_name(f.name), u32::MAX));
                        }
                    }
                    ItemRef::ModuleConst(h) => {
                        let d = h.get(ast);
                        // THE ONE-NAME LAW: the module const claims its
                        // file-scope name. Cross-module const↔let needs no
                        // gate: the const lane resolves per file (`const_in`).
                        self.claim_one_name(
                            d.name,
                            NameKind::ModuleConst,
                            self.at_any(it.any()),
                            None,
                        );
                        self.module_consts.push((
                            self.ir_name(d.name),
                            d.ty.map(|t| InFile::new(self.cur_file(), t)),
                            InFile::new(self.cur_file(), d.init),
                            d.vis(),
                        ));
                    }
                    _ => {}
                }
            }
        }
    }

    /// THE INTRINSIC PACKAGE GATE: `intrinsic` is the engine package's
    /// linkage — only the engine's own tree may spell it. THE MARKER
    /// GRANTS THE PRIVILEGE: the gate reads `engine_builtin`, never the
    /// spec string. The message keeps the name users know (`builtin`).
    /// `true` = the spelling is legal here.
    fn gate_intrinsic_pkg(&mut self, sp: ModuleFileSpan) -> bool {
        if self.engine_builtin {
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
        src: rut_ast::Name,
        kind: NameKind,
        sp: ModuleFileSpan,
        head: Option<String>,
    ) -> bool {
        let name = src.ident;
        // the `__builtin_*` namespace law first: a compiler-internal
        // word never claims a surface name outside the engine tree
        if let Some(msg) = self.builtin_spelling_err(src) {
            self.err(sp, msg);
            return false;
        }
        let key = (self.cur_mod, name);
        if let Some((prev_kind, _, prev_head)) = self.one_name.get(&key).cloned() {
            let msg = match prev_kind {
                NameKind::Use => {
                    let head = prev_head.unwrap_or_default();
                    format!(
                        "duplicate name `{}` — `use {}::{{ {} }}` ({}) already binds it in this file",
                        self.spelling(src),
                        head,
                        self.spelling(src),
                        self.mods.display(self.cur_mod),
                    )
                }
                prev => format!(
                    "duplicate name `{}` — the {} already declares it in this file",
                    self.spelling(src),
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
    fn claim_type_name(&mut self, src: rut_ast::Name, kind: NameKind, sp: ModuleFileSpan) -> bool {
        let name = src.ident;
        let key = (self.cur_mod, name);
        if self.one_name.contains_key(&key) {
            self.claim_one_name(src, kind, sp, None);
            return false;
        }
        if self.type_declared_elsewhere(name) {
            self.err(sp, self.dup_type_msg(name));
            return false;
        }
        self.claim_one_name(src, kind, sp, None)
    }

    pub(crate) fn collect_enum(
        &mut self,
        node: ItemRef,
        _vis: Vis,
        name: rut_ast::Name,
        members: &[rut_ast::Name],
    ) {
        let src = name;
        let name = name.ident;
        let sp = self.at_any(node.any());
        if !self.claim_type_name(src, NameKind::Enum, sp) {
            return;
        }
        // member values: sequential from 0 — each member's label is its
        // own source spelling (the AST name in hand)
        let member_names: Vec<rut_ir::Name> = members.iter().map(|m| self.ir_name(*m)).collect();
        let vals: Vec<(rut_ir::Name, i64)> = member_names
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, m)| (m, i as i64))
            .collect();
        let ty = self.types.intern(RutType {
            name: self.ir_name(src),
            inst: None,
            kind: TyKind::Enum { members: vals },
        });
        self.enums.push((
            name,
            EnumDecl {
                name: self.ir_name(src),
                ty,
                members: member_names,
                node: InFile::new(self.cur_file(), node),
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
        name: rut_ast::Name,
        generics: &[rut_ast::Name],
        requires: &[(rut_ast::Name, TyRef)],
        impls: &[TyRef],
        methods: &[MethodRef],
    ) {
        let src = name;
        let name = name.ident;
        let sp = self.at_any(node.any());
        if !self.claim_type_name(src, NameKind::Struct, sp) {
            return;
        }
        // the instantiation ledger's owner anchor: this decl's bodies
        // live in this unit — every decl's origin IS its module (no
        // source crosses a boundary)
        self.decl_owner.insert(name, self.own_spec.clone());
        // generic records stay a template (empty fields) until instantiated;
        // `Box<T>` and monomorphization enter at `mk_data_inst`
        let placeholder = self.types.intern(RutType {
            name: self.ir_name(src),
            inst: None,
            kind: TyKind::Struct { fields: vec![] },
        });
        let mut mths: Vec<(rut_ir::Name, InFile<Handle<MethodDeclNode>>)> = Vec::new();
        for m in methods {
            let MethodRef::Method(mh) = *m else {
                continue;
            };
            mths.push((
                self.ir_name(mh.get(self.ast()).name),
                InFile::new(self.cur_file(), mh),
            ));
        }
        let node = InFile::new(self.cur_file(), node);
        let linkage = self.data_linkage(node);
        self.datas.push((
            name,
            DataDecl {
                name: self.ir_name(src),
                ty: placeholder,
                node,
                fields: vec![],
                methods: mths,
                generics: generics.iter().map(|g| self.ir_name(*g)).collect(),
                requires: requires
                    .iter()
                    .map(|(g, t)| (self.ir_name(*g), InFile::new(self.cur_file(), *t)))
                    .collect(),
                impls: Vec::new(),
                impls_cross: Vec::new(),
                impl_nodes: impls
                    .iter()
                    .map(|t| InFile::new(self.cur_file(), *t))
                    .collect(),
                vis: _vis,
                linkage,
            },
        ));
    }

    /// The declaration's linkage, read off its AST slot — an
    /// `intrinsic` struct carries the engine's hidden-slot law. The
    /// slot is FILED; the read goes through its own file's tree.
    fn data_linkage(&self, node: InFile<ItemRef>) -> Linkage {
        match node.value {
            ItemRef::Struct(h) => h.get(self.ast()).linkage(),
            _ => Linkage::Plain,
        }
    }

    /// The hidden-layout law's one synthesized field: an intrinsic
    /// struct carries exactly one private `opaque` slot at index 0; the
    /// AST and the source show no field (the engine mints by type name +
    /// this slot).
    fn intrinsic_hidden_field(&mut self) -> FieldInfo {
        FieldInfo {
            name: self.mint("h"),
            ty: TY_OPAQUE,
            vis: FieldVis::Private,
            is_const: false,
        }
    }

    /// Mark a type id bound from a used surface as intrinsic (v36) — the
    /// literal ban and the hidden-slot law read it. A generic template
    /// propagates the mark to its instantiations in `mk_extern_data_inst`.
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

    /// The AST member dial → the descriptor row's spelling
    /// ([`rut_ir::types::FieldVis`]; rut-ir has no AST dep, so the
    /// row carries this enum and the conversion lives at this
    /// boundary). A struct member keeps the dial and defaults
    /// `Private`.
    fn field_vis_of(fvis: Option<Vis>) -> FieldVis {
        match fvis {
            Some(Vis::Pub) => FieldVis::Pub,
            Some(Vis::Pkg) => FieldVis::Pkg,
            Some(Vis::Super) => FieldVis::Super,
            Some(Vis::Self_) | None => FieldVis::Private,
        }
    }

    /// Pass 1b, generic templates — resolve a generic record's field types
    /// under the PARAMETER PLACEHOLDERS (`param_placeholder`'s `#T` rows)
    /// and stamp them on the template row. The template then arrives
    /// complete in the exports: a consumer lays `Vec<i64>` out by substituting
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
        let env: Vec<(rut_ir::Name, TypeId)> = generics
            .iter()
            .cloned()
            .map(|p| (p.clone(), self.param_placeholder(p)))
            .collect();
        let mut resolved: Vec<FieldInfo> = Vec::new();
        for f in fields {
            let FieldRef::Field(fh) = *f else {
                continue;
            };
            let fd = fh.get(self.ast());
            let fty = self.resolve_sig_ty(fd.ty, &env, Some(ty));
            resolved.push(FieldInfo {
                name: rut_ir::Name::new(fd.name.ident, self.spelling(fd.name)),
                ty: fty,
                vis: Self::field_vis_of(fd.vis()),
                is_const: fd.is_const(),
            });
        }
        if linkage == Linkage::Intrinsic {
            resolved.push(self.intrinsic_hidden_field());
        }
        self.types.row_mut(ty).kind = TyKind::Struct { fields: resolved };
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
            let fd = fh.get(self.ast());
            if fd.is_static() {
                self.err(
                    self.at(fh),
                    "`static` fields do not exist — there is no mutable module state; thread state explicitly or hold it in an `opaque` container the host passes back",
                );
            }
            let fty = self.resolve_sig_ty(fd.ty, &[], Some(placeholder));
            resolved.push(FieldInfo {
                name: rut_ir::Name::new(fd.name.ident, self.spelling(fd.name)),
                ty: fty,
                vis: Self::field_vis_of(fd.vis()),
                is_const: fd.is_const(),
            });
        }
        if linkage == Linkage::Intrinsic {
            resolved.push(self.intrinsic_hidden_field());
        }
        // publish the resolved field table on the descriptor (the literal
        // gate reads field visibility, never a kind)
        self.types.row_mut(placeholder).kind = TyKind::Struct {
            fields: resolved.clone(),
        };

        // collect fields with initializers + methods for the compiler
        let mut flds: Vec<FieldRow> = Vec::new();
        for f in fields {
            let FieldRef::Field(fh) = *f else {
                continue;
            };
            let fd = fh.get(self.ast());
            let fty = resolved
                .iter()
                .find(|x| x.name.id == fd.name.ident)
                .map(|x| x.ty)
                .unwrap_or(TY_I32);
            flds.push((
                self.ir_name(fd.name),
                fty,
                fd.init.map(|e| InFile::new(self.cur_file(), e)),
                fd.vis(),
            ));
        }
        if linkage == Linkage::Intrinsic {
            flds.push((self.mint("h"), TY_OPAQUE, None, None));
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
        let sp = self.at_any(node.any());
        if !self.claim_type_name(d.name, NameKind::Alias, sp) {
            return;
        }
        self.aliases.push(AliasDecl {
            name: self.ir_name(d.name),
            node: InFile::new(self.cur_file(), node),
            target: InFile::new(self.cur_file(), d.target),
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
        name: rut_ast::Name,
        generics: &[rut_ast::Name],
        _methods: &[MethodRef],
    ) {
        let src = name;
        let name = name.ident;
        let sp = self.at_any(node.any());
        if !self.claim_type_name(src, NameKind::Interface, sp) {
            return;
        }
        let id = if generics.is_empty() {
            let id = self.ifaces.len() as u32;
            self.ifaces.push(IfaceDesc {
                name: self.ir_name(src),
                base: name,
                args: vec![],
                generics: 0,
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
                name: self.ir_name(src),
                id,
                node: InFile::new(self.cur_file(), node),
                generics: generics.iter().map(|g| self.ir_name(*g)).collect(),
                vis,
            },
        ));
    }

    /// Pass 1b — resolve a declared trait's method signatures.
    pub(crate) fn resolve_iface_sigs(
        &mut self,
        _node: ItemRef,
        name: rut_ast::Name,
        methods: &[MethodRef],
    ) {
        let name_id = name.ident;
        let Some(id) = self.iface_id_of(name_id) else {
            return;
        };
        let mut tms = Vec::new();
        for m in methods {
            let MethodRef::Method(mh) = *m else {
                continue;
            };
            let md = mh.get(self.ast());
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
                        self.err(self.at_any(p.any()), "`self` must be the first parameter");
                    }
                    ParamRef::Param(ph) if ph.get(self.ast()).ty.is_some() => {
                        ptys.push(self.resolve_iface_sig_ty(
                            ph.get(self.ast()).ty.expect("checked"),
                            id,
                            &[],
                        ));
                    }
                    ParamRef::Param(_) => {
                        self.err(
                            self.at_any(p.any()),
                            "interface method parameters need types",
                        );
                        ptys.push(TY_I32);
                    }
                    ParamRef::Error(_) => ptys.push(TY_I32),
                }
            }
            let rty = md.ret.map(|r| self.resolve_iface_sig_ty(r, id, &[]));
            tms.push((md.name, ptys, rty, md.is_async()));
        }
        // trait methods take `self` — except engine-contract
        // members, which may spell plain parameters only. Either way the
        // binary desc's params ARE the full signature: a
        // receiver member's params[0] is the interface's object type, the
        // one shape every call site lowers (the receiver is argv[0]).
        let mut desc = IfaceDesc {
            name: self.ir_name(name),
            base: name_id,
            args: vec![],
            generics: 0,
            methods: vec![],
        };
        for (mname, ptys, rty, is_async) in tms {
            desc.methods.push(rut_ir::program::IfaceMethod {
                name: self.ir_name(mname),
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
        env: &[(rut_ir::Name, TypeId)],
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
    pub(crate) fn mk_iface_inst(&mut self, name: IdentId, args: Vec<TypeId>) -> u32 {
        if self.extern_trait(name).is_some() {
            return self.mint_extern_iface_inst(name, args);
        }
        if let Some(&id) = self.iface_inst.get(&(name, args.clone())) {
            return id;
        }
        let base_label = self
            .iface_decls
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, i)| i.name.text.to_string())
            .unwrap_or_default();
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
        let id = self.ifaces.len() as u32;
        let row_name = rut_ir::Name::new(name, tname.clone());
        self.ifaces.push(IfaceDesc {
            name: row_name.clone(),
            base: name,
            args: args.clone(),
            generics: 0,
            methods: vec![],
        });
        self.iface_inst.insert((name, args.clone()), id);
        let Some(info) = self.find_iface(name).cloned() else {
            return id;
        };
        let subst: Vec<(rut_ir::Name, TypeId)> = info
            .generics
            .iter()
            .cloned()
            .zip(args.iter().cloned())
            .collect();
        let methods: Vec<MethodRef> = match info.node.value {
            ItemRef::Interface(h) => h.get(self.ast()).methods.clone(),
            _ => Vec::new(),
        };
        let mut desc = IfaceDesc {
            name: row_name,
            base: name,
            args: args.clone(),
            generics: 0,
            methods: vec![],
        };
        for m in &methods {
            let MethodRef::Method(mh) = *m else {
                continue;
            };
            let md = mh.get(self.ast());
            let mut ptys = Vec::new();
            for (i, p) in md.params.iter().enumerate() {
                match *p {
                    ParamRef::SelfParam(_) if i == 0 => {
                        ptys.push(self.mk_iface_obj(id));
                    }
                    ParamRef::SelfParam(_) => {}
                    ParamRef::Param(ph) => {
                        if let Some(t) = ph.get(self.ast()).ty {
                            ptys.push(self.resolve_iface_sig_ty(t, id, &subst));
                        }
                    }
                    _ => {}
                }
            }
            let rty = md.ret.map(|r| self.resolve_iface_sig_ty(r, id, &subst));
            desc.methods.push(rut_ir::program::IfaceMethod {
                name: rut_ir::Name::new(md.name.ident, self.spelling(md.name)),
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
    pub(crate) fn param_placeholder(&mut self, p: rut_ir::Name) -> TypeId {
        let spelling: Box<str> = format!("#{}", p.text).into();
        let name = rut_ir::Name::new(p.id, spelling);
        // reuse before mint: an existing Param row for this parameter is
        // THE placeholder (the exports build mints the struct templates'
        // leaves pre-attribution; a later mint — the template window's,
        // a hint's — must land on the SAME row or the struct template
        // splits from its own bodies). Seed-staged rows are never reused:
        // a carried placeholder belongs to the requester's world, never
        // this unit's placeholders.
        if let Some(existing) = self.find_param_row(p.id) {
            return existing;
        }
        let kind_name = p;
        self.types.intern_own(RutType {
            name,
            inst: None,
            kind: TyKind::Param { name: kind_name },
        })
    }

    /// Instantiate a generic record for concrete type arguments (monomorphization). The id is interned and cached before fields resolve
    /// so recursive shapes (`Node<T> { next: Option<Node<T>> }`) terminate.
    /// The struct's inline bounds gate the substitution here (admission-only) — once per concrete argument list, at the spelling
    /// that created it.
    pub(crate) fn mk_data_inst(
        &mut self,
        data: IdentId,
        args: Vec<TypeId>,
        sp: ModuleFileSpan,
    ) -> TypeId {
        if let Some(&t) = self.type_inst.get(&(data, args.clone())) {
            return t;
        }
        // a generic bound from a used module's exports: the DECLARING
        // package owns the instantiation. The consumer lays the concrete
        // row out of the template's placeholder fields and routes the
        // bodies request to the owner — it never compiles them itself.
        if self.find_data(data).is_none() {
            if let Some(g) = self.extern_generics.get(&data).cloned() {
                let t = self.mk_extern_data_inst(data, &g, args);
                // key admission rides the instantiation: a template
                // field substituted to `map<f64, ..>` diagnoses here
                let fields = match self.types.kind(t) {
                    TyKind::Struct { fields } => fields.clone(),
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
        let base_name = self.types.type_at(decl.ty).name.clone();
        let name = format!(
            "{}<{}>",
            decl.name.text,
            args.iter()
                .map(|a| self.type_name(*a).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let row_name = rut_ir::Name::new(base_name.id, name);
        let ty = self.types.intern(RutType {
            name: row_name,
            inst: Some(rut_ir::types::Inst {
                base: decl.ty,
                args: args.clone(),
            }),
            kind: TyKind::Struct { fields: vec![] },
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
        let env: Vec<(rut_ir::Name, TypeId)> = decl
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
        let saved_mod = self.cur_mod;
        self.enter(decl.node.file);
        self.admit_bounds(&decl.requires, &env, sp);
        let field_nodes: Vec<FieldRef> = match decl.node.value {
            ItemRef::Struct(h) => h.get(self.ast()).fields.clone(),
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
            let fd = fh.get(self.ast());
            if fd.is_static() {
                self.err(
                    self.at(fh),
                    "`static` fields do not exist — there is no mutable module state; thread state explicitly or hold it in an `opaque` container the host passes back",
                );
            }
            let fty = self.resolve_sig_ty(fd.ty, &env, Some(ty));
            resolved.push(FieldInfo {
                name: rut_ir::Name::new(fd.name.ident, self.spelling(fd.name)),
                ty: fty,
                vis: Self::field_vis_of(fd.vis()),
                is_const: fd.is_const(),
            });
        }
        if decl.linkage == Linkage::Intrinsic {
            resolved.push(self.intrinsic_hidden_field());
        }
        self.map_key_instantiation = saved_map_key;
        self.cur_mod = saved_mod;
        self.types.row_mut(ty).kind = TyKind::Struct { fields: resolved };
        // key admission at the instantiation (the template laid the
        // placeholder rows; a concrete `Bag<f64>` names the site here)
        let resolved_fields = match self.types.kind(ty) {
            TyKind::Struct { fields } => fields.clone(),
            _ => Vec::new(),
        };
        self.check_map_field_keys(&resolved_fields, sp);
        // the owner-anchored ledger row: wherever this unit's copy of the
        // instantiation travels, the key says whose it is — link unifies
        // rows sharing it into ONE program-wide instantiation
        let owner: Box<str> = self.owner_of_data(data).to_string().into();
        let decl_name = base_name;
        self.ledger_types.push(rut_ir::program::InstTy {
            owner,
            decl: decl_name,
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
    pub(crate) fn mk_extern_data_inst(
        &mut self,
        data: IdentId,
        g: &ExternGeneric,
        args: Vec<TypeId>,
    ) -> TypeId {
        if let Some(&t) = self.type_inst.get(&(data, args.clone())) {
            return t;
        }
        let base_name = self.types.type_at(g.template).name.clone();
        let name = format!(
            "{}<{}>",
            base_name.text,
            args.iter()
                .map(|a| self.type_name(*a).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let env = self.placeholder_env(&g.params, &args);
        let TyKind::Struct { fields: template } = self.types.kind(g.template) else {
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
        let row_name = rut_ir::Name::new(base_name.id, name);
        let ty = self.types.intern(RutType {
            name: row_name,
            inst: Some(rut_ir::types::Inst {
                base: g.template,
                args: args.clone(),
            }),
            kind: TyKind::Struct { fields },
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

        let owner: Box<str> = g.owner.to_string().into();
        self.ledger_types.push(rut_ir::program::InstTy {
            owner,
            decl: base_name,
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
    fn check_map_field_keys(&mut self, fields: &[FieldInfo], sp: ModuleFileSpan) {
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
        sp: ModuleFileSpan,
        depth: u32,
        seen: &mut std::collections::HashSet<TypeId>,
    ) {
        if depth > 32 || !seen.insert(t) {
            return;
        }
        let Some(kind) = self.types.try_type_at(t).map(|r| r.kind.clone()) else {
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
            TyKind::Struct { fields } => {
                for f in fields {
                    self.check_map_key_in(f.ty, sp, depth + 1, seen);
                }
            }
            _ => {}
        }
    }

    /// The interface-object row's substitution half: substitute the
    /// descriptor's applied arguments structurally under `env`; if any
    /// argument changes, mint (or reuse) the descriptor for the
    /// substituted arguments and answer its object row. `None` — the
    /// pass-through — when nothing changes.
    pub(crate) fn subst_iface_obj_row(
        &mut self,
        iface_id: u32,
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> Option<TypeId> {
        let desc = self.ifaces.get(iface_id as usize)?.clone();
        if desc.args.is_empty() {
            return None;
        }
        let new_args: Vec<TypeId> = desc
            .args
            .iter()
            .map(|&a| self.subst_template_ty(a, env))
            .collect();
        if new_args == desc.args {
            return None;
        }
        let base = desc.base;
        if let Some(&existing) = self.iface_inst.get(&(base, new_args.clone())) {
            return Some(self.mk_iface_obj(existing));
        }
        let id = self.ifaces.len() as u32;
        let base_label = self
            .iface_decls
            .iter()
            .find(|(n, _)| *n == base)
            .map(|(_, i)| i.name.text.to_string())
            .or_else(|| {
                self.ifaces
                    .iter()
                    .find(|f| f.base == base && f.args.is_empty())
                    .map(|f| f.name.text.to_string())
            })
            .unwrap_or_default();
        let tname = format!(
            "{}<{}>",
            base_label,
            new_args
                .iter()
                .map(|a| self.type_name(*a).to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        let row_name = rut_ir::Name::new(base, tname);
        self.ifaces.push(IfaceDesc {
            name: row_name,
            base,
            args: new_args.clone(),
            generics: 0,
            methods: vec![],
        });
        self.iface_inst.insert((base, new_args), id);
        let mut methods = Vec::with_capacity(desc.methods.len());
        for tm in &desc.methods {
            let params = tm
                .params
                .iter()
                .map(|&p| self.subst_carried_sig(p, base, id, env))
                .collect();
            let ret = self.subst_carried_sig(tm.ret, base, id, env);
            methods.push(rut_ir::program::IfaceMethod {
                name: tm.name.clone(),
                params,
                ret,
                is_async: tm.is_async,
            });
        }
        self.ifaces[id as usize].methods = methods;
        Some(self.mk_iface_obj(id))
    }

    pub(crate) fn subst_carried_sig(
        &mut self,
        t: TypeId,
        base: IdentId,
        minted: u32,
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> TypeId {
        let s = self.subst_template_ty(t, env);
        if let TyKind::IfaceObj { iface_id, .. } = self.types.kind(s).clone() {
            if self.iface_base(iface_id) == base {
                return self.mk_iface_obj(minted);
            }
        }
        s
    }

    pub(crate) fn subst_template_ty(
        &mut self,
        id: TypeId,
        env: &std::collections::HashMap<TypeId, TypeId>,
    ) -> TypeId {
        if let Some(arg) = self.subst_env_get(env, id) {
            return arg;
        }
        let Some(row) = self.types.try_type_at(id).cloned() else {
            return id;
        };
        if row.name.id == sym::FUTURE {
            if let Some(inst) = &row.inst {
                if inst.args.len() == 1 {
                    let a = self.subst_template_ty(inst.args[0], env);
                    return if a == inst.args[0] {
                        id
                    } else {
                        self.mk_future(a)
                    };
                }
            }
        }
        if let Some(inst) = row.inst.clone() {
            let new_args: Vec<TypeId> = inst
                .args
                .iter()
                .map(|&a| self.subst_template_ty(a, env))
                .collect();
            if new_args != inst.args {
                let base_id = self
                    .types
                    .try_type_at(inst.base)
                    .map(|b| b.name.id)
                    .unwrap_or(row.name.id);
                if base_id == sym::FUTURE && new_args.len() == 1 {
                    return self.mk_future(new_args[0]);
                }
                if let Some(g) = self.extern_generics.get(&base_id).cloned() {
                    if g.params.len() == new_args.len() {
                        return self.mk_extern_data_inst(base_id, &g, new_args);
                    }
                }
                if let Some(d) = self.find_data(base_id).cloned() {
                    if !d.generics.is_empty() && d.generics.len() == new_args.len() {
                        let sp = self.files.module_file_span(ModuleFileId(0));
                        return self.mk_data_inst(base_id, new_args, sp);
                    }
                }
            }
        }
        let rebuilt = match &row.kind {
            TyKind::Array { elem } => {
                let e = self.subst_template_ty(*elem, env);
                (e != *elem).then(|| self.mk_array(e))
            }
            TyKind::Opt { elem } => {
                let e = self.subst_template_ty(*elem, env);
                (e != *elem).then(|| self.mk_opt(e))
            }
            TyKind::Map { key, val } => {
                let k = self.subst_template_ty(*key, env);
                let v = self.subst_template_ty(*val, env);
                (k != *key || v != *val).then(|| self.mk_map(k, v))
            }
            TyKind::Fn { params, ret } => {
                let ps: Vec<TypeId> = params
                    .iter()
                    .map(|&p| self.subst_template_ty(p, env))
                    .collect();
                let r = self.subst_template_ty(*ret, env);
                (ps != *params || r != *ret).then(|| self.mk_fn_ty(ps, r))
            }
            TyKind::IfaceObj { iface_id, .. } => self.subst_iface_obj_row(*iface_id, env),
            TyKind::Struct { fields } if row.name.id == sym::TUPLE && !fields.is_empty() => {
                let fs: Vec<FieldInfo> = fields
                    .iter()
                    .map(|f| FieldInfo {
                        name: f.name.clone(),
                        ty: self.subst_template_ty(f.ty, env),
                        vis: f.vis,
                        is_const: f.is_const,
                    })
                    .collect();
                let changed = fs.iter().zip(fields.iter()).any(|(n, o)| n.ty != o.ty);
                changed.then(|| self.mk_tuple(fs.into_iter().map(|f| f.ty).collect()))
            }
            _ => None,
        };
        rebuilt.unwrap_or(id)
    }
}
