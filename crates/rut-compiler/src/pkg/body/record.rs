//! Record and map literals: the every-field-covered law, the visibility seal, the initializers, and the keyed-table construction.

use super::*;
use crate::pkg::state::TypeComposing;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    pub(crate) fn compile_record_lit(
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
                    let arity = self
                        .pkg_scope
                        .find_data(seg.name.ident)
                        .map(|d| d.generics.len())
                        .or_else(|| {
                            self.pkg_scope
                                .foreign_generics_of()
                                .get(&seg.name.ident)
                                .map(|g| g.params.len())
                        });
                    match (arity, expected) {
                        (Some(n), Some(e))
                            if n > 0
                                && self.types.inst_data().get(&e).map(|(d, _)| *d)
                                    == Some(seg.name.ident) =>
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
        if let TyKind::Map { key, val } = *self.types.table().kind(sty) {
            return self.compile_map_lit(sty, key, val, fields, sp);
        }
        // resolve the record: a local generic instantiation, a local record,
        // or an imported one
        let (field_list, struct_subst, cross_package) = self.record_field_list(sty, sp)?;
        // THE LITERAL BAN — an intrinsic type's layout belongs to the
        // engine; the engine mints it (for the hidden-slot trio
        // `StackTrace`/`Weak`/`DisposalContext`: type name + hidden slot 0;
        // for the engine's `Future<T>`: the one cell the ops
        // mint), never a source literal (this holds inside the engine
        // package too).
        if self.types.type_is_intrinsic(self.pkg_scope, sty) {
            self.build.err(
                sp,
                "an intrinsic type is minted by the engine — no source literal",
            );
            return Err(());
        }
        // THE LITERAL LAW — the whole shape must be visible: every
        // declared field takes the one visibility door; the first
        // invisible field in declaration order seals the literal here.
        let ty_name = self.types.name(sty).to_string();
        for (fname, _, _) in &field_list {
            if self
                .pkg_scope
                .field_vis_err(self.module(), self.types, sty, fname.id, &fname.text)
                .is_some()
            {
                self.build.err(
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
        let mut val_regs: Vec<Option<u16>> = vec![None; field_list.len()];
        let mut set: Vec<bool> = vec![false; field_list.len()];
        for fi in &fields {
            let Some(field) = fi.field else {
                self.build.err(
                    self.at_any(fi.key.any()),
                    "a struct literal's field name must be an identifier",
                );
                return Err(());
            };
            let (fname, v) = (field, &fi.value);
            let Some(fidx) = field_list.iter().position(|(n, _, _)| n.id == fname.ident) else {
                self.build.err(
                    self.at_any(v.any()),
                    format!("`{}` has no field `{}`", ty_name, self.spelling(fname)),
                );
                return Err(());
            };
            if set[fidx] {
                self.build.err(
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
                && !self.types.is_err(t)
                && !self.types.is_err(fty)
                && !self.placeholder_mentions(t)
                && !self.placeholder_mentions(fty)
            {
                self.build.err(
                    self.at_any(v.any()),
                    format!(
                        "field `{}` is `{}`, found `{}`",
                        self.spelling(fname),
                        self.types.name(fty),
                        self.types.name(t)
                    ),
                );
            }
            val_regs[fidx] = Some(self.code.last_reg());
            set[fidx] = true;
        }
        for (fidx, (fname, fty, init)) in field_list.iter().enumerate() {
            if !set[fidx] {
                match init {
                    None => {
                        if cross_package {
                            self.build.err(sp, format!(
                                "record `{}` from another package must initialize every field — `{}` is missing (cross-package field defaults are not carried)",
                                ty_name, fname.text.as_ref()
                            ));
                        } else {
                            // the every-field-covered law: an omitted
                            // field is legal only when the field declares
                            // an initializer — no silent zero-fill
                            self.build.err(
                                sp,
                                format!(
                                "missing field `{}` in the `{}` literal (the every-field-covered law)",
                                fname.text.as_ref(), ty_name
                            ),
                            );
                        }
                        return Err(());
                    }
                    Some(init) => {
                        // initializers are struct code: resolve under the struct subst,
                        // in the initializer's own file (the filed row's). The
                        // struct's env swaps in WHOLE — this site compiles an
                        // expression under it, not a bare type node (BC5)
                        let saved = self.env.see_as(struct_subst.clone(), Some(sty));
                        let t = self
                            .in_module(init.file, |this| this.compile_expr(init.value, Some(*fty)));
                        self.env.unsee(saved);
                        let t = t?;
                        // the quiet-audit law: a poison field (or a
                        // poison initializer) skips the verdict; a
                        // placeholder side defers to the instantiating
                        // compile
                        if t != *fty
                            && !self.types.is_err(t)
                            && !self.types.is_err(*fty)
                            && !self.placeholder_mentions(t)
                            && !self.placeholder_mentions(*fty)
                        {
                            self.build.err(
                                init.span(self.pkg_scope.files()),
                                "field initializer type mismatch",
                            );
                        }
                        val_regs[fidx] = Some(self.code.last_reg());
                    }
                }
            }
        }
        let vals: Vec<u16> = val_regs
            .into_iter()
            .map(|r| r.expect("checked: every field is initialized"))
            .collect();
        let dst = self.new_reg(sty);
        {
            let (argv_off, argc) = self.pool_args(&(vals));
            self.emit(
                Op::MakeRecord {
                    dst,
                    ty: sty,
                    argv_off,
                    argc,
                },
                sp,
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
    #[allow(clippy::type_complexity)] // the tuple is the lane's answer — (field list, struct substitution, crosses-package)
    fn record_field_list(
        &mut self,
        sty: TypeId,
        sp: ModuleFileSpan,
    ) -> TcResult<(
        Vec<(rut_ir::Name, TypeId, Option<InFile<ExprRef>>)>,
        Vec<(rut_ir::Name, TypeId)>,
        bool,
    )> {
        let inst = self.types.inst_data().get(&sty).cloned();
        let local = self
            .pkg_scope
            .datas_of()
            .iter()
            .find(|(_, d)| d.ty == sty)
            .map(|(n, d)| (*n, d.clone()));
        let (field_list, struct_subst, cross_package) = if let Some((dname, cargs)) = inst.clone() {
            match self.pkg_scope.find_data(dname).cloned() {
                Some(d) => {
                    let struct_subst: Vec<(rut_ir::Name, TypeId)> = d
                        .generics
                        .iter()
                        .cloned()
                        .zip(cargs.iter().cloned())
                        .collect();
                    // the field nodes are the DECL's file's — read through
                    // that file's tree, wherever this lane's scope points
                    let decl_ast = self.pkg_scope.files().ast(d.node.file);
                    let field_nodes: Vec<FieldRef> = match d.node.value {
                        ItemRef::Struct(ch) => ch.get(decl_ast).fields.clone(),
                        _ => Vec::new(),
                    };
                    // the field types resolve in the DECL's module
                    // under the STRUCT's instantiation — the env
                    // handed to the door explicitly; the window names
                    // the decl's file, nothing swaps (BC5)
                    let mut list: Vec<(rut_ir::Name, TypeId, Option<InFile<ExprRef>>)> = Vec::new();
                    for f in &field_nodes {
                        let FieldRef::Field(fh) = *f else {
                            continue;
                        };
                        let fd = fh.get(decl_ast);
                        let fty = self.types.resolve(
                            self.build,
                            self.pkg_scope,
                            self.names,
                            self.emit,
                            d.node.file,
                            fd.ty,
                            &struct_subst,
                            Some(sty),
                        );
                        list.push((
                            self.pkg_scope.ir_name(d.node.file, fd.name),
                            fty,
                            fd.init.map(|e| InFile::new(d.node.file, e)),
                        ));
                    }
                    Ok((list, struct_subst, false))
                }
                // a foreign generic's mirror: the row IS the layout — its
                // fields resolved under the caller's substitution at the
                // instantiation, no declaring body in sight. The
                // quiet-audit law: a poison `sty` names no layout — the
                // not-a-record verdict would mint a second diagnostic
                // FROM the poison row (quoting `<err>`); silent skip.
                None => {
                    let TyKind::Struct { fields: desc } = self.types.table().kind(sty) else {
                        if !self.types.is_err(sty) {
                            self.build.err(
                                sp,
                                format!(
                                    "`{}` is not a record of this module",
                                    self.types.name(sty)
                                ),
                            );
                        }
                        return Err(());
                    };
                    let desc = desc.clone();
                    Ok((
                        desc.into_iter()
                            .map(|f| (f.name.clone(), f.ty, None))
                            .collect(),
                        Vec::new(),
                        false,
                    ))
                }
            }
        } else if let Some((_, d)) = local {
            let list: Vec<(rut_ir::Name, TypeId, Option<InFile<ExprRef>>)> = d
                .fields
                .iter()
                .map(|(n, t, i, _)| (n.clone(), *t, *i))
                .collect();
            Ok((list, Vec::new(), false))
        } else {
            // an imported (non-generic) record: the layout is the copied type
            // descriptor; field names compare by string (separate ASTs
            // intern separately), and cross-package field defaults are not
            // carried. The carried `FieldVis` rows are the visibility
            // answer (the all-fields gate below).
            if self.types.is_err(sty) {
                return Err(());
            }
            let TyKind::Struct { fields: desc } = self.types.table().kind(sty).clone() else {
                self.build
                    .err(sp, "a record literal's head must be a struct or a map");
                return Err(());
            };
            Ok((
                desc.into_iter()
                    .map(|f| (f.name.clone(), f.ty, None))
                    .collect(),
                Vec::new(),
                true,
            ))
        }?;
        Ok((field_list, struct_subst, cross_package))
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
        // a poison key/value already diagnosed at its own spelling —
        // quiet audit: no construction row is minted over `<err>`
        if self.types.is_err(sty) || self.types.is_err(key) || self.types.is_err(val) {
            return Err(());
        }
        // the empty/spelled literal's capacity is its entry count
        let cap = self.new_reg(TY_I32);
        self.emit(
            Op::ConstRaw {
                dst: cap,
                bits: fields.len() as u64,
            },
            sp,
        );
        let map_reg = self.new_reg(sty);
        self.emit(
            Op::MapNew {
                dst: map_reg,
                ty: sty,
                cap,
            },
            sp,
        );
        for fi in &fields {
            if !fi.colon {
                self.build
                    .err(self.at_any(fi.key.any()), "map entries spell `key: value`");
                return Err(());
            }
            let kt = self.compile_expr(fi.key, Some(key))?;
            if kt != key
                && !self.types.is_err(kt)
                && !self.types.is_err(key)
                && !self.placeholder_mentions(kt)
                && !self.placeholder_mentions(key)
            {
                self.build.err(
                    self.at_any(fi.key.any()),
                    format!(
                        "map key is `{}`, found `{}`",
                        self.types.name(key),
                        self.types.name(kt)
                    ),
                );
            }
            let kreg = self.code.last_reg();
            let vt = self.compile_expr(fi.value, Some(val))?;
            if vt != val
                && !self.types.is_err(vt)
                && !self.types.is_err(val)
                && !self.placeholder_mentions(vt)
                && !self.placeholder_mentions(val)
            {
                self.build.err(
                    self.at_any(fi.value.any()),
                    format!(
                        "map value is `{}`, found `{}`",
                        self.types.name(val),
                        self.types.name(vt)
                    ),
                );
            }
            let mut argv = vec![kreg];
            if val != TY_NIL {
                let vreg = self.code.last_reg();
                let opt = TypeComposing::opt(val).intern(self.types, self.names);
                let box_reg = self.new_reg(opt);
                self.emit(
                    Op::MakeOpt {
                        dst: box_reg,
                        src: vreg,
                        ty: opt,
                    },
                    sp,
                );
                argv.push(box_reg);
            }
            // the discarded `newly` answer: the literal's register is
            // the map, never the put's bool
            let (argv_off, argc) = self.pool_args(&argv);
            self.emit(
                Op::CallNat {
                    nat: Nat::TablePut,
                    recv: map_reg,
                    argv_off,
                    argc,
                    dst: NOREG,
                },
                sp,
            );
        }
        // the literal's value is the map register itself
        self.code.set_last_reg(map_reg);
        Ok(sty)
    }
}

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
#[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
pub(crate) fn record_lit_key_is_value(
    scope: &PkgScope,
    m: ModuleId,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    subst: &[(rut_ir::Name, TypeId)],
    ty: TyRef,
) -> bool {
    let TyRef::Path(h) = ty else {
        return false;
    };
    let segs = h.get(scope.ast(m)).segs.clone();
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
    let own_import_data = scope.own_import_target(m, name).is_some_and(|m| {
        scope.data_in(m, name).is_some()
            || scope.enum_in(m, name).is_some()
            || scope.iface_in(m, name).is_some()
    });
    if segs.len() == 1
        && (scope.data_in(m, name).is_some()
            || scope.enum_in(m, name).is_some()
            || scope.iface_in(m, name).is_some()
            || scope.foreign_generics_of().contains_key(&name)
            || own_import_data)
    {
        return false;
    }
    let mark = build.diags().len();
    let t = types.resolve_sig_ty_deep(build, scope, names, emit, m, ty, subst, None);
    build.truncate_diags(mark);
    matches!(types.table().kind(t), TyKind::Map { .. })
}
