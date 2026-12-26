//! Body-method calls and the inline-at-call-site fast paths (free fns and methods).

use crate::pkg::body::*;
use crate::pkg::state::TcResult;

/// The inliner's splice state, sealed in this file (BC2): a spliced
/// body's `return` aims at the result slot and end label (`ret`),
/// reads of `self` may answer the receiver register raw (`self_reg`),
/// and `stack` guards recursion.
pub(crate) struct Splice {
    /// while inlining a returned method body: `(result reg, end label)` —
    /// `return` writes here and jumps, instead of emitting `Op::Ret`
    ret: Option<(u16, u32)>,
    /// while inlining a `Slice` accessor, reads of this local
    /// (`self`) use the receiver register directly — no copy, so element
    /// access pays no per-access ref copy
    self_reg: Option<(IdentId, u16)>,
    /// struct methods currently being inlined — a recursion guard
    stack: Vec<(IdentId, IdentId)>,
}

impl Splice {
    pub(crate) fn new() -> Splice {
        Splice {
            ret: None,
            self_reg: None,
            stack: Vec::new(),
        }
    }

    /// The spliced body's `return` target: `(result reg, end label)` —
    /// read by the statement compiler's `return` lowering.
    pub(crate) fn ret_target(&self) -> Option<(u16, u32)> {
        self.ret
    }

    /// The spliced accessor's receiver register: reads of the named
    /// local answer it raw. Read by the path compiler.
    pub(crate) fn self_reg(&self) -> Option<(IdentId, u16)> {
        self.self_reg
    }
}

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    /// Instance-method call on a concrete receiver. The method may be
    /// GENERIC in its own right (`store.get<T>(a)`, the two-pkg store's
    /// whole surface): its type arguments — spelled at the site or
    /// inferred from the arguments through the same unification the
    /// free-function path runs (`self.get(items$)` binds `T` through the
    /// `Readable<T>` template) — join the CLASS instantiation to form the
    /// completed substitution. That full substitution resolves the
    /// callee's signature AND keys the Inst, so a method's parameter
    /// registers are typed per instantiation in the monomorphized frame —
    /// v1's struct-instantiation-only typing is what left a generic
    /// method's `Readable<T>` parameter unresolved (the stale-wrong-value
    /// frames the spike0 e-cluster died of).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn compile_inherent_call(
        &mut self,
        dname: IdentId,
        struct_args: Vec<TypeId>,
        self_ty: TypeId,
        mnode: InFile<Handle<MethodDeclNode>>,
        rreg: u16,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // the decl name may be a struct (generics substitute) or an
        // enum (concrete — the empty substitution)
        let struct_subst: Vec<(rut_ir::Name, TypeId)> = match self.pkg_scope.find_data(dname) {
            Some(d) => d
                .generics
                .iter()
                .cloned()
                .zip(struct_args.iter().cloned())
                .collect(),
            None => vec![],
        };
        let md = mnode.get(self.pkg_scope.files()).clone();
        let member_is_async = md.is_async();
        let (params, ret) = (md.params, md.ret);
        let mname = md.name.ident;
        let dtext = self.pkg_scope.type_text(dname, self.types);
        // the method's name spells against ITS file's text (the member
        // may live in another module than this call)
        let mtext = self
            .pkg_scope
            .files()
            .text(InFile::new(mnode.file, md.name.span))
            .to_string();
        // a receiver call resolves a SELF-BEARING method: a self-less
        // method is a static — addressed by its owner, never through a
        // receiver. `params.len() - 1` below is safe only under this
        // gate (a zero-param method would underflow it).
        if !params
            .first()
            .is_some_and(|p| self.pkg_scope.is_self_param(*p))
        {
            self.build.err(
                sp,
                format!(
                    "`{mtext}` takes no `self` — call it as `{dtext}::{mtext}`, \
                     or spell `self` as its first parameter"
                ),
            );
            return Err(());
        }
        // the method's own generics: the site's explicit list gates
        // first (the arity + resolution law — the helper), then the
        // resolved args join the struct's substitution
        // the checker's env keys by id; the tree's spans die here
        let decl_generics: Vec<rut_ir::Name> = md
            .generics
            .iter()
            .map(|g| self.pkg_scope.ir_name(mnode.file, *g))
            .collect();
        let mbounds: Vec<(rut_ir::Name, InFile<TyRef>)> = md
            .bounds
            .iter()
            .map(|(g, t)| {
                (
                    self.pkg_scope.ir_name(mnode.file, *g),
                    InFile::new(mnode.file, *t),
                )
            })
            .collect();
        let site_args = self.check_method_generics(&mtext, decl_generics.len(), &generics)?;
        let mut subst = struct_subst.clone();
        for (g, t) in decl_generics.iter().cloned().zip(site_args) {
            subst.push((g, t));
        }
        // SAFE BY CONSTRUCTION: the gate above proved a self-bearing
        // method, so its first parameter is the receiver (params.len() ≥ 1).
        if args.len() != params.len() - 1 {
            self.build.err(
                sp,
                format!(
                    "call arity: {} args for {} params",
                    args.len(),
                    params.len() - 1
                ),
            );
            return Err(());
        }
        // the callee's signature may spell `Self`/`T` — resolve under the
        // CALLEE's instantiation (the caller's context is irrelevant)
        let saved = self.env.see_as(subst.clone(), Some(self_ty));
        // the callee's param annotations are ITS file's nodes — read
        // under that file's scope (this runs before the type's window
        // opens below); the shape walks below ride the bound tree
        let callee_ast = self.pkg_scope.files().ast(mnode.file);
        let param_nodes: Vec<Option<TyRef>> = self.in_module(mnode.file, |this| {
            params.iter().skip(1).map(|p| this.param_ty(*p)).collect()
        });
        // the unannotated-lambda diagnosis (v1): a lambda whose
        // parameters spell no types cannot drive the method's inference
        // — its body types never reach unification (the shape hint's
        // placeholders would leak into the result). Diagnose with the
        // fix instead of cascading mismatch errors. The callee's
        // annotation walks through ITS file's tree; the lambda
        // arguments are the caller's nodes and read through the walk's.
        for (i, a) in args.iter().enumerate() {
            let Some(tn) = param_nodes[i] else { continue };
            let free = self.free_generics_in(callee_ast, mnode.file, tn, &decl_generics, &subst);
            if free.is_empty() {
                continue;
            }
            if let ExprRef::Lambda(lh) = *a {
                let ln = lh.get(self.ast());
                let (lps, lret) = (ln.params.clone(), ln.ret);
                // FULLY unannotated: no parameter types and no return
                // type — nothing in the lambda's shape can bind the
                // generic (a partially annotated one — the store's
                // `lift(fn (c) -> i64 ..)` — still binds through the
                // annotated half)
                let fully_unannotated =
                    lps.iter().all(|p| self.param_ty(*p).is_none()) && lret.is_none();
                if fully_unannotated {
                    let free_names = free
                        .iter()
                        .map(|g| g.text.to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    self.build.err(sp, format!(
                        "cannot infer `{}` of `{}::{}` from an unannotated lambda — annotate its parameters (`function(x: T) ..`) or spell the type argument (`::{}<{}>(..)`)",
                        free_names,
                        dtext,
                        mtext,
                        mtext,
                        free_names,
                    ));
                    return Err(());
                }
            }
        }
        // the ARGUMENTS' expected types (best-effort): a parameter node
        // still spelling an unbound generic (`a: Readable<T>`) gets no
        // hint — unification binds the generic from the argument;
        // otherwise the hint resolves under the CALLEE's instantiation
        // (the swap above) — and the shape hint (the phase-2 placeholder
        // env) rides fresh placeholder types for the unbound rest.
        // The annotations resolve in the TYPE's module (phase 3).
        let callee_slot = mnode.map(|h| h.any());
        let hints: Vec<Option<TypeId>> = self.in_module(mnode.file, |this| {
            param_nodes
                .iter()
                .map(|tn| match tn {
                    Some(t) if this.free_generics(*t, &decl_generics, &subst).is_empty() => {
                        Some(this.resolve_type_now(*t))
                    }
                    Some(t) => {
                        Some(this.hint_with_placeholders(callee_slot, *t, &decl_generics, &subst))
                    }
                    None => None,
                })
                .collect()
        });
        // the arguments compile under the CALLER's substitution — a
        // lambda argument may spell the CALLER's generics
        // (`ArrFlow::from_flow`'s `fn (x: T) ..` inside the sink's own
        // generic `T`), and the swap above must not leak into their
        // annotation resolution. The hints are type ids (callee-space);
        // no env rides them.
        self.env.set_subst(saved.0.clone());
        let mut arg_tys: Vec<TypeId> = Vec::new();
        let mut aregs: Vec<u16> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let expected = hints[i];
            let t = self.compile_expr(*a, expected)?;
            arg_tys.push(t);
            aregs.push(self.code.last_reg());
        }
        // re-arm the callee's instantiation for the unification and the
        // signature resolution below
        self.env.set_subst(subst.clone());
        // structural unification binds the method's remaining generics —
        // the annotations read in the TYPE's module (phase 3). The
        // arguments' origin sets are PRE-READ in the caller's file's
        // scope (the args are its nodes — law 5)
        let arg_origins: Vec<Vec<TypeId>> = args.iter().map(|a| self.origins_of_expr(*a)).collect();
        self.in_module(mnode.file, |this| {
            for (i, tn) in param_nodes.iter().enumerate() {
                if let Some(tn) = tn {
                    let r = this.unify_generic_val(
                        *tn,
                        Some(arg_origins[i].clone()),
                        arg_tys[i],
                        &decl_generics,
                        &mut subst,
                        sp,
                    );
                    if r.is_err() {
                        return Err(());
                    }
                }
            }
            Ok(())
        })?;
        for g in &decl_generics {
            if !subst.iter().any(|(n, _)| n == g) {
                self.build.err(sp, format!(
                    "cannot infer generic parameter `{}` of `{}::{}` — annotate the call: `::{}<..>(..)`",
                    g.text, dtext, mtext, mtext
                ));
                return Err(());
            }
        }
        // inline bounds gate the completed substitution. The callee
        // method's bounds (FILED — each node carries its file) and
        // signature resolve in the TYPE's module (the member-home law
        // puts it there).
        let (ptys, ret_ty) = self.in_module(mnode.file, |this| {
            this.types.admit_bounds(
                this.pkg_scope,
                this.build,
                this.names,
                this.emit,
                &mbounds,
                &subst,
                sp,
            );
            // final param/ret types under the completed substitution —
            // through the FnCompiler resolver, so `Self` in the method's
            // own signature binds to the receiver (the `new`/`bump` law)
            this.env.set_subst(subst.clone());
            let mut ptys = Vec::new();
            for tn in param_nodes.iter() {
                match tn {
                    Some(t) => ptys.push(this.resolve_type_now(*t)),
                    None => ptys.push(TY_I32),
                }
            }
            let ret_ty = ret.map(|r| this.resolve_type_now(r)).unwrap_or(TY_NIL);
            this.env.unsee(saved);
            (ptys, ret_ty)
        });
        for (i, _) in args.iter().enumerate() {
            // the argument verdict rides its PRE-READ origin set (the
            // args are the caller's nodes — law 5); the walk is back in
            // the caller's file here, so the refusal files under it
            if !self.widens_val_origins(arg_tys[i], ptys[i], arg_origins[i].clone()) {
                self.build.err(
                    self.at_any(args[i].any()),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.types.name(arg_tys[i]),
                        self.types.name(ptys[i])
                    ),
                );
            }
            // a trait-typed parameter whose expected type was unknown
            // during the argument's compile (it spells a free generic —
            // `a: Readable<T>`) widens HERE, after unification resolved
            // `ptys[i]` (the concrete-ABI scalar boxes, ref values
            // cross as their handles)
            let before = self.code.last_reg();
            if self.code.last_reg() != before {
                aregs[i] = self.code.last_reg();
            }
        }
        // trait-typed parameters specialize per concrete argument (RFC
        // 0012 §5): the Inst carries one origin per trait-obj param
        let mut iface_origins = Vec::new();
        for (i, _) in args.iter().enumerate() {
            if matches!(self.types.table().kind(ptys[i]), TyKind::IfaceObj { .. })
                && !matches!(self.types.table().kind(arg_tys[i]), TyKind::IfaceObj { .. })
            {
                iface_origins.push(arg_tys[i]);
            }
        }
        // small instance methods inline at the call site: a struct's
        // `push`/`pop` are rut code, so an interpreted frame per call
        // is the cost of the design; inlining removes it
        // (generic methods never inline — the generic-method gate inside)
        if self.try_inline_method(
            dname, &subst, self_ty, mnode, mname, rreg, &aregs, &ptys, ret_ty, sp,
        ) {
            return Ok(ret_ty);
        }
        let inst = crate::pkg::state::Inst {
            key: crate::pkg::state::FnKey::Method(self.pkg_scope.in_pkg(mnode)),
            subst,
            iface_origins,
        };
        let fid = crate::pkg::mono::ensure_inst(self.pkg_scope, self.types, self.build, inst);
        // the parked-stack law's call shape: an async member mints a
        // cold future over its instantiation — the pooled span IS the
        // callee's parameter list, receiver first
        if member_is_async {
            let mut argv = Vec::with_capacity(aregs.len() + 1);
            argv.push(rreg);
            argv.extend_from_slice(&aregs);
            return Ok(crate::pkg::body::asyncfn::call::make_future(
                self, fid, &argv, ret_ty, sp,
            ));
        }
        let dst = if ret_ty == TY_NIL {
            None
        } else {
            Some(self.new_reg(ret_ty))
        };
        {
            let (argv_off, argc) = self.pool_recv_args(rreg, &(aregs));
            self.emit(
                Op::Call {
                    func: fid,
                    argv_off,
                    argc,
                    dst: opt_reg(dst),
                },
                sp,
            );
        }
        Ok(ret_ty)
    }

    /// Inline a small, non-recursive instance method body at the call site.
    /// Returns `true` when it compiled the body; `false` to emit `Call`.
    ///
    /// SUSPENDED (the two-pkg store batch): the splice re-interns the
    /// body's pooled operand lists into the caller's pool, and a body
    /// reaching a host fn with `any` params (the nmap `hv` lanes) then
    /// reads its site types from the caller's register file through a
    /// pool the peephole has since re-rewritten — the site types scramble
    /// (`store.kv.put(id, box)` decoded its KEY as the table). Until the
    /// rewriter tracks the register-type table in lockstep, methods stay
    /// real calls: `Call` to the compiled Inst keeps every argv span and
    /// its site types exact. (P1.3's perf stays for FREE fns, whose
    /// bodies never cross the host lanes in the corpus.)
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn try_inline_method(
        &mut self,
        dname: IdentId,
        struct_subst: &[(rut_ir::Name, TypeId)],
        self_ty: TypeId,
        mnode: InFile<Handle<MethodDeclNode>>,
        mname: IdentId,
        recv: u16,
        aregs: &[u16],
        ptys: &[TypeId],
        ret_ty: TypeId,
        sp: ModuleFileSpan,
    ) -> bool {
        let _ = (
            dname,
            struct_subst,
            self_ty,
            mnode,
            mname,
            recv,
            aregs,
            ptys,
            ret_ty,
            sp,
        );
        false
    }

    /// Inline a small, non-recursive free-function body at the call site.
    /// Returns `true` when it compiled the body; `false` to emit `Call`.
    /// Params bind to the argument registers directly — `Op::Call` copies
    /// slots without deep-copying value args, so the inline keeps the
    /// exact aliasing behavior of the call it replaces. Trait-obj params
    /// bind without origins (vtable dispatch inside the body —
    /// conservative, like [`Self::try_inline_method`]'s params).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn try_inline_free_fn(
        &mut self,
        name: IdentId,
        fnode: InFile<Handle<FnNode>>,
        subst: &[(rut_ir::Name, TypeId)],
        aregs: &[u16],
        ptys: &[TypeId],
        ret_ty: TypeId,
        sp: ModuleFileSpan,
    ) -> bool {
        const MAX_STMTS: usize = 24;
        const MAX_DEPTH: usize = 4;
        // the inline stack keys (owner, method) — free fns have no owner
        if self.splice.stack.len() >= MAX_DEPTH || self.splice.stack.contains(&(name, name)) {
            return false;
        }
        // a trait-obj parameter loses its per-call origin specialization
        // in an inline (one clone per concrete argument,
        // each binding statically) — that boundary can't splice, so the
        // call stays a call
        if ptys
            .iter()
            .any(|&t| matches!(self.types.table().kind(t), TyKind::IfaceObj { .. }))
        {
            return false;
        }
        let fd = fnode.get(self.pkg_scope.files()).clone();
        if fd.is_async() {
            return false; // `async` is diagnosed when the body is compiled
        }
        // a bodiless signature (an intrinsic row; a host row's thunk
        // never queues here) has no statements to splice — never a
        // fastpath candidate
        let Some(body) = fd.body else {
            return false;
        };
        let stmts = body.get(self.ast()).stmts.clone();
        if stmts.len() > MAX_STMTS {
            return false;
        }
        let saved_inline_ret = self.splice.ret;
        let saved_inline_self = self.splice.self_reg;
        // the callee's union-spelled bounds gate the spliced body (RFC
        // 0043 §3) — a free function has no struct
        let fbounds: Vec<(rut_ir::Name, InFile<TyRef>)> = fd
            .bounds
            .iter()
            .map(|(g, t)| {
                (
                    self.pkg_scope.ir_name(fnode.file, *g),
                    InFile::new(fnode.file, *t),
                )
            })
            .collect();
        let caller = self.env.splice_frame(
            self.pkg_scope,
            &mut *self.types,
            subst.to_vec(),
            ret_ty,
            &fbounds,
        );
        let base = self.fn_scope.mark();
        let params: Vec<ParamRef> = fd.params.clone();
        let mut ai = 0usize;
        for p in &params {
            let ParamRef::Param(ph) = *p else {
                continue;
            };
            let (pname, ty) = {
                let n = ph.get(self.ast());
                (self.ir_name(n.name), n.ty)
            };
            self.fn_scope.bind(
                pname.clone(),
                aregs[ai],
                ptys[ai],
                // params are mutable by default — no const params
                false,
                Vec::new(),
            );
            self.env
                .note_union_binding(self.pkg_scope, self.module(), pname.id, ty);
            ai += 1;
        }
        let res = self.new_reg(ret_ty);
        let l_end = self.new_label();
        self.splice.ret = Some((res, l_end));
        self.splice.stack.push((name, name));
        // the spliced body's TAIL answers too (the implicit-return law
        // the full compile applies): its value moves into the inline
        // result slot — `return`s wrote it directly during the splice.
        // A nil tail (or a tail-if whose arms all return) answers
        // through the fallback: nothing to move.
        let diag_mark = self.build.diags().len();
        let tail_res = self.compile_block_value(body, Some(ret_ty));
        if let Ok(Some(t)) = &tail_res {
            if *t != TY_NIL {
                self.mov_slot(res, self.code.last_reg(), *t, sp);
            }
        }
        self.splice.stack.pop();
        self.bind(l_end);
        self.fn_scope.unwind(base);
        self.env.restore(caller);
        self.splice.ret = saved_inline_ret;
        self.splice.self_reg = saved_inline_self;
        let _ = sp;
        if tail_res.is_err() {
            // the splice is speculative: a failed attempt's diagnostics
            // come back OUT — the callee's real body compile (its own
            // queue root) reports each site exactly once. Leaving the
            // splice's copy in made `rut run` print the same error twice
            // (once from the splice inside the caller, once from the
            // body).
            self.build.truncate_diags(diag_mark);
            return false;
        }
        self.code.set_last_reg(res);
        true
    }
}
