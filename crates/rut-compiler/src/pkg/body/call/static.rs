//! The static-call lane: resolve the head (`resolve_static_head`), then one match over the head's kind.

use crate::pkg::body::*;
use crate::pkg::scope::{ForeignGeneric, OwnBinding};
use crate::pkg::state::{TcResult, TypeComposing};
use rut_ast::sym;

/// The static head's resolved answer — stage 1's vocabulary. The
/// member stage is an exhaustive match over it; every variant owns its
/// miss, named per kind, at the member segment. `Nothing` is a
/// resolved answer, not a fall-through: the head binds no type, and
/// the type tier's own cascade diagnoses it at the head segment.
pub(crate) enum ResolvedHead {
    /// a boot primitive's head — the ambient constructor/member
    /// spellings (`bytes`/`string`/`opaque`)
    Native,
    /// the current unit's own struct decl (the decl cloned —
    /// stage 2 owns it)
    Data(IdentId, crate::keyed::DeclEntry),
    /// an imported generic struct — the template row (a generic struct rides
    /// `foreign_types` too; this arm answers first)
    ForeignGeneric(ForeignGeneric),
    /// an imported plain type — the exporter's scope-qualified id
    ForeignData(TypeId),
    /// the current unit's own enum
    Enum(crate::keyed::DeclEntry),
    /// the head binds no type — the type tier's cascade answers
    Nothing,
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// The namespace-walked static call (`a::Acc::make`): the qualified call
    /// lane already resolved and visibility-checked the declaration in the
    /// walked module; the head falls back to the package-unique type home.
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
        self.compile_static_call_with(
            true,
            base,
            base_name,
            base_generics,
            member,
            member_name,
            member_generics,
            args,
            expected,
            sp,
            head_span,
            member_span,
        )
    }

    /// The bare `Type::member` static call: the head resolves only in the
    /// current module, the file's typed own-import binding, or its dep
    /// bindings — never another module's unimported declaration.
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn compile_static_call_here(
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
        self.compile_static_call_with(
            false,
            base,
            base_name,
            base_generics,
            member,
            member_name,
            member_generics,
            args,
            expected,
            sp,
            head_span,
            member_span,
        )
    }

    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    fn compile_static_call_with(
        &mut self,
        walked: bool,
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
        // member can use them (`Vec::<uint32>::from(..)` — the element type);
        // everywhere else they stay unsupported rather than silently ignored.
        // An imported struct (own or linked) takes
        // them the same way.
        let m = self.module();
        let own_data = matches!(
            self.compile.scope.own_binding(m, base),
            Some(OwnBinding::Decl { module, node })
                if self
                    .compile
                    .build
                    .decl_at(module, node)
                    .is_some_and(|e| matches!(&e.kind, crate::keyed::DeclSpec::Struct { .. }))
        );
        let walked_data = walked
            && self.compile.scope.type_home(base).is_some_and(|home| {
                self.compile
                    .build
                    .data_in(&self.compile.scope, home, base)
                    .is_some()
            });
        let is_data = self
            .compile
            .build
            .data_in(&self.compile.scope, m, base)
            .is_some()
            || own_data
            || walked_data
            || self.compile.scope.find_foreign_type(m, base).is_some()
            || self.compile.scope.foreign_generics_of().contains_key(&base);
        // the boot map head takes its two type arguments (`map::<K, V>::new`),
        // exactly like a generic struct takes the struct's.
        let is_map = base == sym::MAP;
        if !base_generics.is_empty() && !is_data && !is_map {
            self.compile.build.err(
                sp,
                format!(
                    "generic type paths (`{}::<..>::{}`) are not supported in this build",
                    btext, mtext
                ),
            );
            return Err(());
        }
        // an imported namespace's members (`Math.sqrt`) died with the
        // namespace mechanism — the dep-namespace lane owns qualified
        // member calls now (`math::sqrt(x)`)
        // STAGE 1 — the head: the ONE resolution, today's arm order.
        let head = if walked {
            self.resolve_static_head_walked(base)
        } else {
            self.resolve_static_head(base)
        };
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
                self.compile.build.err(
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
                let unbound = self
                    .compile
                    .scope
                    .own_binding(self.module(), base)
                    .is_none();
                let mut msg = self
                    .compile
                    .scope
                    .not_in_prelude_scope(self.module(), base_name)
                    .or_else(|| {
                        self.compile
                            .scope
                            .use_elsewhere_hint(self.module(), base_name)
                    });
                if msg.is_none() && unbound {
                    msg = self.compile.scope.elsewhere_hint(self.module(), base_name);
                }
                let msg = msg.unwrap_or_else(|| format!("unknown type `{}`", btext));
                self.compile.build.err(head_span, msg);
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
        // the boot keyed table's statics: `map::<K, V>::new()` and
        // `map::<K, V>::with_capacity(n)` — both lower to the one
        // `MapNew` op, the type its operand (an op carries its
        // type), the VM reading `K`/`V` off the map's own row.
        if base == sym::MAP {
            if base_generics.len() != 2 {
                self.compile
                    .build
                    .err(head_span, "`map` takes two type arguments (`map<K, V>`)");
                return Err(());
            }
            let key = self.resolve_type_now(base_generics[0]);
            let val = self.resolve_type_now(base_generics[1]);
            if !self.compile.types.map_key_ok(key) {
                let msg = self.compile.types.map_key_err(key);
                self.compile.build.err(sp, msg);
                return Err(());
            }
            let map_ty = TypeComposing::map(key, val)
                .intern(&mut self.compile.types, &mut self.compile.names);
            match member {
                sym::NEW => {
                    if !args.is_empty() {
                        self.compile.build.err(
                            sp,
                            "`map::<K, V>::new()` takes no arguments — its members are `new`/`with_capacity`/`put`/`get`/`has`/`remove`/`length`",
                        );
                        return Err(());
                    }
                }
                sym::WITH_CAPACITY => {
                    if args.len() != 1 {
                        self.compile.build.err(
                            sp,
                            "`map::<K, V>::with_capacity(n)` takes one `int32` — its members are `new`/`with_capacity`/`put`/`get`/`has`/`remove`/`length`",
                        );
                        return Err(());
                    }
                    let t = self.compile_expr(args[0], Some(TY_I32))?;
                    if t != TY_I32 && !self.compile.types.is_err(t) && !self.placeholder_mentions(t)
                    {
                        self.compile.build.err(
                            self.at_any(args[0].any()),
                            format!(
                                "`with_capacity(n)` takes an `int32`, found `{}`",
                                self.ty_name(t)
                            ),
                        );
                    }
                }
                _ => {
                    self.compile.build.err(
                        member_span,
                        format!(
                            "`map` has no member `{}` — its members are `new`/`with_capacity`/`put`/`get`/`has`/`remove`/`length`",
                            mtext
                        ),
                    );
                    return Err(());
                }
            }
            self.note_builtin_target(member);
            return Ok(Some(map_ty));
        }
        Ok(None)
    }

    /// The boot primitive statics: the ambient `bytes`/`string` constructors and joins.
    fn static_primitive_statics(
        &mut self,
        base: IdentId,
        member: IdentId,
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        // boot primitive statics: the erasure primitive's
        // `downcast` static and the `bytes`/`string` constructors —
        // AMBIENT by kind, no `import` required
        match (base, member) {
            (sym::BYTES, sym::FROM) => {
                // bytes.from(a) — copy an Array<uint8> into an immutable
                // buffer
                if args.len() != 1 {
                    self.compile
                        .build
                        .err(sp, "bytes.from(source) takes one `Array<uint8>`");
                    return Err(());
                }
                let hint = Some(
                    TypeComposing::array(TY_U8)
                        .intern(&mut self.compile.types, &mut self.compile.names),
                );
                let at = self.compile_expr(args[0], hint)?;
                match self.compile.types.table().kind(at) {
                    TyKind::Array { elem } if *elem == TY_U8 => {}
                    _ if self.placeholder_mentions(at) => {}
                    _ => {
                        self.compile.build.err(
                            sp,
                            format!(
                                "bytes.from expects `Array<uint8>` — found `{}`",
                                self.ty_name(at)
                            ),
                        );
                        return Err(());
                    }
                }
                self.note_builtin_target(sym::FROM);
                return Ok(Some(TY_BYTES));
            }
            (sym::BYTES, sym::ZEROED) => {
                // bytes.zeroed(n) — n zeroed octets
                if args.len() != 1 {
                    self.compile
                        .build
                        .err(sp, "bytes.zeroed(n) takes one `int32`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_I32))?;
                if t != TY_I32 && !self.placeholder_mentions(t) {
                    self.compile.build.err(sp, "bytes.zeroed takes an `int32`");
                }
                self.note_builtin_target(sym::ZEROED);
                return Ok(Some(TY_BYTES));
            }
            (sym::BYTES, sym::CONCAT) => {
                // bytes.concat(a, b) — the fresh owned join:
                // concatenation materializes, both operands' window
                // bytes copy out (views flatten to owned)
                if args.len() != 2 {
                    self.compile
                        .build
                        .err(sp, "bytes.concat(a, b) takes two `bytes`");
                    return Err(());
                }
                let at = self.compile_expr(args[0], Some(TY_BYTES))?;
                if !matches!(self.compile.types.table().kind(at), TyKind::Bytes)
                    && !self.placeholder_mentions(at)
                {
                    self.compile.build.err(
                        self.at_any(args[0].any()),
                        format!(
                            "bytes.concat expects `bytes` — found `{}`",
                            self.ty_name(at)
                        ),
                    );
                    return Err(());
                }
                let bt = self.compile_expr(args[1], Some(TY_BYTES))?;
                if !matches!(self.compile.types.table().kind(bt), TyKind::Bytes)
                    && !self.placeholder_mentions(bt)
                {
                    self.compile.build.err(
                        self.at_any(args[1].any()),
                        format!(
                            "bytes.concat expects `bytes` — found `{}`",
                            self.ty_name(bt)
                        ),
                    );
                    return Err(());
                }
                self.note_builtin_target(sym::CONCAT);
                return Ok(Some(TY_BYTES));
            }
            (sym::STR, sym::JOIN) => {
                // string::join(parts: [string]) -> string — the
                // type-method join: every element of an
                // `Array<string>` in one pass (the native sizes
                // once and allocates once). AMBIENT with the
                // primitive itself — no `import` needed.
                if args.len() != 1 {
                    self.compile
                        .build
                        .err(sp, "string::join(parts) takes one `Array<string>`");
                    return Err(());
                }
                let hint = Some(
                    TypeComposing::array(TY_STR)
                        .intern(&mut self.compile.types, &mut self.compile.names),
                );
                let at = self.compile_expr(args[0], hint)?;
                match self.compile.types.table().kind(at) {
                    TyKind::Array { elem } if *elem == TY_STR => {}
                    _ if self.placeholder_mentions(at) => {}
                    _ => {
                        self.compile.build.err(
                            sp,
                            format!(
                                "string::join expects `Array<string>` — found `{}`",
                                self.ty_name(at)
                            ),
                        );
                        return Err(());
                    }
                }
                self.note_builtin_target(sym::JOIN);
                return Ok(Some(TY_STR));
            }
            (sym::STR, sym::FROM_CODE) => {
                // string.from_code(n) -> string — the 1-codepoint string for the
                // codepoint `n` (`char` is gone)
                if args.len() != 1 {
                    self.compile
                        .build
                        .err(sp, "string.from_code(n) takes one `uint32` codepoint");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_U32))?;
                if t != TY_U32 && !self.placeholder_mentions(t) {
                    self.compile.build.err(
                        self.at_any(args[0].any()),
                        format!(
                            "string.from_code takes a `uint32`, found `{}`",
                            self.ty_name(t)
                        ),
                    );
                }
                self.note_builtin_target(sym::FROM_CODE);
                return Ok(Some(TY_STR));
            }
            _ => {}
        }
        Ok(None)
    }

    /// The own struct's static members: the inherent method, the construction seal and the trait-impl mint.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    pub(crate) fn local_struct_methods(
        &self,
        entry: &crate::keyed::DeclEntry,
    ) -> Vec<(IdentId, InFile<Handle<MethodDeclNode>>)> {
        let crate::keyed::DeclSpec::Struct { methods, .. } = &entry.kind else {
            return Vec::new();
        };
        methods
            .iter()
            .filter_map(|mk| {
                let m = self.compile.build.decl(mk)?;
                let any = rut_ast::AnyHandle {
                    kind: mk.node.kind,
                    idx: mk.node.idx,
                };
                let h = any.downcast::<rut_ast::MethodDeclNode>()?;
                Some((m.name.id, InFile::new(mk.module, h)))
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)] // the resolved static-member call shape
    fn static_data_member(
        &mut self,
        dname: IdentId,
        d: crate::keyed::DeclEntry,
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
        let methods = self.local_struct_methods(&d);
        let generics = match &d.kind {
            crate::keyed::DeclSpec::Struct { generics, .. } => generics.clone(),
            _ => Vec::new(),
        };
        let decl_ty = self.compile.types.decl_ty(&d);
        if let Some((_, fmnode)) = methods.iter().find(|(m, _)| *m == member).cloned() {
            // the member-visibility law: a static takes the `public`
            // dial like any member — the construction seal rides
            // the member's `public` too
            let mvis = fmnode.get(self.compile.scope.files()).vis();
            if let Some(msg) = self.compile.scope.member_vis_err(
                self.module(),
                btext,
                fmnode.span(self.compile.scope.files()),
                mtext,
                mvis,
            ) {
                self.compile.build.err(sp, msg);
                return Err(());
            }
            // The mint: (decl name, decl, method node, struct args).
            //
            // The struct is looked up BY NAME: `HashMap<K, int64>` IS
            // the generic struct (one name, one decl — the row form
            // is repealed), so the explicit-arguments arm instanti-
            // ates it directly and the inference arm follows the
            // expected type's own instantiation.
            let mint: (IdentId, InFile<Handle<MethodDeclNode>>, Vec<TypeId>) = if !base_generics
                .is_empty()
            {
                let args: Vec<TypeId> = base_generics
                    .iter()
                    .map(|g| self.resolve_type_now(*g))
                    .collect();
                (dname, fmnode, args)
            } else if !generics.is_empty() {
                // infer from the expected type first: a method whose
                // return elem DIFFERS from the struct's (`enumerate ->
                // Flow<(int32, E)>` on a `Flow<int32>` receiver)
                // constructs at the RETURN's arguments — the
                // enclosing method's struct args would mint the wrong
                // instantiation. `Self`-shaped returns carry the
                // same args, so the ordinary `Flow.new` shape mints
                // identically; the `Self`-ish arm stays as the
                // fallback (`new` with no expected in sight).
                match expected.and_then(|e| self.compile.types.inst_data().get(&e).cloned()) {
                    Some((ed, eargs)) if ed == dname => (dname, fmnode, eargs),
                    _ if self.env.current_struct() == Some(dname) => {
                        let args: Vec<TypeId> = generics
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
                        (dname, fmnode, args)
                    }
                    _ => {
                        self.compile.build.err(sp, format!(
                        "cannot infer the type arguments for `{b}` — annotate the binding (`let c: {b}<T> = {b}::{m}(..)`)",
                        b = btext, m = mtext
                    ));
                        return Err(());
                    }
                }
            } else {
                (dname, fmnode, vec![])
            };
            let (dname, mnode, struct_args) = mint;
            if !generics.is_empty() && struct_args.len() != generics.len() {
                self.compile.build.err(
                    sp,
                    format!(
                        "`{}::<..>` takes {} type argument(s), {} given",
                        btext,
                        generics.len(),
                        struct_args.len()
                    ),
                );
                return Err(());
            }
            let self_ty = if generics.is_empty() {
                decl_ty
            } else {
                self.compile.instantiate(dname, struct_args.clone(), sp)
            };
            return self.compile_direct_method(
                btext,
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
        if !methods.iter().any(|(m, _)| *m == member) {
            let _concrete = if !generics.is_empty() {
                let cargs = if !base_generics.is_empty() {
                    base_generics
                        .iter()
                        .map(|g| self.resolve_type_now(*g))
                        .collect()
                } else {
                    match expected.and_then(|e| self.compile.types.inst_data().get(&e).cloned()) {
                        Some((ed, eargs)) if ed == dname => eargs,
                        _ => {
                            self.compile.build.err(sp, format!(
                            "cannot infer the type arguments for `{b}` — annotate the binding (`let c: {b}<T> = {b}::{m}(..)`)",
                            b = btext, m = mtext
                        ));
                            return Err(());
                        }
                    }
                };
                self.compile.instantiate(dname, cargs, sp)
            } else {
                decl_ty
            };
        }
        // neither the inherent surface nor the trait-impl mint
        // answered: the arm's miss — the struct, at the member
        // segment
        self.compile.build.err(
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
            .compile
            .scope
            .foreign_inherents()
            .iter()
            .position(|x| x.target == g.template)
        {
            if let Some(midx) = self.compile.scope.foreign_inherents()[ih]
                .methods
                .iter()
                .position(|m| m.name.id == member)
            {
                let mut precompiled: Option<Vec<TypeId>> = None;
                let struct_args: Vec<TypeId> = if !base_generics.is_empty() {
                    base_generics
                        .iter()
                        .map(|gn| self.resolve_type_now(*gn))
                        .collect()
                } else if let Some((eargs, matches_decl)) = expected.and_then(|e| {
                    let matches = matches!(
                        self.compile.types.key_of(e),
                        crate::keyed::TypeKey::Decl { decl, .. } if decl == g.decl
                    );
                    self.compile
                        .types
                        .inst_data()
                        .get(&e)
                        .map(|(_, args)| (args.clone(), matches))
                }) {
                    if matches_decl {
                        eargs
                    } else {
                        self.compile.build.err(sp, format!(
                            "cannot infer the type arguments for `{b}` — annotate the binding (`let c: {b}<T> = {b}::{m}(..)`)",
                            b = btext, m = mtext
                        ));
                        return Err(());
                    }
                } else {
                    // infer the struct's arguments from the call's
                    // own arguments (`Weak::new(5)` binds
                    // `T := int32`): compile once here, then reuse
                    // the registers in the call's tail
                    let names = g.params.clone();
                    let row_params = self.compile.scope.foreign_inherents()[ih].methods[midx]
                        .params
                        .clone();
                    if args.len() != row_params.len() {
                        self.compile.build.err(
                            sp,
                            format!(
                                "call arity: {} args for {} params",
                                args.len(),
                                row_params.len()
                            ),
                        );
                        return Err(());
                    }
                    let mut tys = Vec::new();
                    for (i, a) in args.iter().enumerate() {
                        let hint = row_params
                            .get(i)
                            .copied()
                            .filter(|p| !self.mentions_template_row(*p, &names));
                        let t = self.compile_expr(*a, hint)?;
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
                        match self.compile.types.env_arg(&env, p.id) {
                            Some(t) => cargs.push(t),
                            None => {
                                self.compile.build.err(sp, format!(
                                    "cannot infer the type arguments for `{b}` — annotate the binding (`let c: {b}<T> = {b}::{m}(..)`)",
                                    b = btext, m = mtext
                                ));
                                return Err(());
                            }
                        }
                    }
                    precompiled = Some(tys);
                    cargs
                };
                let self_ty = self.compile.instantiate(base, struct_args.clone(), sp);
                if let Some(tys) = precompiled {
                    return self.finish_foreign_struct_method_call(
                        ih,
                        midx,
                        Some(base),
                        struct_args,
                        Some(self_ty),
                        member_generics,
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
        self.compile.build.err(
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
            .compile
            .scope
            .foreign_inherents()
            .iter()
            .position(|x| x.target == t)
        {
            if let Some(midx) = self.compile.scope.foreign_inherents()[ih]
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
        let kind = if matches!(self.compile.types.table().kind(t), TyKind::Enum { .. }) {
            "enum"
        } else {
            "struct"
        };
        self.compile.build.err(
            member_span,
            format!("no member `{}` on {} `{}`", mtext, kind, btext),
        );
        Err(())
    }

    /// The static head's resolution — stage 1 (`Type::member`'s
    /// `Type`). The head sources try in the law's order — boot natives,
    /// the current module's declarations, the file's typed own-import
    /// binding, then the dep-imported generics/types/enums; first hit wins.
    /// An unimported other-module type is `Nothing` (a true miss).
    pub(crate) fn resolve_static_head(&self, base: IdentId) -> ResolvedHead {
        // the boot keyed-table head — the language's vocabulary, like
        // `string`/`bytes` (never shadowable).
        if base == sym::MAP {
            return ResolvedHead::Native;
        }
        let m = self.module();
        let own = self.compile.scope.own_binding(m, base);
        // the boot primitives' heads: the ambient constructor and
        // member spellings (`bytes`/`string`/`opaque`). An imported or local
        // struct that shadows the name resolves through the lanes below.
        if (base == sym::BYTES || base == sym::STR || base == sym::OPAQUE)
            && self.compile.scope.find_foreign_type(m, base).is_none()
            && !self.compile.scope.foreign_generics_of().contains_key(&base)
            && own.is_none()
            && self
                .compile
                .build
                .data_in(&self.compile.scope, m, base)
                .is_none()
        {
            return ResolvedHead::Native;
        }
        // the current module's own declarations
        if let Some(d) = self
            .compile
            .build
            .data_in(&self.compile.scope, m, base)
            .cloned()
        {
            return ResolvedHead::Data(d.name.id, d);
        }
        if let Some(e) = self
            .compile
            .build
            .enum_in(&self.compile.scope, m, base)
            .cloned()
        {
            return ResolvedHead::Enum(e);
        }
        // the file's typed own-import binding — the resolved declaration
        // target, never a lookup of the local spelling in the target module
        if let Some(OwnBinding::Decl { module, node }) = own {
            if let Some(entry) = self.compile.build.decl_at(module, node).cloned() {
                if matches!(&entry.kind, crate::keyed::DeclSpec::Struct { .. }) {
                    return ResolvedHead::Data(entry.name.id, entry);
                }
                if matches!(&entry.kind, crate::keyed::DeclSpec::Enum { .. }) {
                    return ResolvedHead::Enum(entry);
                }
            }
        }
        // a linked generic: the IMPORT-BOUND spelling (the gated-name
        // law — the map carries every crossed template row, the import
        // binding is what arms the name). A file whose own bound foreign
        // type carries the name outranks an unimported closure generic.
        let foreign_ty = self.compile.scope.find_foreign_type(m, base);
        if let Some(g) = self.compile.scope.foreign_generics_of().get(&base).cloned() {
            if self.compile.scope.import_bound_in_file(m, base)
                && foreign_ty.is_none_or(|t| t == g.template)
            {
                return ResolvedHead::ForeignGeneric(g);
            }
        }
        if let Some(t) = foreign_ty {
            return ResolvedHead::ForeignData(t);
        }
        if let Some((t, _)) = self.compile.scope.find_foreign_enum(m, base) {
            return ResolvedHead::ForeignData(t);
        }
        ResolvedHead::Nothing
    }

    /// The namespace-walked head's resolution: the strict current-file
    /// order first, then the declaration's package-unique type home — the
    /// qualified call lane already resolved and visibility-checked it there.
    fn resolve_static_head_walked(&self, base: IdentId) -> ResolvedHead {
        let head = self.resolve_static_head(base);
        if !matches!(head, ResolvedHead::Nothing) {
            return head;
        }
        let Some(home) = self.compile.scope.type_home(base) else {
            return ResolvedHead::Nothing;
        };
        if let Some(d) = self
            .compile
            .build
            .data_in(&self.compile.scope, home, base)
            .cloned()
        {
            return ResolvedHead::Data(d.name.id, d);
        }
        if let Some(e) = self
            .compile
            .build
            .enum_in(&self.compile.scope, home, base)
            .cloned()
        {
            return ResolvedHead::Enum(e);
        }
        ResolvedHead::Nothing
    }

    /// The own enum's static members: none beyond the retired `to_int` helper's refusal and the miss.
    pub(super) fn static_enum_member(
        &mut self,
        e: crate::keyed::DeclEntry,
        member: IdentId,
        sp: ModuleFileSpan,
        member_span: ModuleFileSpan,
        btext: &str,
        mtext: &str,
    ) -> TcResult<TypeId> {
        // enum helpers: Color.to_int(c)
        if member == sym::TO_INT {
            let _ = &e;
            self.compile
                .build
                .err(sp, "enum to_int/from_int are not supported in this build");
            return Err(());
        }
        // the arm's miss: the kind the decl holds, at the member
        // segment — an enum is variants only, never a member home
        self.compile.build.err(
            member_span,
            format!("no member `{}` on enum `{}`", mtext, btext),
        );
        Err(())
    }
}
