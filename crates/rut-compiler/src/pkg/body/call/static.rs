//! The static-call lane: resolve the head (`resolve_static_head`), then one match over the head's kind.

use crate::pkg::body::*;
use crate::pkg::scope::{DataDecl, EnumDecl, ForeignGeneric};
use crate::pkg::state::{TcResult, TypeComposing};
use rut_ir::sym;

/// The static head's resolved answer — stage 1's vocabulary. The
/// member stage is an exhaustive match over it; every variant owns its
/// miss, named per kind, at the member segment. `Nothing` is a
/// resolved answer, not a fall-through: the head binds no type, and
/// the type tier's own cascade diagnoses it at the head segment.
pub(crate) enum ResolvedHead {
    /// a boot primitive's head — the ambient constructor/member
    /// spellings (`bytes`/`str`/`opaque`)
    Native,
    /// the current unit's own struct decl (the decl cloned —
    /// stage 2 owns it)
    Data(IdentId, DataDecl),
    /// an imported generic struct — the template row (a generic struct rides
    /// `foreign_types` too; this arm answers first)
    ForeignGeneric(ForeignGeneric),
    /// an imported plain type — the exporter's scope-qualified id
    ForeignData(TypeId),
    /// the current unit's own enum
    Enum(EnumDecl),
    /// the head binds no type — the type tier's cascade answers
    Nothing,
}

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn compile_static_call(
        &mut self,
        base: IdentId,
        base_name: rut_ast::Name,
        base_generics: Vec<TyRef>,
        member: IdentId,
        member_name: rut_ast::Name,
        member_generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
        head_span: ModuleFileSpan,
        member_span: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let btext = self.spelling(base_name).to_string();
        let mtext = self.spelling(member_name).to_string();
        // Explicit type args on a static head are meaningful only where the
        // member can use them (`Vec<u32>.from(..)` — the element type);
        // everywhere else they stay unsupported rather than silently ignored.
        // An imported struct (own or linked) takes
        // them the same way.
        let is_data = self.pkg_scope.find_data(base).is_some()
            || self
                .pkg_scope
                .find_foreign_type(self.module(), base)
                .is_some()
            || self.pkg_scope.foreign_generics_of().contains_key(&base);
        // the boot map head takes its two type arguments (`map<K, V>::new`),
        // exactly like a generic struct takes the struct's.
        let is_map = base == sym::MAP;
        if !base_generics.is_empty() && !is_data && !is_map {
            self.build.err(
                sp,
                format!(
                    "generic type paths (`{}<..>::{}`) are not supported in this build",
                    btext, mtext
                ),
            );
            return Err(());
        }
        // an imported namespace's members (`Math.sqrt`) died with the
        // namespace mechanism — the dep-namespace lane owns qualified
        // member calls now (`math::sqrt(x)`)
        // STAGE 1 — the head: the ONE resolution, today's arm order.
        let head = self.resolve_static_head(base);
        // STAGE 2 — the member: the exhaustive match over the resolved
        // head. Each arm is today's logic verbatim, plus its own miss —
        // the kind the arm holds, at the member segment.
        match head {
            ResolvedHead::Native => {
                if let Some(r) = self.static_map_member(
                    base,
                    &base_generics,
                    &args,
                    member,
                    sp,
                    head_span,
                    member_span,
                    &mtext,
                )? {
                    return Ok(r);
                }
                if let Some(r) = self.static_primitive_statics(base, member, &args, sp)? {
                    return Ok(r);
                }
                if let Some(r) =
                    self.static_opaque_member(base, member, &args, &member_generics, sp, &mtext)?
                {
                    return Ok(r);
                }
                // the arm's miss: the kind the arm holds — the builtin
                // container — at the member segment
                self.build.err(
                    member_span,
                    format!("no member `{}` on the builtin type `{}`", mtext, btext),
                );
                Err(())
            }
            ResolvedHead::Data(dname, d) => self.static_data_member(
                dname,
                d,
                &base_generics,
                member,
                &member_generics,
                args,
                expected,
                sp,
                member_span,
                &btext,
                &mtext,
            ),
            ResolvedHead::ForeignGeneric(g) => self.static_foreign_generic_member(
                g,
                base,
                &base_generics,
                member,
                &member_generics,
                args,
                expected,
                sp,
                member_span,
                &btext,
                &mtext,
            ),
            ResolvedHead::ForeignData(t) => self.static_foreign_data_member(
                t,
                base,
                member,
                &member_generics,
                args,
                sp,
                member_span,
                &btext,
                &mtext,
            ),
            ResolvedHead::Enum(e) => {
                self.static_enum_member(e, member, sp, member_span, &btext, &mtext)
            }
            // `Nothing` is a resolved answer: the head binds no type.
            // Its diagnostic is the type tier's own cascade — the
            // annotation slot's exact words and order (`r: JsonReader`
            // answers the same way), at the head segment's name span.
            // Deliberately NOT `unbound_hint`: the type tier does not
            // run it for type names, and the head matches the
            // annotation slot exactly.
            ResolvedHead::Nothing => {
                let msg = self
                    .pkg_scope
                    .not_in_prelude_scope(self.module(), base_name)
                    .or_else(|| self.pkg_scope.use_elsewhere_hint(self.module(), base_name))
                    .or_else(|| self.pkg_scope.elsewhere_hint(self.module(), base_name))
                    .unwrap_or_else(|| format!("unknown type `{}`", btext));
                self.build.err(head_span, msg);
                Err(())
            }
        }
    }

    /// The map head's statics: `new` and `with_capacity`, both lowering to the one `MapNew` op.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    fn static_map_member(
        &mut self,
        base: IdentId,
        base_generics: &[TyRef],
        args: &[ExprRef],
        member: IdentId,
        sp: ModuleFileSpan,
        head_span: ModuleFileSpan,
        member_span: ModuleFileSpan,
        mtext: &str,
    ) -> TcResult<Option<TypeId>> {
        // the boot keyed table's statics: `map<K, V>::new()` and
        // `map<K, V>::with_capacity(n)` — both lower to the one
        // `MapNew` op, the type its operand (an op carries its
        // type), the VM reading `K`/`V` off the map's own row.
        if base == sym::MAP {
            if base_generics.len() != 2 {
                self.build
                    .err(head_span, "`map` takes two type arguments (`map<K, V>`)");
                return Err(());
            }
            let key = self.resolve_type_now(base_generics[0]);
            let val = self.resolve_type_now(base_generics[1]);
            if !self.types.map_key_ok(key) {
                let msg = self.types.map_key_err(key);
                self.build.err(sp, msg);
                return Err(());
            }
            let map_ty = TypeComposing::map(key, val).intern(self.types, self.names);
            let cap = match member {
                sym::NEW => {
                    if !args.is_empty() {
                        self.build.err(
                            sp,
                            "`map<K, V>::new()` takes no arguments — its members are `new`/`with_capacity`/`put`/`get`/`has`/`remove`/`len`",
                        );
                        return Err(());
                    }
                    let dst = self.new_reg(TY_I32);
                    self.emit(Op::ConstRaw { dst, bits: 0 }, sp);
                    dst
                }
                sym::WITH_CAPACITY => {
                    if args.len() != 1 {
                        self.build.err(
                            sp,
                            "`map<K, V>::with_capacity(n)` takes one `i32` — its members are `new`/`with_capacity`/`put`/`get`/`has`/`remove`/`len`",
                        );
                        return Err(());
                    }
                    let t = self.compile_expr(args[0], Some(TY_I32))?;
                    if t != TY_I32 && !self.types.is_err(t) && !self.placeholder_mentions(t) {
                        self.build.err(
                            self.at_any(args[0].any()),
                            format!(
                                "`with_capacity(n)` takes an `i32`, found `{}`",
                                self.types.name(t)
                            ),
                        );
                    }
                    self.code.last_reg()
                }
                _ => {
                    self.build.err(
                        member_span,
                        format!(
                            "`map` has no member `{}` — its members are `new`/`with_capacity`/`put`/`get`/`has`/`remove`/`len`",
                            mtext
                        ),
                    );
                    return Err(());
                }
            };
            let dst = self.new_reg(map_ty);
            self.emit(
                Op::MapNew {
                    dst,
                    ty: map_ty,
                    cap,
                },
                sp,
            );
            return Ok(Some(map_ty));
        }
        Ok(None)
    }

    /// The boot primitive statics: the ambient `bytes`/`str` constructors and joins.
    fn static_primitive_statics(
        &mut self,
        base: IdentId,
        member: IdentId,
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        // boot primitive statics: the erasure primitive's
        // `downcast` static and the `bytes`/`str` constructors —
        // AMBIENT by kind, no `import` required
        match (base, member) {
            (sym::BYTES, sym::FROM) => {
                // bytes.from(a) — copy an Array<u8> into an immutable
                // buffer
                if args.len() != 1 {
                    self.build
                        .err(sp, "bytes.from(source) takes one `Array<u8>`");
                    return Err(());
                }
                let hint = Some(TypeComposing::array(TY_U8).intern(self.types, self.names));
                let at = self.compile_expr(args[0], hint)?;
                match self.types.table().kind(at) {
                    TyKind::Array { elem } if *elem == TY_U8 => {}
                    _ if self.placeholder_mentions(at) => {}
                    _ => {
                        self.build.err(
                            sp,
                            format!(
                                "bytes.from expects `Array<u8>` — found `{}`",
                                self.types.name(at)
                            ),
                        );
                        return Err(());
                    }
                }
                let src = self.code.last_reg();
                let dst = self.new_reg(TY_BYTES);
                self.emit(
                    Op::Own {
                        dst,
                        src,
                        ty: TY_BYTES,
                    },
                    sp,
                );
                return Ok(Some(TY_BYTES));
            }
            (sym::BYTES, sym::ZEROED) => {
                // bytes.zeroed(n) — n zeroed octets
                if args.len() != 1 {
                    self.build.err(sp, "bytes.zeroed(n) takes one `i32`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_I32))?;
                if t != TY_I32 && !self.placeholder_mentions(t) {
                    self.build.err(sp, "bytes.zeroed takes an `i32`");
                }
                let len_reg = self.code.last_reg();
                let dst = self.new_reg(TY_BYTES);
                self.emit(
                    Op::ArrNew {
                        dst,
                        ty: TY_BYTES,
                        len: len_reg,
                    },
                    sp,
                );
                return Ok(Some(TY_BYTES));
            }
            (sym::BYTES, sym::CONCAT) => {
                // bytes.concat(a, b) — the fresh owned join:
                // concatenation materializes, both operands' window
                // bytes copy out (views flatten to owned)
                if args.len() != 2 {
                    self.build.err(sp, "bytes.concat(a, b) takes two `bytes`");
                    return Err(());
                }
                let at = self.compile_expr(args[0], Some(TY_BYTES))?;
                if !matches!(self.types.table().kind(at), TyKind::Bytes)
                    && !self.placeholder_mentions(at)
                {
                    self.build.err(
                        self.at_any(args[0].any()),
                        format!(
                            "bytes.concat expects `bytes` — found `{}`",
                            self.types.name(at)
                        ),
                    );
                    return Err(());
                }
                let a = self.code.last_reg();
                let bt = self.compile_expr(args[1], Some(TY_BYTES))?;
                if !matches!(self.types.table().kind(bt), TyKind::Bytes)
                    && !self.placeholder_mentions(bt)
                {
                    self.build.err(
                        self.at_any(args[1].any()),
                        format!(
                            "bytes.concat expects `bytes` — found `{}`",
                            self.types.name(bt)
                        ),
                    );
                    return Err(());
                }
                let b = self.code.last_reg();
                let dst = self.new_reg(TY_BYTES);
                {
                    let (argv_off, argc) = self.pool_args(&[b]);
                    self.emit(
                        Op::CallNat {
                            nat: Nat::BytesConcat,
                            recv: a,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp,
                    );
                }
                return Ok(Some(TY_BYTES));
            }
            (sym::STR, sym::JOIN) => {
                // str::join(parts: [str]) -> str — the
                // type-method join: every element of an
                // `Array<str>` in one pass (the native sizes
                // once and allocates once). AMBIENT with the
                // primitive itself — no `import` needed.
                if args.len() != 1 {
                    self.build
                        .err(sp, "str::join(parts) takes one `Array<str>`");
                    return Err(());
                }
                let hint = Some(TypeComposing::array(TY_STR).intern(self.types, self.names));
                let at = self.compile_expr(args[0], hint)?;
                match self.types.table().kind(at) {
                    TyKind::Array { elem } if *elem == TY_STR => {}
                    _ if self.placeholder_mentions(at) => {}
                    _ => {
                        self.build.err(
                            sp,
                            format!(
                                "str::join expects `Array<str>` — found `{}`",
                                self.types.name(at)
                            ),
                        );
                        return Err(());
                    }
                }
                let src = self.code.last_reg();
                let dst = self.new_reg(TY_STR);
                {
                    let (argv_off, argc) = self.pool_args(&[src]);
                    self.emit(
                        Op::CallNat {
                            nat: Nat::StrJoin,
                            recv: NOREG,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp,
                    );
                }
                return Ok(Some(TY_STR));
            }
            (sym::STR, sym::FROM_CODE) => {
                // str.from_code(n) -> str — the 1-codepoint str for the
                // codepoint `n` (`char` is gone)
                if args.len() != 1 {
                    self.build
                        .err(sp, "str.from_code(n) takes one `u32` codepoint");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_U32))?;
                if t != TY_U32 && !self.placeholder_mentions(t) {
                    self.build.err(
                        self.at_any(args[0].any()),
                        format!(
                            "str.from_code takes a `u32`, found `{}`",
                            self.types.name(t)
                        ),
                    );
                }
                let cp = self.code.last_reg();
                let dst = self.new_reg(TY_STR);
                {
                    let (argv_off, argc) = self.pool_args(&[cp]);
                    self.emit(
                        Op::CallNat {
                            nat: Nat::StrFromCode,
                            recv: NOREG,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp,
                    );
                }
                return Ok(Some(TY_STR));
            }
            _ => {}
        }
        Ok(None)
    }

    /// The erasure primitive's static member: `opaque.downcast<T>(o)`.
    fn static_opaque_member(
        &mut self,
        base: IdentId,
        member: IdentId,
        args: &[ExprRef],
        member_generics: &[TyRef],
        sp: ModuleFileSpan,
        mtext: &str,
    ) -> TcResult<Option<TypeId>> {
        // the erasure primitive's member static:
        // `opaque.downcast<T>(o)` — construction is the call form
        // `opaque(v)`. The lowercase spelling IS the interner's
        // own (`sym::OPAQUE`).
        if base == sym::OPAQUE {
            match member {
                sym::DOWNCAST => {
                    if args.len() != 1 || member_generics.len() != 1 {
                        self.build.err(
                            sp,
                            "opaque.downcast<T>(o) takes one explicit type argument and one value",
                        );
                        return Err(());
                    }
                    let want = self.resolve_type_now(member_generics[0]);
                    // The erasure box recovers by the seal's
                    // EXACT inversion: the box stores the
                    // construction site's spelling (a concrete
                    // type or an interface object's own spelling
                    // — the reflect plan's seal amendment), and
                    // the tid compare matches it by the same id.
                    // An interface spelling recovers a box
                    // sealed AS that interface; every other
                    // content answers nil at runtime (the
                    // recovery stays exact — the effective-type
                    // resolution is `get<T>`'s, not this lane's).
                    let t = self.compile_expr(args[0], Some(TY_OPAQUE))?;
                    if t != TY_OPAQUE && !self.placeholder_mentions(t) {
                        self.build.err(sp, "downcast takes an `opaque` box");
                        return Err(());
                    }
                    let orecv = self.code.last_reg();
                    return self.emit_opaque_downcast(want, orecv, sp).map(Some);
                }
                _ => {
                    self.build.err(sp, format!(
                "`opaque` has no member `{}` — the primitive's member is `downcast<T>`; construct with `opaque(v)`",
                mtext
            ));
                    return Err(());
                }
            }
        }
        Ok(None)
    }

    /// The own struct's static members: the inherent method, the construction seal and the trait-impl mint.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    fn static_data_member(
        &mut self,
        dname: IdentId,
        d: DataDecl,
        base_generics: &[TyRef],
        member: IdentId,
        member_generics: &[TyRef],
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
        member_span: ModuleFileSpan,
        btext: &str,
        mtext: &str,
    ) -> TcResult<TypeId> {
        // struct method call: `Circle.new(..)` — resolve the
        // struct BY NAME first, then its member: searching for the first
        // struct with a same-named method would shadow every later struct
        // (two `new`s in one module made the second uncallable)
        // (stage 1 resolved the decl; the clone rides the arm)
        if let Some((_, fmnode)) = d.methods.iter().find(|(m, _)| m.id == member).cloned() {
            // the member-visibility law: a static takes the `public`
            // dial like any member — the construction seal rides
            // the member's `public` too
            let mvis = fmnode.get(self.pkg_scope.files()).vis();
            if let Some(msg) = self.pkg_scope.member_vis_err(
                self.module(),
                &self.pkg_scope.type_text(dname, self.types),
                fmnode.span(self.pkg_scope.files()),
                mtext,
                mvis,
            ) {
                self.build.err(sp, msg);
                return Err(());
            }
            // The mint: (decl name, decl, method node, struct args).
            //
            // The struct is looked up BY NAME: `HashMap<K, i64>` IS
            // the generic struct (one name, one decl — the row form
            // is repealed), so the explicit-arguments arm instanti-
            // ates it directly and the inference arm follows the
            // expected type's own instantiation.
            let mint: (
                IdentId,
                DataDecl,
                InFile<Handle<MethodDeclNode>>,
                Vec<TypeId>,
            ) = if !base_generics.is_empty() {
                let args: Vec<TypeId> = base_generics
                    .iter()
                    .map(|g| self.resolve_type_now(*g))
                    .collect();
                (dname, d.clone(), fmnode, args)
            } else if !d.generics.is_empty() {
                // infer from the expected type first: a method whose
                // return elem DIFFERS from the struct's (`enumerate ->
                // Flow<(i32, E)>` on a `Flow<i32>` receiver)
                // constructs at the RETURN's arguments — the
                // enclosing method's struct args would mint the wrong
                // instantiation. `Self`-shaped returns carry the
                // same args, so the ordinary `Flow.new` shape mints
                // identically; the `Self`-ish arm stays as the
                // fallback (`new` with no expected in sight).
                match expected.and_then(|e| self.types.inst_data().get(&e).cloned()) {
                    Some((ed, eargs)) if ed == dname => (dname, d.clone(), fmnode, eargs),
                    _ if self.env.current_struct() == Some(dname) => {
                        let args: Vec<TypeId> = d
                            .generics
                            .iter()
                            .map(|g| {
                                self.env
                                    .subst()
                                    .iter()
                                    .find(|(n, _)| n == g)
                                    .map(|(_, t)| *t)
                                    .unwrap_or(TY_I32)
                            })
                            .collect();
                        (dname, d.clone(), fmnode, args)
                    }
                    _ => {
                        self.build.err(sp, format!(
                        "cannot infer the type arguments for `{b}` — annotate the binding (`let c: {b}<T> = {b}::{m}(..)`)",
                        b = btext, m = mtext
                    ));
                        return Err(());
                    }
                }
            } else {
                (dname, d.clone(), fmnode, vec![])
            };
            let (dname, d, mnode, struct_args) = mint;
            if !d.generics.is_empty() && struct_args.len() != d.generics.len() {
                self.build.err(
                    sp,
                    format!(
                        "`{}`<..> takes {} type argument(s), {} given",
                        self.pkg_scope.type_text(dname, self.types),
                        d.generics.len(),
                        struct_args.len()
                    ),
                );
                return Err(());
            }
            let self_ty = if d.generics.is_empty() {
                d.ty
            } else {
                self.types.instantiate(
                    self.pkg_scope,
                    self.build,
                    self.names,
                    self.emit,
                    dname,
                    struct_args.clone(),
                    sp,
                )
            };
            return self.compile_direct_method(
                dname,
                struct_args,
                self_ty,
                mnode,
                member_generics,
                args,
                sp,
            );
        }
        // no inherent member: a trait impl's NO-SELF static —
        // `ArrFlow::from_flow(it)` (the FromFlow surface). The struct
        // instantiation rides the same explicit-or-expected mint.
        if !d.methods.iter().any(|(m, _)| m.id == member) {
            let _concrete = if !d.generics.is_empty() {
                let cargs = if !base_generics.is_empty() {
                    base_generics
                        .iter()
                        .map(|g| self.resolve_type_now(*g))
                        .collect()
                } else {
                    match expected.and_then(|e| self.types.inst_data().get(&e).cloned()) {
                        Some((ed, eargs)) if ed == dname => eargs,
                        _ => {
                            self.build.err(sp, format!(
                            "cannot infer the type arguments for `{b}` — annotate the binding (`let c: {b}<T> = {b}::{m}(..)`)",
                            b = btext, m = mtext
                        ));
                            return Err(());
                        }
                    }
                };
                self.types.instantiate(
                    self.pkg_scope,
                    self.build,
                    self.names,
                    self.emit,
                    dname,
                    cargs,
                    sp,
                )
            } else {
                d.ty
            };
        }
        // neither the inherent surface nor the trait-impl mint
        // answered: the arm's miss — the struct, at the member
        // segment
        self.build.err(
            member_span,
            format!("no member `{}` on struct `{}`", mtext, btext),
        );
        Err(())
    }

    /// An imported generic struct's static members: the template row's inherent methods, explicit or inferred.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    pub(crate) fn static_foreign_generic_member(
        &mut self,
        g: ForeignGeneric,
        base: IdentId,
        base_generics: &[TyRef],
        member: IdentId,
        member_generics: &[TyRef],
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
        member_span: ModuleFileSpan,
        btext: &str,
        mtext: &str,
    ) -> TcResult<TypeId> {
        // imported structs: the exports'
        // inherent rows answer static (struct-method) calls — a plain
        // struct binds the exporter's fn, a generic struct resolves its
        // arguments here (explicit ones, else the expected type's own
        // instantiation) and mints the mirror instantiation the
        // owner's unit compiles. (Generic structs ride `foreign_types`
        // too — the template row — so the generic arm answers first.)
        if let Some(ih) = self
            .pkg_scope
            .foreign_inherents()
            .iter()
            .position(|x| x.target == g.template)
        {
            if let Some(midx) = self.pkg_scope.foreign_inherents()[ih]
                .methods
                .iter()
                .position(|m| m.name.id == member)
            {
                let mut precompiled: Option<(Vec<u16>, Vec<TypeId>)> = None;
                let struct_args: Vec<TypeId> = if !base_generics.is_empty() {
                    base_generics
                        .iter()
                        .map(|gn| self.resolve_type_now(*gn))
                        .collect()
                } else if let Some((ed, eargs)) =
                    expected.and_then(|e| self.types.inst_data().get(&e).cloned())
                {
                    if ed == base {
                        eargs
                    } else {
                        self.build.err(sp, format!(
                            "cannot infer the type arguments for `{b}` — annotate the binding (`let c: {b}<T> = {b}::{m}(..)`)",
                            b = btext, m = mtext
                        ));
                        return Err(());
                    }
                } else {
                    // infer the struct's arguments from the call's
                    // own arguments (`Weak::new(5)` binds
                    // `T := i32`): compile once here, then reuse
                    // the registers in the call's tail
                    let names = g.params.clone();
                    let row_params = self.pkg_scope.foreign_inherents()[ih].methods[midx]
                        .params
                        .clone();
                    if args.len() != row_params.len() {
                        self.build.err(
                            sp,
                            format!(
                                "call arity: {} args for {} params",
                                args.len(),
                                row_params.len()
                            ),
                        );
                        return Err(());
                    }
                    let mut aregs = Vec::new();
                    let mut tys = Vec::new();
                    for (i, a) in args.iter().enumerate() {
                        let hint = row_params
                            .get(i)
                            .copied()
                            .filter(|p| !self.mentions_template_row(*p, &names));
                        let t = self.compile_expr(*a, hint)?;
                        aregs.push(self.code.last_reg());
                        tys.push(t);
                    }
                    let mut env = std::collections::HashMap::new();
                    for (i, p) in row_params.iter().enumerate() {
                        if let Some(t) = tys.get(i) {
                            self.infer_named_placeholders(*p, *t, &names, &mut env, sp)?;
                        }
                    }
                    let mut cargs = Vec::with_capacity(g.params.len());
                    for p in &g.params {
                        match self.types.env_arg(&env, p.id) {
                            Some(t) => cargs.push(t),
                            None => {
                                self.build.err(sp, format!(
                                    "cannot infer the type arguments for `{b}` — annotate the binding (`let c: {b}<T> = {b}::{m}(..)`)",
                                    b = btext, m = mtext
                                ));
                                return Err(());
                            }
                        }
                    }
                    precompiled = Some((aregs, tys));
                    cargs
                };
                let self_ty = self.types.instantiate(
                    self.pkg_scope,
                    self.build,
                    self.names,
                    self.emit,
                    base,
                    struct_args.clone(),
                    sp,
                );
                if let Some((aregs, tys)) = precompiled {
                    return self.finish_foreign_struct_method_call(
                        ih,
                        midx,
                        Some(base),
                        struct_args,
                        Some(self_ty),
                        member_generics,
                        aregs,
                        tys,
                        sp,
                    );
                }
                return self.compile_foreign_struct_method_call(
                    ih,
                    midx,
                    Some(base),
                    struct_args,
                    Some(self_ty),
                    member_generics,
                    args,
                    sp,
                );
            }
        }
        // the arm's miss: an imported generic struct is a struct
        self.build.err(
            member_span,
            format!("no member `{}` on struct `{}`", mtext, btext),
        );
        Err(())
    }

    /// An imported plain type's static members: the exporter's inherent rows, else the member miss.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    pub(crate) fn static_foreign_data_member(
        &mut self,
        t: TypeId,
        base: IdentId,
        member: IdentId,
        member_generics: &[TyRef],
        args: Vec<ExprRef>,
        sp: ModuleFileSpan,
        member_span: ModuleFileSpan,
        btext: &str,
        mtext: &str,
    ) -> TcResult<TypeId> {
        if let Some(ih) = self
            .pkg_scope
            .foreign_inherents()
            .iter()
            .position(|x| x.target == t)
        {
            if let Some(midx) = self.pkg_scope.foreign_inherents()[ih]
                .methods
                .iter()
                .position(|m| m.name.id == member)
            {
                return self.compile_foreign_struct_method_call(
                    ih,
                    midx,
                    Some(base),
                    vec![],
                    Some(t),
                    member_generics,
                    args,
                    sp,
                );
            }
        }
        // the arm's miss: the kind the export row carries — a used
        // record is a struct, an enum is an enum
        let kind = if matches!(self.types.table().kind(t), TyKind::Enum { .. }) {
            "enum"
        } else {
            "struct"
        };
        self.build.err(
            member_span,
            format!("no member `{}` on {} `{}`", mtext, kind, btext),
        );
        Err(())
    }

    /// The own enum's static members: none beyond the retired `to_int` helper's refusal and the miss.
    fn static_enum_member(
        &mut self,
        e: EnumDecl,
        member: IdentId,
        sp: ModuleFileSpan,
        member_span: ModuleFileSpan,
        btext: &str,
        mtext: &str,
    ) -> TcResult<TypeId> {
        // enum helpers: Color.to_int(c)
        if member == sym::TO_INT {
            let _ = &e;
            self.build
                .err(sp, "enum to_int/from_int are not supported in this build");
            return Err(());
        }
        // the arm's miss: the kind the decl holds, at the member
        // segment — an enum is variants only, never a member home
        self.build.err(
            member_span,
            format!("no member `{}` on enum `{}`", mtext, btext),
        );
        Err(())
    }

    /// The static head's resolution — stage 1 (`Type::member`'s
    /// `Type`). The head sources try in today's arm order — the
    /// prelude's natives, own data, foreign generics (a generic struct
    /// rides `foreign_types` too: the template row answers first),
    /// plain foreign types, enums — first hit wins; order preservation
    /// is behavior preservation.
    pub(crate) fn resolve_static_head(&self, base: IdentId) -> ResolvedHead {
        // the boot keyed-table head — the language's vocabulary, like
        // `str`/`bytes` (never shadowable).
        if base == sym::MAP {
            return ResolvedHead::Native;
        }
        // the boot primitives' heads: the ambient constructor and
        // member spellings (`bytes`/`str`/`opaque`). An imported struct that
        // shadows the name resolves through the foreign lanes below.
        if (base == sym::BYTES || base == sym::STR || base == sym::OPAQUE)
            && self
                .pkg_scope
                .find_foreign_type(self.module(), base)
                .is_none()
            && !self.pkg_scope.foreign_generics_of().contains_key(&base)
        {
            return ResolvedHead::Native;
        }
        if let Some((n, d)) = self.pkg_scope.datas_of().iter().find(|(n, _)| *n == base) {
            return ResolvedHead::Data(*n, d.clone());
        }
        // a linked generic: the IMPORT-BOUND spelling (the gated-name
        // law — the map carries every crossed template row, the import
        // binding is what arms the name)
        if let Some(g) = self.pkg_scope.foreign_generics_of().get(&base).cloned() {
            if self.pkg_scope.import_bound_in_file(self.module(), base) {
                return ResolvedHead::ForeignGeneric(g);
            }
        }
        if let Some(t) = self.pkg_scope.find_foreign_type(self.module(), base) {
            return ResolvedHead::ForeignData(t);
        }
        if let Some(e) = self.pkg_scope.find_enum(base).cloned() {
            return ResolvedHead::Enum(e);
        }
        ResolvedHead::Nothing
    }
}
