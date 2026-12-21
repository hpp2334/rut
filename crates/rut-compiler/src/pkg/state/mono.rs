//! The instantiation queue's doors, ledgers, requests, template window and stubs.

use super::*;

/// One consumer request routed to a declaring package's compile: an
/// instantiation (`decl<args>`) a consumer's code used, addressed to the
/// pkg that owns the bodies. The graph resolves requests after the walk
/// (canonical, sorted order): a source owner is recompiled with the
/// seeds; a packaged owner's binary must already carry the row.
#[derive(Clone, Debug)]
pub(crate) struct InstRequest {
    pub(crate) owner: Spec,
    /// the declaration's name, as the consumer spells it
    pub(crate) decl: IdentId,
    /// the concrete arguments, in the consumer's type space
    pub(crate) args: Vec<TypeId>,
    /// the methods whose mirrors this request exists for (the
    /// linkable-structs phase): an instantiation IS its bodies, but a
    /// body only compiles when some call site needs it — the owner
    /// seeds exactly the mirrored methods at the requested
    /// instantiation, never the whole method set (a body may only
    /// typecheck at some instantiations)
    pub(crate) methods: Vec<IdentId>,
    /// a GENERIC FN seed (the linkable-structs phase): `decl` names a
    /// fn, not a type, and `args` are the fn's type arguments — the
    /// owner queues the fn's monomorphized body
    pub(crate) is_fn: bool,
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum FnKey {
    Free(rut_ir::Name),
    Method {
        data: rut_ir::Name,
        name: rut_ir::Name,
    },
    /// one lambda AST node (its enclosing fn is non-generic in this build,
    /// so one instantiation per node), FILED — the key carries the file
    /// (two files mint the same arena index)
    Lambda(InFile<Handle<LambdaNode>>),
    /// one `async { }` block AST node (v20): the mint plan (captures +
    /// answer type) rides `ctx.mint.async_block_sigs`; unit-local like a
    /// lambda — no ledger row. FILED, like the lambda.
    AsyncBlock(InFile<Handle<AsyncBlockNode>>),
    /// An engine-backed thunk: a bodyless FuncCode whose
    /// `host` names the embedder's registered body — the sleep
    /// future's `Future::yield`. The VM joins it like any host fn.
    HostThunk(rut_ir::Name),
}

/// A monomorphization instantiation: fn key + generic substitution.
/// `iface_origins` specializes trait-typed parameters per concrete
/// argument (a trait parameter IS an implicit generic bound):
/// one clone of the fn per distinct origin list, each body statically
/// binding calls on those parameters.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Inst {
    pub(crate) key: FnKey,
    /// generic param → concrete type
    pub(crate) subst: Vec<(rut_ir::Name, TypeId)>,
    /// concrete origins for the fn's trait-obj parameters, in order
    pub(crate) iface_origins: Vec<TypeId>,
}

impl Inst {
    /// The plain instantiation: no substitution, no trait origins —
    /// the shape an eager root or a table lookup keys.
    pub(crate) fn plain(key: FnKey) -> Inst {
        Inst {
            key,
            subst: vec![],
            iface_origins: vec![],
        }
    }
}

impl<'a> Ctx<'a> {
    /// Is `t` one of the CURRENT template window's placeholder rows?
    /// True only inside the template pass (v22) — a bound-member call on
    /// such a row mints a stub instead of resolving.
    pub(crate) fn is_template_param(&self, t: TypeId) -> bool {
        self.template_params.iter().any(|(_, row)| *row == t)
    }

    /// Mint a bodyless bound-member stub (the template window's
    /// placeholder call): a FuncCode with no body and no host — the
    /// stub shape the mirror law already uses — recorded for the
    /// wire's `TemplateRow`. The link-side materialization resolves the
    /// stub against the concrete argument's own inherent surface. The
    /// stub's signature IS the bound member's — receiver included (the
    /// one-signature law).
    pub(crate) fn mint_member_stub(
        &mut self,
        param: TypeId,
        member: rut_ir::Name,
        params: Vec<TypeId>,
        ret: TypeId,
    ) -> u32 {
        let pname = self
            .template_params
            .iter()
            .find(|(_, row)| *row == param)
            .map(|(n, _)| n.text.to_string())
            .unwrap_or_default();
        // the machine label is the string this site already builds
        let fname: Box<str> = format!("#{pname}.${}", member.text).into();
        let fid = self.funcs.len() as u32;
        self.funcs.push(FuncCode {
            name: fname,
            params,
            ret,
            n_captures: 0,
            regs: vec![],
            argv: vec![],
            labels: vec![],
            code: vec![],
            spans: vec![],
            pos: vec![],
            host: None,
        });
        self.member_stubs.push((fid, param, member));
        fid
    }

    fn request_key(
        &self,
        owner: &Spec,
        decl: IdentId,
        args: &[TypeId],
        methods: Vec<IdentId>,
        is_fn: bool,
    ) -> InstKey {
        InstKey {
            owner: owner.to_string().into(),
            decl,
            args: args.iter().map(|&a| canon(&self.types, a)).collect(),
            methods,
            is_fn,
        }
    }

    /// Route an instantiation request to its declaring package
    /// (deduplicated — one request per `owner + decl + args`).
    pub(crate) fn request_inst(&mut self, owner: Spec, decl: IdentId, args: Vec<TypeId>) {
        let key = self.request_key(&owner, decl, &args, vec![], false);
        if self.requests_seen.insert(key) {
            self.inst_requests.push(InstRequest {
                owner,
                decl,
                args,
                methods: vec![],
                is_fn: false,
            });
        }
    }

    /// Route a mirrored METHOD body request (the linkable-structs
    /// phase): the mirror stub's instantiation + the method whose body
    /// must exist in the owner. Dedup per `owner + decl + args +
    /// method`; several methods on one instantiation ride as several
    /// rows that the owner merges.
    pub(crate) fn request_inst_method(
        &mut self,
        owner: Spec,
        decl: IdentId,
        args: Vec<TypeId>,
        method: IdentId,
    ) {
        let key = self.request_key(&owner, decl, &args, vec![method], false);
        if self.requests_seen.insert(key) {
            self.inst_requests.push(InstRequest {
                owner,
                decl,
                args,
                methods: vec![method],
                is_fn: false,
            });
        }
    }

    /// Route a mirrored GENERIC FN body request (the linkable-structs
    /// phase): `name` is the fn, `args` its type arguments in the
    /// consumer's space (the seed block carries their rows to the
    /// owner, so the ids spell identically there).
    pub(crate) fn request_generic_fn_body(
        &mut self,
        owner: Spec,
        name: IdentId,
        args: Vec<TypeId>,
    ) {
        let key = self.request_key(&owner, name, &args, vec![], true);
        if self.requests_seen.insert(key) {
            self.inst_requests.push(InstRequest {
                owner,
                decl: name,
                args,
                methods: vec![],
                is_fn: true,
            });
        }
    }

    /// Do two type ids name the SAME owner-anchored instantiation?
    /// Every unit lays its own mirror row for a foreign instantiation —
    /// distinct ids pre-link, one row at link. The checker's
    /// identity-sensitive comparisons read the ledger: same
    /// `(owner, decl, args)` key, same type. A row this unit only
    /// REGISTERED (a linked dep's returned instantiation) carries no
    /// ledger row — its structural `inst` is its identity here.
    pub(crate) fn same_instantiation(&self, a: TypeId, b: TypeId) -> bool {
        if a == b {
            return true;
        }
        let row_of = |ty: TypeId| self.ledger_types.iter().find(|r| r.ty == ty);
        let arg_eq = |x: TypeId, y: TypeId| {
            x == y
                || self.spells_same(x, y)
                || self.name_only_same(x, y)
                || self.same_instantiation(x, y)
        };
        if let (Some(ra), Some(rb)) = (row_of(a), row_of(b)) {
            return ra.owner == rb.owner
                && ra.decl.id == rb.decl.id
                && ra.args.len() == rb.args.len()
                && ra
                    .args
                    .iter()
                    .zip(rb.args.iter())
                    .all(|(x, y)| arg_eq(*x, *y));
        }
        // a row this unit only REGISTERED (a linked dep's returned
        // instantiation) carries no ledger row — compare its structural
        // `(base head, args)` off the row's inst mirror (the `TY_ERR`
        // sentinel base of a bare fallback `Future<T>` row names the
        // row's own base ident).
        let inst_of = |ty: TypeId| -> Option<(IdentId, Vec<TypeId>)> {
            let row = self.types.try_type_at(ty)?;
            let inst = row.inst.as_ref()?;
            let base = if inst.base == TY_ERR {
                row.name.id
            } else {
                self.types
                    .try_type_at(inst.base)
                    .map(|b| b.name.id)
                    .unwrap_or(row.name.id)
            };
            Some((base, inst.args.clone()))
        };
        match (inst_of(a), inst_of(b)) {
            (Some((ba, aa)), Some((bb, ab))) => {
                ba == bb
                    && aa.len() == ab.len()
                    && aa.iter().zip(ab.iter()).all(|(x, y)| arg_eq(*x, *y))
            }
            _ => false,
        }
    }

    /// The instantiation queue's three touches — the driver's (`pkg/mono.rs`)
    /// only doors to it; the field stays private to `state/` (the stage-tree law).
    pub(crate) fn queue_push(&mut self, inst: Inst) {
        self.queue.push(inst);
    }

    pub(crate) fn queue_pop(&mut self) -> Option<Inst> {
        self.queue.pop()
    }

    /// Run `f` with the queue set aside and restore it after (`mirror_inst`:
    /// a mirror mints its fid without leaving a body on the queue).
    pub(crate) fn queue_set_aside<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = std::mem::take(&mut self.queue);
        let out = f(self);
        self.queue = saved;
        out
    }
}
