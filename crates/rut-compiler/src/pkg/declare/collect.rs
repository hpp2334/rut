//! Collection: four passes over the root items — use rows (read off
//! the index), type declarations, field and signature resolution,
//! members/fns/consts. A `[disposal]` member queues eagerly; generic
//! instantiation is `pkg::resolve::inst`.

use super::*;
use crate::graph::Emitter;
use crate::pkg::scope::NameKind;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{TyEmitter, Types};
use rut_ir::program::IfaceDesc;
use rut_ir::Interner;

impl PkgScope<'_> {
    // ---- collection ----

    pub(crate) fn collect(
        &mut self,
        names: &mut Interner,
        emit: &mut Emitter<'_>,
        types: &mut Types,
        build: &mut Build,
    ) {
        // pass 0: the use rows — `use_sites`, and the ONE-NAME
        // REGISTRY's use claims — recorded BEFORE anything resolves (a
        // pass-1b field type may name a used generic, and the per-file
        // gate reads these rows). Each row is keyed by the file whose
        // `use` wrote it — the SAME rows, in the same order, the use
        // index bound from (`used` rides the index's own fill). The
        // leaves were resolved once, in the graph; collect reads the
        // records.
        let use_leaves: Vec<_> = self.use_index().source_leaves().cloned().collect();
        for row in &use_leaves {
            let m = row.file;
            let files = self.files();
            // THE ONE-NAME LAW: the use leaf claims its file-scope
            // name in the one registry — a SECOND spelling of the
            // same name in the SAME file (a decl of any kind, or
            // another use leaf, regardless of head or package,
            // including twice within one list) errors at the second
            // registration, citing the first. `use a::{x}; use
            // a::{y}` is fine: the NAME is the rule, not the package.
            self.claim_one_name(
                m,
                build,
                row.name(files),
                NameKind::Use,
                row.span,
                Some(row.node.get(files).path[0]),
            );
            // record what the module wrote — the binding gate for
            // used modules' exports (used, never ambient). The binding is per
            // FILE — each name records the module whose file bound it
            // (a flat package records one module, `""`, and gates
            // exactly as before).
            self.record_use_site(row.name(files).ident, row.file);
        }
        // pass 1a: declare types (enums, structs, ifaces,
        // aliases) and the `mod NAME;` file edges, so every name is in
        // scope before any field/signature is resolved. Each arm
        // claims its file-scope name in the one-name registry first —
        // and each file's decls resolve in THEIR module (the loop's
        // own `m`).
        for m in self.files().modules() {
            let ast = self.ast(m);
            for &it in self.files().items(m) {
                match it {
                    ItemRef::ModDecl(h) => {
                        // the `mod NAME;` file edge binds a file-scope name
                        // like any decl (the loader stages the body; the
                        // name is the edge's)
                        let d = h.get(ast);
                        self.claim_one_name(
                            m,
                            build,
                            d.name,
                            NameKind::Mod,
                            self.at_any(m, it.any()),
                            None,
                        );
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
                        self.collect_enum(m, types, build, it, d.vis(), d.name, &members)
                    }
                    ItemRef::Struct(h) => {
                        let d = h.get(ast).clone();
                        // THE INTRINSIC PACKAGE GATE — a struct the engine
                        // implements is legal only in the engine package.
                        if d.linkage() == Linkage::Intrinsic {
                            self.gate_intrinsic_pkg(build, self.at_any(m, it.any()));
                        }
                        self.declare_data(
                            m,
                            build,
                            it,
                            d.vis(),
                            d.name,
                            &d.generics,
                            &d.requires,
                            &d.impls,
                            &d.methods,
                            types,
                        );
                    }
                    ItemRef::Interface(h) => {
                        let d = h.get(ast).clone();
                        self.declare_iface(
                            m,
                            types,
                            build,
                            it,
                            d.vis(),
                            d.name,
                            &d.generics,
                            &d.methods,
                        )
                    }
                    ItemRef::Alias(h) => self.declare_alias(m, build, it, h.get(ast)),
                    ItemRef::Primitive(h) => {
                        let d = h.get(ast);
                        let pname = d.name.ident;
                        let plabel = self.spelling(m, d.name).to_string();
                        // THE INTRINSIC PACKAGE GATE — a boot primitive is
                        // the engine's; the grammar's one spelling is
                        // `intrinsic primitive`.
                        if self.gate_intrinsic_pkg(build, self.at_any(m, it.any())) {
                            if !rut_ir::primitives::is_boot_primitive(pname) {
                                build.err(
                                    self.name_at(m, d.name),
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
                                        build.err(
                                            self.at_any(m, it.any()),
                                            "`map` takes exactly two type parameters (`map<K, V>`)",
                                        );
                                    }
                                } else if !d.generics.is_empty() {
                                    build.err(
                                        self.at_any(m, it.any()),
                                        format!("`{plabel}` takes no type parameters"),
                                    );
                                }
                                for mm in &d.members {
                                    let MethodRef::Method(mh) = *mm else {
                                        continue;
                                    };
                                    let mname = mh.get(ast).name;
                                    if !rut_ir::primitives::is_lowered_prim_member(
                                        pname,
                                        mname.ident,
                                    ) {
                                        build.err(
                                            self.at(m, mh),
                                            format!(
                                                "`{plabel}::{}(..)` has no lowering — a primitive member must be one the compiler implements",
                                                self.spelling(m, mname)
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
        for m in self.files().modules() {
            let ast = self.ast(m);
            for &it in self.files().items(m) {
                if let ItemRef::Alias(h) = it {
                    types.validate_alias(build, self, names, emit, h.get(ast).name.ident);
                }
            }
            for &it in self.files().items(m) {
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
                        self.resolve_template_fields(m, names, emit, types, build, nid, &fields);
                    } else {
                        self.resolve_data_fields(m, names, emit, types, build, nid, &fields);
                    }
                }
                if let ItemRef::Interface(h) = it {
                    let (name, methods) = {
                        let d = h.get(ast);
                        (d.name, d.methods.clone())
                    };
                    self.resolve_iface_sigs(m, names, emit, types, build, it, name, &methods)
                }
            }
        }
        // pass 2: data-body members, fns, consts — each decl's
        // member signatures resolve in ITS module (the filed node's
        // own file, the loop's `m`)
        let decls: Vec<(IdentId, DataDecl)> = self.datas_iter().collect();
        for (name, d) in decls {
            let m = d.node.file;
            self.validate_data_members(m, names, emit, types, build, name, &d);
        }
        for m in self.files().modules() {
            let ast = self.ast(m);
            for &it in self.files().items(m) {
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
                                self.gate_intrinsic_pkg(build, self.at(m, fh));
                            }
                            Linkage::Host => {}
                            Linkage::Plain if f.body.is_none() => {
                                build.err(
                                self.at(m, fh),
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
                            build.err(
                            self.at(m, fh),
                            "generic async fns are not woven in this build (v1: monomorphic async fns)",
                        );
                        }
                        // THE ONE-NAME LAW, same file: the fn claims its
                        // file-scope name (the flat fn↔fn duplicate law's
                        // same-file half is the registry now).
                        if self.claim_one_name(
                            m,
                            build,
                            f.name,
                            NameKind::Fn,
                            self.at_any(m, it.any()),
                            None,
                        ) {
                            // THE CONSERVATIVE CROSS-MODULE GATE: two fns
                            // of one name in DIFFERENT modules still
                            // refuse — the compile keys (`FnKey::Free`,
                            // the instantiation map, the link ledger's
                            // `Free { name }` row) are name-keyed within
                            // the owner package; a same-named pair would
                            // share one compiled body. Same-file pairs
                            // never reach here (the claim above reported
                            // them).
                            if self.fn_decl(f.name.ident).is_some() {
                                let msg = match self
                                    .fn_nodes_iter()
                                    .find(|(n, _)| n.id == f.name.ident)
                                {
                                    Some((_, node))
                                        if self.mod_of(node.span(self.files())) != m =>
                                    {
                                        let home = self.mod_of(node.span(self.files()));
                                        format!(
                                        "duplicate fn `{}` — already declared in module `{}` ({})",
                                        self.spelling(m, f.name),
                                        self.modules().key(home),
                                        self.modules().display(home)
                                    )
                                    }
                                    _ => {
                                        format!("duplicate fn `{}`", self.spelling(m, f.name))
                                    }
                                };
                                build.err(self.at_any(m, it.any()), msg);
                            }
                        }
                        let fname = self.ir_name(m, f.name);

                        self.record_fn(fname.clone(), InFile::new(m, fh));
                        // `offer fn` — the host-callable surface;
                        // signature checked against the crossing rule below
                        if f.is_offer() {
                            self.record_offer(fname, InFile::new(m, fh));
                        }
                        // a host row is an ordinary DECL but never this
                        // lane's export: its own compile lays the row's
                        // export row (the compile law's host loop — `host`
                        // + `linkage: Host` + the row's registration name),
                        // so `exports` carries none
                        if is_pub && f.linkage() != Linkage::Host {
                            // name recorded; the func id binds at finalize
                        }
                    }
                    ItemRef::ModuleConst(h) => {
                        let d = h.get(ast);
                        // THE ONE-NAME LAW: the module const claims its
                        // file-scope name. Cross-module const↔let needs no
                        // gate: the const lane resolves per file (`const_in`).
                        self.claim_one_name(
                            m,
                            build,
                            d.name,
                            NameKind::ModuleConst,
                            self.at_any(m, it.any()),
                            None,
                        );
                        self.record_module_const((
                            self.ir_name(m, d.name),
                            d.ty.map(|t| InFile::new(m, t)),
                            InFile::new(m, d.init),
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
    fn gate_intrinsic_pkg(&mut self, build: &mut Build, sp: ModuleFileSpan) -> bool {
        if self.engine_builtin() {
            return true;
        }
        build.err(
            sp,
            format!(
                "`intrinsic` is the engine package's linkage — only `{}` may spell it",
                sym::ENGINE_PKG
            ),
        );
        false
    }

    /// THE ONE-NAME LAW (per file): claim `(m, name)` for `kind`.
    /// The FIRST spelling claims; the SECOND registration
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
        m: ModuleId,
        build: &mut Build,
        src: rut_ast::Name,
        kind: NameKind,
        sp: ModuleFileSpan,
        head: Option<rut_ast::Name>,
    ) -> bool {
        let name = src.ident;
        // the `__builtin_*` namespace law first: a compiler-internal
        // word never claims a surface name outside the engine tree
        if let Some(msg) = self.builtin_spelling_err(m, src) {
            build.err(sp, msg);
            return false;
        }
        let key = (m, name);
        if let Some((prev_kind, _, prev_head)) = self.one_name_at(key) {
            let msg = match prev_kind {
                NameKind::Use => {
                    // the head's own span: a name of THIS file's tree
                    // (the registry is per file — the key's module), so
                    // the citation slices its file's own text
                    let head = prev_head
                        .map(|h| self.text(InFile::new(m, h.span)).to_string())
                        .unwrap_or_default();
                    format!(
                        "duplicate name `{}` — `use {}::{{ {} }}` ({}) already binds it in this file",
                        self.spelling(m, src),
                        head,
                        self.spelling(m, src),
                        self.modules().display(m),
                    )
                }
                prev => format!(
                    "duplicate name `{}` — the {} already declares it in this file",
                    self.spelling(m, src),
                    prev.word(),
                ),
            };
            build.err(sp, msg);
            return false;
        }
        self.record_one_name(key, (kind, sp, head));
        true
    }

    /// The type declare sites' one-name sequence: the same-file law
    /// FIRST (a second same-file spelling errors at its own span,
    /// citing the first — a `use`-bound name cites the use), then the
    /// conservative cross-module gate ([`PkgScope::type_declared_elsewhere`]
    /// — the name-keyed type tables keep the retired program-wide
    /// refusal), and only then the registry claim, so a conservatively
    /// refused decl never claims the name (a later same-file spelling
    /// cites what actually exists). `false` = the caller skips its
    /// decl.
    fn claim_type_name(
        &mut self,
        m: ModuleId,
        build: &mut Build,
        src: rut_ast::Name,
        kind: NameKind,
        sp: ModuleFileSpan,
    ) -> bool {
        let name = src.ident;
        let key = (m, name);
        if self.one_name_has(key) {
            self.claim_one_name(m, build, src, kind, sp, None);
            return false;
        }
        if self.type_declared_elsewhere(m, name) {
            build.err(sp, self.dup_type_msg(name));
            return false;
        }
        self.claim_one_name(m, build, src, kind, sp, None)
    }

    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn collect_enum(
        &mut self,
        m: ModuleId,
        types: &mut Types,
        build: &mut Build,
        node: ItemRef,
        _vis: Vis,
        name: rut_ast::Name,
        members: &[rut_ast::Name],
    ) {
        let src = name;
        let name = name.ident;
        let sp = self.at_any(m, node.any());
        if !self.claim_type_name(m, build, src, NameKind::Enum, sp) {
            return;
        }
        // member values: sequential from 0 — each member's label is its
        // own source spelling (the AST name in hand)
        let member_names: Vec<rut_ir::Name> =
            members.iter().map(|mm| self.ir_name(m, *mm)).collect();
        let vals: Vec<(rut_ir::Name, i64)> = member_names
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, mm)| (mm, i as i64))
            .collect();
        let ty = types.intern_row(RutType {
            name: self.ir_name(m, src),
            inst: None,
            kind: TyKind::Enum { members: vals },
        });
        self.record_enum(
            name,
            EnumDecl {
                name: self.ir_name(m, src),
                ty,
                members: member_names,
                node: InFile::new(m, node),
                vis: _vis,
            },
        );
    }

    /// Pass 1a — intern a struct placeholder and register its name.
    /// Fields are resolved later (pass 1b), so a field may name this type or
    /// any type declared later in the module (recursive shapes).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn declare_data(
        &mut self,
        m: ModuleId,
        build: &mut Build,
        node: ItemRef,
        _vis: Vis,
        name: rut_ast::Name,
        generics: &[rut_ast::Name],
        requires: &[(rut_ast::Name, TyRef)],
        impls: &[TyRef],
        methods: &[MethodRef],
        types: &mut Types,
    ) {
        let src = name;
        let name = name.ident;
        let sp = self.at_any(m, node.any());
        if !self.claim_type_name(m, build, src, NameKind::Struct, sp) {
            return;
        }
        // the instantiation ledger's owner anchor: this decl's bodies
        // live in this unit — every decl's origin IS its module (no
        // source crosses a boundary)
        self.record_decl_owner(name, self.own_spec().clone());
        // generic records stay a template (empty fields) until instantiated;
        // `Box<T>` and monomorphization enter at `mk_data_inst`
        let placeholder = types.intern_row(RutType {
            name: self.ir_name(m, src),
            inst: None,
            kind: TyKind::Struct { fields: vec![] },
        });
        let mut mths: Vec<(rut_ir::Name, InFile<Handle<MethodDeclNode>>)> = Vec::new();
        for meth in methods {
            let MethodRef::Method(mh) = *meth else {
                continue;
            };
            mths.push((
                self.ir_name(m, mh.get(self.ast(m)).name),
                InFile::new(m, mh),
            ));
        }
        let node = InFile::new(m, node);
        let linkage = self.data_linkage(node);
        self.record_data(
            name,
            DataDecl {
                name: self.ir_name(m, src),
                ty: placeholder,
                node,
                fields: vec![],
                methods: mths,
                generics: generics.iter().map(|g| self.ir_name(m, *g)).collect(),
                requires: requires
                    .iter()
                    .map(|(g, t)| (self.ir_name(m, *g), InFile::new(m, *t)))
                    .collect(),
                impls: Vec::new(),
                impls_cross: Vec::new(),
                impl_nodes: impls.iter().map(|t| InFile::new(m, *t)).collect(),
                vis: _vis,
                linkage,
            },
        );
    }

    /// The declaration's linkage, read off its AST slot — an
    /// `intrinsic` struct carries the engine's hidden-slot law. The
    /// slot is FILED; the read goes through its own file's tree.
    fn data_linkage(&self, node: InFile<ItemRef>) -> Linkage {
        match node.value {
            ItemRef::Struct(h) => h.get(self.ast(node.file)).linkage(),
            _ => Linkage::Plain,
        }
    }

    /// Pass 1b, generic templates — resolve a generic record's field types
    /// under the PARAMETER PLACEHOLDERS (`param_placeholder`'s `#T` rows)
    /// and stamp them on the template row. The template then arrives
    /// complete in the exports: a consumer lays `Vec<i64>` out by substituting
    /// the placeholders, without the declaring body in sight. The
    /// concrete instantiations still enter at `mk_data_inst`, which
    /// re-reads the declaration under the caller's substitution.
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    pub(crate) fn resolve_template_fields(
        &mut self,
        m: ModuleId,
        names: &mut Interner,
        emit: &mut Emitter<'_>,
        types: &mut Types,
        build: &mut Build,
        name: IdentId,
        fields: &[FieldRef],
    ) {
        let Some(idx) = self.datas_of().iter().position(|(n, _)| *n == name) else {
            return;
        };
        let ty = self.datas_of()[idx].1.ty;
        let linkage = self.data_linkage(self.datas_of()[idx].1.node);
        let generics = self.datas_of()[idx].1.generics.clone();
        let env: Vec<(rut_ir::Name, TypeId)> = generics
            .iter()
            .cloned()
            .map(|p| {
                (
                    p.clone(),
                    types.param_placeholder(
                        self.in_pkg(self.datas_of()[idx].1.node.map(|r| r.any())),
                        p,
                    ),
                )
            })
            .collect();
        let mut resolved: Vec<FieldInfo> = Vec::new();
        for f in fields {
            let FieldRef::Field(fh) = *f else {
                continue;
            };
            let fd = fh.get(self.ast(m));
            let fty = types.resolve(build, self, names, emit, m, fd.ty, &env, Some(ty));
            resolved.push(FieldInfo {
                name: rut_ir::Name::new(fd.name.ident, self.spelling(m, fd.name)),
                ty: fty,
                vis: field_vis_of(fd.vis()),
                is_const: fd.is_const(),
            });
        }
        if linkage == Linkage::Intrinsic {
            resolved.push(types.intrinsic_hidden_field(names));
        }
        types.row_mut(ty).kind = TyKind::Struct { fields: resolved };
    }

    /// Pass 1b — resolve a declared record's field types, stamp the payload
    /// layout, and fill the `DataDecl`'s field list.
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    pub(crate) fn resolve_data_fields(
        &mut self,
        m: ModuleId,
        names: &mut Interner,
        emit: &mut Emitter<'_>,
        types: &mut Types,
        build: &mut Build,
        name: IdentId,
        fields: &[FieldRef],
    ) {
        let Some(idx) = self.datas_of().iter().position(|(n, _)| *n == name) else {
            return;
        };
        let placeholder = self.datas_of()[idx].1.ty;
        let linkage = self.data_linkage(self.datas_of()[idx].1.node);
        let mut resolved: Vec<FieldInfo> = Vec::new();
        for f in fields {
            let FieldRef::Field(fh) = *f else {
                continue;
            };
            let fd = fh.get(self.ast(m));
            if fd.is_static() {
                build.err(
                    self.at(m, fh),
                    "`static` fields do not exist — there is no mutable module state; thread state explicitly or hold it in an `opaque` container the host passes back",
                );
            }
            let fty = types.resolve(build, self, names, emit, m, fd.ty, &[], Some(placeholder));
            resolved.push(FieldInfo {
                name: rut_ir::Name::new(fd.name.ident, self.spelling(m, fd.name)),
                ty: fty,
                vis: field_vis_of(fd.vis()),
                is_const: fd.is_const(),
            });
        }
        if linkage == Linkage::Intrinsic {
            resolved.push(types.intrinsic_hidden_field(names));
        }
        // publish the resolved field table on the descriptor (the literal
        // gate reads field visibility, never a kind)
        types.row_mut(placeholder).kind = TyKind::Struct {
            fields: resolved.clone(),
        };

        // collect fields with initializers + methods for the compiler
        let mut flds: Vec<FieldRow> = Vec::new();
        for f in fields {
            let FieldRef::Field(fh) = *f else {
                continue;
            };
            let fd = fh.get(self.ast(m));
            let fty = resolved
                .iter()
                .find(|x| x.name.id == fd.name.ident)
                .map(|x| x.ty)
                .unwrap_or(TY_I32);
            flds.push((
                self.ir_name(m, fd.name),
                fty,
                fd.init.map(|e| InFile::new(m, e)),
                fd.vis(),
            ));
        }
        if linkage == Linkage::Intrinsic {
            flds.push((crate::pkg::state::mint(names, "h"), TY_OPAQUE, None, None));
        }
        self.set_data_fields(idx, flds);
    }

    /// Pass 1a — register a `type X = A;` / `type X = A | B;` alias,
    /// plain and union forms — one name, one decl: the
    /// alias head admits no members (a generic head is a parse error)
    /// and the name gate is the one-name sequence (same-file law,
    /// then the conservative cross-module gate) exactly like the
    /// enum/data/trait declare sites. The
    /// target validates in pass 1b (`validate_alias`), so forward
    /// references are legal.
    pub(crate) fn declare_alias(
        &mut self,
        m: ModuleId,
        build: &mut Build,
        node: ItemRef,
        h: &AliasNode,
    ) {
        let d = h;
        let sp = self.at_any(m, node.any());
        if !self.claim_type_name(m, build, d.name, NameKind::Alias, sp) {
            return;
        }
        self.record_alias(AliasDecl {
            name: self.ir_name(m, d.name),
            node: InFile::new(m, node),
            target: InFile::new(m, d.target),
            vis: d.vis(),
        });
    }

    /// Pass 1a — reserve the trait's id and register its name; signatures
    /// are resolved in pass 1b, once every type name is in scope.
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn declare_iface(
        &mut self,
        m: ModuleId,
        types: &mut Types,
        build: &mut Build,
        node: ItemRef,
        vis: Vis,
        name: rut_ast::Name,
        generics: &[rut_ast::Name],
        _methods: &[MethodRef],
    ) {
        let src = name;
        let name = name.ident;
        let sp = self.at_any(m, node.any());
        if !self.claim_type_name(m, build, src, NameKind::Interface, sp) {
            return;
        }
        let id = if generics.is_empty() {
            let id = types.ifaces().len() as u32;
            types.push_iface(IfaceDesc {
                name: self.ir_name(m, src),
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
        self.record_iface_decl(
            name,
            IfaceDeclInfo {
                name: self.ir_name(m, src),
                id,
                node: InFile::new(m, node),
                generics: generics.iter().map(|g| self.ir_name(m, *g)).collect(),
                vis,
            },
        );
    }

    /// Pass 1b — resolve a declared trait's method signatures.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve_iface_sigs(
        &mut self,
        m: ModuleId,
        names: &mut Interner,
        emit: &mut Emitter<'_>,
        types: &mut Types,
        build: &mut Build,
        _node: ItemRef,
        name: rut_ast::Name,
        methods: &[MethodRef],
    ) {
        let name_id = name.ident;
        let Some(id) = types.find_iface(self, name_id) else {
            return;
        };
        let mut tms = Vec::new();
        for meth in methods {
            let MethodRef::Method(mh) = *meth else {
                continue;
            };
            let md = mh.get(self.ast(m));
            let mut ptys = Vec::new();
            for (i, p) in md.params.iter().enumerate() {
                match *p {
                    ParamRef::SelfParam(_) if i == 0 => {
                        // the receiver IS params[0] (the one-signature
                        // law): an interface member's receiver is the
                        // interface's own object type
                        ptys.push(
                            crate::pkg::state::TypeComposing::iface_obj(id).intern(types, names),
                        );
                    }
                    ParamRef::SelfParam(_) => {
                        build.err(
                            self.at_any(m, p.any()),
                            "`self` must be the first parameter",
                        );
                    }
                    ParamRef::Param(ph) if ph.get(self.ast(m)).ty.is_some() => {
                        ptys.push(self.resolve_iface_sig_ty(
                            types,
                            build,
                            names,
                            emit,
                            m,
                            ph.get(self.ast(m)).ty.expect("checked"),
                            id,
                            &[],
                        ));
                    }
                    ParamRef::Param(_) => {
                        build.err(
                            self.at_any(m, p.any()),
                            "interface method parameters need types",
                        );
                        ptys.push(TY_I32);
                    }
                    ParamRef::Error(_) => ptys.push(TY_I32),
                }
            }
            let rty = md
                .ret
                .map(|r| self.resolve_iface_sig_ty(types, build, names, emit, m, r, id, &[]));
            tms.push((md.name, ptys, rty, md.is_async()));
        }
        // trait methods take `self` — except engine-contract
        // members, which may spell plain parameters only. Either way the
        // binary desc's params ARE the full signature: a
        // receiver member's params[0] is the interface's object type, the
        // one shape every call site lowers (the receiver is argv[0]).
        let mut desc = IfaceDesc {
            name: self.ir_name(m, name),
            base: name_id,
            args: vec![],
            generics: 0,
            methods: vec![],
        };
        for (mname, ptys, rty, is_async) in tms {
            desc.methods.push(rut_ir::program::IfaceMethod {
                name: self.ir_name(m, mname),
                params: ptys,
                ret: rty.unwrap_or(TY_NIL),
                is_async,
            });
        }
        types.set_iface(id, desc);
    }

    /// Resolve a trait-method signature type under `env`: a bare
    /// `Self` is the trait's object type. `m` is the module the
    /// annotation was written in.
    #[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
    pub(crate) fn resolve_iface_sig_ty(
        &self,
        types: &mut Types,
        build: &mut Build,
        names: &mut Interner,
        ask: &mut dyn TyEmitter,
        m: ModuleId,
        node: TyRef,
        iface_id: u32,
        env: &[(rut_ir::Name, TypeId)],
    ) -> TypeId {
        // a trait declaration's `Self` is the trait object at any
        // structural depth (`(?Self, ?E)` — the rut-json batch phase 1,
        // gap 2's signature half); the impl side resolves against its
        // concrete target through resolve_sig_ty
        let tobj = crate::pkg::state::TypeComposing::iface_obj(iface_id).intern(types, names);
        types.resolve_sig_ty_deep(build, self, names, ask, m, node, env, Some(tobj))
    }
}
