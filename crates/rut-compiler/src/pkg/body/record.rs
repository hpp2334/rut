//! Record and map literals: the every-field-covered law, the visibility seal, the initializers, and the keyed-table construction.

use super::*;
use crate::identity::Spec;
use crate::keyed::{DeclSpec, TypeKey};
use crate::pkg::Compile;

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_record_lit(
        &mut self,
        ty: TyRef,
        fields: Vec<FieldInit>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let src_fields = fields.clone();
        let sty = match self.compile_record_lit_inner(ty, fields, expected, sp) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let init_fields = self.recorder.take_init_fields();
        let key = self.compile.types.key_of(sty);
        let is_map = matches!(self.compile.types.table().kind(sty), TyKind::Map { .. });
        let kind = if is_map {
            let mut entries = Vec::new();
            let mut ci = 0usize;
            for _ in &src_fields {
                let k = ch.get(ci).copied().unwrap_or(ch[0]);
                let v = ch.get(ci + 1).copied().unwrap_or(ch[0]);
                ci += 2;
                entries.push(crate::typed::MapEntryIr { key: k, val: v });
            }
            crate::typed::Kind::Record {
                sty: key.clone(),
                fields: Vec::new(),
                entries,
                is_map: true,
            }
        } else {
            let field_rows: Vec<(crate::vocab::Name, TypeId)> =
                match self.compile.types.table().kind(sty).clone() {
                    TyKind::Struct { fields } => {
                        fields.into_iter().map(|f| (f.name, f.ty)).collect()
                    }
                    _ => Vec::new(),
                };
            let mut values: Vec<Option<crate::typed::IrNode>> = vec![None; field_rows.len()];
            let mut ci = 0usize;
            for fi in &src_fields {
                if let Some(fname) = fi.field {
                    if let Some(idx) = field_rows.iter().position(|(n, _)| n.id == fname.ident) {
                        if let Some(node) = ch.get(ci).copied() {
                            values[idx] = Some(node);
                            ci += 1;
                        }
                    }
                }
            }
            let mut fvec = Vec::new();
            for (idx, (_, fty)) in field_rows.iter().enumerate() {
                let init = init_fields
                    .iter()
                    .find(|(i, _)| *i as usize == idx)
                    .map(|(_, f)| Box::new(f.clone()));
                fvec.push(crate::typed::RecordFieldIr {
                    ty: self.compile.types.key_of(*fty),
                    value: values[idx],
                    init,
                });
            }
            crate::typed::Kind::Record {
                sty: key.clone(),
                fields: fvec,
                entries: Vec::new(),
                is_map: false,
            }
        };
        self.recorder.node(kind, key, m, sp);
        Ok(sty)
    }

    fn compile_record_lit_inner(
        &mut self,
        ty: TyRef,
        fields: Vec<FieldInit>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // `Self` binds inside struct bodies. A generic head
        // spelled WITHOUT its arguments (`M { .. }` where `M` is generic)
        // takes them from the expected instantiation — the literal types
        // against its annotation or return (`let m: M<i64, ?Item> = M { .. }`)
        let sty = match ty {
            TyRef::Path(ph) if ph.get(self.ast()).segs.len() == 1 => {
                let seg = &ph.get(self.ast()).segs[0];
                if seg.generics.is_empty() {
                    let name = seg.name.ident;
                    let local = self
                        .compile
                        .build
                        .data_in(&self.compile.scope, self.module(), name)
                        .map(|d| {
                            let arity = match &d.kind {
                                DeclSpec::Struct { generics, .. } => generics.len(),
                                _ => 0,
                            };
                            (arity, d.key.clone())
                        });
                    let own = match self.compile.scope.own_binding(self.module(), name) {
                        Some(crate::pkg::scope::OwnBinding::Decl { module, node }) => self
                            .compile
                            .build
                            .decl_at(module, node)
                            .and_then(|d| match &d.kind {
                                DeclSpec::Struct { generics, .. } => {
                                    Some((generics.len(), d.key.clone()))
                                }
                                _ => None,
                            }),
                        _ => None,
                    };
                    let foreign = self
                        .compile
                        .scope
                        .foreign_generics_of()
                        .get(&name)
                        .map(|g| (g.params.len(), g.decl.clone()));
                    let (arity, decl_key) = match local.or(own).or(foreign) {
                        Some((arity, decl)) => (Some(arity), Some(decl)),
                        None => (None, None),
                    };
                    match (arity, expected) {
                        (Some(n), Some(e))
                            if n > 0
                                && decl_key.as_ref().is_some_and(|k| {
                                    matches!(
                                        self.compile.types.key_of(e),
                                        TypeKey::Decl { decl, .. } if decl == *k
                                    )
                                }) =>
                        {
                            e
                        }
                        _ => self.resolve_type_now(ty),
                    }
                } else {
                    self.resolve_type_now(ty)
                }
            }
            _ => self.resolve_type_now(ty),
        };
        // the one record literal's head decides: a map head is the keyed
        // table's literal (MapNew + one TablePut per entry).
        if let TyKind::Map { key, val } = *self.compile.types.table().kind(sty) {
            return self.compile_map_lit(sty, key, val, fields, sp);
        }
        // resolve the record: a local generic instantiation, a local record,
        // or an imported one
        let (field_list, _struct_subst, _cross_package, _owner, foreign_ctx) =
            self.record_field_list(sty, sp)?;
        // THE LITERAL BAN — an intrinsic type's layout belongs to the
        // engine; the engine mints it (for the hidden-slot trio
        // `StackTrace`/`Weak`/`DisposalContext`: type name + hidden slot 0;
        // for the engine's `Future<T>`: the one cell the ops
        // mint), never a source literal (this holds inside the engine
        // package too).
        if self.compile.type_is_intrinsic(sty) {
            self.compile.build.err(
                sp,
                "an intrinsic type is minted by the engine — no source literal",
            );
            return Err(());
        }
        // THE LITERAL LAW — the whole shape must be visible: every
        // declared field takes the one visibility door; the first
        // invisible field in declaration order seals the literal here.
        let ty_name = self.ty_name(sty).to_string();
        for (fname, _, _, _) in &field_list {
            if self
                .compile
                .field_vis_err(self.module(), sty, fname.id, &fname.text)
                .is_some()
            {
                self.compile.build.err(
                    sp,
                    format!(
                        "struct `{ty_name}` is sealed here — field `{}` is not visible; a record literal needs every field visible (construct through `{ty_name}`'s struct methods)",
                        fname.text.as_ref()
                    ),
                );
                return Err(());
            }
        }
        // every field initialized (any order, by name) or has an initializer;
        // collect each field value in a register, then mint the
        // whole record with one MakeRecord (no NewCell/SetF/MovRef sequence)
        let mut set: Vec<bool> = vec![false; field_list.len()];
        for fi in &fields {
            let Some(field) = fi.field else {
                self.compile.build.err(
                    self.at_any(fi.key.any()),
                    "a struct literal's field name must be an identifier",
                );
                return Err(());
            };
            let (fname, v) = (field, &fi.value);
            let Some(fidx) = field_list
                .iter()
                .position(|(n, _, _, _)| n.id == fname.ident)
            else {
                self.compile.build.err(
                    self.at_any(v.any()),
                    format!("`{}` has no field `{}`", ty_name, self.spelling(fname)),
                );
                return Err(());
            };
            if set[fidx] {
                self.compile.build.err(
                    self.at_any(v.any()),
                    format!(
                        "duplicate field `{}` in the `{}` literal",
                        self.spelling(fname),
                        ty_name
                    ),
                );
                return Err(());
            }
            let fty = field_list[fidx].1;
            let t = self.compile_expr(*v, Some(fty))?;
            // the quiet-audit law: a poison field (or a poison value)
            // skips the verdict; a `#<param>` placeholder side defers
            // the verdict to the instantiating compile
            if t != fty
                && !self.compile.types.is_err(t)
                && !self.compile.types.is_err(fty)
                && !self.placeholder_mentions(t)
                && !self.placeholder_mentions(fty)
            {
                self.compile.build.err(
                    self.at_any(v.any()),
                    format!(
                        "field `{}` is `{}`, found `{}`",
                        self.spelling(fname),
                        self.ty_name(fty),
                        self.ty_name(t)
                    ),
                );
            }
            set[fidx] = true;
        }
        let sty_key = self.compile.types.key_of(sty);
        let (struct_decl, struct_args) = match &sty_key {
            TypeKey::Decl { decl, type_args } => (Some(decl.clone()), type_args.clone()),
            _ => (None, Vec::new()),
        };
        for (fidx, (fname, _fty, init, fnode)) in field_list.iter().enumerate() {
            if set[fidx] {
                continue;
            }
            let field_key = if let Some(fnode) = fnode {
                Some(self.compile.scope.node_key(fnode.file, fnode.value.any()))
            } else {
                struct_decl.as_ref().and_then(|decl| {
                    let entry = if decl.pkg == *self.compile.scope.own_spec() {
                        self.compile.build.decl(decl)
                    } else {
                        self.compile
                            .inputs
                            .data(&decl.pkg)
                            .and_then(|d| d.decl(decl))
                    }?;
                    let crate::keyed::DeclSpec::Struct { fields, .. } = &entry.kind else {
                        return None;
                    };
                    fields
                        .iter()
                        .find(|f| f.name.id == fname.id)
                        .map(|f| f.key.clone())
                })
            };
            let has_init = init.is_some()
                || struct_decl.as_ref().is_some_and(|decl| {
                    let entry = if decl.pkg == *self.compile.scope.own_spec() {
                        self.compile.build.decl(decl)
                    } else {
                        self.compile
                            .inputs
                            .data(&decl.pkg)
                            .and_then(|d| d.decl(decl))
                    };
                    entry.is_some_and(|e| {
                        matches!(&e.kind, crate::keyed::DeclSpec::Struct { fields, .. }
                            if fields.iter().any(|f| f.name.id == fname.id && f.init.is_some()))
                    })
                });
            if !has_init {
                let foreign = foreign_ctx.is_some();
                if foreign {
                    self.compile.build.err(
                        sp,
                        format!(
                            "record `{}` from another package must initialize every field — `{}` is missing (the field declares no default)",
                            ty_name,
                            fname.text.as_ref()
                        ),
                    );
                } else {
                    self.compile.build.err(
                        sp,
                        format!(
                            "missing field `{}` in the `{}` literal (the every-field-covered law)",
                            fname.text.as_ref(),
                            ty_name
                        ),
                    );
                }
                return Err(());
            }
            let field = field_key.ok_or(())?;
            self.recorder.note_init_field(
                fidx as u32,
                crate::typed::FieldInitIr {
                    field,
                    type_args: struct_args.clone(),
                },
            );
        }
        Ok(sty)
    }

    /// The literal's record resolution: a local generic instantiation
    /// (fields re-resolved under the struct's substitution in the
    /// decl's own module), a foreign generic's mirror row, a local
    /// record, or an imported one — answering the field list, the struct
    /// substitution, and whether the head crosses a package. An
    /// unresolvable head is diagnosed here and `Err`.
    #[allow(clippy::type_complexity)] // the tuple is the lane's answer — (field list, struct substitution, crosses-package, owner node)
    pub(crate) fn record_field_list(
        &mut self,
        sty: TypeId,
        sp: ModuleFileSpan,
    ) -> TcResult<(
        Vec<(
            crate::vocab::Name,
            TypeId,
            Option<InFile<ExprRef>>,
            Option<InFile<Handle<FieldDeclNode>>>,
        )>,
        Vec<(crate::vocab::Name, TypeId)>,
        bool,
        Option<InFile<AnyHandle>>,
        Option<(Spec, IdentId, Vec<TypeId>)>,
    )> {
        if self.compile.types.is_err(sty) {
            return Err(());
        }
        let key = self.compile.types.key_of(sty);
        let TypeKey::Decl { decl, type_args } = &key else {
            self.compile
                .build
                .err(sp, "a record literal's head must be a struct or a map");
            return Err(());
        };
        let entry = if decl.pkg == *self.compile.scope.own_spec() {
            self.compile.build.decl(decl).cloned()
        } else {
            self.compile
                .inputs
                .data(&decl.pkg)
                .and_then(|d| d.decl(decl))
                .cloned()
        };
        let Some(entry) = entry else {
            if !self.compile.types.is_err(sty) {
                self.compile.build.err(
                    sp,
                    format!("`{}` is not a record of this module", self.ty_name(sty)),
                );
            }
            return Err(());
        };
        let DeclSpec::Struct { generics, .. } = &entry.kind else {
            self.compile
                .build
                .err(sp, "a record literal's head must be a struct or a map");
            return Err(());
        };
        let TyKind::Struct { fields: desc } = self.compile.types.table().kind(sty).clone() else {
            self.compile
                .build
                .err(sp, "a record literal's head must be a struct or a map");
            return Err(());
        };
        let arg_ids: Vec<TypeId> = type_args
            .iter()
            .map(|k| self.compile.types.lookup_key(k).unwrap_or(TY_ERR))
            .collect();
        let struct_subst: Vec<(crate::vocab::Name, TypeId)> = generics
            .iter()
            .cloned()
            .zip(arg_ids.iter().copied())
            .collect();
        let local = decl.pkg == *self.compile.scope.own_spec();
        let fields_spec = match &entry.kind {
            DeclSpec::Struct { fields, .. } => fields.clone(),
            _ => Vec::new(),
        };
        let mut list = Vec::with_capacity(desc.len());
        for f in &desc {
            let spec = fields_spec.iter().find(|r| r.name.id == f.name.id);
            let (fnode, init) = if local {
                let node = spec.and_then(|r| {
                    let h = AnyHandle {
                        kind: r.key.node.kind,
                        idx: r.key.node.idx,
                    }
                    .downcast::<FieldDeclNode>()?;
                    let node = InFile::new(r.key.module, h);
                    Some((node, node.get(self.compile.scope.files()).init))
                });
                match node {
                    Some((n, init)) => (Some(n), init.map(|e| InFile::new(n.file, e))),
                    None => (None, None),
                }
            } else {
                (None, None)
            };
            list.push((f.name.clone(), f.ty, init, fnode));
        }
        let owner = if local {
            Some(InFile::new(
                decl.module,
                AnyHandle {
                    kind: decl.node.kind,
                    idx: decl.node.idx,
                },
            ))
        } else {
            None
        };
        let foreign = if local {
            None
        } else {
            Some((decl.pkg.clone(), entry.name.id, arg_ids))
        };
        Ok((list, struct_subst, !local, owner, foreign))
    }

    /// The map literal: every entry must spell `key: value` (no
    /// shorthand), the key/value expressions type as `K`/`V` (a unit
    /// map's value must be `nil`), and the construction is the ONE
    /// `MapNew` + one `TablePut` per entry in source order. Duplicate
    /// keys behave as successive puts; a trap mid-literal leaves the
    /// partially built map in the owning register and the ordinary
    /// scope release reclaims it.
    fn compile_map_lit(
        &mut self,
        sty: TypeId,
        key: TypeId,
        val: TypeId,
        fields: Vec<FieldInit>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        if self.compile.types.is_err(sty)
            || self.compile.types.is_err(key)
            || self.compile.types.is_err(val)
        {
            return Err(());
        }
        let _ = sp;
        for fi in &fields {
            if !fi.colon {
                self.compile
                    .build
                    .err(self.at_any(fi.key.any()), "map entries spell `key: value`");
                return Err(());
            }
            let kt = self.compile_expr(fi.key, Some(key))?;
            if kt != key
                && !self.compile.types.is_err(kt)
                && !self.compile.types.is_err(key)
                && !self.placeholder_mentions(kt)
                && !self.placeholder_mentions(key)
            {
                self.compile.build.err(
                    self.at_any(fi.key.any()),
                    format!(
                        "map key is `{}`, found `{}`",
                        self.ty_name(key),
                        self.ty_name(kt)
                    ),
                );
            }
            let vt = self.compile_expr(fi.value, Some(val))?;
            if vt != val
                && !self.compile.types.is_err(vt)
                && !self.compile.types.is_err(val)
                && !self.placeholder_mentions(vt)
                && !self.placeholder_mentions(val)
            {
                self.compile.build.err(
                    self.at_any(fi.value.any()),
                    format!(
                        "map value is `{}`, found `{}`",
                        self.ty_name(val),
                        self.ty_name(vt)
                    ),
                );
            }
        }
        Ok(sty)
    }
}

impl Compile<'_> {
    /// The one record literal's head decides whether an entry's key is
    /// a value use: a map head's key is an ordinary expression (the
    /// bare-name spelling `m{ k: 1 }` uses `k`), while a data head's
    /// key is a field label. The head resolves through the ordinary
    /// type lane — local and imported aliases and multi-segment paths
    /// included.
    ///
    /// Two quiet-audit rules keep the prepass silent: a bare generic
    /// DATA head (`Weak { .. }`) takes its arguments from the expected
    /// type at the literal, so it is answered without resolution; and
    /// any other head's probe rolls its diagnostics back — the real
    /// compile is the one that speaks.
    pub(crate) fn record_lit_key_is_value(
        &mut self,
        m: ModuleId,
        subst: &[(crate::vocab::Name, TypeId)],
        ty: TyRef,
    ) -> bool {
        let TyRef::Path(h) = ty else {
            return false;
        };
        let segs = h.get(self.scope.ast(m)).segs.clone();
        let Some(head) = segs.first() else {
            return false;
        };
        let name = head.name.ident;
        if name == sym::MAP {
            return true;
        }
        if name == sym::SELF_TY {
            return false;
        }
        // a local data/enum/interface head is never a map — and a bare
        // generic one takes its arguments from the literal's expected
        // type, so the ordinary lane would diagnose its missing
        // arguments here
        let own_import_data = matches!(
            self.scope.own_binding(m, name),
            Some(crate::pkg::scope::OwnBinding::Decl { module, node })
                if self
                    .build
                    .decl_at(module, node)
                    .is_some_and(|e| matches!(
                        &e.kind,
                        DeclSpec::Struct { .. }
                            | DeclSpec::Enum { .. }
                            | DeclSpec::Interface { .. }
                    ))
        );
        if segs.len() == 1
            && (self.build.data_in(&self.scope, m, name).is_some()
                || self.build.enum_in(&self.scope, m, name).is_some()
                || self.build.iface_in(&self.scope, m, name).is_some()
                || self.scope.foreign_generics_of().contains_key(&name)
                || own_import_data)
        {
            return false;
        }
        let mark = self.build.diags().len();
        let t = self.resolve_sig_ty_deep(m, ty, subst, None);
        self.build.truncate_diags(mark);
        matches!(self.types.table().kind(t), TyKind::Map { .. })
    }
}
