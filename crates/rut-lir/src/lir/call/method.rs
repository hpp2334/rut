//! Method dispatch on a value receiver: resolution through inherent and registered trait impls, plus the missing-method diagnostic and receiver naming.

use crate::check::{MemberSrc, TcResult};

/// `find_extern_inherent`'s hit row: `(surface row, method index,
/// class substitution args, decl name when the class is generic)`.
type ExternInherentHit = (usize, usize, Vec<(IdentId, TypeId)>, Option<IdentId>);

use crate::lir::slice::SliceSource;
use crate::lir::*;
use rut_core::sym;

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_method(
        &mut self,
        recv: ExprRef,
        name: IdentId,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: rut_lexer::span::Span,
    ) -> TcResult<TypeId> {
        // `Method` is VALUE access now: `::` builds name-resolution paths
        // (`Vec::from(..)`, `Color::to_int(c)`, `Circle::new(..)`, namespace
        // heads), and those arrive as `Call { callee: Path[..] }` — the
        // callee-path lane routes them (compile_path_call). A postfix `.`'
        // receiver here is always a value expression: a local (`p.m(..)`),
        // a field chain, a `::`-path VALUE (`Dial::Low.flipped()` — the
        // enum-member value dispatches its own method). The old
        // static-receiver spellings (`Vec.from(..)`) stop resolving: the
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
        // downstream lane here (union capability, builtin impls, the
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
        self.check_union_capability(recv, name, sp);
        // the generic-args gate for the CLOSED contracts: the builtin
        // intrinsics and the str/bytes/trace/weak members declare no
        // binders — a spelled list is surplus (the arity gate) and
        // still resolves as types (the unknown-name family at each
        // arg's span). The user-type lanes validate below against
        // their own decl.
        if !generics.is_empty()
            && matches!(
                self.ctx.types.kind(rt),
                TyKind::Prim(_) | TyKind::Str | TyKind::Bytes | TyKind::Trace | TyKind::Weak { .. }
            )
        {
            self.check_method_generics(name, 0, &generics)?;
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
                        self.ctx.name(name),
                        self.ctx.name(name)
                    ),
                );
                return Err(());
            };
            return self.compile_intrinsic_method(i, rt, rreg, *rhs, sp);
        }
        // primitives have no method syntax: `str`/`bytes`
        // operations are free functions (`string_len`, `string_encode`,
        // `bytes_len`, `bytes_decode`, `bytes_from`) — except `s.code()`,
        // the v1.1 codepoint reader that replaced `char`
        match self.ctx.types.kind(rt) {
            TyKind::Str => {
                if name == sym::CODE && args.is_empty() {
                    // s.code() -> u32 — the FIRST codepoint; traps on empty.
                    // ONE op (the char exorcism: the slot already carried
                    // the codepoint as bits — no char intermediate, no Conv)
                    let dst = self.new_reg(TY_U32);
                    let zero = self.new_reg(TY_I32);
                    self.emit(Op::ConstRaw { dst: zero, bits: 0 }, sp.lo);
                    self.emit(
                        Op::StrCodeAt {
                            dst,
                            s: rreg,
                            idx: zero,
                        },
                        sp.lo,
                    );
                    self.last_reg = dst;
                    return Ok(TY_U32);
                }
                if name == sym::ENCODE && args.is_empty() {
                    // s.encode() -> bytes — the UTF-8 octets
                    let dst = self.emit_string_encode(rreg, sp.lo);
                    self.last_reg = dst;
                    return Ok(TY_BYTES);
                }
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
                if name == sym::SCAN && args.len() == 2 {
                    // s.scan(from, set) -> i64 (json-perf phase 2) — the
                    // fused host-side scan/classify: walk codepoints from
                    // `from`, classify each through the caller's `[u8]`
                    // table (`set[min(cp, set.len()-1)]`), stop at the
                    // first nonzero class. Returns the packed pair
                    // `(stop_index << 8) | stop_class`; end of input is
                    // `(s.len() << 8) | 0`. The whole per-byte loop runs
                    // in the host — a tokenizer pays O(calls), not
                    // O(bytes) of interpreted ops.
                    let ft = self.compile_expr(args[0], Some(TY_I32))?;
                    if ft != TY_I32 {
                        self.ctx
                            .err(sp, "scan(from, set) takes an `i32` start index");
                        return Err(());
                    }
                    let fr = self.last_reg;
                    let st = self.compile_expr(args[1], Some(TY_BYTES))?;
                    if !matches!(self.ctx.types.kind(st), TyKind::Array { elem } if *elem == TY_U8)
                    {
                        self.ctx.err(sp, "scan(from, set) takes a `[u8]` class table — entry `min(cp, len-1)` classes each codepoint, `0` keeps scanning");
                        return Err(());
                    }
                    let sr = self.last_reg;
                    let dst = self.new_reg(TY_I64);
                    {
                        let (argv_off, argc) = self.pool_args(&[fr, sr]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::StrScan,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst,
                            },
                            sp.lo,
                        );
                    }
                    return Ok(TY_I64);
                }
                if name == sym::STARTS_WITH && args.len() == 2 {
                    // s.starts_with(from, head) -> bool (json-perf phase
                    // 2) — the prefix test at a codepoint offset,
                    // compared host-side (no per-char str cells)
                    let ft = self.compile_expr(args[0], Some(TY_I32))?;
                    if ft != TY_I32 {
                        self.ctx
                            .err(sp, "starts_with(from, head) takes an `i32` start index");
                        return Err(());
                    }
                    let fr = self.last_reg;
                    let ht = self.compile_expr(args[1], Some(TY_STR))?;
                    if ht != TY_STR {
                        self.ctx
                            .err(sp, "starts_with(from, head) takes a `str` head");
                        return Err(());
                    }
                    let hr = self.last_reg;
                    let dst = self.new_reg(TY_BOOL);
                    {
                        let (argv_off, argc) = self.pool_args(&[fr, hr]);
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
                    "`str` has no method `{}` — its members are `len`/`slice`/`code`/`code_at`/`scan`/`starts_with`/`encode` (`string_len({who})` is the free-fn spelling)",
                    self.ctx.name(name)
                ));
                return Err(());
            }
            TyKind::Bytes => {
                if name == sym::DECODE && args.is_empty() {
                    // b.decode() -> str — UTF-8, lossy
                    let dst = self.emit_bytes_decode(rreg, sp.lo);
                    self.last_reg = dst;
                    return Ok(TY_STR);
                }
                if name == sym::LEN && args.is_empty() {
                    if let Some(info) = self.slice_info(rt) {
                        self.emit_slice_len(rreg, &info, sp.lo)?;
                        return Ok(TY_I32);
                    }
                }
                if name == sym::CLONE && args.is_empty() {
                    // b.clone() -> bytes — a one-shot buffer copy (RFC
                    // 0044): a materializing copy (`concat` is the
                    // other one, by design). Every binding
                    // shares its cell; this member mints a fresh one.
                    let dst = self.new_reg(TY_BYTES);
                    {
                        let (argv_off, argc) = self.pool_args(&[]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::BytesClone,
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
                    "`bytes` has no method `{}` — its members are `len`/`decode`/`clone`/`slice` (`bytes_len({who})` is the free-fn spelling)",
                    self.ctx.name(name)
                ));
                return Err(());
            }
            TyKind::Trace => {
                // the StackTrace member contract (err-channel
                // phase 2): engine-builtins on the snapshot,
                // lowered to the trace natives — lazy symbolication lives
                // in the VM, per access
                match (name, args.len()) {
                    (sym::LEN, 0) => {
                        let dst = self.new_reg(TY_I32);
                        {
                            let (argv_off, argc) = self.pool_args(&[]);
                            self.emit(
                                Op::CallNat {
                                    nat: Nat::TraceLen,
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
                    (sym::NAME, 1) => {
                        let it = self.compile_expr(args[0], Some(TY_I32))?;
                        if it != TY_I32 {
                            self.ctx.err(sp, "name(i) takes an `i32` index");
                            return Err(());
                        }
                        let ir = self.last_reg;
                        let dst = self.new_reg(TY_STR);
                        {
                            let (argv_off, argc) = self.pool_args(&[ir]);
                            self.emit(
                                Op::CallNat {
                                    nat: Nat::TraceName,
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
                    (sym::LINE, 1) => {
                        let it = self.compile_expr(args[0], Some(TY_I32))?;
                        if it != TY_I32 {
                            self.ctx.err(sp, "line(i) takes an `i32` index");
                            return Err(());
                        }
                        let ir = self.last_reg;
                        let dst = self.new_reg(TY_I32);
                        {
                            let (argv_off, argc) = self.pool_args(&[ir]);
                            self.emit(
                                Op::CallNat {
                                    nat: Nat::TraceLine,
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
                    (sym::COL, 1) => {
                        let it = self.compile_expr(args[0], Some(TY_I32))?;
                        if it != TY_I32 {
                            self.ctx.err(sp, "col(i) takes an `i32` index");
                            return Err(());
                        }
                        let ir = self.last_reg;
                        let dst = self.new_reg(TY_I32);
                        {
                            let (argv_off, argc) = self.pool_args(&[ir]);
                            self.emit(
                                Op::CallNat {
                                    nat: Nat::TraceCol,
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
                    (sym::RENDER, 0) => {
                        let dst = self.new_reg(TY_STR);
                        {
                            let (argv_off, argc) = self.pool_args(&[]);
                            self.emit(
                                Op::CallNat {
                                    nat: Nat::TraceRender,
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
                    _ => {
                        self.ctx.err(sp, format!(
                            "`StackTrace` has no method `{}` with {} argument(s) — its members are `len`/`name(i)`/`line(i)`/`col(i)`/`render`",
                            self.ctx.name(name),
                            args.len()
                        ));
                        return Err(());
                    }
                }
            }
            TyKind::Weak { elem } => {
                // the Weak member contract: one engine
                // builtin — `upgrade()` answers the live referent as `?T`
                // or nil. For `Weak<?U>` the answer is `??U` (MakeOpt
                // wraps the box — the sticky-`?` law, no unguarded unwrap).
                match (name, args.len()) {
                    (sym::UPGRADE, 0) => {
                        let opt_ty = self.ctx.mk_opt(*elem);
                        let dst = self.new_reg(opt_ty);
                        {
                            let (_argv_off, _argc) = self.pool_args(&[]);
                            self.emit(
                                Op::WeakUpgrade {
                                    recv: rreg,
                                    dst,
                                    ty: opt_ty,
                                },
                                sp.lo,
                            );
                        }
                        return Ok(opt_ty);
                    }
                    _ => {
                        self.ctx.err(sp, format!(
                            "`Weak` has no method `{}` with {} argument(s) — its member is `upgrade()`",
                            self.ctx.name(name),
                            args.len()
                        ));
                        return Err(());
                    }
                }
            }
            _ => {}
        }
        // a generic METHOD call (`store.get<T>(a)`) resolves on a user
        // class below (the inherent-method path takes the site's type
        // arguments); every other receiver shape has no generic member
        // surface in this build
        if !generics.is_empty() && !matches!(self.ctx.types.kind(rt), TyKind::Data { .. }) {
            self.ctx.err(sp, "generic method calls are not supported on this receiver — only class methods take type arguments (the `store.get<T>` family)");
            return Err(());
        }
        // `s.len()` — the Slice surface member shared by every sequence;
        // lowered fused, including the `Vec<T>` class
        if name == sym::LEN && args.is_empty() {
            if let Some(info) = self.slice_info(rt) {
                // the fused member declares no binders — the arity gate
                self.check_method_generics(name, 0, &generics)?;
                self.emit_slice_len(rreg, &info, sp.lo)?;
                return Ok(TY_I32);
            }
        }
        // `v.slice(from, to)` — an O(1) array window: mints
        // an `ArrView` cell over the backing array and boxes it as
        // `*Vec<T>`/`*Array<T>`. Reads AND writes through the pointer go
        // to the parent (the `*T` aliasing law); the window is
        // fixed-length. str has its own slice (handled above).
        if name == sym::SLICE && args.len() == 2 {
            if let Some(info) = self.slice_info(rt) {
                // the fused member declares no binders — the arity gate
                self.check_method_generics(name, 0, &generics)?;
                match &info.source {
                    SliceSource::DataBuf {
                        buf_field,
                        len_field,
                    } => {
                        let arr_ty = info.array_ty(self.ctx);
                        let arr = self.new_reg(arr_ty);
                        self.emit(
                            Op::GetF {
                                dst: arr,
                                obj: rreg,
                                field: *buf_field,
                                repr: Repr::Ref,
                            },
                            sp.lo,
                        );
                        let live = self.new_reg(TY_I32);
                        self.emit(
                            Op::GetF {
                                dst: live,
                                obj: rreg,
                                field: *len_field,
                                repr: Repr::Prim(PrimTy::I32),
                            },
                            sp.lo,
                        );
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
                        let view = self.new_reg(arr_ty);
                        {
                            let (argv_off, argc) = self.pool_args(&[fr, tr, live]);
                            self.emit(
                                Op::CallNat {
                                    nat: Nat::ArrSlice,
                                    recv: arr,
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
        if let TyKind::Data { .. } = self.ctx.types.kind(rt).clone() {
            // the cx protocol members inline as
            // FIELD OPS on the engine-minted record — no calls, the
            // frozen surface is the signature set, the lowering is the
            // compiler's (the state field holds the checkpoint enum's
            // singleton; `checkpoint()` answers it — the divergence the
            // survey blessed, invisible off the weave)
            if rt == self.ctx.run_context_ty() {
                return self.compile_cx_member(name, rreg, &generics, &args, sp);
            }
            // the receiver is either an instantiated generic (decl + args in
            // `inst_data`) or a local non-generic record. An
            // owner-anchored body's first touch may race the seed-row
            // dedup (the instantiation arrived as a carried row) — force
            // the inst row so the unit's own class answers.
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
                            .find(|(mn, _)| *mn == name)
                            .map(|(_, mnode)| (*mnode, cargs.clone()))
                    })
                    .map(|(mnode, cargs)| (dname, cargs, mnode))
            });
            if let Some((dname, class_args, mnode)) = found {
                // the member-visibility law: a plain method is
                // module-private — the call site's module must see the
                // declaring module through the dial
                let mvis = mnode.get(self.ctx.ast).vis();
                if let Some(msg) =
                    self.ctx
                        .member_vis_err(dname, mnode.span(self.ctx.ast), name, mvis)
                {
                    self.ctx.err(sp, msg);
                    return Err(());
                }
                return self.compile_inherent_call(
                    dname, class_args, rt, mnode, rreg, generics, args, expected, sp,
                );
            }
            // a used class (the linkable-classes phase): the surface's
            // inherent rows answer — a plain class binds the exporter's
            // fn, a generic class mints the mirror instantiation the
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
            if self.ctx.type_is_carried(rt) {
                if let Some(ifaces) = self.subst.iter().find_map(|(n, t)| {
                    if *t == rt {
                        self.iface_bounds.get(n).cloned()
                    } else {
                        None
                    }
                }) {
                    let (ptys, ret_ty, decl_iface) =
                        self.iface_member_shape(rt, &ifaces, name, sp)?;
                    // the bound's member declares no binders — the gate
                    self.check_method_generics(name, 0, &generics)?;
                    if args.len() != ptys.len() {
                        self.ctx.err(
                            sp,
                            format!("call arity: {} args for {} params", args.len(), ptys.len()),
                        );
                        return Err(());
                    }
                    let mut aregs = Vec::new();
                    for (i, a) in args.iter().enumerate() {
                        let t = self.compile_expr(*a, Some(ptys[i]))?;
                        if !self.widens_val(*a, t, ptys[i]) {
                            self.ctx.err(
                                a.span(self.ctx.ast),
                                format!(
                                    "argument {} is `{}`, `{}` expected",
                                    i + 1,
                                    self.ctx.type_name(t),
                                    self.ctx.type_name(ptys[i])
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
                            Op::CallM {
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
                        self.iface_bounds.get(n).cloned()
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
                let (ptys, ret_ty, _) = self.iface_member_shape(rt, &ifaces, name, sp)?;
                // the bound's member declares no binders — the gate
                self.check_method_generics(name, 0, &generics)?;
                if args.len() != ptys.len() {
                    self.ctx.err(
                        sp,
                        format!("call arity: {} args for {} params", args.len(), ptys.len()),
                    );
                    return Err(());
                }
                let mut aregs = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    let t = self.compile_expr(*a, Some(ptys[i]))?;
                    if !self.widens_val(*a, t, ptys[i]) {
                        self.ctx.err(
                            a.span(self.ctx.ast),
                            format!(
                                "argument {} is `{}`, `{}` expected",
                                i + 1,
                                self.ctx.type_name(t),
                                self.ctx.type_name(ptys[i])
                            ),
                        );
                    }
                    aregs.push(self.last_reg);
                }
                let fid = self.ctx.mint_member_stub(rt, name, ptys, ret_ty, true);
                let dst = if ret_ty == TY_NIL {
                    None
                } else {
                    Some(self.new_reg(ret_ty))
                };
                let _ = expected;
                {
                    let (argv_off, argc) = self.pool_recv_args(rreg, &(aregs));
                    self.emit(
                        Op::CallM {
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
            self.no_method_error(rt, name, sp);
            return Err(());
        }
        // enums: inherent methods answer on the decl (same module) —
        // self methods dispatch like a record's, `Self` binds the
        // enum's own type; a used enum rides the exporter's surface
        // rows.
        if let TyKind::Enum { .. } = self.ctx.types.kind(rt).clone() {
            if let Some((ename, e)) = self.ctx.enums.iter().find(|(_, e)| e.ty == rt).cloned() {
                if let Some((_, mnode)) = e.methods.iter().find(|(mn, _)| *mn == name).cloned() {
                    // the member-visibility law: enum members take the
                    // `pub` dial like a class's
                    let mvis = mnode.get(self.ctx.ast).vis();
                    if let Some(msg) =
                        self.ctx
                            .member_vis_err(ename, mnode.span(self.ctx.ast), name, mvis)
                    {
                        self.ctx.err(sp, msg);
                        return Err(());
                    }
                    return self.compile_inherent_call(
                        ename,
                        vec![],
                        rt,
                        mnode,
                        rreg,
                        generics,
                        args,
                        expected,
                        sp,
                    );
                }
            }
            if let Some((ih, midx, subst, dname)) = self.find_extern_inherent(rt, name) {
                return self.compile_extern_method_call(
                    ih, midx, &subst, dname, rt, rreg, generics, args, expected, sp,
                );
            }
            self.no_method_error(rt, name, sp);
            return Err(());
        }
        // primitives take no member surface beyond core's `builtin
        // impl` (checked above): capability on a primitive is
        // manufactured by spelling a wrapper class
        if matches!(self.ctx.types.kind(rt), TyKind::Prim(_)) {
            self.no_method_error(rt, name, sp);
            return Err(());
        }
        if let TyKind::IfaceObj { iface_id } = self.ctx.types.kind(rt).clone() {
            // interface-typed receiver: ONLY that interface's methods.
            // Single concrete origin ⇒ static bind to the origin's OWN
            // inherent member (the slot holds that origin's cell, the
            // register crosses raw); a merged/loaded/unknown origin
            // consults the itable — the vtable row keyed by the value's
            // concrete type (the fill was proved at the boxing site)
            let tdesc = self.ctx.iface_by_id(iface_id).clone();
            if let Some(midx) = tdesc.methods.iter().position(|m| m.name == name) {
                if let ExprRef::Path(ph) = recv {
                    let segs = &ph.get(self.ctx.ast).segs;
                    if segs.len() == 1 {
                        let origins = self.origins_of(segs[0].name.ident);
                        if origins.len() == 1 {
                            let origin = origins[0];
                            if let Some(member) = self.ctx.find_inherent_member(origin, name) {
                                match member {
                                    MemberSrc::Local { node, data, .. } => {
                                        // the single-origin static bind IS
                                        // a member call — the visibility
                                        // law rides it
                                        let mvis = node.get(self.ctx.ast).vis();
                                        if let Some(msg) = self.ctx.member_vis_err(
                                            data,
                                            node.span(self.ctx.ast),
                                            name,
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
                                            data, cargs, origin, node, rreg, generics, args,
                                            expected, sp,
                                        );
                                    }
                                    MemberSrc::Extern { .. } => {
                                        if let Some((ih, emidx, subst, dname)) =
                                            self.find_extern_inherent(origin, name)
                                        {
                                            return self.compile_extern_method_call(
                                                ih, emidx, &subst, dname, origin, rreg, generics,
                                                args, expected, sp,
                                            );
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
                    self.ctx.name(tdesc.name),
                    self.ctx.name(tdesc.name),
                    self.ctx.name(name)
                ),
            );
            return Err(());
        }
        self.ctx.err(
            sp,
            format!(
                "`{}` has no method `{}` in this build",
                self.ctx.type_name(rt),
                self.ctx.name(name)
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
        name: IdentId,
        declared: usize,
        generics: &[TyRef],
    ) -> TcResult<Vec<TypeId>> {
        if generics.len() > declared {
            let lo = generics[0].span(self.ctx.ast).lo;
            let hi = generics[generics.len() - 1].span(self.ctx.ast).hi;
            self.ctx.err(
                rut_lexer::span::Span::new(lo, hi),
                format!(
                    "`{}` takes {} type argument(s), {} given",
                    self.ctx.name(name),
                    declared,
                    generics.len()
                ),
            );
            return Err(());
        }
        Ok(generics.iter().map(|g| self.resolve_type_now(*g)).collect())
    }

    /// The diagnostic for a missing method on a user type. With the
    /// impl registry gone, the shape is plain: satisfaction failures
    /// speak at their boundary (the instantiation's `admit_bounds`, the
    /// widening site's check) — this is the residue.
    pub(crate) fn no_method_error(&mut self, rt: TypeId, name: IdentId, sp: rut_lexer::span::Span) {
        // the quiet-audit law (receiver silence): the poison row never
        // reaches the residue — every caller lane is guarded upstream;
        // this is the belt to the suspenders
        if self.ctx.ty_is_err(rt) {
            return;
        }
        self.ctx.err(
            sp,
            format!(
                "`{}` has no method `{}`",
                self.ctx.type_name(rt),
                self.ctx.name(name)
            ),
        );
    }

    /// The used class whose inherent surface answers `name` on `rt`:
    /// `(row, method index, class substitution, decl name when
    /// generic)`. The mirror machinery needs the decl name + argument
    /// types for the owner request; a plain class returns `None` for
    /// both (its fn id rides the surface row).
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
            let Some(midx) = ih.methods.iter().position(|m| m.name == name) else {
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
            .map(|s| ctx.name(s.name.ident).to_string())
            .collect::<Vec<_>>()
            .join("::"),
        _ => "expr".to_string(),
    }
}
