//! Builtin receivers: `bytes(n)` allocation, the `?T` erasure-box recovery, and static calls to named builtins.

use crate::check::{DataDecl, EnumDecl, ExternGeneric, TcResult};
use crate::lir::*;
use rut_core::sym;

/// The static head's resolved answer — stage 1's vocabulary. The
/// member stage is an exhaustive match over it; every variant owns its
/// miss, named per kind, at the member segment. `Nothing` is a
/// resolved answer, not a fall-through: the head binds no type, and
/// the type tier's own cascade diagnoses it at the head segment.
pub(crate) enum ResolvedHead {
    /// a boot primitive's head — the ambient constructor/member
    /// spellings (`bytes`/`str`/`opaque`)
    Native,
    /// the current unit's own struct/class decl (the decl cloned —
    /// stage 2 owns it)
    Data(IdentId, DataDecl),
    /// a used generic class — the template row (a generic class rides
    /// `extern_types` too; this arm answers first)
    ExternGeneric(ExternGeneric),
    /// a used plain type — the exporter's scope-qualified id
    ExternData(TypeId),
    /// the current unit's own enum
    Enum(EnumDecl),
    /// the head binds no type — the type tier's cascade answers
    Nothing,
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// `bytes(n)` — a zeroed immutable buffer of `n` octets.
    pub(crate) fn compile_bytes_alloc(
        &mut self,
        args: Vec<ExprRef>,
        sp: rut_lexer::span::Span,
    ) -> TcResult<TypeId> {
        let len_reg = match args.len() {
            0 => {
                let z = self.new_reg(TY_I32);
                self.emit(Op::ConstRaw { dst: z, bits: 0 }, sp.lo);
                z
            }
            1 => {
                let t = self.compile_expr(args[0], Some(TY_I32))?;
                if t != TY_I32 {
                    self.ctx.err(
                        sp,
                        format!(
                            "bytes(n) takes an `i32` length, found `{}`",
                            self.ctx.type_name(t)
                        ),
                    );
                }
                self.last_reg
            }
            _ => {
                self.ctx.err(sp, "bytes() or bytes(n)");
                return Err(());
            }
        };
        let dst = self.new_reg(TY_BYTES);
        self.emit(
            Op::ArrNew {
                dst,
                ty: TY_BYTES,
                len: len_reg,
                repr: self.ctx.types.repr_of(TY_U8),
            },
            sp.lo,
        );
        Ok(TY_BYTES)
    }

    /// The `?T` erasure-box recovery (refval-round2): tidof +
    /// icmp + br (the reified-type-id check) + the ALIAS
    /// handoff. No allocation on EITHER branch — the `(T, bool)` tuple's
    /// `MakeRecord` mint (a record cell + field copy + bool + rc per
    /// call, ~175 ns/get in the round-1 attribution) is gone: a match
    /// hands the box ITSELF back as the `?T` (one `MovRef` retain — the
    /// box shares its inner cell, the one-cell law; a prim payload's
    /// bits were copied at `opaque(v)` construction, so the handoff is
    /// value semantics for free), a mismatch is the null slot (nil).
    /// The `?T` auto-deref (`GetF` field 0) reads through the box.
    pub(crate) fn emit_opaque_downcast(
        &mut self,
        want: TypeId,
        orecv: u16,
        sp: rut_lexer::span::Span,
    ) -> TcResult<TypeId> {
        // refval-round2: downcast yields `?T` — nil on a mismatch (RFC
        // 0014 amended); the zero-value-on-false `(T, bool)` is gone
        let nty = self.ctx.mk_opt(want);
        let tid_reg = self.new_reg(TY_U32);
        self.emit(
            Op::TidOf {
                dst: tid_reg,
                obj: orecv,
            },
            sp.lo,
        );
        let want_reg = self.new_reg(TY_U32);
        let wk = self.konst(ConstVal::TypeId(want));
        self.emit(
            Op::Const {
                dst: want_reg,
                k: wk as u32,
            },
            sp.lo,
        );
        let eq = self.new_reg(TY_BOOL);
        self.emit(cmpop(CmpOp::Eq, PrimTy::U32, eq, tid_reg, want_reg), sp.lo);
        let dst = self.new_reg(nty);
        let l_some = self.new_label();
        let l_none = self.new_label();
        let l_end = self.new_label();
        self.br(eq, l_some, l_none);
        self.bind(l_some);
        // the ALIAS handoff: the result register takes the box's handle
        // (MovRef = one retain). The box is the `?T` — its payload slot
        // IS field 0 to every nullable use (deref, nil check).
        self.emit(Op::MovRef { dst, src: orecv }, sp.lo);
        self.jmp(l_end);
        self.bind(l_none);
        // the mismatch: the null slot — no cell, no zero value
        self.emit(Op::ConstRaw { dst, bits: 0 }, sp.lo);
        self.bind(l_end);
        Ok(nty)
    }

    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn compile_static_call(
        &mut self,
        base: IdentId,
        base_generics: Vec<TyRef>,
        member: IdentId,
        member_generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: rut_lexer::span::Span,
        head_span: rut_lexer::span::Span,
        member_span: rut_lexer::span::Span,
    ) -> TcResult<TypeId> {
        // Explicit type args on a static head are meaningful only where the
        // member can use them (`Vec<u32>.from(..)` — the element type);
        // everywhere else they stay unsupported rather than silently ignored.
        // A used class (own or linked — the linkable-classes phase) takes
        // them the same way.
        let is_data = self.ctx.find_data(base).is_some()
            || self.ctx.extern_type(base).is_some()
            || self.ctx.extern_generics.contains_key(&base);
        // the boot map head takes its two type arguments (`map<K, V>::new`),
        // exactly like a generic class takes the class's.
        let is_map = base == sym::MAP;
        if !base_generics.is_empty() && !is_data && !is_map {
            self.ctx.err(
                sp,
                format!(
                    "generic type paths (`{}<..>::{}`) are not supported in this build",
                    self.ctx.name(base),
                    self.ctx.name(member)
                ),
            );
            return Err(());
        }
        // a used namespace's members (`Math.sqrt`) died with the
        // namespace mechanism — the dep-module lane owns qualified
        // member calls now (`math::sqrt(x)`)
        // STAGE 1 — the head: the ONE resolution, today's arm order.
        let head = self.resolve_static_head(base);
        // STAGE 2 — the member: the exhaustive match over the resolved
        // head. Each arm is today's logic verbatim, plus its own miss —
        // the kind the arm holds, at the member segment.
        match head {
            ResolvedHead::Native => {
                // the boot keyed table's statics: `map<K, V>::new()` and
                // `map<K, V>::with_capacity(n)` — both lower to the one
                // `TableNew` crossing (argv `[cap, TypeId(map_ty)]`), the
                // VM reading `K`/`V` off the map's own row.
                if base == sym::MAP {
                    if base_generics.len() != 2 {
                        self.ctx
                            .err(head_span, "`map` takes two type arguments (`map<K, V>`)");
                        return Err(());
                    }
                    let key = self.resolve_type_now(base_generics[0]);
                    let val = self.resolve_type_now(base_generics[1]);
                    if !self.ctx.map_key_ok(key) {
                        let msg = self.ctx.map_key_err(key);
                        self.ctx.err(sp, msg);
                        return Err(());
                    }
                    let map_ty = self.ctx.mk_map(key, val);
                    let cap = match member {
                        sym::NEW => {
                            if !args.is_empty() {
                                self.ctx.err(
                                    sp,
                                    "`map<K, V>::new()` takes no arguments — its members are `new`/`with_capacity`/`put`/`get`/`has`/`remove`/`len`",
                                );
                                return Err(());
                            }
                            let dst = self.new_reg(TY_I32);
                            self.emit(Op::ConstRaw { dst, bits: 0 }, sp.lo);
                            dst
                        }
                        sym::WITH_CAPACITY => {
                            if args.len() != 1 {
                                self.ctx.err(
                                    sp,
                                    "`map<K, V>::with_capacity(n)` takes one `i32` — its members are `new`/`with_capacity`/`put`/`get`/`has`/`remove`/`len`",
                                );
                                return Err(());
                            }
                            let t = self.compile_expr(args[0], Some(TY_I32))?;
                            if t != TY_I32 && !self.ctx.ty_is_err(t) {
                                self.ctx.err(
                                    args[0].span(self.ctx.ast),
                                    format!(
                                        "`with_capacity(n)` takes an `i32`, found `{}`",
                                        self.ctx.type_name(t)
                                    ),
                                );
                            }
                            self.last_reg
                        }
                        _ => {
                            self.ctx.err(
                                member_span,
                                format!(
                                    "`map` has no member `{}` — its members are `new`/`with_capacity`/`put`/`get`/`has`/`remove`/`len`",
                                    self.ctx.name(member)
                                ),
                            );
                            return Err(());
                        }
                    };
                    let map_k = self.konst(ConstVal::TypeId(map_ty));
                    let ty_reg = self.new_reg(TY_U32);
                    self.emit(
                        Op::Const {
                            dst: ty_reg,
                            k: map_k as u32,
                        },
                        sp.lo,
                    );
                    let dst = self.new_reg(map_ty);
                    {
                        let (argv_off, argc) = self.pool_args(&[cap, ty_reg]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::TableNew,
                                recv: NOREG,
                                argv_off,
                                argc,
                                dst,
                            },
                            sp.lo,
                        );
                    }
                    return Ok(map_ty);
                }
                // boot primitive statics: the erasure primitive's
                // `downcast` static and the `bytes`/`str` constructors —
                // AMBIENT by kind, no `use` required
                match (base, member) {
                    (sym::BYTES, sym::FROM) => {
                        // bytes.from(a) — copy an Array<u8> into an immutable
                        // buffer
                        if args.len() != 1 {
                            self.ctx.err(sp, "bytes.from(source) takes one `Array<u8>`");
                            return Err(());
                        }
                        let hint = Some(self.ctx.mk_array(TY_U8));
                        let at = self.compile_expr(args[0], hint)?;
                        match self.ctx.types.kind(at) {
                            TyKind::Array { elem } if *elem == TY_U8 => {}
                            _ => {
                                self.ctx.err(
                                    sp,
                                    format!(
                                        "bytes.from expects `Array<u8>` — found `{}`",
                                        self.ctx.type_name(at)
                                    ),
                                );
                                return Err(());
                            }
                        }
                        let src = self.last_reg;
                        let dst = self.new_reg(TY_BYTES);
                        self.emit(
                            Op::Own {
                                dst,
                                src,
                                ty: TY_BYTES,
                            },
                            sp.lo,
                        );
                        return Ok(TY_BYTES);
                    }
                    (sym::BYTES, sym::ZEROED) => {
                        // bytes.zeroed(n) — n zeroed octets
                        if args.len() != 1 {
                            self.ctx.err(sp, "bytes.zeroed(n) takes one `i32`");
                            return Err(());
                        }
                        let t = self.compile_expr(args[0], Some(TY_I32))?;
                        if t != TY_I32 {
                            self.ctx.err(sp, "bytes.zeroed takes an `i32`");
                        }
                        let len_reg = self.last_reg;
                        let dst = self.new_reg(TY_BYTES);
                        self.emit(
                            Op::ArrNew {
                                dst,
                                ty: TY_BYTES,
                                len: len_reg,
                                repr: self.ctx.types.repr_of(TY_U8),
                            },
                            sp.lo,
                        );
                        return Ok(TY_BYTES);
                    }
                    (sym::BYTES, sym::CONCAT) => {
                        // bytes.concat(a, b) — the fresh owned join:
                        // concatenation materializes, both operands' window
                        // bytes copy out (views flatten to owned)
                        if args.len() != 2 {
                            self.ctx.err(sp, "bytes.concat(a, b) takes two `bytes`");
                            return Err(());
                        }
                        let at = self.compile_expr(args[0], Some(TY_BYTES))?;
                        if !matches!(self.ctx.types.kind(at), TyKind::Bytes) {
                            self.ctx.err(
                                args[0].span(self.ctx.ast),
                                format!(
                                    "bytes.concat expects `bytes` — found `{}`",
                                    self.ctx.type_name(at)
                                ),
                            );
                            return Err(());
                        }
                        let a = self.last_reg;
                        let bt = self.compile_expr(args[1], Some(TY_BYTES))?;
                        if !matches!(self.ctx.types.kind(bt), TyKind::Bytes) {
                            self.ctx.err(
                                args[1].span(self.ctx.ast),
                                format!(
                                    "bytes.concat expects `bytes` — found `{}`",
                                    self.ctx.type_name(bt)
                                ),
                            );
                            return Err(());
                        }
                        let b = self.last_reg;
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
                                sp.lo,
                            );
                        }
                        return Ok(TY_BYTES);
                    }
                    (sym::STR, sym::JOIN) => {
                        // str::join(parts: [str]) -> str — the
                        // type-method join: every element of an
                        // `Array<str>` in one pass (the native sizes
                        // once and allocates once). AMBIENT with the
                        // primitive itself — no `use` needed.
                        if args.len() != 1 {
                            self.ctx.err(sp, "str::join(parts) takes one `Array<str>`");
                            return Err(());
                        }
                        let hint = Some(self.ctx.mk_array(TY_STR));
                        let at = self.compile_expr(args[0], hint)?;
                        match self.ctx.types.kind(at) {
                            TyKind::Array { elem } if *elem == TY_STR => {}
                            _ => {
                                self.ctx.err(
                                    sp,
                                    format!(
                                        "str::join expects `Array<str>` — found `{}`",
                                        self.ctx.type_name(at)
                                    ),
                                );
                                return Err(());
                            }
                        }
                        let src = self.last_reg;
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
                                sp.lo,
                            );
                        }
                        return Ok(TY_STR);
                    }
                    (sym::STR, sym::FROM_CODE) => {
                        // str.from_code(n) -> str — the 1-codepoint str for the
                        // codepoint `n` (`char` is gone)
                        if args.len() != 1 {
                            self.ctx
                                .err(sp, "str.from_code(n) takes one `u32` codepoint");
                            return Err(());
                        }
                        let t = self.compile_expr(args[0], Some(TY_U32))?;
                        if t != TY_U32 {
                            self.ctx.err(
                                args[0].span(self.ctx.ast),
                                format!(
                                    "str.from_code takes a `u32`, found `{}`",
                                    self.ctx.type_name(t)
                                ),
                            );
                        }
                        let cp = self.last_reg;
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
                                sp.lo,
                            );
                        }
                        return Ok(TY_STR);
                    }
                    _ => {}
                }
                // the erasure primitive's member static:
                // `opaque.downcast<T>(o)` — construction is the call form
                // `opaque(v)`. The lowercase spelling IS the interner's
                // own (`sym::OPAQUE`).
                if base == sym::OPAQUE {
                    match member {
                        sym::DOWNCAST => {
                            if args.len() != 1 || member_generics.len() != 1 {
                                self.ctx.err(
                            sp,
                            "opaque.downcast<T>(o) takes one explicit type argument and one value",
                        );
                                return Err(());
                            }
                            let want = self.resolve_type_now(member_generics[0]);
                            // The erasure box recovers concrete types; the ONE trait-
                            // object exception is the engine-woven Future (the
                            // async lane's crossings — phase 2b): the box stores
                            // the construction site's `Future<T>` object spelling,
                            // so `downcast<Future<nil>>` matches the sleep mint's
                            // seal by the same id. Every other trait object keeps
                            // the refusal (the amendment lands with the
                            // any-removal phase).
                            let downcastable = match self.ctx.types.kind(want) {
                                TyKind::IfaceObj { iface_id } => {
                                    let tid = *iface_id;
                                    self.ctx
                                        .iface_inst
                                        .iter()
                                        .find(|(_, &id)| id == tid)
                                        .map(|((n, _), _)| *n == sym::FUTURE)
                                        .unwrap_or(false)
                                }
                                _ => true,
                            };
                            if !downcastable {
                                self.ctx.err(sp, "downcast needs a CONCRETE type — interface objects have no recovery path");
                                return Err(());
                            }
                            let t = self.compile_expr(args[0], Some(TY_OPAQUE))?;
                            if t != TY_OPAQUE {
                                self.ctx.err(sp, "downcast takes an `opaque` box");
                                return Err(());
                            }
                            let orecv = self.last_reg;
                            return self.emit_opaque_downcast(want, orecv, sp);
                        }
                        _ => {
                            self.ctx.err(sp, format!(
                        "`opaque` has no member `{}` — the primitive's member is `downcast<T>`; construct with `opaque(v)`",
                        self.ctx.name(member)
                    ));
                            return Err(());
                        }
                    }
                }
                // the arm's miss: the kind the arm holds — the builtin
                // container — at the member segment
                self.ctx.err(
                    member_span,
                    format!(
                        "no member `{}` on the builtin type `{}`",
                        self.ctx.name(member),
                        self.ctx.name(base)
                    ),
                );
                Err(())
            }
            // class method call: `Circle.new(..)` — resolve the
            // class BY NAME first, then its member: searching for the first
            // class with a same-named method would shadow every later class
            // (two `new`s in one module made the second uncallable)
            // (stage 1 resolved the decl; the clone rides the arm)
            ResolvedHead::Data(dname, d) => {
                if let Some((_, fmnode)) = d.methods.iter().find(|(m, _)| *m == member).cloned() {
                    // the member-visibility law: a static takes the `pub`
                    // dial like any member — the `[constructor]` sugar
                    // (`Type(..)`) lowers through this very arm, so the
                    // construction seal rides the member's `pub` too
                    let mvis = fmnode.get(self.ctx.ast).vis();
                    if let Some(msg) =
                        self.ctx
                            .member_vis_err(dname, fmnode.span(self.ctx.ast), member, mvis)
                    {
                        self.ctx.err(sp, msg);
                        return Err(());
                    }
                    // The mint: (decl name, decl, method node, class args).
                    //
                    // The class is looked up BY NAME: `HashMap<K, i64>` IS
                    // the generic class (one name, one decl — the row form
                    // is repealed), so the explicit-arguments arm instanti-
                    // ates it directly and the inference arm follows the
                    // expected type's own instantiation.
                    let mint: (IdentId, DataDecl, Handle<MethodDeclNode>, Vec<TypeId>) =
                        if !base_generics.is_empty() {
                            let args: Vec<TypeId> = base_generics
                                .iter()
                                .map(|g| self.resolve_type_now(*g))
                                .collect();
                            (dname, d.clone(), fmnode, args)
                        } else if !d.generics.is_empty() {
                            // infer from the expected type first: a method whose
                            // return elem DIFFERS from the class's (`enumerate ->
                            // Flow<(i32, E)>` on a `Flow<i32>` receiver)
                            // constructs at the RETURN's arguments — the
                            // enclosing method's class args would mint the wrong
                            // instantiation. `Self`-shaped returns carry the
                            // same args, so the ordinary `Flow.new` shape mints
                            // identically; the `Self`-ish arm stays as the
                            // fallback (`new` with no expected in sight).
                            match expected.and_then(|e| self.ctx.inst_data.get(&e).cloned()) {
                                Some((ed, eargs)) if ed == dname => {
                                    (dname, d.clone(), fmnode, eargs)
                                }
                                _ if self.current_class == Some(dname) => {
                                    let args: Vec<TypeId> = d
                                        .generics
                                        .iter()
                                        .map(|g| {
                                            self.subst
                                                .iter()
                                                .find(|(n, _)| n == g)
                                                .map(|(_, t)| *t)
                                                .unwrap_or(TY_I32)
                                        })
                                        .collect();
                                    (dname, d.clone(), fmnode, args)
                                }
                                _ => {
                                    self.ctx.err(sp, format!(
                                "cannot infer the type arguments for `{b}` — annotate the binding (`let c: {b}<T> = {b}::{m}(..)`)",
                                b = self.ctx.name(base), m = self.ctx.name(member)
                            ));
                                    return Err(());
                                }
                            }
                        } else {
                            (dname, d.clone(), fmnode, vec![])
                        };
                    let (dname, d, mnode, class_args) = mint;
                    if !d.generics.is_empty() && class_args.len() != d.generics.len() {
                        self.ctx.err(
                            sp,
                            format!(
                                "`{}`<..> takes {} type argument(s), {} given",
                                self.ctx.name(dname),
                                d.generics.len(),
                                class_args.len()
                            ),
                        );
                        return Err(());
                    }
                    let self_ty = if d.generics.is_empty() {
                        d.ty
                    } else {
                        self.ctx.mk_data_inst(dname, class_args.clone(), sp)
                    };
                    return self.compile_direct_method(
                        dname,
                        class_args,
                        self_ty,
                        mnode,
                        &member_generics,
                        args,
                        sp,
                    );
                }
                // no inherent member: a trait impl's NO-SELF static —
                // `ArrFlow::from_flow(it)` (the FromFlow surface). The class
                // instantiation rides the same explicit-or-expected mint.
                if !d.methods.iter().any(|(m, _)| *m == member) {
                    let _concrete = if !d.generics.is_empty() {
                        let cargs = if !base_generics.is_empty() {
                            base_generics
                                .iter()
                                .map(|g| self.resolve_type_now(*g))
                                .collect()
                        } else {
                            match expected.and_then(|e| self.ctx.inst_data.get(&e).cloned()) {
                                Some((ed, eargs)) if ed == dname => eargs,
                                _ => {
                                    self.ctx.err(sp, format!(
                                    "cannot infer the type arguments for `{b}` — annotate the binding (`let c: {b}<T> = {b}::{m}(..)`)",
                                    b = self.ctx.name(base), m = self.ctx.name(member)
                                ));
                                    return Err(());
                                }
                            }
                        };
                        self.ctx.mk_data_inst(dname, cargs, sp)
                    } else {
                        d.ty
                    };
                }
                // neither the inherent surface nor the trait-impl mint
                // answered: the arm's miss — the kind the decl holds, at
                // the member segment
                let kind = match d.kind {
                    crate::check::DataKind::Struct => "struct",
                    crate::check::DataKind::Class => "class",
                };
                self.ctx.err(
                    member_span,
                    format!(
                        "no member `{}` on {} `{}`",
                        self.ctx.name(member),
                        kind,
                        self.ctx.name(base)
                    ),
                );
                Err(())
            }
            // used classes (the linkable-classes phase): the surface's
            // inherent rows answer static (class-method) calls — a plain
            // class binds the exporter's fn, a generic class resolves its
            // arguments here (explicit ones, else the expected type's own
            // instantiation) and mints the mirror instantiation the
            // owner's unit compiles. (Generic classes ride `extern_types`
            // too — the template row — so the generic arm answers first.)
            ResolvedHead::ExternGeneric(g) => {
                if let Some(ih) = self
                    .ctx
                    .extern_inherents
                    .iter()
                    .position(|x| x.target == g.template)
                {
                    if let Some(midx) = self.ctx.extern_inherents[ih]
                        .methods
                        .iter()
                        .position(|m| m.name == member)
                    {
                        let mut precompiled: Option<(Vec<u16>, Vec<TypeId>)> = None;
                        let class_args: Vec<TypeId> = if !base_generics.is_empty() {
                            base_generics
                                .iter()
                                .map(|gn| self.resolve_type_now(*gn))
                                .collect()
                        } else if let Some((ed, eargs)) =
                            expected.and_then(|e| self.ctx.inst_data.get(&e).cloned())
                        {
                            if ed == base {
                                eargs
                            } else {
                                self.ctx.err(sp, format!(
                                    "cannot infer the type arguments for `{b}` — annotate the binding (`let c: {b}<T> = {b}::{m}(..)`)",
                                    b = self.ctx.name(base), m = self.ctx.name(member)
                                ));
                                return Err(());
                            }
                        } else {
                            // infer the class's arguments from the call's
                            // own arguments (`Weak::new(5)` binds
                            // `T := i32`): compile once here, then reuse
                            // the registers in the call's tail
                            let names = g.params.clone();
                            let row_params =
                                self.ctx.extern_inherents[ih].methods[midx].params.clone();
                            if args.len() != row_params.len() {
                                self.ctx.err(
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
                                aregs.push(self.last_reg);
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
                                let key = format!("#{}", self.ctx.name(*p));
                                match env.get(&key).copied() {
                                    Some(t) => cargs.push(t),
                                    None => {
                                        self.ctx.err(sp, format!(
                                            "cannot infer the type arguments for `{b}` — annotate the binding (`let c: {b}<T> = {b}::{m}(..)`)",
                                            b = self.ctx.name(base), m = self.ctx.name(member)
                                        ));
                                        return Err(());
                                    }
                                }
                            }
                            precompiled = Some((aregs, tys));
                            cargs
                        };
                        let self_ty = self.ctx.mk_data_inst(base, class_args.clone(), sp);
                        if let Some((aregs, tys)) = precompiled {
                            return self.finish_extern_class_method_call(
                                ih,
                                midx,
                                Some(base),
                                class_args,
                                Some(self_ty),
                                &member_generics,
                                aregs,
                                tys,
                                sp,
                            );
                        }
                        return self.compile_extern_class_method_call(
                            ih,
                            midx,
                            Some(base),
                            class_args,
                            Some(self_ty),
                            &member_generics,
                            args,
                            sp,
                        );
                    }
                }
                // the arm's miss: a used generic class is a class
                self.ctx.err(
                    member_span,
                    format!(
                        "no member `{}` on class `{}`",
                        self.ctx.name(member),
                        self.ctx.name(base)
                    ),
                );
                Err(())
            }
            ResolvedHead::ExternData(t) => {
                if let Some(ih) = self.ctx.extern_inherents.iter().position(|x| x.target == t) {
                    if let Some(midx) = self.ctx.extern_inherents[ih]
                        .methods
                        .iter()
                        .position(|m| m.name == member)
                    {
                        return self.compile_extern_class_method_call(
                            ih,
                            midx,
                            Some(base),
                            vec![],
                            Some(t),
                            &member_generics,
                            args,
                            sp,
                        );
                    }
                }
                // the arm's miss: the kind the surface row carries — a used
                // class spells class, a used struct struct, a used enum enum
                let kind = if matches!(self.ctx.types.kind(t), TyKind::Enum { .. }) {
                    "enum"
                } else if self.ctx.extern_classes.contains(&t) {
                    "class"
                } else {
                    "struct"
                };
                self.ctx.err(
                    member_span,
                    format!(
                        "no member `{}` on {} `{}`",
                        self.ctx.name(member),
                        kind,
                        self.ctx.name(base)
                    ),
                );
                Err(())
            }
            ResolvedHead::Enum(e) => {
                // enum helpers: Color.to_int(c)
                if self.ctx.name(member) == "to_int" {
                    let _ = &e;
                    self.ctx
                        .err(sp, "enum to_int/from_int are not supported in this build");
                    return Err(());
                }
                // the arm's miss: the kind the decl holds, at the member
                // segment — an enum is variants only, never a member home
                self.ctx.err(
                    member_span,
                    format!(
                        "no member `{}` on enum `{}`",
                        self.ctx.name(member),
                        self.ctx.name(base)
                    ),
                );
                Err(())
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
                    .ctx
                    .not_in_core_scope(base)
                    .or_else(|| self.ctx.use_elsewhere_hint(base))
                    .or_else(|| self.ctx.elsewhere_hint(base))
                    .unwrap_or_else(|| format!("unknown type `{}`", self.ctx.name(base)));
                self.ctx.err(head_span, msg);
                Err(())
            }
        }
    }

    /// The static head's resolution — stage 1 (`Type::member`'s
    /// `Type`). The head sources try in today's arm order — core
    /// natives, own data, extern generics (a generic class rides
    /// `extern_types` too: the template row answers first), plain
    /// extern types, enums — first hit wins; order preservation is
    /// behavior preservation.
    pub(crate) fn resolve_static_head(&self, base: IdentId) -> ResolvedHead {
        // the boot keyed-table head — the language's vocabulary, like
        // `str`/`bytes` (never shadowable).
        if base == sym::MAP {
            return ResolvedHead::Native;
        }
        // the boot primitives' heads: the ambient constructor and
        // member spellings (`bytes`/`str`/`opaque`). A used class that
        // shadows the name resolves through the extern lanes below.
        if (base == sym::BYTES || base == sym::STR || base == sym::OPAQUE)
            && self.ctx.extern_type(base).is_none()
            && !self.ctx.extern_generics.contains_key(&base)
        {
            return ResolvedHead::Native;
        }
        if let Some((n, d)) = self.ctx.datas.iter().find(|(n, _)| *n == base) {
            return ResolvedHead::Data(*n, d.clone());
        }
        if let Some(g) = self.ctx.extern_generics.get(&base).cloned() {
            return ResolvedHead::ExternGeneric(g);
        }
        if let Some(t) = self.ctx.extern_type(base) {
            return ResolvedHead::ExternData(t);
        }
        if let Some(e) = self.ctx.find_enum(base).cloned() {
            return ResolvedHead::Enum(e);
        }
        ResolvedHead::Nothing
    }
}
