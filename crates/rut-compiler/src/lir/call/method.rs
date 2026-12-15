//! Method dispatch on a value receiver: resolution through inherent and registered trait impls, plus the missing-method diagnostic and receiver naming.

use crate::check::{MemberSrc, TcResult};

/// `find_extern_inherent`'s hit row: `(export row, method index,
/// struct substitution args, decl name when the struct is generic)`.
type ExternInherentHit = (usize, usize, Vec<(rut_ir::Name, TypeId)>, Option<IdentId>);

use crate::lir::slice::SliceSource;
use crate::lir::*;
use rut_ir::sym;

impl<'a, 'b> FnCompiler<'a, 'b> {
    #[allow(clippy::too_many_arguments)] // call site + source spelling — plumbing, not an API to nest
    pub(crate) fn compile_method(
        &mut self,
        recv: ExprRef,
        name: IdentId,
        name_sp: rut_ast::Name,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: rut_ast::lexer::span::Span,
    ) -> TcResult<TypeId> {
        let name_text = self.ctx.spelling(name_sp).to_string();
        // `Method` is VALUE access now: `::` builds name-resolution paths
        // (`bytes::from(..)`, `Color::to_int(c)`, `Circle::new(..)`, namespace
        // heads), and those arrive as `Call { callee: Path[..] }` — the
        // callee-path lane routes them (compile_path_call). A postfix `.`'
        // receiver here is always a value expression: a local (`p.m(..)`),
        // a field chain, a `::`-path VALUE (`Dial::Low.flipped()` — the
        // enum-member value dispatches its own method). The old
        // static-receiver spellings (`Box.from(..)`) stop resolving: the
        // bare type name is not a value, and the miss diagnoses below.
        // receiver bypass: a mutating method operates
        // on the ORIGINAL binding — a single-name receiver uses its register
        // raw instead of a boundary clone; a PROMOTED binding reads
        // through the capture law's accessor instead (its register
        // holds the shared cell, the value loads from it — method
        // mutation through the read hits the same shared cell). The
        // receiver's binding is never checked: mutability is the
        // default, and the const law gates only direct reassignment.
        let recv_raw = match recv {
            ExprRef::Path(ph)
                if ph.get(self.ctx.ast).segs.len() == 1
                    && ph.get(self.ctx.ast).segs[0].generics.is_empty() =>
            {
                let l = self
                    .lookup(ph.get(self.ctx.ast).segs[0].name.ident)
                    .cloned();
                l.map(|l| {
                    let reg = if l.cell.is_some() {
                        self.read_local(&l, sp.lo)
                    } else {
                        l.reg
                    };
                    (l.ty, reg)
                })
            }
            _ => None,
        };
        // an exact nullable trait impl binds the NULLABLE ITSELF, before
        // the auto-deref (the rut-json batch phase 1, sanctioned checker
        // gap 1's dispatch side): `impl I for ?T` means a `?T` receiver
        // calls that impl — nil IS a value it inspects — so the deref
        // fallback below must never steal the call. No local match → the
        // ordinary `p.m(..)` deref law continues unchanged.
        let recv_opt_raw = match recv_raw {
            Some((ty, reg)) => match self.ctx.types.kind(ty) {
                TyKind::Opt { .. } => Some((ty, reg)),
                _ => None,
            },
            None => None,
        };
        if let Some((_ty, _reg)) = recv_opt_raw {}
        let (rt, rreg) = match recv_raw {
            Some((ty, reg)) => {
                // the law: the receiver never peels — `p.m(..)` on a
                // nullable demands the assert (`p!.m(..)`)
                self.demand_assert(ty, sp)?;
                (ty, reg)
            }
            None => {
                let rt = self.compile_expr(recv, None)?;
                let rreg = self.last_reg;
                self.demand_assert(rt, sp)?;
                (rt, rreg)
            }
        };
        // receiver silence (the quiet-audit law): a method call on the
        // poison row resolves NOTHING and diagnoses NOTHING — the
        // failure that minted the row already diagnosed, so every
        // downstream lane here (union capability, primitive impls, the
        // prim contracts, the no-method residue) must never speak
        if self.ctx.ty_is_err(rt) {
            return Err(());
        }
        // capability resolution through a union bound (native-fastpath
        // phase 1): a method call on a value whose
        // declared type is a union-bounded `K` requires EVERY member of
        // the bound to provide the method — the union admits all of its
        // members at once, so each instantiation must typecheck. Dispatch
        // below stays per-instantiation (the concrete member's impl).
        self.check_union_capability(recv, name_sp, sp);
        // the generic-args gate for the CLOSED contracts: the builtin
        // intrinsics and the str/bytes/trace/weak members declare no
        // binders — a spelled list is surplus (the arity gate) and
        // still resolves as types (the unknown-name family at each
        // arg's span). The user-type lanes validate below against
        // their own decl.
        if !generics.is_empty()
            && matches!(
                self.ctx.types.kind(rt),
                TyKind::Prim(_) | TyKind::Str | TyKind::Bytes
            )
        {
            self.check_method_generics(&name_text, 0, &generics)?;
        }
        // core's builtin-impl numeric methods:
        // `x.wrapping_add(y)` on an integer receiver — ambient on the
        // primitive (no `use`), lowered inline off the receiver's width.
        // The receiver compiled once above; its register is reused, so a
        // side-effecting receiver still evaluates exactly once.
        if let Some(i) = self.ctx.builtin_impl(name, rt) {
            let [rhs, ..] = &args[..] else {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}.{}` takes one argument — `x.{}(y)`",
                        self.ctx.type_name(rt),
                        name_text,
                        name_text
                    ),
                );
                return Err(());
            };
            return self.compile_intrinsic_method(i, rt, rreg, *rhs, sp);
        }
        // primitives have no method syntax beyond their declared
        // member contracts: the `str`/`bytes` conversions are the
        // GATED free fns (`encode_utf8`/`decode_utf8`/
        // `decode_utf8_lossy` — the ambient-vocabulary law), the
        // numeric widths' methods ride the primitive-impl table above.
        match self.ctx.types.kind(rt) {
            TyKind::Map { key, val } => {
                // the keyed table's seven members lower to the one
                // `Table*` family: `put` boxes `V → ?V` (a unit map
                // stores the key alone), `get` answers the stored box,
                // and `has`/`remove`/`len` are raw answers.
                let (key, val) = (*key, *val);
                let compile_key = |this: &mut Self, a: ExprRef| -> TcResult<u16> {
                    let t = this.compile_expr(a, Some(key))?;
                    if !this.ctx.spells_same(t, key)
                        && !this.ctx.ty_is_err(t)
                        && !this.ctx.ty_is_err(key)
                    {
                        this.ctx.err(
                            a.span(this.ctx.ast),
                            format!(
                                "map key is `{}`, found `{}`",
                                this.ctx.type_name(key),
                                this.ctx.type_name(t)
                            ),
                        );
                    }
                    Ok(this.last_reg)
                };
                match name {
                    sym::PUT => {
                        if args.len() != 2 {
                            self.ctx.err(sp, "map.put(k, v) takes two arguments");
                            return Err(());
                        }
                        let kreg = compile_key(self, args[0])?;
                        let mut argv = vec![kreg];
                        if val == TY_NIL {
                            // the unit map: the value is still checked
                            // as `nil`, but the table stores no column
                            let vt = self.compile_expr(args[1], Some(TY_NIL))?;
                            if vt != TY_NIL && !self.ctx.ty_is_err(vt) {
                                self.ctx.err(
                                    args[1].span(self.ctx.ast),
                                    format!(
                                        "map value is `nil`, found `{}`",
                                        self.ctx.type_name(vt)
                                    ),
                                );
                            }
                        } else {
                            let vt = self.compile_expr(args[1], Some(val))?;
                            if !self.ctx.spells_same(vt, val)
                                && !self.ctx.ty_is_err(vt)
                                && !self.ctx.ty_is_err(val)
                            {
                                self.ctx.err(
                                    args[1].span(self.ctx.ast),
                                    format!(
                                        "map value is `{}`, found `{}`",
                                        self.ctx.type_name(val),
                                        self.ctx.type_name(vt)
                                    ),
                                );
                            }
                            let vreg = self.last_reg;
                            let opt = self.ctx.mk_opt(val);
                            let box_reg = self.new_reg(opt);
                            self.emit(
                                Op::MakeOpt {
                                    dst: box_reg,
                                    src: vreg,
                                    ty: opt,
                                },
                                sp.lo,
                            );
                            argv.push(box_reg);
                        }
                        let dst = self.new_reg(TY_BOOL);
                        {
                            let (argv_off, argc) = self.pool_args(&argv);
                            self.emit(
                                Op::CallNat {
                                    nat: Nat::TablePut,
                                    recv: rreg,
                                    argv_off,
                                    argc,
                                    dst,
                                },
                                sp.lo,
                            );
                        }
                        return Ok(TY_BOOL);
                    }
                    sym::GET => {
                        if args.len() != 1 {
                            self.ctx.err(sp, "map.get(k) takes one argument");
                            return Err(());
                        }
                        let kreg = compile_key(self, args[0])?;
                        let answer = self.ctx.mk_opt(val);
                        let dst = self.new_reg(answer);
                        {
                            let (argv_off, argc) = self.pool_args(&[kreg]);
                            self.emit(
                                Op::CallNat {
                                    nat: Nat::TableGet,
                                    recv: rreg,
                                    argv_off,
                                    argc,
                                    dst,
                                },
                                sp.lo,
                            );
                        }
                        return Ok(answer);
                    }
                    sym::HAS | sym::REMOVE => {
                        if args.len() != 1 {
                            self.ctx
                                .err(sp, format!("map.{} takes one argument", name_text));
                            return Err(());
                        }
                        let kreg = compile_key(self, args[0])?;
                        let nat = if name == sym::HAS {
                            Nat::TableHas
                        } else {
                            Nat::TableRemove
                        };
                        let dst = self.new_reg(TY_BOOL);
                        {
                            let (argv_off, argc) = self.pool_args(&[kreg]);
                            self.emit(
                                Op::CallNat {
                                    nat,
                                    recv: rreg,
                                    argv_off,
                                    argc,
                                    dst,
                                },
                                sp.lo,
                            );
                        }
                        return Ok(TY_BOOL);
                    }
                    sym::LEN => {
                        if !args.is_empty() {
                            self.ctx.err(sp, "map.len() takes no arguments");
                            return Err(());
                        }
                        let dst = self.new_reg(TY_I32);
                        {
                            let (argv_off, argc) = self.pool_args(&[]);
                            self.emit(
                                Op::CallNat {
                                    nat: Nat::TableLen,
                                    recv: rreg,
                                    argv_off,
                                    argc,
                                    dst,
                                },
                                sp.lo,
                            );
                        }
                        return Ok(TY_I32);
                    }
                    _ => {
                        self.ctx.err(
                            sp,
                            format!(
                                "`map<K, V>` has no method `{}` — its members are `put`/`get`/`has`/`remove`/`len` (and the `map<K, V>::new`/`with_capacity` statics)",
                                name_text
                            ),
                        );
                        return Err(());
                    }
                }
            }
            TyKind::Str => {
                if name == sym::SLICE && args.len() == 2 {
                    // s.slice(from, to) — an O(1) view
                    let ft = self.compile_expr(args[0], Some(TY_I32))?;
                    if ft != TY_I32 {
                        self.ctx.err(sp, "slice(from, to) takes `i32` bounds");
                        return Err(());
                    }
                    let fr = self.last_reg;
                    let tt = self.compile_expr(args[1], Some(TY_I32))?;
                    if tt != TY_I32 {
                        self.ctx.err(sp, "slice(from, to) takes `i32` bounds");
                        return Err(());
                    }
                    let tr = self.last_reg;
                    let dst = self.new_reg(TY_STR);
                    {
                        let (argv_off, argc) = self.pool_args(&[fr, tr]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::StrSlice,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst,
                            },
                            sp.lo,
                        );
                    }
                    return Ok(TY_STR);
                }
                if name == sym::LEN && args.is_empty() {
                    if let Some(info) = self.slice_info(rt) {
                        self.emit_slice_len(rreg, &info, sp.lo)?;
                        return Ok(TY_I32);
                    }
                }
                if name == sym::CODE_AT && args.len() == 1 {
                    // s.code_at(i) -> u32 (json-perf phase 2) — the
                    // codepoint at codepoint index i; out-of-bounds traps
                    // (the index is a bug, not data — the `slice` law)
                    let it = self.compile_expr(args[0], Some(TY_I32))?;
                    if it != TY_I32 {
                        self.ctx.err(sp, "code_at(i) takes an `i32` index");
                        return Err(());
                    }
                    let ir = self.last_reg;
                    // ONE op — the u32 codepoint (the char exorcism's
                    // re-spell; see s.code())
                    let dst = self.new_reg(TY_U32);
                    self.emit(
                        Op::StrCodeAt {
                            dst,
                            s: rreg,
                            idx: ir,
                        },
                        sp.lo,
                    );
                    self.last_reg = dst;
                    return Ok(TY_U32);
                }
                if name == sym::STARTS_WITH && args.len() == 1 {
                    // s.starts_with(head) -> bool — the prefix test at the
                    // string's start, compared host-side (no per-char str
                    // cells). The old `from` offset rode the same call
                    // until the ambient-vocabulary flip; offset cases
                    // spell `s.slice(pos, s.len()).starts_with(head)`.
                    let ht = self.compile_expr(args[0], Some(TY_STR))?;
                    if ht != TY_STR {
                        self.ctx.err(sp, "starts_with(head) takes a `str` head");
                        return Err(());
                    }
                    let hr = self.last_reg;
                    let dst = self.new_reg(TY_BOOL);
                    {
                        let (argv_off, argc) = self.pool_args(&[hr]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::StrStartsWith,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst,
                            },
                            sp.lo,
                        );
                    }
                    return Ok(TY_BOOL);
                }
                // a registered trait impl on the ref target dispatches
                // statically on the bare receiver — the
                // concrete and slot ABIs coincide for ref targets (P1.1),
                // so the raw register crosses as-is (`k.hash()` /
                // `k.hash_eq(..)` in a monomorphized map body, P4)
                let who = recv_name(self.ctx, recv);
                self.ctx.err(sp, format!(
                    "`str` has no method `{}` — its members are `len`/`code_at`/`slice`/`starts_with` (the type-methods `str::join`/`str::from_code`; the codec `encode_utf8`/`decode_utf8` are gated free fns; receiver `{who}`)",
                    name_text
                ));
                return Err(());
            }
            TyKind::Bytes => {
                if name == sym::LEN && args.is_empty() {
                    if let Some(info) = self.slice_info(rt) {
                        self.emit_slice_len(rreg, &info, sp.lo)?;
                        return Ok(TY_I32);
                    }
                }
                if name == sym::SLICE && args.len() == 2 {
                    // b.slice(from, to) -> bytes — an O(1) window: mints
                    // an `ArrView` over the octets and answers it as a
                    // plain `bytes` (str.slice's law: the view IS the
                    // value, NOT boxed). Bounds are OCTET bounds,
                    // validated by the native against the live octet
                    // count — the exact emission of the Array-source
                    // window (`ArrLen` for live, then `ArrSlice`).
                    let ft = self.compile_expr(args[0], Some(TY_I32))?;
                    if ft != TY_I32 {
                        self.ctx.err(sp, "slice(from, to) takes `i32` bounds");
                        return Err(());
                    }
                    let fr = self.last_reg;
                    let tt = self.compile_expr(args[1], Some(TY_I32))?;
                    if tt != TY_I32 {
                        self.ctx.err(sp, "slice(from, to) takes `i32` bounds");
                        return Err(());
                    }
                    let tr = self.last_reg;
                    let live = self.new_reg(TY_I32);
                    {
                        let (argv_off, argc) = self.pool_args(&[]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::ArrLen,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst: live,
                            },
                            sp.lo,
                        );
                    }
                    let dst = self.new_reg(TY_BYTES);
                    {
                        let (argv_off, argc) = self.pool_args(&[fr, tr, live]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::ArrSlice,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst,
                            },
                            sp.lo,
                        );
                    }
                    self.last_reg = dst;
                    return Ok(TY_BYTES);
                }
                // a registered trait impl on the ref target dispatches
                // statically on the bare receiver (same law as `str`
                // above — one ABI variant, the raw register crosses)
                let who = recv_name(self.ctx, recv);
                self.ctx.err(sp, format!(
                    "`bytes` has no method `{}` — its members are `len`/`slice` (`decode_utf8`/`decode_utf8_lossy` are the gated free fns; `bytes::concat` is the one materializer; receiver `{who}`)",
                    name_text
                ));
                return Err(());
            }
            // the float math surface (the primitive law): `x.sqrt()` on
            // an `f64`/`f32` receiver — ambient like the integers'
            // numeric methods, lowered to the per-width `Nat` off the
            // ONE table (`rut_ir::primitives::float_member`), the width
            // riding the receiver. The receiver is compiled once above;
            // its register is reused, so a side-effecting receiver
            // still evaluates exactly once.
            TyKind::Prim(p) if matches!(p, PrimTy::F32 | PrimTy::F64) => {
                let prim_id = if matches!(p, PrimTy::F32) {
                    sym::F32
                } else {
                    sym::F64
                };
                let Some(nat) = rut_ir::primitives::float_member(prim_id, name) else {
                    let who = recv_name(self.ctx, recv);
                    self.ctx.err(sp, format!(
                        "`{}` has no method `{}` — its members are the float math surface: sqrt/floor/ceil/round/trunc/exp/ln/log2/log10/sin/cos/tan/asin/acos/atan/sinh/cosh/tanh/abs/signum/pow/atan2/hypot/copysign/fma/min/max (compiler-lowered; receiver `{who}`)",
                        self.ctx.type_name(rt),
                        name_text
                    ));
                    return Err(());
                };
                // the signature: the receiver's width is every
                // argument's width (the arity data rides the table's
                // lane — `float_member_args`)
                let want = rut_ir::primitives::float_member_args(nat) as usize;
                if args.len() != want {
                    let call = member_call_shape(self.ctx, &name_text, want);
                    let count = match want {
                        0 => "no arguments",
                        1 => "one argument",
                        _ => "two arguments",
                    };
                    self.ctx.err(sp, format!("`{call}` takes {count}"));
                    return Err(());
                }
                let mut argv = Vec::with_capacity(want);
                for a in &args {
                    let t = self.compile_expr(*a, Some(rt))?;
                    if !self.ctx.spells_same(t, rt)
                        && !self.ctx.ty_is_err(t)
                        && !self.ctx.ty_is_err(rt)
                    {
                        let call = member_call_shape(self.ctx, &name_text, want);
                        let s = if want == 1 { "" } else { "s" };
                        let count = if want == 1 { "one " } else { "two " };
                        self.ctx.err(
                            a.span(self.ctx.ast),
                            format!(
                                "`{call}` takes {count}`{}` argument{s} — the receiver's width",
                                self.ctx.type_name(rt)
                            ),
                        );
                    }
                    argv.push(self.last_reg);
                }
                let dst = self.new_reg(rt);
                {
                    let (argv_off, argc) = self.pool_args(&argv);
                    self.emit(
                        Op::CallNat {
                            nat,
                            recv: rreg,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp.lo,
                    );
                }
                return Ok(rt);
            }
            _ => {}
        }
        // a generic METHOD call (`store.get<T>(a)`) resolves on a user
        // struct below (the inherent-method path takes the site's type
        // arguments); every other receiver shape has no generic member
        // surface in this build
        if !generics.is_empty() && !matches!(self.ctx.types.kind(rt), TyKind::Struct { .. }) {
            self.ctx.err(sp, "generic method calls are not supported on this receiver — only struct methods take type arguments (the `store.get<T>` family)");
            return Err(());
        }
        // `s.len()` — the Slice surface member shared by every sequence;
        // lowered fused (`[T]`, `str`, `bytes`)
        if name == sym::LEN && args.is_empty() {
            if let Some(info) = self.slice_info(rt) {
                // the fused member declares no binders — the arity gate
                self.check_method_generics(&name_text, 0, &generics)?;
                self.emit_slice_len(rreg, &info, sp.lo)?;
                return Ok(TY_I32);
            }
        }
        // `a.slice(from, to)` — an O(1) array window: mints
        // an `ArrView` cell over the backing array and boxes it as
        // `?[T]`. Reads AND writes through the pointer go
        // to the parent (the `*T` aliasing law); the window is
        // fixed-length. str has its own slice (handled above).
        if name == sym::SLICE && args.len() == 2 {
            if let Some(info) = self.slice_info(rt) {
                // the fused member declares no binders — the arity gate
                self.check_method_generics(&name_text, 0, &generics)?;
                match &info.source {
                    SliceSource::Array => {
                        let ft = self.compile_expr(args[0], Some(TY_I32))?;
                        if ft != TY_I32 {
                            self.ctx.err(sp, "slice(from, to) takes `i32` bounds");
                            return Err(());
                        }
                        let fr = self.last_reg;
                        let tt = self.compile_expr(args[1], Some(TY_I32))?;
                        if tt != TY_I32 {
                            self.ctx.err(sp, "slice(from, to) takes `i32` bounds");
                            return Err(());
                        }
                        let tr = self.last_reg;
                        let live = self.new_reg(TY_I32);
                        {
                            let (argv_off, argc) = self.pool_args(&[]);
                            self.emit(
                                Op::CallNat {
                                    nat: Nat::ArrLen,
                                    recv: rreg,
                                    argv_off,
                                    argc,
                                    dst: live,
                                },
                                sp.lo,
                            );
                        }
                        let view = self.new_reg(rt);
                        {
                            let (argv_off, argc) = self.pool_args(&[fr, tr, live]);
                            self.emit(
                                Op::CallNat {
                                    nat: Nat::ArrSlice,
                                    recv: rreg,
                                    argv_off,
                                    argc,
                                    dst: view,
                                },
                                sp.lo,
                            );
                        }
                        let ptr_ty = self.ctx.mk_opt(rt);
                        let dst = self.new_reg(ptr_ty);
                        self.emit(
                            Op::MakeOpt {
                                dst,
                                src: view,
                                ty: ptr_ty,
                            },
                            sp.lo,
                        );
                        return Ok(ptr_ty);
                    }
                    _ => {
                        self.ctx
                            .err(sp, "`slice` on this sequence is not supported");
                        return Err(());
                    }
                }
            }
        }
        // `a.push(v)` / `a.pop()` — the growable `[T]` surface (the
        // one-sequence law). Only the builtin array arm: `str`/`bytes`
        // never grow (their own arms above diagnose the member miss).
        if let Some(info) = self.slice_info(rt) {
            if matches!(info.source, SliceSource::Array) {
                if name == sym::PUSH {
                    if args.len() != 1 {
                        self.ctx.err(
                            sp,
                            format!(
                                "`push` takes one argument — `a.push(v)` (got {})",
                                args.len()
                            ),
                        );
                        return Err(());
                    }
                    self.check_method_generics(&name_text, 0, &generics)?;
                    let at = self.compile_expr(args[0], Some(info.elem))?;
                    let arg = self.last_reg;
                    if !self.widens_val(args[0], at, info.elem) {
                        self.ctx.err(
                            args[0].span(self.ctx.ast),
                            format!(
                                "argument 1 is `{}`, `{}` expected",
                                self.ctx.type_name(at),
                                self.ctx.type_name(info.elem)
                            ),
                        );
                    }
                    let dst = self.new_reg(TY_NIL);
                    {
                        let (argv_off, argc) = self.pool_args(&[arg]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::ArrPush,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst,
                            },
                            sp.lo,
                        );
                    }
                    return Ok(TY_NIL);
                }
                if name == sym::POP {
                    if !args.is_empty() {
                        self.ctx
                            .err(sp, format!("`pop` takes no arguments (got {})", args.len()));
                        return Err(());
                    }
                    self.check_method_generics(&name_text, 0, &generics)?;
                    let dst = self.new_reg(info.elem);
                    {
                        let (argv_off, argc) = self.pool_args(&[]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::ArrPop,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst,
                            },
                            sp.lo,
                        );
                    }
                    self.last_reg = dst;
                    return Ok(info.elem);
                }
            }
        }
        // builtin members: `opaque` rejects methods — its one member is
        // the engine's downcast static
        if self.ctx.types.kind(rt).clone() == TyKind::Opaque {
            self.ctx.err(
                sp,
                "`opaque` has no methods in this build — recover with `opaque::downcast<T>(o)`",
            );
            return Err(());
        }
        // user types: inherent methods first (direct), then trait impls
        // — statically bound for this concrete receiver (nominal, RFC
        // 0012 §5: an impl is registered for exactly this (trait, type))
        if let TyKind::Struct { .. } = self.ctx.types.kind(rt).clone() {
            // the receiver is either an instantiated generic (decl + args in
            // `inst_data`) or a local non-generic record. An
            // owner-anchored body's first touch may race the seed-row
            // dedup (the instantiation arrived as a carried row) — force
            // the inst row so the unit's own struct answers.
            self.ctx.ensure_local_inst_row(rt);
            let target = match self.ctx.inst_data.get(&rt).cloned() {
                Some((dname, cargs)) => Some((dname, cargs)),
                None => self
                    .ctx
                    .datas
                    .iter()
                    .find(|(_, d)| d.ty == rt)
                    .map(|(n, _)| (*n, vec![])),
            };
            let found = target.and_then(|(dname, cargs)| {
                self.ctx
                    .find_data(dname)
                    .and_then(|d| {
                        d.methods
                            .iter()
                            .find(|(mn, _)| mn.id == name)
                            .map(|(_, mnode)| (*mnode, cargs.clone()))
                    })
                    .map(|(mnode, cargs)| (dname, cargs, mnode))
            });
            if let Some((dname, struct_args, mnode)) = found {
                // the member-visibility law: a plain method is
                // module-private — the call site's module must see the
                // declaring module through the dial
                let mvis = mnode.get(self.ctx.ast).vis();
                if let Some(msg) = self.ctx.member_vis_err(
                    &self.ctx.type_text(dname),
                    mnode.span(self.ctx.ast),
                    &name_text,
                    mvis,
                ) {
                    self.ctx.err(sp, msg);
                    return Err(());
                }
                return self.compile_inherent_call(
                    dname,
                    struct_args,
                    rt,
                    mnode,
                    rreg,
                    generics,
                    args,
                    expected,
                    sp,
                );
            }
            // a used struct (the linkable-structs phase): the exports'
            // inherent rows answer — a plain struct binds the exporter's
            // fn, a generic struct mints the mirror instantiation the
            // owner's unit compiles
            if let Some((ih, midx, subst, dname)) = self.find_extern_inherent(rt, name) {
                return self.compile_extern_method_call(
                    ih, midx, &subst, dname, rt, rreg, generics, args, expected, sp,
                );
            }
            // the carried-member law: a REQUESTER-CARRIED instantiation
            // (an owner-anchored mirror body over a consumer's type)
            // binds through the bound's descriptor — the mirror's
            // ledger row names the type's HOME unit, link unifies it
            // with the real body
            if self.ctx.type_is_carried(rt) && !self.ctx.is_template_param(rt) {
                if let Some(ifaces) = self.subst.iter().find_map(|(n, t)| {
                    if *t == rt {
                        self.iface_bounds.get(&n.id).cloned()
                    } else {
                        None
                    }
                }) {
                    let (ptys, ret_ty, decl_iface) =
                        self.iface_member_shape(rt, &ifaces, name, name_sp, sp)?;
                    // the bound's member declares no binders — the gate
                    self.check_method_generics(&name_text, 0, &generics)?;
                    // the receiver IS params[0] (the one-signature law):
                    // the site's args exclude it, the pool span does not
                    if args.len() + 1 != ptys.len() {
                        self.ctx.err(
                            sp,
                            format!(
                                "call arity: {} args for {} params",
                                args.len(),
                                ptys.len() - 1
                            ),
                        );
                        return Err(());
                    }
                    let mut aregs = Vec::new();
                    for (i, a) in args.iter().enumerate() {
                        let want = ptys[i + 1];
                        let t = self.compile_expr(*a, Some(want))?;
                        if !self.widens_val(*a, t, want) {
                            self.ctx.err(
                                a.span(self.ctx.ast),
                                format!(
                                    "argument {} is `{}`, `{}` expected",
                                    i + 1,
                                    self.ctx.type_name(t),
                                    self.ctx.type_name(want)
                                ),
                            );
                        }
                        aregs.push(self.last_reg);
                    }
                    let fid = self.mirror_carried(rt, decl_iface, name);
                    let dst = if ret_ty == TY_NIL {
                        None
                    } else {
                        Some(self.new_reg(ret_ty))
                    };
                    let _ = expected;
                    {
                        let (argv_off, argc) = self.pool_recv_args(rreg, &(aregs));
                        self.emit(
                            Op::Call {
                                func: fid,
                                argv_off,
                                argc,
                                dst: opt_reg(dst),
                            },
                            sp.lo,
                        );
                    }
                    return Ok(ret_ty);
                }
            }
            // the template window (v22): the receiver is a `#<param>`
            // placeholder row — the bound's descriptor names the member
            // and the resolution MINTS A STUB (the wire's TemplateRow
            // records it; the link-side materialization resolves it
            // against the concrete argument's own surface)
            if self.ctx.is_template_param(rt) {
                let ifaces = self.subst.iter().find_map(|(n, t)| {
                    if *t == rt {
                        self.iface_bounds.get(&n.id).cloned()
                    } else {
                        None
                    }
                });
                let Some(ifaces) = ifaces else {
                    self.ctx.err(sp, format!(
                        "`{}` names no interface bound here — a template's bound-member call needs one",
                        self.ctx.type_name(rt)
                    ));
                    return Err(());
                };
                let (ptys, ret_ty, _) = self.iface_member_shape(rt, &ifaces, name, name_sp, sp)?;
                // the bound's member declares no binders — the gate
                self.check_method_generics(&name_text, 0, &generics)?;
                // the receiver IS params[0]: the site's args exclude it,
                // the pool span does not
                if args.len() + 1 != ptys.len() {
                    self.ctx.err(
                        sp,
                        format!(
                            "call arity: {} args for {} params",
                            args.len(),
                            ptys.len() - 1
                        ),
                    );
                    return Err(());
                }
                let mut aregs = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    let want = ptys[i + 1];
                    let t = self.compile_expr(*a, Some(want))?;
                    if !self.widens_val(*a, t, want) {
                        self.ctx.err(
                            a.span(self.ctx.ast),
                            format!(
                                "argument {} is `{}`, `{}` expected",
                                i + 1,
                                self.ctx.type_name(t),
                                self.ctx.type_name(want)
                            ),
                        );
                    }
                    aregs.push(self.last_reg);
                }
                let fid = self.ctx.mint_member_stub(
                    rt,
                    rut_ir::Name::new(name, name_text.clone()),
                    ptys,
                    ret_ty,
                );
                let dst = if ret_ty == TY_NIL {
                    None
                } else {
                    Some(self.new_reg(ret_ty))
                };
                let _ = expected;
                {
                    let (argv_off, argc) = self.pool_recv_args(rreg, &(aregs));
                    self.emit(
                        Op::Call {
                            func: fid,
                            argv_off,
                            argc,
                            dst: opt_reg(dst),
                        },
                        sp.lo,
                    );
                }
                return Ok(ret_ty);
            }
            self.no_method_error(rt, &name_text, sp);
            return Err(());
        }
        // primitives take no member surface beyond core's `builtin
        // impl` (checked above): capability on a primitive is
        // manufactured by spelling a wrapper struct
        if matches!(self.ctx.types.kind(rt), TyKind::Prim(_)) {
            self.no_method_error(rt, &name_text, sp);
            return Err(());
        }
        if let TyKind::IfaceObj { iface_id, .. } = self.ctx.types.kind(rt).clone() {
            // interface-typed receiver: ONLY that interface's methods.
            // Single concrete origin ⇒ static bind to the origin's OWN
            // inherent member (the slot holds that origin's cell, the
            // register crosses raw); a merged/loaded/unknown origin
            // consults the itable — the vtable row keyed by the value's
            // concrete type (the fill was proved at the boxing site)
            let tdesc = self.ctx.iface_by_id(iface_id).clone();
            if let Some(midx) = tdesc.methods.iter().position(|m| m.name.id == name) {
                if let ExprRef::Path(ph) = recv {
                    let segs = &ph.get(self.ctx.ast).segs;
                    if segs.len() == 1 {
                        let origins = self.origins_of(segs[0].name.ident);
                        if origins.len() == 1 {
                            let origin = origins[0];
                            // a `Self`-spelled (or same-interface) PARAMETER
                            // belongs to the INTERFACE signature: the call
                            // site passes the interface object, so the itable
                            // is the safe bind. A static bind would type the
                            // argument against the concrete member's applied
                            // `Self` and reject the boxed value. (The
                            // receiver IS params[0] — the interface's own
                            // object type, bridged by base name like every
                            // carried descriptor leaf — so the scan starts
                            // past it.)
                            let recv = tdesc.methods[midx]
                                .params
                                .first()
                                .is_some_and(|&p| {
                                    matches!(self.ctx.types.kind(p), TyKind::IfaceObj { iface_id: t, .. }
                                        if self.ctx.iface_base(*t) == self.ctx.iface_base(iface_id))
                                });
                            let self_param = tdesc.methods[midx]
                                .params
                                .iter()
                                .skip(if recv { 1 } else { 0 })
                                .any(|&p| {
                                    matches!(
                                        self.ctx.types.kind(p),
                                        TyKind::IfaceObj { iface_id: t, .. } if *t == iface_id
                                    )
                                });
                            if !self_param {
                                if let Some(member) = self.ctx.find_inherent_member(origin, name) {
                                    match member {
                                        MemberSrc::Local { node, data, .. } => {
                                            // the single-origin static bind IS
                                            // a member call — the visibility
                                            // law rides it
                                            let mvis = node.get(self.ctx.ast).vis();
                                            if let Some(msg) = self.ctx.member_vis_err(
                                                &self.ctx.type_text(data.id),
                                                node.span(self.ctx.ast),
                                                &name_text,
                                                mvis,
                                            ) {
                                                self.ctx.err(sp, msg);
                                                return Err(());
                                            }
                                            let cargs = self
                                                .ctx
                                                .inst_data
                                                .get(&origin)
                                                .cloned()
                                                .map(|(_, a)| a)
                                                .unwrap_or_default();
                                            return self.compile_inherent_call(
                                                data.id, cargs, origin, node, rreg, generics, args,
                                                expected, sp,
                                            );
                                        }
                                        MemberSrc::Extern { .. } => {
                                            if let Some((ih, emidx, subst, dname)) =
                                                self.find_extern_inherent(origin, name)
                                            {
                                                return self.compile_extern_method_call(
                                                    ih, emidx, &subst, dname, origin, rreg,
                                                    generics, args, expected, sp,
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                let slot = self.ctx.iface_slot(iface_id, midx as u32).unwrap();
                return self.finish_iface_call(
                    slot,
                    tdesc.methods[midx].params.clone(),
                    tdesc.methods[midx].ret,
                    rreg,
                    args,
                    expected,
                    sp,
                );
            }
            self.ctx.err(
                sp,
                format!(
                    "`{}` values reach only `{}`'s methods — `{}` is not one of them",
                    tdesc.name.text, tdesc.name.text, name_text
                ),
            );
            return Err(());
        }
        self.ctx.err(
            sp,
            format!(
                "`{}` has no method `{}` in this build",
                self.ctx.type_name(rt),
                name_text
            ),
        );
        Err(())
    }

    /// The method-call generic-args gate: the site's explicit list
    /// validates against the RESOLVED method's declared binders — more
    /// args than binders errs with the house text at the list's own
    /// span (first spelled arg through last), and every spelled arg
    /// resolves as a TYPE through the same lanes an `x: T` slot rides
    /// (the unknown-name family reports at the arg's own span). Fewer
    /// args than binders rides inference — the unification lanes bind
    /// the rest, and their `cannot infer` diagnostics stay the honesty
    /// gate. The resolved types come back positionally for the
    /// caller's binder zip (one resolution per site: no double
    /// diagnosis).
    pub(crate) fn check_method_generics(
        &mut self,
        name: &str,
        declared: usize,
        generics: &[TyRef],
    ) -> TcResult<Vec<TypeId>> {
        if generics.len() > declared {
            let lo = generics[0].span(self.ctx.ast).lo;
            let hi = generics[generics.len() - 1].span(self.ctx.ast).hi;
            self.ctx.err(
                rut_ast::lexer::span::Span::new(lo, hi),
                format!(
                    "`{name}` takes {} type argument(s), {} given",
                    declared,
                    generics.len()
                ),
            );
            return Err(());
        }
        Ok(generics.iter().map(|g| self.resolve_type_now(*g)).collect())
    }

    /// The diagnostic for a missing method on a user type. With
    /// conformance declared (the head's impl list), satisfaction
    /// failures speak at their boundary (the instantiation's
    /// `admit_bounds`, the widening site's check) — this is the residue.
    pub(crate) fn no_method_error(
        &mut self,
        rt: TypeId,
        name: &str,
        sp: rut_ast::lexer::span::Span,
    ) {
        // the quiet-audit law (receiver silence): the poison row never
        // reaches the residue — every caller lane is guarded upstream;
        // this is the belt to the suspenders
        if self.ctx.ty_is_err(rt) {
            return;
        }
        self.ctx.err(
            sp,
            format!("`{}` has no method `{name}`", self.ctx.type_name(rt)),
        );
    }

    /// The used struct whose inherent surface answers `name` on `rt`:
    /// `(row, method index, struct substitution, decl name when
    /// generic)`. The mirror machinery needs the decl name + argument
    /// types for the owner request; a plain struct returns `None` for
    /// both (its fn id rides the export row).
    pub(crate) fn find_extern_inherent(
        &self,
        rt: TypeId,
        name: IdentId,
    ) -> Option<ExternInherentHit> {
        let (dname, cargs) = match self.ctx.inst_data.get(&rt) {
            Some((d, args)) => (Some(*d), args.clone()),
            None => (None, vec![]),
        };
        for (i, ih) in self.ctx.extern_inherents.iter().enumerate() {
            let generic = dname.and_then(|d| self.ctx.extern_generics.get(&d));
            let hit = ih.target == rt || generic.is_some_and(|g| g.template == ih.target);
            if !hit {
                continue;
            }
            let Some(midx) = ih.methods.iter().position(|m| m.name.id == name) else {
                continue;
            };
            let subst = generic
                .map(|g| {
                    g.params
                        .iter()
                        .cloned()
                        .zip(cargs.iter().cloned())
                        .collect()
                })
                .unwrap_or_default();
            return Some((
                i,
                midx,
                subst,
                generic.map(|_g| dname.expect("generic implies decl name")),
            ));
        }
        None
    }
}

/// The receiver's source name for a diagnostic (`x` for `x.f()`, else
/// `expr`) — used when a primitive method call is rejected.
fn recv_name(ctx: &crate::check::Ctx, recv: ExprRef) -> String {
    match recv {
        ExprRef::Path(ph) => ph
            .get(ctx.ast)
            .segs
            .iter()
            .map(|s| ctx.spelling(s.name).to_string())
            .collect::<Vec<_>>()
            .join("::"),
        _ => "expr".to_string(),
    }
}

/// The call shape a float-member diagnostic spells — `x.sqrt()`,
/// `x.pow(y)`, `x.fma(y, z)` — the arity carried by the shape (the
/// receiver is always spelled `x`; `recv_name` names the real one).
fn member_call_shape(_ctx: &crate::check::Ctx, name: &str, want: usize) -> String {
    let n = name;
    match want {
        0 => format!("x.{n}()"),
        1 => format!("x.{n}(y)"),
        _ => format!("x.{n}(y, z)"),
    }
}
