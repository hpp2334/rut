//! Calls and member resolution: builtin/free-fn/method/static dispatch,
//! generic instantiation by unification, the
//! vtable-always rule for trait members, trait-typed receivers, and field reads.

use super::*;
use crate::check::TcResult;
use rut_ir::sym;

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
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let _ = node;
        // fn-typed local call: `f(x)` where f is a param/local of fn type
        if let ExprRef::Path(cph) = callee {
            let segs = cph.get(self.ctx.ast()).segs.clone();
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
            let n = ch.get(self.ctx.ast());
            (n.callee, n.args.clone())
        };
        if args.len() != 1 {
            return None;
        }
        let ExprRef::Path(ph) = callee else {
            return None;
        };
        let segs = ph.get(self.ctx.ast()).segs.clone();
        if segs.len() != 1 || segs[0].name.ident != sym::OPAQUE {
            return None;
        }
        let ExprRef::Path(ih) = args[0] else {
            return None;
        };
        let isegs = ih.get(self.ctx.ast()).segs.clone();
        if isegs.len() != 1 || !isegs[0].generics.is_empty() {
            return None;
        }
        let t = self.lookup(isegs[0].name.ident)?.ty;
        self.future_answer_ty(t)
    }

    /// The `Future<E>` answer behind `t`: an array's element first (the
    /// cohort spelling), then — for a MINTED weave's Future row — the
    /// minting frame's own ANSWER lane, then the `Future<E>` elem keying
    /// (`mk_future`'s own record). The mint lane answers first because
    /// the runtime derive reads the child FRAME's answer lane: the
    /// Future struct's `h` box erases the element, so same-spelling
    /// composite rows share one structurally-deduped Future row whose
    /// `future_elems` entry is last-writer-wins (a seed-mounted row's
    /// substitution can overwrite the mint's composite) — the mint
    /// record is the id the runtime will actually see.
    fn future_answer_ty(&self, t: TypeId) -> Option<TypeId> {
        match self.ctx.types.kind(t) {
            TyKind::Array { elem } => self.future_answer_ty(*elem),
            _ => {
                if let Some(frame) = self.ctx.mint.frame_of_fut(t) {
                    if let Some(lane) = self.mint_answer_lane(frame) {
                        return Some(lane);
                    }
                }
                self.ctx.future_elems.get(&t).copied()
            }
        }
    }

    /// A minted frame's ANSWER lane — the composite the mint laid in the
    /// frame's fixed answer field (the same mechanical read the engine's
    /// `answer_ty_of` performs at runtime).
    fn mint_answer_lane(&self, frame: TypeId) -> Option<TypeId> {
        match self.ctx.types.kind(frame) {
            TyKind::AsyncFrame { fields, .. } => fields
                .get(rut_ir::async_frame::ANSWER_FIELD as usize)
                .map(|f| f.ty),
            _ => None,
        }
    }

    /// The static type question's call-site fold (`builtin::ty::is_same_type`):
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
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        if name != sym::IS_SAME_TYPE {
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
            sp,
        );
        self.mark_cond_fold(dst, bits);
        Some(Ok(TY_BOOL))
    }

    pub(crate) fn finish_call_fn(
        &mut self,
        freg: u16,
        args: Vec<ExprRef>,
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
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
                    self.ctx.at_any(a.any()),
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
                sp,
            );
        }
        Ok(ret)
    }

    pub(crate) fn compile_path_call(
        &mut self,
        segs: Vec<PathSeg>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        if segs.len() == 2 {
            // the qualified call (`layout::mk(..)`) rides FIRST: the
            // head names a child mod of the current module or of an
            // ancestor. `None` falls to the static-call form
            // (`Type::member(..)`) — the type/enum/namespace lane.
            if let Some(r) = self.compile_qualified_call(
                &segs[..1],
                segs[1].name.ident,
                segs[1].name,
                &segs[1].generics,
                &args,
                expected,
                sp,
                self.ctx.name_at(segs[1].name),
            ) {
                return r;
            }
            let base = segs[0].name.ident;
            let member = segs[1].name.ident;
            // a used package's name as the head: uses are the only
            // cross-package door — the diagnostic names the use fix
            if self.ctx.used_pkgs.contains(self.ctx.spelling(segs[0].name)) {
                self.package_head_error(&segs[..1], segs[1].name, sp);
                return Err(());
            }
            // the static head is a bare type name: it resolves in the
            // current module (phase 3). A type of another module names
            // its qualified spelling.
            if let Some(home) = self.ctx.type_home(base) {
                if home != self.ctx.cur_mod {
                    let home_key = self.ctx.mods.key(home);
                    let q = home_key.replace('/', "::");
                    let prefix = if q.is_empty() {
                        String::new()
                    } else {
                        format!("{q}::")
                    };
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}` is declared in module `{home_key}` ({}) — bind it with `use {q}::{{ {} }}` (or qualify: `{}{}::{}`(..))",
                            self.ctx.spelling(segs[0].name),
                            self.ctx.mods.display(home),
                            self.ctx.spelling(segs[0].name),
                            prefix,
                            self.ctx.spelling(segs[0].name),
                            self.ctx.spelling(segs[1].name),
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
                if let Some(&concrete) = self
                    .subst
                    .iter()
                    .find(|(n, _)| n.id == base)
                    .map(|(_, t)| t)
                {
                    let ifaces = self.iface_bounds.get(&base).cloned();
                    return self.compile_bound_param_static_call(
                        concrete,
                        ifaces,
                        member,
                        segs[1].name,
                        args,
                        expected,
                        sp,
                    );
                }
            }
            let base_generics = segs[0].generics.clone();
            let member_generics = segs[1].generics.clone();
            return self.compile_static_call(
                base,
                segs[0].name,
                base_generics,
                member,
                segs[1].name,
                member_generics,
                args,
                expected,
                sp,
                // each stage's miss at its own segment's name span
                self.ctx.name_at(segs[0].name),
                self.ctx.name_at(segs[1].name),
            );
        }
        if segs.len() >= 3 {
            // `pkg::a::Type::member(..)` — the unified mod walk, then the
            // leaf or the static form on the walked module's type
            if let Some(r) = self.compile_qualified_call(
                &segs[..segs.len() - 1],
                segs[segs.len() - 1].name.ident,
                segs[segs.len() - 1].name,
                &segs[segs.len() - 1].generics,
                &args,
                expected,
                sp,
                self.ctx.name_at(segs[segs.len() - 1].name),
            ) {
                return r;
            }
            if self.ctx.used_pkgs.contains(self.ctx.spelling(segs[0].name)) {
                self.package_head_error(&segs[..segs.len() - 1], segs[segs.len() - 1].name, sp);
                return Err(());
            }
            self.ctx.err(
                sp,
                format!(
                    "unknown call path `{}` — calls go through a module (`mod::fn(..)`) or a type (`Type::member(..)`)",
                    segs.iter().map(|s| self.ctx.spelling(s.name).to_string()).collect::<Vec<_>>().join("::")
                ),
            );
            return Err(());
        }
        let src_name = segs[0].name;
        let name = src_name.ident;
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
            // a local bodyless intrinsic fn (the engine package's own
            // source calling its engine rows, e.g. `builtin::reflect`)
            // lowers from the table/host lane — never the bodyless stub.
            let local_intrinsic = self.ctx.fn_nodes.iter().any(|(n, h)| {
                n.id == name && h.get(self.ctx.files).linkage() == rut_ast::Linkage::Intrinsic
            });
            if local_intrinsic {
                if let Some(r) = self.lower_intrinsic_free(name, &args, sp) {
                    return r;
                }
            }
            return self.compile_free_fn_call(src_name, generics, args, expected, sp);
        }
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
                // An interface object seals too — the box records the
                // object's spelling (the reflect plan's seal amendment:
                // `Value::of(c: J)` rides this lane, and the typed
                // readers resolve the seal to the payload cell's exact
                // type; the old refusal died with the only exception it
                // kept, the engine-woven Future).
                if args.len() != 1 {
                    self.ctx.err(sp, "opaque(v) takes one value");
                    return Err(());
                }
                let t = self.compile_expr(args[0], None)?;
                let src = self.last_reg;
                let dst = self.new_reg(TY_OPAQUE);
                self.emit(
                    Op::Box {
                        dst,
                        val: src,
                        ty: t,
                    },
                    sp,
                );
                return Ok(TY_OPAQUE);
            }
            sym::UNOPAQUE => {
                // `unopaque<T>(b)`: the erasure box's inverse — the typed
                // recovery. Where `downcast<T>` is the checked `?T` (a
                // mismatch is `nil`), `unopaque<T>` is the bad-cast lane:
                // a box whose runtime type is not `T` traps `BadUnbox`
                // naming both types (`Op::Unbox` is the runtime half; the
                // compiler guards what it can know). The recovery is the
                // seal's EXACT inversion: a box sealed as an interface
                // object recovers by its own spelling (`unopaque<Shape>`
                // on a `Shape`-sealed box matches; the typed readers'
                // effective-type resolution is `get<T>`'s, not this
                // lane's). Every other mismatch is a runtime fact — the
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
                    sp,
                );
                return Ok(want);
            }
            sym::STR => {
                if args.len() != 1 {
                    self.ctx.err(sp, "str(x) takes one argument");
                    return Err(());
                }
                let t = self.compile_expr(args[0], None)?;
                self.check_formattable(t, self.ctx.at_any(args[0].any()))?;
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
                        sp,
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
            if let Some(fnode) = self.ctx.fn_in(target, name) {
                let from = self.ctx.cur_mod;
                let vis = fnode.get(self.ctx.files).vis();
                if !self.ctx.vis_crosses(from, target, vis) {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.ctx.mods.key(target),
                            self.ctx.spelling(src_name),
                            self.ctx
                                .vis_hint(self.ctx.spelling(src_name), from, target, vis)
                        ),
                    );
                    return Err(());
                }
                return self.compile_free_fn_call(src_name, generics, args, expected, sp);
            }
        }
        // used function: the ONE call lane (the compile law) — the
        // row's `(params, ret)` from the exports, the bodyless thunk
        // inst ensured, the args type-checked against the value
        // signature, one linked type id per declared type parameter
        // prepended, `Op::Call` at the thunk. A consumer call passes
        // the packed `(row_scope, local)`; the boot join binds it
        // through the thunk's `host`.
        if let Some(ef) = self.ctx.extern_fn(name).cloned() {
            return self.compile_extern_call(name, &ef, generics, args, expected, sp);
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
                self.ctx.spelling(src_name)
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
                self.ctx.spelling(src_name)
            ));
            return Err(());
        }
        let msg = self
            .ctx
            .builtin_spelling_err(src_name)
            .or_else(|| self.ctx.not_in_prelude_scope(src_name))
            .or_else(|| self.ctx.use_elsewhere_hint(src_name))
            .or_else(|| self.ctx.unbound_hint(src_name))
            .or_else(|| self.ctx.elsewhere_hint(src_name))
            .unwrap_or_else(|| format!("unknown function `{}`", self.ctx.spelling(src_name)));
        self.ctx.err(sp, msg);
        Err(())
    }

    /// The ONE call lane for a host row or any other used fn (the
    /// compile law): resolve the row's `(params, ret)`, the v36
    /// intrinsic gate, the host future's async split, the engine-backed
    /// mints keyed on the row's own registration name, the arity and
    /// type-parameter checks, one linked type id per declared type
    /// parameter prepended to the argv, and `Op::Call` at the thunk.
    /// A local call passes the unit-local fid; a consumer call the
    /// packed `(row_scope, local)` — the boot join binds both through
    /// the thunk's `host`.
    pub(crate) fn compile_extern_call(
        &mut self,
        name: IdentId,
        ef: &crate::check::ExternFn,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // the v36 linkage flag: a used intrinsic free fn lowers from
        // the compiler's one-home table
        if ef.is_intrinsic {
            if let Some(r) = self.lower_intrinsic_free(name, &args, sp) {
                return r;
            }
            self.ctx
                .err(sp, format!("`{}` has no intrinsic lowering", ef.name.text));
            return Err(());
        }
        // the host future lane (phase 4): an async host fn's call
        // mints the cold engine-woven frame over `__start`'s state
        // cell — the weave owns the call site
        if ef.is_async {
            if ef.host.is_some() {
                return crate::lir::asyncfn::compile_host_async_call(
                    self, name, ef, &args, expected, sp,
                );
            }
            // the crossed rut-owned export (plan10 phase 3): an
            // ordinary Call into the exporter's start wrapper — the
            // wrapper IS the weave's call shape, the driven half
            // stays the exporter's woven body
            return crate::lir::asyncfn::compile_crossed_async_call(
                self, name, ef, &args, expected, sp,
            );
        }
        // the engine-backed mints fire at the raw rows' call sites,
        // keyed on the CALLED row's own registration name (`ef.host` —
        // e.g. `futures::__sleep`): the mint derives `{host}_yield` +
        // `{host}_yield.wrap` from it directly. No package name is
        // hard-coded in the compiler — the row declares itself.
        let host = ef.host.as_deref();
        if name == sym::SLEEP_RAW {
            if let Some(host) = host {
                crate::lir::asyncfn::ensure_sleep_future(self.ctx, host)?;
            }
        }
        // the structured-competition mints fire at the wrapper's
        // call, keyed on the answer types (compile-time only — the
        // decl rows stay concrete `opaque` wires). `__select2`'s
        // answers derive from the boxed arguments — the same source
        // the engine row reads at runtime (the sealed children) —
        // so the call spelling carries no type arguments;
        // `__select_all` spells its element answer at the call (a
        // cohort's uniformity is the caller's declaration, not
        // derivable past the box). The rows match by well-known id
        // — the same lane `sym::SLEEP_RAW` uses: the caller's
        // interner binds the extern row and the call from the same
        // table, so the id compare is exact where it runs.
        if name == sym::SELECT2_RAW {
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
            if let Some(host) = host {
                crate::lir::asyncfn::ensure_select_future(
                    self.ctx, host, answers[0], answers[1], sp,
                )?;
            }
        } else if name == sym::SELECT_ALL_RAW {
            if generics.len() != 1 {
                self.ctx.err(
                    sp,
                    "`__select_all<T>` takes the cohort's answer type — the typed surface is futures' `select_all`",
                );
                return Err(());
            }
            let resolved: Vec<TypeId> =
                generics.iter().map(|g| self.resolve_type_now(*g)).collect();
            if let Some(host) = host {
                crate::lir::asyncfn::ensure_select_all_future(self.ctx, host, resolved[0], sp)?;
            }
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
                        ef.name.text,
                        ef.type_params,
                        if ef.type_params == 1 { "" } else { "s" },
                        generics.len()
                    ),
                );
                return Err(());
            }
            let resolved: Vec<TypeId> =
                generics.iter().map(|g| self.resolve_type_now(*g)).collect();
            if name == sym::COMPLETER_RAW {
                // the completer's engine-backed frame mints at its
                // call, keyed on the answer type and the row's own
                // registration name
                if let Some(host) = host {
                    crate::lir::asyncfn::ensure_completer_future(self.ctx, host, resolved[0])?;
                }
            }
        } else if !generics.is_empty() {
            self.ctx.err(
                sp,
                format!(
                    "`{}` is a used fn and takes no type arguments",
                    ef.name.text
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
                    sp,
                );
                aregs.push(r);
            }
        }
        for (i, a) in args.iter().enumerate() {
            let t = self.compile_expr(*a, Some(ef.params[i]))?;
            if !self.widens_val(*a, t, ef.params[i]) {
                self.ctx.err(
                    self.ctx.at_any(a.any()),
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
                sp,
            );
        }
        Ok(ef.ret)
    }

    /// The LOCAL host row as the extern-call row (the compile law's
    /// own-package arm): the row lowers through
    /// [`crate::host::row_of`] — the one row-lowering every lane
    /// shares — the wire signature registers in `ctx.host_row_sigs`
    /// (idempotent beside the unit lay), the bodyless thunk inst
    /// ensures (the SAME key the lay used — one fid), and the
    /// `ExternFn` carries the local fid so the call emits `Op::Call`
    /// at the unit-local thunk. A call from another module of the
    /// owning package rides this lane through the own-use free-fn
    /// route.
    pub(crate) fn local_host_extern(
        &mut self,
        name: IdentId,
        node: InFile<Handle<FnNode>>,
        _sp: ModuleFileSpan,
    ) -> TcResult<crate::check::ExternFn> {
        // the row's module is the declaring item's node's segments
        // (`ModuleTree::segments` — empty at the root, the unit lay's
        // same attribution)
        let module = self.ctx.mod_of(node.span(self.ctx.files));
        let segments = self.ctx.mods.segments(module);
        let row = match crate::host::row_of(
            self.ctx.files,
            node.file,
            self.ctx.files.ast(node.file),
            &segments,
            node.value,
        ) {
            Ok(r) => r,
            Err((rsp, msg)) => {
                self.ctx.err(rsp, msg);
                return Err(());
            }
        };
        // the routed node IS the called name (the caller found it by
        // name) — the row's own name answers it
        let node_name = node.get(self.ctx.files).name;
        debug_assert_eq!(node_name.ident, name, "the routed node names the call");
        debug_assert_eq!(
            row.name,
            // the row's own name, spelled against ITS file's text
            self.ctx.files.text(InFile::new(node.file, node_name.span))
        );
        // the registration spelling: the bare half of this unit's
        // mount key prefixes the row's own path-qualified name
        let full = row.full_name(self.ctx.own_spec.pkg());
        let id = self.ctx.intern(&full);
        // the row resolves ONCE per lane here too — idempotent
        // interning (L5c): the unit lay resolved the same shapes
        // already, so these land on the same rows
        let sig = (
            row.params.iter().map(|s| self.ctx.shape_ty(s)).collect(),
            self.ctx.shape_ty(&row.ret),
        );
        self.ctx
            .host_row_sigs
            .insert(full.clone().into_boxed_str(), sig.clone());
        let fid = self.ctx.ensure_inst(crate::check::Inst {
            key: crate::check::FnKey::HostThunk(rut_ir::Name::new(id, full.clone())),
            subst: vec![],
            iface_origins: vec![],
        });
        Ok(crate::check::ExternFn {
            // the row's own name, spelled against ITS file's text (the
            // decl may live in another module than this call)
            name: rut_ir::Name::new(
                node_name.ident,
                self.ctx.files.text(InFile::new(node.file, node_name.span)),
            ),
            func: fid,
            // the checker-facing signature is the VALUE parameters:
            // the leading `u32` per declared type parameter is the
            // compiler's own lane (the call site prepends the ids)
            params: sig.0[row.type_params..].to_vec(),
            ret: sig.1,
            is_async: row.is_async,
            host: Some(full),
            type_params: row.type_params as u32,
            is_intrinsic: false,
        })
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
        leaf: rut_ast::Name,
        sp: ModuleFileSpan,
    ) {
        let mut fix = String::new();
        for s in segs {
            fix.push_str(self.ctx.spelling(s.name));
            fix.push_str("::");
        }
        self.ctx.err(
            sp,
            format!(
                "`{}` is a package, not a module — uses are the only cross-package door: `use {}{{ {} }}` first",
                self.ctx.spelling(segs[0].name),
                fix,
                self.ctx.spelling(leaf)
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
        member_name: rut_ast::Name,
        generics: &[TyRef],
        args: &[ExprRef],
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
        member_span: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        if segs.is_empty() || !segs[0].generics.is_empty() {
            return None; // generics on a non-module segment: not a mod path
        }
        let from = self.ctx.cur_mod;
        let Some(mut m) = self.ctx.resolve_mod_head(from, segs[0].name) else {
            // the dep-module lane: a module a `use` bound (`use
            // calc::{ math }`) or a declared dep's pkg-name root —
            // `math::sqrt(x)` / `calc::math::sqrt(x)`
            return self.compile_dep_mod_call(segs, name, generics, args, expected, sp);
        };
        for (i, seg) in segs.iter().enumerate().skip(1) {
            // a child mod extends the walk
            if let Some((child, _)) = self.ctx.mods.child(m, self.ctx.spelling(seg.name)) {
                m = child;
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
                        self.ctx.spelling(seg.name),
                        self.ctx.mods.key(m)
                    ),
                );
                return Some(Err(()));
            }
            let vis = if let Some(d) = self.ctx.data_in(m, seg.name.ident) {
                d.vis
            } else if let Some(e) = self.ctx.enum_in(m, seg.name.ident) {
                e.vis
            } else {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is not declared in module `{}` ({})",
                        self.ctx.spelling(seg.name),
                        self.ctx.mods.key(m),
                        self.ctx.mods.display(m),
                    ),
                );
                return Some(Err(()));
            };
            if !self.ctx.vis_crosses(from, m, vis) {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}.{}(..)` — {}",
                        self.ctx.mods.key(m),
                        self.ctx.spelling(seg.name),
                        self.ctx.vis_hint(self.ctx.spelling(seg.name), from, m, vis)
                    ),
                );
                return Some(Err(()));
            }
            return Some(self.compile_static_call(
                seg.name.ident,
                seg.name,
                seg.generics.clone(),
                name,
                member_name,
                generics.to_vec(),
                args.to_vec(),
                expected,
                sp,
                // the walked type's segment, and the trailing member's
                self.ctx.name_at(seg.name),
                member_span,
            ));
        }
        // the whole receiver walked as mods: `name` is the leaf
        let m_key = self.ctx.mods.key(m);
        let found = self.ctx.fn_in(m, name).is_some()
            || self.ctx.data_in(m, name).is_some()
            || self.ctx.enum_in(m, name).is_some()
            || self.ctx.const_in(m, name).is_some();
        if !found {
            let msg = match self.ctx.decl_home(name) {
                Some(home) => format!(
                    "`{}` is not declared in module `{m_key}` ({}) — it lives in module `{}`",
                    self.ctx.spelling(member_name),
                    self.ctx.mods.display(m),
                    self.ctx.mods.key(home),
                ),
                None => format!(
                    "`{}` is not declared in module `{m_key}` ({})",
                    self.ctx.spelling(member_name),
                    self.ctx.mods.display(m),
                ),
            };
            self.ctx.err(sp, msg);
            return Some(Err(()));
        }
        let mtext = self.ctx.spelling(member_name).to_string();
        let vis_gate = |ctx: &Ctx, label: &str, vis: Vis| -> Option<String> {
            if ctx.vis_crosses(from, m, vis) {
                None
            } else {
                Some(format!(
                    "`{m_key}::{label}` — {}",
                    ctx.vis_hint(label, from, m, vis)
                ))
            }
        };
        if let Some(fnode) = self.ctx.fn_in(m, name) {
            if let Some(msg) = vis_gate(self.ctx, &mtext, fnode.get(self.ctx.files).vis()) {
                self.ctx.err(sp, msg);
                return Some(Err(()));
            }
            // names are package-unique: the ordinary free-fn call
            let g = generics.to_vec();
            return Some(self.compile_free_fn_call(member_name, g, args.to_vec(), expected, sp));
        }
        if let Some(d) = self.ctx.data_in(m, name) {
            if let Some(msg) = vis_gate(self.ctx, &mtext, d.vis) {
                self.ctx.err(sp, msg);
                return Some(Err(()));
            }
            // the type-call miss — a struct has no call form
            self.ctx.err(sp, format!(
                "`{0}` is not callable — construct through a struct method (`{0}::new(..)`) or a record literal (`{0} {{ .. }}`) where every field is visible",
                self.ctx.spelling(member_name)
            ));
            return Some(Err(()));
        }
        if let Some(e) = self.ctx.enum_in(m, name) {
            if let Some(msg) = vis_gate(self.ctx, &mtext, e.vis) {
                self.ctx.err(sp, msg);
                return Some(Err(()));
            }
            self.ctx.err(
                sp,
                format!(
                    "`{}` is an enum — construct a member: `{}.Member`",
                    self.ctx.spelling(member_name),
                    self.ctx.spelling(member_name)
                ),
            );
            return Some(Err(()));
        }
        // a module const is a constant, not a callable
        if self.ctx.const_in(m, name).is_some() {
            if let Some((_, _, _, lvis)) = self.ctx.const_in(m, name) {
                if let Some(msg) = vis_gate(self.ctx, &mtext, lvis) {
                    self.ctx.err(sp, msg);
                    return Some(Err(()));
                }
            }
            self.ctx.err(
                sp,
                format!(
                    "`{}` is a constant — it takes no arguments",
                    self.ctx.spelling(member_name)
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
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        let mut m = self.ctx.extern_mod(segs[0].name.ident)?;
        // the qualified spelling folds exactly like the bare one
        // (`builtin::ty::is_same_type<T, U>(..)`)
        if let Some(r) = self.fold_is_same_type(name, generics, sp) {
            return Some(r);
        }
        let walked = |up_to: usize| -> String {
            segs[..up_to]
                .iter()
                .map(|s| self.ctx.spelling(s.name).to_string())
                .collect::<Vec<_>>()
                .join("::")
        };
        for (i, seg) in segs.iter().enumerate().skip(1) {
            match m.children.get(&seg.name.ident).cloned() {
                Some(child) => {
                    // the gated tombstone: the child is a capability
                    // surface this unit never declared — the row names
                    // its key here, and the gate message renders from it
                    if let Some(key) = child.gated {
                        self.ctx.err(sp, crate::compile::gate_msg(key));
                        return Some(Err(()));
                    }
                    m = child;
                }
                None => {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}` is not a module of `{}` — only `pub mod` children extend a dep module path",
                            self.ctx.spelling(seg.name),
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
                    format!(
                        "`{path}::{}` takes no type arguments",
                        self.ctx.spelling(segs[segs.len() - 1].name)
                    ),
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
                        self.ctx.at_any(a.any()),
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
                    sp,
                );
            }
            return Some(Ok(ef.ret));
        }
        if let Some(gf) = m.generic_fns.get(&name).cloned() {
            // the mirror mint reads the PER-FILE generic table for the
            // owner-side body request — bind the row here (idempotent)
            // so the stub's body is requested from the owner
            let site = self.ctx.cur_mod;
            self.ctx.add_extern_generic_fn(
                crate::check::Site::Module(site),
                gf.name.clone(),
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
                    self.ctx.spelling(segs[segs.len() - 1].name)
                ),
            );
            return Some(Err(()));
        }
        self.ctx.err(
            sp,
            format!(
                "`{}` is not exported by the dep module `{path}` — a module's exports are its `pub` names only",
                self.ctx.spelling(segs[segs.len() - 1].name)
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
    /// parameter? (The template law's identity — see `widens`.)
    pub(crate) fn same_template_row(&self, a: TypeId, b: TypeId) -> bool {
        a != b
            && matches!(
                (self.ctx.types.kind(a), self.ctx.types.kind(b)),
                (TyKind::Param { name: na }, TyKind::Param { name: nb }) if na.id == nb.id
            )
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
        if self.ctx.same_instantiation(from, to) || self.ctx.spells_same(from, to) {
            return true;
        }
        // equal TUPLE shapes are one shape: a dep export row and
        // the consumer's own annotation may be minted in different scope
        // blocks (and a carried export row may be NAME-ONLY — its field
        // list did not cross). The tuple's spelling — its element types
        // in order — is the identity, exactly as the link's layout law
        // speaks it.
        if self.ctx.is_tuple_ty(from) && self.tuple_widenable(from, to) {
            return true;
        }
        if let TyKind::IfaceObj { iface_id, .. } = self.ctx.types.kind(to).clone() {
            if self.ctx.declares_impl(from, iface_id) {
                return true;
            }
            let msg = self.ctx.impl_refusal(from, iface_id);
            self.ctx
                .err(self.span.range(self.span.value.lo, self.span.value.lo), msg);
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
        if self.ctx.name_only_same(from, to) {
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
            (TyKind::Struct { fields: a }, TyKind::Struct { fields: b })
                if self.ctx.is_tuple_ty(from) && self.ctx.is_tuple_ty(to) && a.len() == b.len() =>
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
    /// path carries its binding's origins — a LOCAL of the walk in
    /// progress (read through the walk's own tree at the mint).
    pub(crate) fn widens_val(&mut self, node: ExprRef, from: TypeId, to: TypeId) -> bool {
        let origins = self.origins_of_expr(node);
        self.widens_val_origins(from, to, origins)
    }

    /// [`Self::widens_val`]'s read half with the value's origin set
    /// PRE-READ: the caller computes them in the ARGUMENT's own file's
    /// scope (a call's unify window runs under the callee's, so the
    /// caller-node read must not ride the walk's tree there — law 5).
    pub(crate) fn widens_val_origins(
        &mut self,
        from: TypeId,
        to: TypeId,
        origins: Vec<TypeId>,
    ) -> bool {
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
        if self.ctx.same_instantiation(from, to) || self.ctx.spells_same(from, to) {
            return true;
        }
        if matches!(self.ctx.types.kind(from), TyKind::IfaceObj { .. }) {
            if matches!(self.ctx.types.kind(to), TyKind::IfaceObj { .. }) {
                if let TyKind::IfaceObj {
                    iface_id: from_if, ..
                } = self.ctx.types.kind(from).clone()
                {
                    if let TyKind::IfaceObj {
                        iface_id: to_if, ..
                    } = self.ctx.types.kind(to).clone()
                    {
                        if from_if != to_if {
                            return self.widen_boxed(from, to_if, origins);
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
                if origins.len() == 1 && origins[0] == to {
                    return true;
                }
            }
        }
        self.widens(from, to)
    }

    /// The boxed pass behind [`Self::widens_val`]: the value's origin
    /// set, pre-read in its own file's scope.
    fn widen_boxed(&mut self, from: TypeId, to_if: u32, origins: Vec<TypeId>) -> bool {
        let sp = self.span.range(self.span.value.lo, self.span.value.lo);
        if origins.is_empty() {
            self.ctx.err(sp, format!(
                "`{}` does not implement `{}` — the value's concrete origin is untracked (the origin law)",
                self.ctx.type_name(from),
                self.ctx.iface_display(to_if),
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
            ExprRef::Path(ph) if ph.get(self.ctx.ast()).segs.len() == 1 => {
                self.origins_of(ph.get(self.ctx.ast()).segs[0].name.ident)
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
