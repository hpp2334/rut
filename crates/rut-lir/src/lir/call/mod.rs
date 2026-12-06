//! Calls and member resolution: builtin/free-fn/method/static dispatch,
//! generic instantiation by unification, the
//! vtable-always rule for trait members, trait-typed receivers, and field reads.

use super::*;
use crate::check::TcResult;
use rut_core::sym;

// ============ part 3: calls & members ============

// The `impl FnCompiler` is split across submodules by dispatch kind —
// one impl block per file, the crate's seam pattern: `builtin` (bytes
// alloc, `?T` recovery, static builtins), `free` (free fns + direct
// methods), `method` (receiver dispatch + the missing-method
// diagnostic), `trait_static` (registered/generic/extern trait
// statics + the vtable finisher), `inline` (inherent calls + the
// inline-at-site fast paths), `extern_struct` (used-struct method
// calls — the linkable-structs phase), `field` (field reads + union
// guards). Shared arg-widening and receiver-mut helpers stay here.
mod builtin;
mod extern_struct;
mod field;
mod free;
mod inline;
mod method;
mod trait_static;

pub(crate) use builtin::ResolvedHead;

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_call(
        &mut self,
        node: ExprRef,
        callee: ExprRef,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: rut_lexer::span::Span,
    ) -> TcResult<TypeId> {
        let _ = node;
        // fn-typed local call: `f(x)` where f is a param/local of fn type
        if let ExprRef::Path(cph) = callee {
            let segs = cph.get(self.ctx.ast).segs.clone();
            if segs.len() == 1 && self.lookup(segs[0].name.ident).is_some() {
                let ft = self.compile_expr(callee, None)?;
                // the callee never peels: `f(x)` on a `?fn` demands
                // the assert (`f!(x)`) — the erased-program lane
                // spells it at the call
                self.demand_assert(ft, sp)?;
                match self.ctx.types.kind(ft).clone() {
                    TyKind::Fn { .. } => {
                        let freg = self.last_reg;
                        return self.finish_call_fn(freg, args, expected, sp);
                    }
                    _ if self.ctx.ty_is_err(ft) => {
                        // the quiet-audit law: a poison-typed callee
                        // calls nothing and diagnoses nothing — the
                        // failed annotation already diagnosed
                        return Err(());
                    }
                    _ => {
                        self.ctx
                            .err(sp, format!("`{}` is not callable", self.ctx.type_name(ft)));
                        return Err(());
                    }
                }
            }
            return self.compile_path_call(segs, args, expected, sp);
        }
        // fn-typed value call: `f(x)` where f: fn(T) -> U — the same
        // law: a `?fn` callee demands the assert (`f!(x)`)
        let ft = self.compile_expr(callee, None)?;
        self.demand_assert(ft, sp)?;
        match self.ctx.types.kind(ft).clone() {
            TyKind::Fn { .. } => {
                let freg = self.last_reg;
                self.finish_call_fn(freg, args, expected, sp)
            }
            _ if self.ctx.ty_is_err(ft) => {
                // the quiet-audit law: a poison-typed callee is silent
                // (see the local arm above)
                Err(())
            }
            _ => {
                self.ctx
                    .err(sp, format!("`{}` is not callable", self.ctx.type_name(ft)));
                Err(())
            }
        }
    }

    /// The sealed argument's answer type — the compile-time mirror of
    /// what the engine rows read at runtime: `opaque(f)` seals ONE
    /// future (a plain path is the only spelling the typed surface
    /// gives), and a `Future<E>` binding answers `E` (the
    /// `Future<E>` keying), a `[Future<E>]` cohort `E` off its
    /// element. `None` = not that shape — the caller diagnoses.
    fn sealed_answer_ty(&mut self, e: ExprRef) -> Option<TypeId> {
        let ExprRef::Call(ch) = e else {
            return None;
        };
        let (callee, args) = {
            let n = ch.get(self.ctx.ast);
            (n.callee, n.args.clone())
        };
        if args.len() != 1 {
            return None;
        }
        let ExprRef::Path(ph) = callee else {
            return None;
        };
        let segs = ph.get(self.ctx.ast).segs.clone();
        if segs.len() != 1 || segs[0].name.ident != sym::OPAQUE {
            return None;
        }
        let ExprRef::Path(ih) = args[0] else {
            return None;
        };
        let isegs = ih.get(self.ctx.ast).segs.clone();
        if isegs.len() != 1 || !isegs[0].generics.is_empty() {
            return None;
        }
        let t = self.lookup(isegs[0].name.ident)?.ty;
        self.future_answer_ty(t)
    }

    /// The `Future<E>` answer behind `t`: an array's element first (the
    /// cohort spelling), then the `Future<E>` elem keying (`mk_future`'s
    /// own record — the one home the await lane reads too).
    fn future_answer_ty(&self, t: TypeId) -> Option<TypeId> {
        match self.ctx.types.kind(t) {
            TyKind::Array { elem } => self.future_answer_ty(*elem),
            _ => self.ctx.future_elems.get(&t).copied(),
        }
    }

    /// The static type question's call-site fold (`core::ty::is_same_type`):
    /// both type arguments concrete → the call IS the answer — one
    /// `ConstRaw` of `same_ty`, the pruning tail re-marked (the if
    /// lowerings drop the dead arm per instantiation, exactly like the
    /// `==` fold's). `None` when the name is not the question or an
    /// argument is a template placeholder — an ordinary call rides the
    /// generic lane into the body (the template law: the body's `==`
    /// remaps its const rows per materialization, so the runtime
    /// compare answers per instantiation).
    fn fold_is_same_type(
        &mut self,
        name: IdentId,
        generics: &[TyRef],
        sp: rut_lexer::span::Span,
    ) -> Option<TcResult<TypeId>> {
        if name != sym::IS_SAME_TYPE || !self.ctx.is_core_intrinsic(name) {
            return None;
        }
        if generics.len() != 2 {
            self.ctx
                .err(sp, "`is_same_type<T, U>()` takes two type arguments");
            return Some(Err(()));
        }
        let a = self.resolve_type_now(generics[0]);
        let b = self.resolve_type_now(generics[1]);
        if self.ctx.is_template_param(a) || self.ctx.is_template_param(b) {
            return None;
        }
        let bits = self.same_ty(a, b);
        let dst = self.new_reg(TY_BOOL);
        self.emit(
            Op::ConstRaw {
                dst,
                bits: bits as u64,
            },
            sp.lo,
        );
        self.mark_cond_fold(dst, bits);
        Some(Ok(TY_BOOL))
    }

    pub(crate) fn finish_call_fn(
        &mut self,
        freg: u16,
        args: Vec<ExprRef>,
        _expected: Option<TypeId>,
        sp: rut_lexer::span::Span,
    ) -> TcResult<TypeId> {
        let (ptys, ret) = match self.ctx.types.kind(self.regs[freg as usize]).clone() {
            TyKind::Fn { params, ret } => (params, ret),
            TyKind::Err => {
                // the quiet-audit law: a poison-typed fn value is silent
                return Err(());
            }
            _ => {
                self.ctx.err(sp, "not a function value");
                return Err(());
            }
        };
        // trailing captures are not callable args
        let declared = ptys.len();
        if args.len() != declared {
            self.ctx.err(
                sp,
                format!("call arity: {} args for {} params", args.len(), declared),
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
        let dst = if ret == TY_NIL {
            None
        } else {
            Some(self.new_reg(ret))
        };
        {
            let (argv_off, argc) = self.pool_args(&(aregs));
            self.emit(
                Op::CallFn {
                    fval: freg,
                    argv_off,
                    argc,
                    dst: opt_reg(dst),
                },
                sp.lo,
            );
        }
        Ok(ret)
    }

    pub(crate) fn compile_path_call(
        &mut self,
        segs: Vec<PathSeg>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: rut_lexer::span::Span,
    ) -> TcResult<TypeId> {
        if segs.len() == 2 {
            // the qualified call (`layout::mk(..)`) rides FIRST: the
            // head names a child mod of the current module or of an
            // ancestor. `None` falls to the static-call form
            // (`Type::member(..)`) — the type/enum/namespace lane.
            if let Some(r) = self.compile_qualified_call(
                &segs[..1],
                segs[1].name.ident,
                &segs[1].generics,
                &args,
                expected,
                sp,
                segs[1].name.span,
            ) {
                return r;
            }
            let base = segs[0].name.ident;
            let member = segs[1].name.ident;
            // a used package's name as the head: uses are the only
            // cross-package door — the diagnostic names the use fix
            if self.ctx.used_pkgs.contains(self.ctx.name(base)) {
                self.package_head_error(&segs[..1], segs[1].name.ident, sp);
                return Err(());
            }
            // the static head is a bare type name: it resolves in the
            // current module (phase 3). A type of another module names
            // its qualified spelling.
            if let Some(home) = self.ctx.type_home(base) {
                if home != self.ctx.cur_mod {
                    let q = home.replace('/', "::");
                    let prefix = if q.is_empty() {
                        String::new()
                    } else {
                        format!("{q}::")
                    };
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}` is declared in module `{home}` ({}) — bind it with `use {q}::{{ {} }}` (or qualify: `{}{}::{}`(..))",
                            self.ctx.name(base),
                            self.ctx.mods.display(&home),
                            self.ctx.name(base),
                            prefix,
                            self.ctx.name(base),
                            self.ctx.name(member),
                        ),
                    );
                    return Err(());
                }
            }
            // an in-scope TYPE PARAMETER as the static head (the
            // rut-json batch phase 1's sanctioned checker gap 2):
            // `T::decode(r)` — the trait's Self param spelled by name
            // (the no-self law). The body compiles per
            // instantiation, so the parameter names its substituted
            // concrete type here; the trait impl on THAT type answers.
            if segs[0].generics.is_empty() {
                if let Some(&concrete) = self.subst.iter().find(|(n, _)| *n == base).map(|(_, t)| t)
                {
                    let ifaces = self.iface_bounds.get(&base).cloned();
                    return self.compile_bound_param_static_call(
                        concrete, ifaces, member, args, expected, sp,
                    );
                }
            }
            let base_generics = segs[0].generics.clone();
            let member_generics = segs[1].generics.clone();
            return self.compile_static_call(
                base,
                base_generics,
                member,
                member_generics,
                args,
                expected,
                sp,
                // each stage's miss at its own segment's name span
                segs[0].name.span,
                segs[1].name.span,
            );
        }
        if segs.len() >= 3 {
            // `pkg::a::Type::member(..)` — the unified mod walk, then the
            // leaf or the static form on the walked module's type
            if let Some(r) = self.compile_qualified_call(
                &segs[..segs.len() - 1],
                segs[segs.len() - 1].name.ident,
                &segs[segs.len() - 1].generics,
                &args,
                expected,
                sp,
                segs[segs.len() - 1].name.span,
            ) {
                return r;
            }
            if self
                .ctx
                .used_pkgs
                .contains(self.ctx.name(segs[0].name.ident))
            {
                self.package_head_error(
                    &segs[..segs.len() - 1],
                    segs[segs.len() - 1].name.ident,
                    sp,
                );
                return Err(());
            }
            self.ctx.err(
                sp,
                format!(
                    "unknown call path `{}` — calls go through a module (`mod::fn(..)`) or a type (`Type::member(..)`)",
                    segs.iter().map(|s| self.ctx.name(s.name.ident).to_string()).collect::<Vec<_>>().join("::")
                ),
            );
            return Err(());
        }
        let name = segs[0].name.ident;
        let generics = segs[0].generics.clone();
        // THE LOCAL RUNG comes first (the layer law: local → file
        // scope → ambient, inner wins). The engine's prelude/native
        // spellings below are the AMBIENT layer — the fallback a file
        // scope shadows (`fn panic` binds its own, and the call is
        // the user's). A name the file declares can never be
        // use-bound here (the one-name law refuses that pairing), so
        // this rung reorders nothing else. Retired prelude spellings
        // (`assert`, `print`, `i32(x)`, …) are ordinary identifiers:
        // they fall to the resolution miss at the bottom and
        // diagnose as the unknown names they are.
        if self.ctx.fn_is_here(name) {
            return self.compile_free_fn_call(name, generics, args, expected, sp);
        }
        // core prelude functions: compiler-lowered, visible
        // only when the name was used from the core surface — the
        // prelude is used, never ambient.
        let core_fn = self.ctx.is_core_intrinsic(name);
        // the static type question's fold rides FIRST: the bare
        // spelling answers at the site when both arguments are
        // concrete; a placeholder falls through to the ordinary
        // generic call into the body
        if let Some(r) = self.fold_is_same_type(name, &generics, sp) {
            return r;
        }
        match name {
            sym::OPAQUE => {
                // `opaque(v)`: the erasure box. The payload IS `v` —
                // a record/str/bytes binding shares its cell, a primitive
                // is copied, and a `?T` binding stores the nullable box
                // (the old `&v`-then-box shape, one spelling shorter).
                if args.len() != 1 {
                    self.ctx.err(sp, "opaque(v) takes one value");
                    return Err(());
                }
                let t = self.compile_expr(args[0], None)?;
                // The erasure box seals concrete values; the ONE trait-object
                // exception is the engine-woven Future (the async lane's
                // crossings — phase 2b): `launch_future` hands the frame
                // to the driving loop through the erasure box, and the
                // box records the `Future<T>` object spelling so the
                // `downcast<Future<..>>` recovery matches. Every other
                // trait object keeps the refusal (the amendment:
                // with `any` gone, the erasure box is the only value
                // lane — polymorphism crosses sealed).
                let sealed = match self.ctx.types.kind(t) {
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
                if !sealed {
                    self.ctx.err(
                        sp,
                        "`opaque` rejects interface objects — they are never boxed",
                    );
                    return Err(());
                }
                let src = self.last_reg;
                let dst = self.new_reg(TY_OPAQUE);
                self.emit(
                    Op::Box {
                        dst,
                        val: src,
                        ty: t,
                    },
                    sp.lo,
                );
                return Ok(TY_OPAQUE);
            }
            sym::UNOPAQUE => {
                // `unopaque<T>(b)`: the erasure box's inverse — the
                // typed recovery. Where `downcast<T>` is the checked
                // `?T` (a mismatch is `nil`), `unopaque<T>` is the
                // bad-cast lane: a box whose runtime type is not `T`
                // traps `BadUnbox` naming both types (`Op::Unbox` is
                // the runtime half; the compiler guards what it can
                // know). The seal law is knowable at compile time and
                // enforced HERE: an interface object can never sit in
                // a box (the ONE Future exception rides the async
                // lane), so `unopaque<Drawable>` diagnoses without a
                // run. Every other mismatch is a runtime fact — the
                // box's content is erased statically.
                let (want_node, args) = match generics.as_slice() {
                    [g] => (*g, args),
                    _ => {
                        self.ctx.err(sp, "unopaque<T>(b) takes one explicit type argument and one `opaque` value");
                        return Err(());
                    }
                };
                if args.len() != 1 {
                    self.ctx.err(
                        sp,
                        "unopaque<T>(b) takes one explicit type argument and one `opaque` value",
                    );
                    return Err(());
                }
                let want = self.resolve_type_now(want_node);
                let recoverable = match self.ctx.types.kind(want) {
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
                if !recoverable {
                    self.ctx.err(sp, "unopaque needs a CONCRETE type — interface objects are never boxed, the recovery can never match");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_OPAQUE))?;
                if t != TY_OPAQUE {
                    self.ctx.err(sp, "unopaque takes an `opaque` box");
                    return Err(());
                }
                let o = self.last_reg;
                let dst = self.new_reg(want);
                self.emit(
                    Op::Unbox {
                        dst,
                        box_: o,
                        ty: want,
                    },
                    sp.lo,
                );
                return Ok(want);
            }
            sym::PANIC if core_fn => {
                if args.len() != 1 {
                    self.ctx.err(sp, "panic(msg) takes a message");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_STR))?;
                if t != TY_STR {
                    self.ctx.err(sp, "panic takes a `str`");
                }
                self.emit(Op::Panic { msg: self.last_reg }, sp.lo);
                return Ok(TY_NIL);
            }
            sym::ENCODE_UTF8 if core_fn => {
                // `encode_utf8(s) -> bytes`: the UTF-8 octets. The
                // lowering is the EXISTING inline two-pass walker (the
                // one `str.encode` rides) — the free fn is the same
                // machinery under the gated name.
                if args.len() != 1 {
                    self.ctx.err(sp, "encode_utf8(s) takes one `str`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_STR))?;
                if t != TY_STR {
                    self.ctx.err(
                        sp,
                        format!(
                            "encode_utf8 expects a `str` — found `{}`",
                            self.ctx.type_name(t)
                        ),
                    );
                    return Err(());
                }
                let src = self.last_reg;
                let dst = self.emit_string_encode(src, sp.lo);
                self.last_reg = dst;
                return Ok(TY_BYTES);
            }
            sym::DECODE_UTF8 if core_fn => {
                // `decode_utf8(b) -> (?str, ?str)`: the STRICT decode —
                // `(str, nil)` on success, `(nil, "invalid UTF-8 at
                // octet {i}")` on failure, exactly one leg non-nil. The
                // op is a native at heart but carries its type (the
                // MakeOpt law): the tuple row travels in the op, so the
                // runtime can mint the record and its opt legs without
                // a CallNat indirection.
                if args.len() != 1 {
                    self.ctx.err(sp, "decode_utf8(b) takes one `bytes`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_BYTES))?;
                if t != TY_BYTES {
                    self.ctx.err(
                        sp,
                        format!(
                            "decode_utf8 expects `bytes` — found `{}`",
                            self.ctx.type_name(t)
                        ),
                    );
                    return Err(());
                }
                let src = self.last_reg;
                let os = self.ctx.mk_opt(TY_STR);
                let tty = self.ctx.mk_tuple(vec![os, os]);
                let dst = self.new_reg(tty);
                self.emit(Op::DecodeUtf8 { dst, src, ty: tty }, sp.lo);
                self.last_reg = dst;
                return Ok(tty);
            }
            sym::DECODE_UTF8_LOSSY if core_fn => {
                // `decode_utf8_lossy(b) -> str`: the lossy decode —
                // invalid octets yield U+FFFD. A plain native (no type
                // to carry: the answer is a `str`), so CallNat with the
                // bytes in `recv`, no args.
                if args.len() != 1 {
                    self.ctx.err(sp, "decode_utf8_lossy(b) takes one `bytes`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_BYTES))?;
                if t != TY_BYTES {
                    self.ctx.err(
                        sp,
                        format!(
                            "decode_utf8_lossy expects `bytes` — found `{}`",
                            self.ctx.type_name(t)
                        ),
                    );
                    return Err(());
                }
                let src = self.last_reg;
                let dst = self.new_reg(TY_STR);
                {
                    let (argv_off, argc) = self.pool_args(&[]);
                    self.emit(
                        Op::CallNat {
                            nat: Nat::DecodeUtf8Lossy,
                            recv: src,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp.lo,
                    );
                }
                return Ok(TY_STR);
            }
            sym::STR => {
                if args.len() != 1 {
                    self.ctx.err(sp, "str(x) takes one argument");
                    return Err(());
                }
                let t = self.compile_expr(args[0], None)?;
                self.check_formattable(t, args[0].span(self.ctx.ast))?;
                let src = self.last_reg;
                let dst = self.new_reg(TY_STR);
                {
                    let (argv_off, argc) = self.pool_args(&[src]);
                    self.emit(
                        Op::CallNat {
                            nat: Nat::Str,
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
        // an own-package use binding (the intra-package import): the
        // name resolves through the TARGET module's fn — names are
        // package-unique, so the ordinary free-fn call lowers it, the
        // crossing predicate gating at the use site
        if let Some(target) = self.ctx.own_use_target(name) {
            if let Some(fnode) = self.ctx.fn_in(&target, name) {
                let from = self.ctx.cur_mod.clone();
                let vis = fnode.get(self.ctx.ast).vis();
                if !self.ctx.vis_crosses(&from, &target, vis) {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            target,
                            self.ctx.name(name),
                            self.ctx.vis_hint(name, &from, &target, vis)
                        ),
                    );
                    return Err(());
                }
                return self.compile_free_fn_call(name, generics, args, expected, sp);
            }
        }
        // used function: signature from the surface, a direct call to the
        // exporter's scope-qualified id. The per-file key IS the gate
        // (the per-file binding law): the name resolves only in the
        // file whose `use` bound it.
        if let Some(ef) = self.ctx.extern_fn(name).cloned() {
            // the host future lane (phase 4): an async host fn's call
            // mints the cold engine-woven frame over `__start`'s state
            // cell — the weave owns the call site
            if ef.is_async {
                if ef.host.is_some() {
                    return crate::lir::asyncfn::compile_host_async_call(
                        self, name, &ef, &args, expected, sp,
                    );
                }
                // the crossed rut-owned export (plan10 phase 3): an
                // ordinary Call into the exporter's start wrapper — the
                // wrapper IS the weave's call shape, the driven half
                // stays the exporter's woven body
                return crate::lir::asyncfn::compile_crossed_async_call(
                    self, name, &ef, &args, expected, sp,
                );
            }
            // the engine-backed sleep future: minting rides
            // the first `__sleep` call — the host set's `sleep` wrapper
            // is the only intended caller
            if name == sym::SLEEP_RAW {
                crate::lir::asyncfn::ensure_sleep_future(self.ctx)?;
            }
            // the structured-competition mints fire at the wrapper's
            // call, keyed on the answer types (compile-time only — the
            // decl rows stay concrete `opaque` wires). `__select2`'s
            // answers derive from the boxed arguments — the same source
            // the engine row reads at runtime (the sealed children) —
            // so the call spelling carries no type arguments;
            // `__select_all` spells its element answer at the call (a
            // cohort's uniformity is the caller's declaration, not
            // derivable past the box). The rows are matched by NAME
            // TEXT (not well-known symbols — the well-known table is
            // binary-format surface, pinned by the committed bundles):
            // the caller's interner binds the extern row and the call
            // from the same table, so the text compare is exact where
            // it runs.
            let row_name = self.ctx.name(name).to_string();
            if row_name == "__select2" {
                if !generics.is_empty() {
                    self.ctx.err(
                        sp,
                        "`__select2` takes no type arguments — the answers derive from the boxed futures",
                    );
                    return Err(());
                }
                let mut answers: Vec<TypeId> = Vec::new();
                for a in &args {
                    match self.sealed_answer_ty(*a) {
                        Some(t) => answers.push(t),
                        None => {
                            self.ctx.err(
                                sp,
                                "`__select2` takes two boxed futures (`opaque(f)`) — the typed surface is futures' `select2`",
                            );
                            return Err(());
                        }
                    }
                }
                if answers.len() != 2 {
                    self.ctx.err(
                        sp,
                        "`__select2` takes two boxed futures (`opaque(f)`) — the typed surface is futures' `select2`",
                    );
                    return Err(());
                }
                crate::lir::asyncfn::ensure_select_future(self.ctx, answers[0], answers[1], sp)?;
            } else if row_name == "__select_all" {
                if generics.len() != 1 {
                    self.ctx.err(
                        sp,
                        "`__select_all<T>` takes the cohort's answer type — the typed surface is futures' `select_all`",
                    );
                    return Err(());
                }
                let resolved: Vec<TypeId> =
                    generics.iter().map(|g| self.resolve_type_now(*g)).collect();
                crate::lir::asyncfn::ensure_select_all_future(self.ctx, resolved[0], sp)?;
            } else if ef.type_params > 0 {
                // the declared type parameters (the host-row type-param
                // law): the call spelling validates their count, the
                // mint rides the call, and the argv LEADS with one
                // linked type id per parameter — the wire row's
                // signature is unchanged (each id crosses as one u32).
                if generics.len() != ef.type_params as usize {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}` takes {} type argument{}, {} given",
                            self.ctx.name(name),
                            ef.type_params,
                            if ef.type_params == 1 { "" } else { "s" },
                            generics.len()
                        ),
                    );
                    return Err(());
                }
                let resolved: Vec<TypeId> =
                    generics.iter().map(|g| self.resolve_type_now(*g)).collect();
                if row_name == "__completer" {
                    // the completer's engine-backed frame mints at its
                    // call, keyed on the answer type
                    crate::lir::asyncfn::ensure_completer_future(self.ctx, resolved[0])?;
                }
            } else if !generics.is_empty() {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is a used fn and takes no type arguments",
                        self.ctx.name(name)
                    ),
                );
                return Err(());
            }
            if args.len() != ef.params.len() {
                self.ctx.err(
                    sp,
                    format!(
                        "call arity: {} args for {} params",
                        args.len(),
                        ef.params.len()
                    ),
                );
                return Err(());
            }
            let mut aregs = Vec::new();
            // the declared type parameters cross FIRST: one linked type
            // id per parameter, ahead of every value argument
            if ef.type_params > 0 {
                for g in &generics {
                    let t = self.resolve_type_now(*g);
                    let k = self.konst(ConstVal::TypeId(t));
                    let r = self.new_reg(TY_U32);
                    self.emit(
                        Op::Const {
                            dst: r,
                            k: k as u32,
                        },
                        sp.lo,
                    );
                    aregs.push(r);
                }
            }
            for (i, a) in args.iter().enumerate() {
                let t = self.compile_expr(*a, Some(ef.params[i]))?;
                if !self.widens_val(*a, t, ef.params[i]) {
                    self.ctx.err(
                        a.span(self.ctx.ast),
                        format!(
                            "argument {} is `{}`, `{}` expected",
                            i + 1,
                            self.ctx.type_name(t),
                            self.ctx.type_name(ef.params[i])
                        ),
                    );
                }
                aregs.push(self.last_reg);
            }
            let dst = if ef.ret == TY_NIL {
                None
            } else {
                Some(self.new_reg(ef.ret))
            };
            {
                let (argv_off, argc) = self.pool_args(&(aregs));
                self.emit(
                    Op::Call {
                        func: ef.func,
                        argv_off,
                        argc,
                        dst: opt_reg(dst),
                    },
                    sp.lo,
                );
            }
            return Ok(ef.ret);
        }
        // a used GENERIC fn (the linkable-structs phase): the body
        // lives per argument list in the owner — infer the type
        // arguments against the placeholder signature, mint the mirror
        // instantiation, and request the body. Per-file key = the gate.
        if let Some(gf) = self.ctx.extern_generic_fn(name).cloned() {
            return self.compile_extern_generic_fn_call(name, &gf, generics, args, expected, sp);
        }
        // builtin bytes type-call: `bytes(n)` zeroed
        if name == sym::BYTES {
            return self.compile_bytes_alloc(args, sp);
        }
        // the weak box's retired type-call spelling: construction is a
        // struct method now — `Weak.new(v)` (the Weak arm in
        // compile_static_call carries the semantics). The loud,
        // actionable diagnostic names the fix.
        if name == sym::WEAK {
            self.ctx.err(
                sp,
                "`Weak(v)` is not a function — construction is a struct method: `Weak::new(v)`",
            );
            return Err(());
        }
        // the local type-call spelling (`JsonI64(64)`) — REFUSED in the
        // CURRENT module: a struct has no call form (the newtype mint
        // died with the positional grammar, the v31 marker cut retired
        // `[constructor]`); construction is a struct method or a visible
        // record literal.
        if self.ctx.data_here(name).is_some() {
            self.ctx.err(sp, format!(
                "`{0}` is not callable — construct through a struct method (`{0}::new(..)`) or a record literal (`{0} {{ .. }}`) where every field is visible",
                self.ctx.name(name)
            ));
            return Err(());
        }
        // a used type's miss — a known name, a known fix: a braced
        // struct constructs through a struct method or a visible
        // record literal (no call form). An unknown name keeps the
        // ordinary miss below.
        // Per-file key = the gate.
        if self.ctx.extern_type(name).is_some() {
            self.ctx.err(sp, format!(
                "`{0}` is not callable — construct through a struct method (`{0}::new(..)`) or a record literal (`{0} {{ .. }}`) where every field is visible",
                self.ctx.name(name)
            ));
            return Err(());
        }
        let msg = self
            .ctx
            .builtin_spelling_err(name)
            .or_else(|| self.ctx.not_in_core_scope(name))
            .or_else(|| self.ctx.use_elsewhere_hint(name))
            .or_else(|| self.ctx.unbound_hint(name))
            .or_else(|| self.ctx.elsewhere_hint(name))
            .unwrap_or_else(|| format!("unknown function `{}`", self.ctx.name(name)));
        self.ctx.err(sp, msg);
        Err(())
    }

    /// The qualified CALL (`layout::column(..)`, two segments): the
    /// head names a child `mod` of the current module or of an
    /// ancestor; the leaf is that module's fn (the ordinary free-fn
    /// call),
    /// gated by the crossing predicate. `None` = the head is not a
    /// module — the caller's static-call form carries on.
    /// The cross-package head's refusal (positions, phase 3): a used
    /// package's name may head neither a value nor a type position —
    /// uses are the only cross-package door, and the diagnostic spells
    /// the exact `use` that opens it. `segs` is the receiver chain,
    /// `leaf` the trailing name (the method's, or the path's last).
    pub(crate) fn package_head_error(
        &mut self,
        segs: &[PathSeg],
        leaf: IdentId,
        sp: rut_lexer::span::Span,
    ) {
        let mut fix = String::new();
        for s in segs {
            fix.push_str(self.ctx.name(s.name.ident));
            fix.push_str("::");
        }
        self.ctx.err(
            sp,
            format!(
                "`{}` is a package, not a module — uses are the only cross-package door: `use {}{{ {} }}` first",
                self.ctx.name(segs[0].name.ident),
                fix,
                self.ctx.name(leaf)
            ),
        );
    }

    /// The unified qualified CALL (`layout::mk(3)`, `pkg::a::five()`,
    /// `a::c::Circle::area(..)`): `segs` is the receiver path, `name` the
    /// trailing member. The head names a child `mod` of the current
    /// module or of an ancestor (nearest scope wins; the unit's own
    /// pkg name names the root); each further segment walks child mods
    /// until one names a TYPE of the walked module — the static form
    /// (`Type::member(..)`) — or the walk exhausts and `name` is the
    /// leaf (a fn, or the module's type-call). Every crossing runs the
    /// visibility predicate. `None` = the head is not a module — the
    /// caller's ordinary arms carry on. `member_span` is the trailing
    /// member's name span (the static form's member-stage miss sits
    /// there).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn compile_qualified_call(
        &mut self,
        segs: &[PathSeg],
        name: IdentId,
        generics: &[TyRef],
        args: &[ExprRef],
        expected: Option<TypeId>,
        sp: rut_lexer::span::Span,
        member_span: rut_lexer::span::Span,
    ) -> Option<TcResult<TypeId>> {
        if segs.is_empty() || !segs[0].generics.is_empty() {
            return None; // generics on a non-module segment: not a mod path
        }
        let from = self.ctx.cur_mod.clone();
        let Some(mut m) = self.ctx.resolve_mod_head(&from, segs[0].name.ident) else {
            // the dep-module lane: a module a `use` bound (`use
            // calc::{ math }`) or a declared dep's pkg-name root —
            // `math::sqrt(x)` / `calc::math::sqrt(x)`
            return self.compile_dep_mod_call(segs, name, generics, args, expected, sp);
        };
        for (i, seg) in segs.iter().enumerate().skip(1) {
            // a child mod extends the walk
            if let Some((path, _vis)) = self
                .ctx
                .mods
                .scopes
                .get(&m)
                .and_then(|s| s.children.get(self.ctx.name(seg.name.ident)))
            {
                m = path.clone();
                continue;
            }
            // a non-mod segment ends the chain — only as the LAST
            // receiver segment, the walked module's static form
            // (`Type::member(..)`)
            if i != segs.len() - 1 {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is not a module under `{}` — only `mod` children extend a qualified path",
                        self.ctx.name(seg.name.ident),
                        m
                    ),
                );
                return Some(Err(()));
            }
            let vis = if let Some(d) = self.ctx.data_in(&m, seg.name.ident) {
                d.vis
            } else if let Some(e) = self.ctx.enum_in(&m, seg.name.ident) {
                e.vis
            } else {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is not declared in module `{m}` ({})",
                        self.ctx.name(seg.name.ident),
                        self.ctx.mods.display(&m),
                    ),
                );
                return Some(Err(()));
            };
            if !self.ctx.vis_crosses(&from, &m, vis) {
                self.ctx.err(
                    sp,
                    format!(
                        "`{m}.{}(..)` — {}",
                        self.ctx.name(seg.name.ident),
                        self.ctx.vis_hint(seg.name.ident, &from, &m, vis)
                    ),
                );
                return Some(Err(()));
            }
            return Some(self.compile_static_call(
                seg.name.ident,
                seg.generics.clone(),
                name,
                generics.to_vec(),
                args.to_vec(),
                expected,
                sp,
                // the walked type's segment, and the trailing member's
                seg.name.span,
                member_span,
            ));
        }
        // the whole receiver walked as mods: `name` is the leaf
        let found = self.ctx.fn_in(&m, name).is_some()
            || self.ctx.data_in(&m, name).is_some()
            || self.ctx.enum_in(&m, name).is_some()
            || self.ctx.const_in(&m, name).is_some();
        if !found {
            let msg = match self.ctx.decl_home(name) {
                Some(home) => format!(
                    "`{}` is not declared in module `{m}` ({}) — it lives in module `{home}`",
                    self.ctx.name(name),
                    self.ctx.mods.display(&m),
                ),
                None => format!(
                    "`{}` is not declared in module `{m}` ({})",
                    self.ctx.name(name),
                    self.ctx.mods.display(&m),
                ),
            };
            self.ctx.err(sp, msg);
            return Some(Err(()));
        }
        let vis_gate = |ctx: &Ctx, name: IdentId, vis: Vis| -> Option<String> {
            if ctx.vis_crosses(&from, &m, vis) {
                None
            } else {
                Some(format!(
                    "`{m}::{}` — {}",
                    ctx.name(name),
                    ctx.vis_hint(name, &from, &m, vis)
                ))
            }
        };
        if let Some(fnode) = self.ctx.fn_in(&m, name) {
            if let Some(msg) = vis_gate(self.ctx, name, fnode.get(self.ctx.ast).vis()) {
                self.ctx.err(sp, msg);
                return Some(Err(()));
            }
            // names are package-unique: the ordinary free-fn call
            let g = generics.to_vec();
            return Some(self.compile_free_fn_call(name, g, args.to_vec(), expected, sp));
        }
        if let Some(d) = self.ctx.data_in(&m, name) {
            if let Some(msg) = vis_gate(self.ctx, name, d.vis) {
                self.ctx.err(sp, msg);
                return Some(Err(()));
            }
            // the type-call miss — a struct has no call form
            self.ctx.err(sp, format!(
                "`{0}` is not callable — construct through a struct method (`{0}::new(..)`) or a record literal (`{0} {{ .. }}`) where every field is visible",
                self.ctx.name(name)
            ));
            return Some(Err(()));
        }
        if let Some(e) = self.ctx.enum_in(&m, name) {
            if let Some(msg) = vis_gate(self.ctx, name, e.vis) {
                self.ctx.err(sp, msg);
                return Some(Err(()));
            }
            self.ctx.err(
                sp,
                format!(
                    "`{}` is an enum — construct a member: `{}.Member`",
                    self.ctx.name(name),
                    self.ctx.name(name)
                ),
            );
            return Some(Err(()));
        }
        // a module const is a constant, not a callable
        if self.ctx.const_in(&m, name).is_some() {
            if let Some((_, _, _, lvis)) = self.ctx.const_in(&m, name) {
                if let Some(msg) = vis_gate(self.ctx, name, lvis) {
                    self.ctx.err(sp, msg);
                    return Some(Err(()));
                }
            }
            self.ctx.err(
                sp,
                format!(
                    "`{}` is a constant — it takes no arguments",
                    self.ctx.name(name)
                ),
            );
            return Some(Err(()));
        }
        None
    }

    /// The dep-module call lane (`math::sqrt(x)`, `calc::math::sqrt(x)`):
    /// the head names a module of a dep — either a module THIS file's
    /// `use` bound (`use calc::{ math }`) or the pkg-name root of a
    /// declared tree-carrying dep (ambient). Interior segments walk
    /// `pub mod` children; the leaf compiles as the module's exported
    /// fn (a concrete row, or a generic row's mirror instantiation).
    /// `None` = the head names no dep module (the caller's ladder
    /// carries on — the used-pkg refusal stays that ladder's own).
    fn compile_dep_mod_call(
        &mut self,
        segs: &[PathSeg],
        name: IdentId,
        generics: &[TyRef],
        args: &[ExprRef],
        expected: Option<TypeId>,
        sp: rut_lexer::span::Span,
    ) -> Option<TcResult<TypeId>> {
        // the manifest gate rides FIRST: a qualified `core::reflect::..`
        // head with no `use` line is the same per-pkg gate the use
        // lines answer — the walk never sees the module
        if let Some(msg) = self
            .ctx
            .reflect_qualified_gate(segs[0].name.ident, &segs[1..])
        {
            self.ctx.err(sp, msg);
            return Some(Err(()));
        }
        let mut m = self.ctx.extern_mod(segs[0].name.ident)?;
        // the qualified spelling folds exactly like the bare one
        // (`core::ty::is_same_type<T, U>(..)`)
        if let Some(r) = self.fold_is_same_type(name, generics, sp) {
            return Some(r);
        }
        let walked = |up_to: usize| -> String {
            segs[..up_to]
                .iter()
                .map(|s| self.ctx.name(s.name.ident).to_string())
                .collect::<Vec<_>>()
                .join("::")
        };
        for (i, seg) in segs.iter().enumerate().skip(1) {
            match m.children.get(&seg.name.ident).cloned() {
                Some(child) => m = child,
                None => {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}` is not a module of `{}` — only `pub mod` children extend a dep module path",
                            self.ctx.name(seg.name.ident),
                            walked(i)
                        ),
                    );
                    return Some(Err(()));
                }
            }
        }
        let path = walked(segs.len());
        if let Some(ef) = m.fns.get(&name).cloned() {
            // the async rows ride the same weaves the free-call lane
            // runs (a host future, or a crossed woven export)
            if ef.is_async {
                if ef.host.is_some() {
                    return Some(crate::lir::asyncfn::compile_host_async_call(
                        self, name, &ef, args, expected, sp,
                    ));
                }
                return Some(crate::lir::asyncfn::compile_crossed_async_call(
                    self, name, &ef, args, expected, sp,
                ));
            }
            if !generics.is_empty() {
                self.ctx.err(
                    sp,
                    format!("`{path}::{}` takes no type arguments", self.ctx.name(name)),
                );
                return Some(Err(()));
            }
            if args.len() != ef.params.len() {
                self.ctx.err(
                    sp,
                    format!(
                        "call arity: {} args for {} params",
                        args.len(),
                        ef.params.len()
                    ),
                );
                return Some(Err(()));
            }
            let mut aregs = Vec::new();
            for (i, a) in args.iter().enumerate() {
                let t = match self.compile_expr(*a, Some(ef.params[i])) {
                    Ok(t) => t,
                    Err(()) => return Some(Err(())),
                };
                if !self.widens(t, ef.params[i]) {
                    self.ctx.err(
                        a.span(self.ctx.ast),
                        format!(
                            "argument {} is `{}`, `{}` expected",
                            i + 1,
                            self.ctx.type_name(t),
                            self.ctx.type_name(ef.params[i])
                        ),
                    );
                }
                aregs.push(self.last_reg);
            }
            let dst = if ef.ret == TY_NIL {
                None
            } else {
                Some(self.new_reg(ef.ret))
            };
            {
                let (argv_off, argc) = self.pool_args(&aregs);
                self.emit(
                    Op::Call {
                        func: ef.func,
                        argv_off,
                        argc,
                        dst: opt_reg(dst),
                    },
                    sp.lo,
                );
            }
            return Some(Ok(ef.ret));
        }
        if let Some(gf) = m.generic_fns.get(&name).cloned() {
            // the mirror mint reads the PER-FILE generic table for the
            // owner-side body request — bind the row here (idempotent)
            // so the stub's body is requested from the owner
            let site = self.ctx.cur_mod.clone();
            self.ctx.add_extern_generic_fn(
                &site,
                name,
                gf.owner.clone(),
                gf.params.clone(),
                gf.args.clone(),
                gf.ret,
            );
            return Some(self.compile_extern_generic_fn_call(
                name,
                &gf,
                generics.to_vec(),
                args.to_vec(),
                expected,
                sp,
            ));
        }
        if m.consts.contains_key(&name) {
            self.ctx.err(
                sp,
                format!(
                    "`{path}::{}` is a constant — it takes no arguments",
                    self.ctx.name(name)
                ),
            );
            return Some(Err(()));
        }
        self.ctx.err(
            sp,
            format!(
                "`{}` is not exported by the dep module `{path}` — its surface is `pub` names only",
                self.ctx.name(name)
            ),
        );
        Some(Err(()))
    }

    /// Implicit widening — exact > interface-typed when the concrete
    /// type's DECLARATION names the interface (the head clause). The
    /// boundary reads the declaration, never re-searches the member set;
    /// the admitted pair records the itable fill demand. Same-type
    /// always widens.
    /// Are `a` and `b` both `#<param>` placeholder rows of the same
    /// spelling? (The template law's identity — see `widens`.)
    pub(crate) fn same_template_row(&self, a: TypeId, b: TypeId) -> bool {
        a != b
            && self.ctx.ty_is_placeholder(a)
            && self.ctx.ty_is_placeholder(b)
            && self.ctx.type_name(a) == self.ctx.type_name(b)
    }

    pub(crate) fn widens(&mut self, from: TypeId, to: TypeId) -> bool {
        if from == to {
            return true;
        }
        // the poison law: a failing resolution answers `TY_ERR` (the
        // row minted beside its diagnostic), and its cause is already
        // on the diag list — the poison widens from and to anything,
        // so the failure diagnoses once instead of cascading a false
        // mismatch at every boundary it touches
        if matches!(self.ctx.types.kind(from), TyKind::Err)
            || matches!(self.ctx.types.kind(to), TyKind::Err)
        {
            return true;
        }
        // the template law (v22): two `#<param>` placeholder rows of the
        // same spelling are ONE parameter — the template window's compile
        // resolves the same generic through several envs, and equal
        // spellings dedup to one row unless an env minted its own; the
        // placeholder's identity IS its name
        if self.same_template_row(from, to) {
            return true;
        }
        // mirrors of one owner-anchored instantiation unify at link —
        // the checker treats the keys as the identity they compile to
        if self.ctx.same_instantiation(from, to) {
            return true;
        }
        // equal TUPLE shapes are one shape: a dep surface's ret row and
        // the consumer's own annotation may be minted in different scope
        // blocks (and a carried surface row may be NAME-ONLY — its field
        // list did not cross). The tuple's spelling — its element types
        // in order — is the identity, exactly as the link's layout law
        // speaks it.
        if self.ctx.type_name(from).starts_with('(') && self.tuple_widenable(from, to) {
            return true;
        }
        if let TyKind::IfaceObj { iface_id } = self.ctx.types.kind(to).clone() {
            if self.ctx.declares_impl(from, iface_id) {
                return true;
            }
            let msg = self.ctx.impl_refusal(from, iface_id);
            self.ctx
                .err(rut_lexer::span::Span::new(self.span, self.span), msg);
            return false;
        }
        false
    }

    /// A tuple (or an optional-wrapped tuple) widens when each field has
    /// the SAME spelling: equality by structure (a carried row may be
    /// NAME-ONLY) and nested / `?`-wrapped tuples recurse. There is NO
    /// implicit `T -> ?T` step INSIDE a tuple's fields — tuple fields are
    /// stored raw, and the slot-coercion lane emits no element-wise
    /// `MakeOpt`; `?T -> T` is the explicit-assert law's (`!`) in any
    /// case. The `Opt`-to-`Opt` arm recurses only because both sides
    /// already carry the optionality.
    fn tuple_widenable(&self, from: TypeId, to: TypeId) -> bool {
        if from == to || self.ctx.spells_same(from, to) {
            return true;
        }
        let name_only = |t: TypeId| matches!(self.ctx.types.kind(t), TyKind::Data { fields } if fields.is_empty());
        if self.ctx.type_name(from) == self.ctx.type_name(to) && (name_only(from) || name_only(to))
        {
            return true;
        }
        match (
            self.ctx.types.kind(from).clone(),
            self.ctx.types.kind(to).clone(),
        ) {
            (TyKind::Opt { elem: a }, TyKind::Opt { elem: b }) => self.tuple_widenable(a, b),
            // NO per-element (or outer) implicit `T -> ?T` step for
            // tuples: the slot-coercion lane has no element-wise
            // `MakeOpt` codegen, so accepting it would hand the VM a
            // plain cell where an optional box is expected. The tuple
            // widens only with identical element spellings (equal-shape
            // unification and the name-only carry still apply).
            (TyKind::Data { fields: a }, TyKind::Data { fields: b })
                if self.ctx.type_name(from).starts_with('(')
                    && self.ctx.type_name(to).starts_with('(')
                    && a.len() == b.len() =>
            {
                a.iter()
                    .zip(b.iter())
                    .all(|(x, y)| self.tuple_widenable(x.ty, y.ty))
            }
            _ => false,
        }
    }

    /// The value-position widening: [`Self::widens`] plus the
    /// BOXED-TO-BOXED pass. A trait-typed VALUE (`width: Readable<f64>`,
    /// already boxed at its binding) flowing into a DIFFERENT trait's
    /// slot (`set<T>(s: Writable<T>, ..)`) finds no inherent members on
    /// the box — the plain check refuses — but the value is not
    /// anonymous: origin counting pinned its concrete origin at the
    /// boxing site. The pass re-binds through that origin: conformance
    /// re-checks there (the write-side law answers with a span — an
    /// origin whose declaration does not name the target refuses), and
    /// the itable fill demands at the ORIGIN's row — the row the
    /// payload cell carries at runtime, exactly what the callee's
    /// dynamic dispatch reads. This is the fill/dispatch identity law:
    /// a fill recorded against one row (the box) while the dispatch
    /// reads another (the payload) is the trap shape — the demand must
    /// land on the dispatch's row. A value with no tracked origin (a
    /// merge of boxes, an untracked arrival) proves nothing: the honest
    /// structural refusal. `node` names the value expression; the bare
    /// path carries its binding's origins.
    pub(crate) fn widens_val(&mut self, node: ExprRef, from: TypeId, to: TypeId) -> bool {
        if from == to {
            return true;
        }
        // the poison law (see `widens`): one honest failure, never a
        // cascade — checked before the boxed pass so a poison side
        // never runs a satisfaction check of its own
        if matches!(self.ctx.types.kind(from), TyKind::Err)
            || matches!(self.ctx.types.kind(to), TyKind::Err)
        {
            return true;
        }
        if self.same_template_row(from, to) {
            return true;
        }
        if self.ctx.same_instantiation(from, to) {
            return true;
        }
        if matches!(self.ctx.types.kind(from), TyKind::IfaceObj { .. }) {
            if matches!(self.ctx.types.kind(to), TyKind::IfaceObj { .. }) {
                if let TyKind::IfaceObj { iface_id: from_if } = self.ctx.types.kind(from).clone() {
                    if let TyKind::IfaceObj { iface_id: to_if } = self.ctx.types.kind(to).clone() {
                        if from_if != to_if {
                            return self.widen_boxed(node, from, to_if);
                        }
                        // same base, different rows: the member sets are
                        // spelled per instantiation — the plain check's
                        // structural answer
                    }
                }
            } else {
                // the origin-directed unbox: the value's tracked origin
                // names the concrete target exactly — the slot already
                // carries that row's cell (a box is representational),
                // so the static bind through the origin answers. A
                // merged origin set pins no single row: refuse.
                let origins = self.origins_of_expr(node);
                if origins.len() == 1 && origins[0] == to {
                    return true;
                }
            }
        }
        self.widens(from, to)
    }

    /// The boxed pass behind [`Self::widens_val`].
    fn widen_boxed(&mut self, node: ExprRef, from: TypeId, to_if: u32) -> bool {
        let origins = self.origins_of_expr(node);
        let sp = rut_lexer::span::Span::new(self.span, self.span);
        if origins.is_empty() {
            self.ctx.err(sp, format!(
                "`{}` does not implement `{}` — the value's concrete origin is untracked (the origin law)",
                self.ctx.type_name(from),
                self.ctx.iface_base_name(to_if),
            ));
            return false;
        }
        let mut first_err: Option<String> = None;
        for &origin in &origins {
            if !self.ctx.declares_impl(origin, to_if) && first_err.is_none() {
                first_err = Some(self.ctx.impl_refusal(origin, to_if));
            }
        }
        if let Some(msg) = first_err {
            self.ctx.err(sp, msg);
            return false;
        }
        // no fill demand here — the declared-fill table is complete at
        // the declarations and instantiations, and `declares_impl`'s
        // read above kept the proven origin's pair recorded
        true
    }

    /// The origin set of a VALUE EXPRESSION (origin counting): a bare
    /// path carries its binding's origins; anything else is untracked.
    fn origins_of_expr(&self, node: ExprRef) -> Vec<TypeId> {
        match node {
            ExprRef::Path(ph) if ph.get(self.ctx.ast).segs.len() == 1 => {
                self.origins_of(ph.get(self.ctx.ast).segs[0].name.ident)
            }
            _ => Vec::new(),
        }
    }

    /// Identity-sensitive type equality for the assignment checks: the
    /// ordinary id compare, plus the owner-anchored mirrors (distinct
    /// ids pre-link, one row at link).
    pub(crate) fn same_ty(&self, a: TypeId, b: TypeId) -> bool {
        self.ctx.same_instantiation(a, b)
    }
}
