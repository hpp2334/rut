//! The monomorphization driver: the instantiation queue,
//! vtable construction (trait members never devirtualize),
//! exports, and module-const emission.

use super::*;
use crate::lir::FnCompiler;
use rut_ir::program::FuncCode;

impl<'a> Ctx<'a> {
    // ---- monomorphization driver (generic calls enter the
    // queue; HIR contains no generic code) ----

    pub(crate) fn ensure_inst(&mut self, inst: Inst) -> u32 {
        if let Some(&f) = self.inst_map.get(&inst) {
            return f;
        }
        // reserve the slot with a placeholder so recursion terminates
        let fid = self.funcs.len() as u32;
        self.inst_map.insert(inst.clone(), fid);
        // the machine label IS the inst name this site already renders
        let fname: Box<str> = self.inst_name(&inst).into();
        self.funcs.push(FuncCode {
            name: fname,
            params: vec![],
            ret: TY_NIL,
            n_captures: 0,
            regs: vec![],
            argv: vec![],
            labels: vec![],
            code: vec![],
            spans: vec![],
            pos: vec![],
            host: None,
        });
        // the owner-anchored fn ledger: link unifies instantiations
        // sharing a canonical `(owner, decl, args)` key into ONE
        // program-wide copy. Lambdas and async blocks are
        // unit-local by construction (their keys name this unit's AST
        // nodes) and never referenced across packages — no row.
        let subst: Vec<TypeId> = inst.subst.iter().map(|(_, t)| *t).collect();
        let origins = inst.iface_origins.clone();
        match &inst.key {
            FnKey::Lambda(_) | FnKey::AsyncBlock(_) => {}
            FnKey::Free(n) => {
                // a mirrored FOREIGN generic fn names its owner (the
                // linkable-structs phase): the stub's row must spell the
                // same owner text the real body's row does, or the keys
                // never unify at link. Own fns keep this unit's spec.
                let origin = match self.extern_generic_fn(n.id) {
                    Some(gf) => gf.owner.clone(),
                    None => self.own_spec.clone(),
                };
                let owner: Box<str> = origin.to_string().into();
                self.ledger_fns.push(rut_ir::program::InstFn {
                    owner,
                    kind: rut_ir::program::InstFnKind::Free {
                        name: n.clone(),
                        subst,
                        origins,
                    },
                    fid,
                });
            }
            FnKey::Method { data, name, .. } => {
                // the carried-type law: a mirror over a REQUESTER-CARRIED
                // row names the row's HOME unit (set by the mirror site),
                // so link unifies the stub with the real body there
                let owner = match self.pending_mirror_owner.take() {
                    Some(o) => o,
                    None => self.owner_of_data(data.id),
                };
                let owner: Box<str> = owner.to_string().into();
                self.ledger_fns.push(rut_ir::program::InstFn {
                    owner,
                    kind: rut_ir::program::InstFnKind::Method {
                        data: data.clone(),
                        name: name.clone(),
                        subst,
                        origins,
                    },
                    fid,
                });
            }
            FnKey::HostThunk(n) => {
                let owner: Box<str> = self.own_spec.to_string().into();
                self.ledger_fns.push(rut_ir::program::InstFn {
                    owner,
                    kind: rut_ir::program::InstFnKind::HostThunk {
                        name: n.text.clone(),
                    },
                    fid,
                });
            }
        }

        self.queue.push(inst);
        fid
    }

    /// Mint an instantiation's fn id + ledger row WITHOUT queueing a
    /// body — the mirror arm of [`Ctx::ensure_inst`] (the
    /// linkable-structs phase): a consumer's call into a used generic
    /// struct's method binds a mirror fn that has no body here. The
    /// ledger row names the declaring package as owner, so LINK
    /// redirects the mirror onto the owner's compiled copy (the key
    /// canonicalizes the instantiation the same way the owner's own
    /// row spells it) and drops the bodyless stub.
    pub(crate) fn mirror_inst(&mut self, inst: Inst) -> u32 {
        if let Some(&f) = self.inst_map.get(&inst) {
            return f;
        }
        // a mirrored GENERIC fn or GENERIC-struct method doubles as the
        // owner-side body request: the stub's ledger row claims nothing
        // until the owner's unit compiles the body at this
        // instantiation
        match &inst.key {
            FnKey::Method { data, name } => {
                let args: Vec<TypeId> = inst.subst.iter().map(|(_, t)| *t).collect();
                if let Some(g) = self.extern_generics.get(&data.id).cloned() {
                    let owner = g.owner.clone();
                    self.request_inst_method(owner, data.id, args, name.id);
                } else if self
                    .extern_inherents
                    .iter()
                    .any(|ih| self.types.type_at(ih.target).name.id == data.id)
                    || self.extern_origins.contains_key(&data.id)
                {
                    // a plain struct's GENERIC method: the row's bound
                    // name names the declaring package, and the body
                    // rides the same owner-side machinery
                    let owner = self.owner_of_data(data.id);
                    self.request_inst_method(owner, data.id, args, name.id);
                }
            }
            FnKey::Free(name) => {
                if let Some(gf) = self.extern_generic_fn(name.id).cloned() {
                    let args: Vec<TypeId> = inst.subst.iter().map(|(_, t)| *t).collect();
                    self.request_generic_fn_body(gf.owner, name.id, args);
                }
            }
            _ => {}
        }
        let saved_queue = std::mem::take(&mut self.queue);
        let fid = self.ensure_inst(inst);
        self.queue = saved_queue;
        fid
    }

    pub(crate) fn inst_name(&self, inst: &Inst) -> String {
        match &inst.key {
            FnKey::Free(n) => n.text.to_string(),
            FnKey::Method { data, name } => format!("{}${}", data.text, name.text),
            FnKey::Lambda(node) => format!("lambda@{}", node.value.index()),
            FnKey::AsyncBlock(node) => format!("async@{}", node.value.index()),
            FnKey::HostThunk(name) => format!("host@{}", name.text),
        }
    }

    #[allow(clippy::result_unit_err)] // TcResult's unit marks "diag recorded"
    pub(crate) fn compile_queue(&mut self, root: Inst) -> TcResult<()> {
        self.ensure_inst(root);
        self.drain_queue()
    }

    /// Drain the instantiation queue without a root — the library
    /// shape's compile entry (a pkg may seed method bodies via owner
    /// requests and carry no `main`/`offer fn`/struct-method roots of
    /// its own).
    #[allow(clippy::result_unit_err)] // TcResult's unit marks "diag recorded"
    pub(crate) fn drain_queue(&mut self) -> TcResult<()> {
        let mut guard = 0;
        let mut failed = false;
        while let Some(inst) = self.queue.pop() {
            guard += 1;
            if guard > 100_000 {
                self.err(
                    self.files.module_file_span(ModuleFileId(0)),
                    "monomorphization queue exploded (>100k instantiations)",
                );
                return Err(());
            }
            if self.diags.len() > 64 {
                return Err(());
            }
            let fid = self.inst_map[&inst];
            // the template window (v22): a body at or above the window's
            // first fid is a TEMPLATE compilation — its substitution's
            // values are the `#<param>` placeholder rows, and the
            // bound-member call paths need to see them (a member the
            // placeholder row cannot resolve mints a stub the wire's
            // TemplateRow records)
            let is_template = fid >= self.template_first_fid;
            let saved_params = if is_template {
                std::mem::replace(&mut self.template_params, inst.subst.clone())
            } else {
                std::mem::take(&mut self.template_params)
            };
            let done = FnCompiler::compile(self, &inst, fid);
            self.template_params = saved_params;
            if done.is_err() {
                // a body's diags are already in ctx.diags — keep
                // draining so a LATER body's sites report too (the
                // first failure used to starve every body behind it).
                // Each site prints exactly once and the unit still
                // fails: the callers refuse on non-empty diags.
                failed = true;
            }
        }
        if failed {
            return Err(());
        }
        Ok(())
    }

    /// after all instantiations: materialize the declared itables.
    /// Each fill is a (concrete type × interface) pair the type's head
    /// DECLARES (the declared-fill law: the walk reads the emitted
    /// declaration table, never the boxing sites); the pair's row
    /// binds every interface member slot to the concrete type's own
    /// inherent member — the member compiles here (with its transitive
    /// calls) so every reachable slot carries a real function id. A
    /// fill body that cannot compile is a unit error — the diag is
    /// already in `ctx.diags`; swallowing it here would ship the
    /// reserved empty fn and fail verification instead.
    #[allow(clippy::result_unit_err)] // TcResult's unit marks "diag recorded"
    pub(crate) fn build_vtables(&mut self) -> TcResult<Vec<Vec<Vec<Option<u32>>>>> {
        // (type, slot, inst) — collected first, compiled after, so
        // queue-driven interning cannot mutate what we walk. Pairs sort
        // on the type id (the packed `(scope, local)` bits — scope
        // order then local order, deterministic emission — the same
        // source always emits the same binary); the dedupe is a no-op
        // by construction (every collection point checks) and keeps
        // the walk honest if that ever drifts.
        let mut fills: Vec<(TypeId, u32, Inst)> = Vec::new();
        let mut pairs = self.type_impls.clone();
        #[allow(clippy::unnecessary_sort_by)]
        // the plan's grep gate forbids the key-sorting method spelling here
        pairs.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        pairs.dedup();
        for (concrete, iface_id) in pairs {
            let desc = self.iface_by_id(iface_id).clone();
            for (midx, tm) in desc.methods.iter().enumerate() {
                let Some(slot) = self.iface_slot(iface_id, midx as u32) else {
                    continue;
                };
                let Some(member) = self.find_inherent_member(concrete, tm.name.id) else {
                    // no member surface for this pair in THIS unit (a
                    // carried/mirror row): the declaring unit's fill
                    // merges onto the same global row at link
                    continue;
                };
                let inst = match member {
                    crate::check::impls::MemberSrc::Local { env, data, .. } => Inst {
                        key: FnKey::Method {
                            data,
                            name: tm.name.clone(),
                        },
                        subst: env,
                        iface_origins: vec![],
                    },
                    crate::check::impls::MemberSrc::Extern { subst, data, .. } => {
                        // the exporter's compiled fn, mirrored: the stub's
                        // ledger row names the declaring package, link
                        // redirects it onto the owner's copy. The fill
                        // STILL lands (the vtable row binds the slot to
                        // the mirror's fn id) — skipping the push left
                        // every (concrete × iface) pair whose members
                        // live in another module with an EMPTY slot,
                        // and the first dispatch trapped.
                        let inst = Inst {
                            key: FnKey::Method {
                                data,
                                name: tm.name.clone(),
                            },
                            subst,
                            iface_origins: vec![],
                        };
                        self.mirror_inst(inst.clone());
                        inst
                    }
                };
                fills.push((concrete, slot, inst));
            }
        }
        for (_, _, inst) in &fills {
            self.compile_queue(inst.clone())?;
        }

        let total_slots: usize = self.ifaces.iter().map(|t| t.methods.len()).sum();
        // the shipped rows: scope → type local → slot — every mounted
        // row gets a slot row of Nones (the shape the wire decode
        // rebuilds, so encode → decode round-trips the table exactly)
        let mut vt: Vec<Vec<Vec<Option<u32>>>> = self
            .types
            .blocks
            .iter()
            .map(|b| vec![vec![None; total_slots]; b.as_ref().map_or(0, |b| b.rows.len())])
            .collect();
        for (ty, slot, inst) in fills {
            if let Some(&fid) = self.inst_map.get(&inst) {
                vt[ty.scope_id() as usize][ty.local_id() as usize][slot as usize] = Some(fid);
            }
        }
        // the async weave's engine-minted fills: the hidden
        // frame's `Future::yield` row and the sleep future's engine-
        // backed row — no AST method nodes, so the walk above can't
        // see them; their (type, slot, fid) fills were recorded at mint.
        // A borrow, never a drain: the rows are idempotent (the same
        // fid rewrites the same slot), and a later pass — the driver
        // builds vtables twice around the fill-body drain — must see
        // them again.
        for (ty, slot, fid) in self.mint.vtable_fills() {
            vt[ty.scope_id() as usize][ty.local_id() as usize][*slot as usize] = Some(*fid);
        }
        Ok(vt)
    }

    // ---- module consts (load-time expressions only) ----

    /// The per-type disposal rows (the cell-death dispatch): entry per
    /// type row — `Some(dispose func id)` when the type carries a
    /// `[disposal]`-marked member, None otherwise, nested scope → type
    /// local (the table's own layout). The engine's release
    /// path reads this table at refcount zero; no vtable and no trait
    /// lookup — the marker IS the designated slot (v20). The member
    /// queues eagerly at its impl (no call site exists); a generic
    /// target was refused at collect — no static row.
    pub(crate) fn disposal_impls(&mut self) -> Vec<Vec<Option<u32>>> {
        let mut out: Vec<Vec<Option<u32>>> = self
            .types
            .blocks
            .iter()
            .map(|b| vec![None; b.as_ref().map_or(0, |b| b.rows.len())])
            .collect();
        let disposal = sym::DISPOSAL_MARKER;
        let datas = self.datas.clone();
        for (_dname, d) in datas {
            for (n, mnode) in &d.methods {
                if mnode.get(self.files).marker().map(|w| w.ident) != Some(disposal) {
                    continue;
                }
                let key = Inst {
                    key: FnKey::Method {
                        data: d.name.clone(),
                        name: n.clone(),
                    },
                    subst: vec![],
                    iface_origins: vec![],
                };
                if let Some(&fid) = self.inst_map.get(&key) {
                    out[d.ty.scope_id() as usize][d.ty.local_id() as usize] = Some(fid);
                }
                break;
            }
        }
        out
    }

    /// The set of types carrying a `[disposal]` member (the SROA
    /// guard): a record of one of these types observes its own lifetime
    /// — the marked member runs at refcount zero — so the optimizer must
    /// not delete its mint. Derived from the DECLARATIONS, so it is
    /// stable at every point of the monomorphization queue.
    pub(crate) fn disposal_set(&self) -> std::collections::HashSet<TypeId> {
        let mut set = std::collections::HashSet::new();
        let disposal = sym::DISPOSAL_MARKER;
        for (_, d) in &self.datas {
            if d.methods
                .iter()
                .any(|(_, m)| m.get(self.files).marker().map(|w| w.ident) == Some(disposal))
            {
                set.insert(d.ty);
            }
        }
        set
    }

    pub(crate) fn compile_module_consts(&mut self) {
        let entries: Vec<ModuleConstRow> = self.module_consts.clone();
        for (_, ty, init, _) in entries {
            let sp = init.span(self.files);
            // the initializer is the DECL's file's node — read through
            // its own file's tree, wherever this walk's scope points
            let decl_ast = self.files.ast(init.file);
            // the load-time law is the exports fold's (`const_lit_bits`):
            // a literal, or its exact bit-level negation (the sign flip
            // — `-inf` and `-0.0` included)
            let lit_is_load_time = match init.value {
                ExprRef::Lit(lh) => matches!(
                    lh.get(decl_ast).lit,
                    Lit::Int(..) | Lit::Float(..) | Lit::Str(_) | Lit::Bool(_)
                ),
                ExprRef::Unary(h) => {
                    let n = h.get(decl_ast);
                    n.op == UnOp::Neg
                        && matches!(
                            n.expr,
                            ExprRef::Lit(lh) if matches!(lh.get(decl_ast).lit, Lit::Float(..))
                        )
                }
                _ => false,
            };
            if !lit_is_load_time {
                self.err(
                    sp,
                    "module `const` initializers must be load-time expressions — literals only in this build",
                );
            }
            let _ = ty;
        }
    }
}
