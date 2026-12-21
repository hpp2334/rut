//! The unit's bodies compile in bands, in fid order, never sorted:
//! the published roots, the private dead-code roots, the closed-union
//! enumeration, and the template window — the TRIAL compilation whose
//! dropped window takes its own diagnostics with it.
use rut_ir::ops::Op;
use rut_ir::program::ModuleExports;
use rut_ir::types::{TyKind, TypeId};
use rut_ir::IdentId;

use crate::pkg::state::{Ctx, FnKey, Inst, TcResult};

use super::PkgCompiler;

/// The template window (v22): the rows, the stubs and the fid range the
/// link drops.
pub(crate) struct TemplateWindow {
    pub(crate) rows: Vec<rut_ir::program::TemplateRow>,
    pub(crate) stubs: Vec<rut_ir::program::TemplateStub>,
    /// `funcs.len()` when no window ran — never zero
    pub(crate) first_fid: u32,
    pub(crate) end_fid: u32,
}

/// Resolve an exports `fn_generics` row back to its unit-local fn decl.
/// The exports spell a module-resident fn MOD-QUALIFIED
/// (`reactive::mutate` — the qualified-use composition law), while the
/// unit's fn table (and every checker-side instantiation key) spells
/// the BARE leaf per module. Both the closed-union enumeration and the
/// template pass must find the real node — keyed the way the checker
/// knows it — or the row silently falls through as a bodyless template
/// (and, once bodies DO compile, the closed-union shapes refuse the
/// stability law). Answers the `(name id, fn node)` pair, matched on
/// the leaf text + the row's module path; `None` leaves the row on its
/// export id (doctored exports refuse loudly downstream).
fn resolve_local_fn<'a>(
    ctx: &Ctx<'a>,
    leaf: IdentId,
    module: &[Box<str>],
) -> Option<(
    rut_ir::Name,
    crate::filed::InFile<rut_ast::Handle<rut_ast::FnNode>>,
)> {
    ctx.fn_nodes
        .iter()
        .find(|(n, node)| {
            let segs = ctx.mods.segments(ctx.mod_of(node.span(ctx.files)));
            n.id == leaf
                && segs.len() == module.len()
                && segs
                    .iter()
                    .zip(module.iter())
                    .all(|(a, b)| *a == b.as_ref())
        })
        .map(|(n, node)| (n.clone(), *node))
}

impl<'a> PkgCompiler<'a> {
    /// The compilation roots: every `offer fn` — the host-callable
    /// surface. A module may have none (pure library shape);
    /// `main` is an ordinary name, never a root by convention.
    pub(super) fn published_bodies(&self) -> Vec<Inst> {
        let mut roots: Vec<Inst> = Vec::new();
        for name in self.ctx.offers.clone() {
            if self.ctx.find_free_fn(name.id) {
                roots.push(Inst::plain(FnKey::Free(name.clone())));
            }
        }
        // library surface: every non-generic `pub fn` is usable, so its body
        // must be compiled even when nothing local calls it. PRIVATE free
        // fns join the roots at the TAIL (see the dead-code-checking block
        // before the final drain) — the pre-snapshot root set stays exactly
        // what the published envelopes were packed with, so every id a
        // consumer may already have bound keeps its local.
        for (name, node) in self.ctx.fn_nodes.clone() {
            let is_pub = self.ctx.exports.iter().any(|(n, _)| *n == name);
            if !is_pub {
                continue;
            }
            if !node.get(self.ctx.files).generics.is_empty() {
                continue;
            }
            // a `pub async fn` roots too (plan10 phase 3): the export
            // materializes its woven body eagerly — the export row needs
            // the woven layout (the start wrapper mints frames of it), and
            // an uncalled export must cross exactly like a called one.
            // GENERIC async fns skipped above stay uncrossed (the weave
            // refuses generics; the use line speaks the gap).
            roots.push(Inst::plain(FnKey::Free(name.clone())));
        }
        // library surface, struct half (the linkable-structs phase): every
        // non-generic data's pub methods are callable from a
        // consumer, so their bodies compile even when nothing local calls
        // them — the inherent export rows carry the fn ids. Generic
        // structs monomorphize per instantiation (the owner-side request
        // machinery seeds their bodies). An async METHOD roots for the
        // refusal only — an async method is refused in this build, dead or
        // called, and the export rows still carry none; generic METHODS
        // stay call-site shapes and cross in no export row. Private methods join
        // at the tail (the dead-code-checking block).
        for (_dname, d) in self.ctx.datas.clone() {
            if !d.generics.is_empty() {
                continue;
            }
            for (mname, mnode) in &d.methods {
                let md = mnode.get(self.ctx.files);
                let exported = md.vis() == Some(rut_ast::Vis::Pub);
                if !exported || !md.generics.is_empty() {
                    continue;
                }
                roots.push(Inst::plain(FnKey::Method {
                    data: d.name.clone(),
                    name: mname.clone(),
                }));
            }
        }
        roots
    }

    /// The dead-code-checking roots: every PRIVATE non-generic
    /// free fn and every private concrete struct method compiles too
    /// — the fused typecheck+codegen walk must see real source whether or
    /// not anything calls it (a bogus body in dead code is a real
    /// diagnostic, and rut-lsp rides this lane). They run HERE, after the
    /// exports snapshot + seed attach + the seed scans: their bodies mint
    /// type rows, and a row minted before the snapshot would shift every
    /// later local and stale the ids a consumer already bound — the
    /// exports must keep byte-matching this compile). Appended tail ids
    /// ride no export row; `ensure_inst`
    /// dedups, so a private fn an earlier root's call site already
    /// reached compiles exactly once.
    ///
    /// A body is call-site-shaped only when its Inst key NEEDS a call
    /// site: a generic substitution, or a trait-object parameter's
    /// `iface_origins`. A private FREE fn with box params stays
    /// call-site-shaped: the call mints its Inst with one concrete origin
    /// per box param (the specialization law — the origins ride the KEY),
    /// so an origin-less eager root would be a SECOND instantiation whose
    /// boxed lanes refuse (the origin law). Its body checks at its call
    /// sites, where the origins are known. Methods need no such gate —
    /// their Inst keys never carry origins — and a generic body stays
    /// call-site-shaped everywhere (no substitution roots it). `async`
    /// is neither a substitution nor an origin: a non-generic free fn is
    /// a compile root whatever its modifiers, so a dead async body
    /// checks right here, exactly like a sync one. An async METHOD
    /// roots the same way — for the refusal only: its compile refuses
    /// at the landing (`async methods are not woven in this build`).
    pub(super) fn private_bodies(&mut self) -> Vec<Inst> {
        let mut late_roots: Vec<Inst> = Vec::new();
        for (name, node) in self.ctx.fn_nodes.clone() {
            let is_pub = self.ctx.exports.iter().any(|(n, _)| *n == name);
            if is_pub {
                continue;
            }
            let fd = node.get(self.ctx.files);
            // a host row's thunk is the unit lay's `HostThunk` inst —
            // the row never roots as a body (there is no body)
            if matches!(fd.linkage(), rut_ast::Linkage::Host) {
                continue;
            }
            if !fd.generics.is_empty() {
                continue;
            }
            // the signature resolves in the fn's module
            let module = self.ctx.mod_of(node.span(self.ctx.files));
            let boxed = self.ctx.in_mod(module, |ctx| {
                fd.params.iter().any(|&p| match p {
                    rut_ast::ParamRef::Param(ph) => match ph.get(ctx.ast()).ty {
                        Some(t) => {
                            let ty = ctx.resolve_sig_ty(t, &[], None);
                            matches!(ctx.types.kind(ty), TyKind::IfaceObj { .. })
                        }
                        None => false,
                    },
                    _ => false,
                })
            });
            if boxed {
                continue;
            }
            late_roots.push(Inst::plain(FnKey::Free(name.clone())));
        }
        for (dname, d) in self.ctx.datas.clone() {
            if !d.generics.is_empty() {
                continue;
            }
            for (mname, mnode) in &d.methods {
                let md = mnode.get(self.ctx.files);
                let exported = md.vis() == Some(rut_ast::Vis::Pub);
                if exported || !md.generics.is_empty() {
                    continue;
                }
                late_roots.push(Inst::plain(FnKey::Method {
                    data: self.ctx.any_label(dname),
                    name: mname.clone(),
                }));
            }
        }
        late_roots
    }

    /// ---- the closed-union export enumeration ----
    ///
    /// An exported generic fn whose EVERY parameter carries a closed
    /// union bound has finitely many instantiations: the pack compiles
    /// each member HERE (concrete substitution — the bodies are
    /// ordinary fns, below the template window) and the delivery law's
    /// FIRST lane answers every consumer request from the pack-time
    /// ledger. No template row, no placeholder compile — which is the
    /// point: a closed-union body may branch on the member
    /// (`is_same_type<T, f32>()`, the per-width dispatch), and a fold
    /// baked into
    /// a placeholder template would lie for all but one width. The union
    /// bound's admission at every call site keeps the request set
    /// inside the enumeration, so a ledger miss for these names is
    /// impossible in a sound bundle (an out-of-union request is the
    /// loud refusal).
    ///
    /// Answers the enumerated export ids — the template window skips
    /// exactly these rows (a closed-union fn rides the ledger; no
    /// template row, no placeholder compile).
    pub(super) fn enumerate_closed_unions(
        &mut self,
        exports: &ModuleExports,
    ) -> TcResult<std::collections::HashSet<IdentId>> {
        let mut enumerated: std::collections::HashSet<IdentId> = std::collections::HashSet::new();
        if !exports.fn_generics.is_empty() {
            let mut seeds: Vec<crate::pkg::state::Inst> = Vec::new();
            let saved_mod = self.ctx.cur_mod;
            for g in &exports.fn_generics {
                let Some((local_name, node)) = resolve_local_fn(&self.ctx, g.name.id, &g.module)
                else {
                    continue;
                };
                // the fn's bounds resolve in the FN's file (the declaration's
                // own scope — the same law a substitution admits under)
                self.ctx.enter(node.file);
                let bounds: Vec<(rut_ir::IdentId, crate::filed::InFile<rut_ast::TyRef>)> = node
                    .get(self.ctx.files)
                    .bounds
                    .iter()
                    .map(|(g, t)| (g.ident, crate::filed::InFile::new(node.file, *t)))
                    .collect();
                // every parameter must carry a bound whose members are ALL
                // concrete (a trait member admits infinitely many
                // satisfiers — that decl stays on the template lane)
                let mut per_param: Vec<Vec<TypeId>> = Vec::new();
                let mut closed = true;
                for p in &g.params {
                    let Some((_, bnode)) = bounds.iter().find(|(b, _)| *b == p.id) else {
                        closed = false;
                        break;
                    };
                    let Some(members) = self.ctx.bound_concrete_members(*bnode) else {
                        closed = false;
                        break;
                    };
                    if members.is_empty() {
                        closed = false;
                        break;
                    }
                    per_param.push(members);
                }
                if !closed {
                    continue;
                }
                // the cartesian product over the members (calc's shape is
                // one union-bound param — the product is its member list)
                let mut combos: Vec<Vec<TypeId>> = vec![Vec::new()];
                for members in &per_param {
                    let mut next = Vec::new();
                    for combo in &combos {
                        for &m in members {
                            let mut c = combo.clone();
                            c.push(m);
                            next.push(c);
                        }
                    }
                    combos = next;
                }
                for combo in combos {
                    let subst: Vec<(rut_ir::Name, TypeId)> =
                        g.params.iter().cloned().zip(combo).collect();
                    // the seed keys the LOCAL name id — the checker's
                    // FnKey::Free resolution walks `fn_nodes` by that id,
                    // and a mod-qualified key misses it (the silent
                    // empty-body lane: "unknown fn — already diagnosed")
                    seeds.push(crate::pkg::state::Inst {
                        key: crate::pkg::state::FnKey::Free(local_name.clone()),
                        subst,
                        iface_origins: vec![],
                    });
                }
                enumerated.insert(g.name.id);
            }
            self.ctx.cur_mod = saved_mod;
            if !seeds.is_empty() {
                for inst in seeds {
                    let _ = self.ctx.ensure_inst(inst.clone());
                }
                self.ctx.drain_queue()?;
            }
        }
        Ok(enumerated)
    }

    /// ---- the template pass (v22): generic bodies ride the binary ----
    ///
    /// Every exported generic decl compiles ONCE here, against its
    /// `#<param>` placeholder rows, and the body appends after the
    /// module's functions. A consumer-spelled shape the pack-time closure
    /// never saw (`decode_json<Todo>`) monomorphizes at LINK from these
    /// rows — the delivery law: a generic export serves requests from
    /// the pack-time ledger OR its templates, never from source. Nested
    /// generic calls inside a template cascade to the callee's own
    /// template fid (lazily emitted by the same drain, depth-first over
    /// the template graph; a cycle is the compile error it always was),
    /// and a bound-member call the placeholder row cannot resolve mints
    /// a STUB the wire records. The window's requests are consumed here —
    /// the materialization re-derives them from the template bodies.
    ///
    /// The window is built BEFORE the condition is tested, so a unit
    /// with no templates carries `funcs.len()` for both ends — never
    /// zero.
    pub(super) fn compile_templates(
        &mut self,
        enumerated: &std::collections::HashSet<IdentId>,
        exports: &ModuleExports,
    ) -> TcResult<TemplateWindow> {
        let mut window = TemplateWindow {
            rows: Vec::new(),
            stubs: Vec::new(),
            first_fid: self.ctx.funcs.len() as u32,
            end_fid: self.ctx.funcs.len() as u32,
        };
        if !exports.fn_generics.is_empty()
            || exports
                .inherents
                .iter()
                .any(|ih| ih.methods.iter().any(|m| m.local == 0))
        {
            let pre_requests = self.ctx.inst_requests.len();
            let pre_fns = self.ctx.ledger_fns.len();
            let pre_tys = self.ctx.ledger_types.len();
            let pre_diags = self.ctx.diags.len();
            self.ctx.template_first_fid = window.first_fid;
            // the decl list, in exports order: the exported generic fns
            // (the exports' fn_generics order), then the exported generic
            // methods (a generic struct's members, or a generic method on a
            // plain struct — the inherents order). The bounds ride the
            // decl — read back directly at the rows below.
            enum Decl {
                Free {
                    name: rut_ir::Name,
                    generics: Vec<rut_ir::Name>,
                    bounds: Vec<IdentId>,
                },
                Method {
                    data: rut_ir::Name,
                    name: rut_ir::Name,
                    generics: Vec<rut_ir::Name>,
                    bounds: Vec<IdentId>,
                },
            }
            let mut decls: Vec<Decl> = Vec::new();
            for g in &exports.fn_generics {
                // a closed-union fn rides the ledger (the enumeration
                // above) — no template row, no placeholder compile
                if enumerated.contains(&g.name.id) {
                    continue;
                }
                // The export row spells a module-resident fn MOD-QUALIFIED
                // while the unit's fn table (and every checker-side
                // instantiation key) spells the BARE leaf per module —
                // resolve the row back to its unit-local decl (see
                // [`resolve_local_fn`]) so the template roots key the ids
                // the checker knows and the placeholder bodies actually
                // compile. An unresolved row (doctored exports) keeps the
                // export id: the row emits, but the materialization match
                // refuses it loudly.
                let (local_name, node) = resolve_local_fn(&self.ctx, g.name.id, &g.module)
                    .map(|(n, node)| (n, Some(node)))
                    .unwrap_or((g.name.clone(), None));
                let bounds: Vec<IdentId> = node
                    .map(|node| {
                        node.get(self.ctx.files)
                            .bounds
                            .iter()
                            .map(|(g, _)| g.ident)
                            .collect()
                    })
                    .unwrap_or_default();
                decls.push(Decl::Free {
                    name: local_name,
                    generics: g.params.clone(),
                    bounds,
                });
            }
            for (_dname, d) in self.ctx.datas.clone() {
                for (mname, mnode) in &d.methods {
                    let md = mnode.get(self.ctx.files);
                    if md.vis() != Some(rut_ast::Vis::Pub) || md.is_async() {
                        continue;
                    }
                    if d.generics.is_empty() && md.generics.is_empty() {
                        continue;
                    }
                    let mut generics = d.generics.clone();
                    generics.extend(md.generics.iter().map(|g| self.ctx.ir_name(*g)));
                    let mut bounds: Vec<IdentId> = d.requires.iter().map(|(g, _)| g.id).collect();
                    bounds.extend(md.bounds.iter().map(|(g, _)| g.ident));
                    decls.push(Decl::Method {
                        data: d.name.clone(),
                        name: mname.clone(),
                        generics,
                        bounds,
                    });
                }
            }
            // mint the placeholder substitutions and queue every template
            // root — ensure_inst appends in decl order, so the exported
            // rows' fids are in exports order
            let mut roots = Vec::new();
            for decl in &decls {
                let (name, data, generics, bounds) = match decl {
                    Decl::Free {
                        name,
                        generics,
                        bounds,
                    } => (name, None, generics, bounds),
                    Decl::Method {
                        data,
                        name,
                        generics,
                        bounds,
                    } => (name, Some(data), generics, bounds),
                };
                let subst: Vec<(rut_ir::Name, TypeId)> = generics
                    .iter()
                    .cloned()
                    .map(|p| (p.clone(), self.ctx.param_placeholder(p)))
                    .collect();
                let key = match data {
                    Some(d) => FnKey::Method {
                        data: d.clone(),
                        name: name.clone(),
                    },
                    None => FnKey::Free(name.clone()),
                };
                let inst = Inst {
                    key,
                    subst,
                    iface_origins: vec![],
                };
                let fid = self.ctx.ensure_inst(inst.clone());
                roots.push((inst, fid, bounds.clone()));
            }
            let failed = self.ctx.drain_queue().is_err();
            // the STABILITY law (v22): a template body's repr-carrying ops
            // must be grounded — any op whose type operand mentions a
            // `#<param>` placeholder row bakes the placeholder's own Ref
            // repr; a different byte means emission depended on the
            // concrete T beyond the TypeId operands. The offending window
            // drops (the pack's templates-must-emit gate refuses when
            // bodies were required — the pinned recipe).
            let stable = check_template_stability(&self.ctx, window.first_fid).is_none();
            if !failed && stable && self.ctx.diags.is_empty() {
                // the rows: the roots' fids, in decl order; the window's
                // stubs ride the section table
                for (inst, fid, bounds) in roots {
                    let (name, data) = match &inst.key {
                        FnKey::Free(n) => (n.clone(), None),
                        FnKey::Method { data, name } => (name.clone(), Some(data.clone())),
                        _ => continue,
                    };
                    let kind = match data {
                        Some(d) => rut_ir::program::TemplateKind::Method {
                            data: d.id,
                            name: name.id,
                        },
                        None => rut_ir::program::TemplateKind::Free { name: name.id },
                    };
                    let param_rows: Vec<TypeId> = inst.subst.iter().map(|(_, t)| *t).collect();
                    window.rows.push(rut_ir::program::TemplateRow {
                        kind,
                        param_rows,
                        bounds,
                        fid,
                    });
                }
                // the closed-union evidence never rides the wire: the members'
                // LEDGER rows (concrete subst + real bodies, below the template
                // window) are what the pack/mount gates read as proof the
                // open-looking exports are closed (the generic members all served).

                // the window's end: every body + stub the drain appended —
                // link drops the whole range from the merged table (the
                // templates serve the PRE-link owner mount only)
                window.end_fid = self.ctx.funcs.len() as u32;
                window.stubs = self
                    .ctx
                    .member_stubs
                    .iter()
                    .map(|(fid, param, member)| rut_ir::program::TemplateStub {
                        fid: *fid,
                        param: *param,
                        member: member.id,
                    })
                    .collect();
            } else {
                // the window could not lower as placeholder-stable bodies:
                // drop it WHOLE (funcs back to the window start, the
                // window's ledger rows with it, and the TRIAL's diagnostics
                // with them — they describe a compilation that does not
                // ship). The drop is local to this window — an ordinary
                // directory compile is untouched.
                self.ctx.funcs.truncate(window.first_fid as usize);
                window.end_fid = self.ctx.funcs.len() as u32;
                self.ctx.ledger_fns.truncate(pre_fns);
                self.ctx.ledger_types.truncate(pre_tys);
                self.ctx.diags.truncate(pre_diags);
                window.rows.clear();
                window.stubs.clear();
                window.first_fid = self.ctx.funcs.len() as u32;
            }
            self.ctx.inst_requests.truncate(pre_requests);
            self.ctx.template_first_fid = u32::MAX;
            self.ctx.template_params.clear();
            self.ctx.member_stubs.clear();
        }
        Ok(window)
    }
}

/// The template stability law (v22): a template body's emission must
/// have followed the MECHANICAL rule — every repr-carrying op bakes the
/// repr its (template-side) type operands resolve to. A different byte
/// means emission depended on the concrete T beyond the TypeId
/// operands, and the materialization's rewrite could not repair it.
/// Returns `(fn name, construct)` on the first violation.
fn check_template_stability(ctx: &Ctx, first_fid: u32) -> Option<(String, String)> {
    for fc in ctx.funcs.iter().skip(first_fid as usize) {
        let reg_ty = |r: u16| -> TypeId {
            fc.regs
                .get(r as usize)
                .copied()
                .unwrap_or(rut_ir::types::TY_NIL)
        };
        let field_ty = |t: TypeId, field: u32| -> Option<TypeId> {
            // record cells: the weave's field ops target frame rows the
            // same audit rides
            match ctx.types.kind(t) {
                TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => {
                    fields.get(field as usize).map(|f| f.ty)
                }
                _ => None,
            }
        };
        let arr_elem = |t: TypeId| -> Option<TypeId> {
            match ctx.types.kind(t) {
                TyKind::Array { elem } => Some(*elem),
                _ => None,
            }
        };
        let refuse = |fc: &rut_ir::program::FuncCode, what: &str| -> Option<(String, String)> {
            Some((fc.name.to_string(), what.to_string()))
        };
        for op in &fc.code {
            match op {
                Op::GetF {
                    obj, field, repr, ..
                }
                | Op::SetF {
                    obj, field, repr, ..
                } => {
                    let want = field_ty(reg_ty(*obj), *field).map(|f| ctx.types.repr_of(f));
                    if let Some(w) = want {
                        if w != *repr {
                            return refuse(
                                fc,
                                "a field access whose baked repr is not the field type's",
                            );
                        }
                    }
                }
                Op::ArrGet { arr, repr, .. } | Op::ArrSet { arr, repr, .. } => {
                    if let Some(e) = arr_elem(reg_ty(*arr)) {
                        if ctx.types.elem_of(e) != *repr {
                            return refuse(
                                fc,
                                "an array element op whose baked repr is not the element type's",
                            );
                        }
                    }
                }
                Op::ArrGetF {
                    obj, field, repr, ..
                }
                | Op::ArrSetF {
                    obj, field, repr, ..
                } => {
                    let want = field_ty(reg_ty(*obj), *field)
                        .and_then(arr_elem)
                        .map(|e| ctx.types.elem_of(e));
                    if let Some(w) = want {
                        if w != *repr {
                            return refuse(
                                fc,
                                "a field-array op whose baked repr is not the element type's",
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }
    None
}
