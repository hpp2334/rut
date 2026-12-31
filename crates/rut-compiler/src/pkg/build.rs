//! What ONE package compile owns while it runs: its diagnostics, its
//! local code sink, its declaration rows, the template closure and its
//! dispatch rows. Private fields; every question and write is a door.

use crate::vocab::types::TypeId;
use rut_ast::lexer::diag::{Diag, DIAG_MAX, DIAG_SUMMARY};
use rut_ast::lexer::span::Span;
use rut_ast::Doc;
use rut_ast::IdentId;
use std::collections::HashMap;

use crate::filed::InFile;
use crate::graph::OwnedDiag;
use crate::key::Spec;
use crate::keyed::{
    BodyCode, BodyEntry, BodyKey, BodySite, DeclEntry, DeclSpec, DispatchRows, LocalBody,
    LocalIface, LocalSlot, LocalTy, NodeId, NodeKey, Specialization, Template, TypeKey,
};
use crate::module_tree::ModuleId;
use crate::pkg::scope::{DeclKind, PkgScope};
use crate::pkg::state::{TcResult, Types};
use crate::session::files::{ModuleFileSpan, PkgFiles};
use crate::session::Pkg;
use crate::typed::TypedIr;

/// One package compile's owned state.
pub(crate) struct Build<'a> {
    files: &'a PkgFiles<'a>,
    pkg_spec: Spec,
    diags: Vec<OwnedDiag>,
    scratch_insts: HashMap<(IdentId, Vec<TypeId>), TypeId>,
    /// this package's own code sink (local body/const numbering)
    program: ProgramCode,
    decls: Vec<DeclEntry>,
    decl_index: HashMap<NodeKey, usize>,
    templates: Vec<Template>,
    specializations: Vec<Specialization>,
    body_irs: BodyIrStore,
    dispatch: DispatchRows,
    cycle_stack: std::rc::Rc<std::cell::RefCell<Vec<NodeKey>>>,
    /// finalised rows read by `Compile::snapshot`
    final_bodies: Vec<BodyEntry>,
}

impl<'a> Build<'a> {
    pub(crate) fn over(pkg: &'a Pkg<'a>) -> Build<'a> {
        Build {
            files: &pkg.files,
            pkg_spec: pkg.spec.clone(),
            diags: Vec::new(),
            scratch_insts: HashMap::new(),
            program: ProgramCode::new(),
            decls: Vec::new(),
            decl_index: HashMap::new(),
            templates: Vec::new(),
            specializations: Vec::new(),
            body_irs: BodyIrStore::new(),
            dispatch: DispatchRows::default(),
            cycle_stack: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
            final_bodies: Vec::new(),
        }
    }

    pub(crate) fn scratch_inst_of(&self, decl: IdentId, args: &[TypeId]) -> Option<TypeId> {
        self.scratch_insts.get(&(decl, args.to_vec())).copied()
    }

    pub(crate) fn record_scratch_inst(&mut self, decl: IdentId, args: Vec<TypeId>, ty: TypeId) {
        self.scratch_insts.insert((decl, args), ty);
    }

    // ---- diagnostics: born with their owner package ----

    pub(crate) fn err(&mut self, at: ModuleFileSpan, msg: impl Into<String>) {
        let diag = if at.is_none() {
            Diag::new(at.span(), msg)
        } else {
            self.files.diag(at, msg)
        };
        self.err_diag(self.pkg_spec.clone(), diag);
    }

    pub(crate) fn err_diag(&mut self, pkg: Spec, diag: Diag) {
        self.record_diag(pkg, diag);
    }

    /// One package budget: exact duplicate rows drop, the first
    /// `nesting too deep` row survives past the cap, and a marker row
    /// records overflow; the flat canonicalization runs in `take_diags`.
    fn record_diag(&mut self, pkg: Spec, diag: Diag) {
        if diag.msg == DIAG_SUMMARY {
            return;
        }
        if self.diags.iter().any(|o| o.diag == diag) {
            return;
        }
        let real = self
            .diags
            .iter()
            .filter(|o| o.diag.msg != DIAG_SUMMARY)
            .count();
        let is_nest = diag.msg == "nesting too deep";
        let has_nest = self.diags.iter().any(|o| o.diag.msg == "nesting too deep");
        if real < DIAG_MAX || (is_nest && !has_nest) {
            self.diags.push(OwnedDiag { pkg, diag });
            return;
        }
        if !self.diags.iter().any(|o| o.diag.msg == DIAG_SUMMARY) {
            self.diags.push(OwnedDiag {
                pkg: self.pkg_spec.clone(),
                diag: Diag::new(Span::new(0, 0), DIAG_SUMMARY),
            });
        }
    }

    pub(crate) fn diags(&self) -> &[OwnedDiag] {
        &self.diags
    }

    pub(crate) fn extend_diags(&mut self, rows: impl IntoIterator<Item = Diag>) {
        let pkg = self.pkg_spec.clone();
        for diag in rows {
            self.record_diag(pkg.clone(), diag);
        }
    }

    pub(crate) fn take_diags(&mut self) -> Vec<OwnedDiag> {
        let raw = std::mem::take(&mut self.diags);
        let flat: Vec<Diag> = raw.iter().map(|o| o.diag.clone()).collect();
        let canonical = Doc::canonical_panel(flat);
        let mut pool = raw;
        let mut out = Vec::with_capacity(canonical.len());
        for diag in canonical {
            if let Some(pos) = pool.iter().position(|o| o.diag == diag) {
                out.push(pool.remove(pos));
            } else {
                out.push(OwnedDiag {
                    pkg: self.pkg_spec.clone(),
                    diag,
                });
            }
        }
        out
    }

    pub(crate) fn truncate_diags(&mut self, mark: usize) {
        self.diags.truncate(mark);
    }

    // ---- code ----

    pub(crate) fn body_slot(&mut self, key: BodyKey) -> LocalBody {
        let name = match &key {
            BodyKey::Node { node, .. } => format!("body@{:?}:{}", node.node.kind, node.node.idx),
        };
        let fid = self.program.slot_key(&key, &name).0;
        LocalBody(fid)
    }

    /// Reserve/reuse a body slot and record the source site that refers
    /// to it (the Linker renders an unresolved body at that site).
    pub(crate) fn body_slot_at(&mut self, key: BodyKey, at: ModuleFileSpan) -> LocalBody {
        let slot = self.body_slot(key);
        if !at.is_none() {
            self.program.record_site(
                slot.0,
                BodySite {
                    module: at.file,
                    span: at.span(),
                },
            );
        }
        slot
    }

    pub(crate) fn define_body(&mut self, key: BodyKey, code: BodyCode) -> LocalBody {
        let slot = self.body_slot(key);
        self.program.write_body(slot.0, code);
        slot
    }

    pub(crate) fn body_of_key(&self, key: &BodyKey) -> Option<LocalBody> {
        self.program.key_slot(key).map(LocalBody)
    }

    pub(crate) fn body_defined(&self, key: &BodyKey) -> bool {
        self.program
            .key_slot(key)
            .and_then(|slot| self.program.bodies().get(slot as usize))
            .is_some_and(|code| code.is_some())
    }

    // ---- declarations / templates / dispatch / body IR ----

    pub(crate) fn put_decls(&mut self, decls: Vec<DeclEntry>) {
        let mut index = HashMap::with_capacity(decls.len());
        for (i, d) in decls.iter().enumerate() {
            let prev = index.insert(d.key.clone(), i);
            debug_assert!(prev.is_none(), "duplicate declaration key in Build");
        }
        self.decl_index = index;
        self.decls = decls;
    }

    pub(crate) fn decls(&self) -> &[DeclEntry] {
        &self.decls
    }

    pub(crate) fn decl(&self, key: &NodeKey) -> Option<&DeclEntry> {
        let &i = self.decl_index.get(key)?;
        self.decls.get(i)
    }

    pub(crate) fn decl_mut(&mut self, key: &NodeKey) -> Option<&mut DeclEntry> {
        let &i = self.decl_index.get(key)?;
        self.decls.get_mut(i)
    }

    /// Resolve one own-package declaration by its typed module/node address —
    /// the own-import binding's target (never the local spelling).
    pub(crate) fn decl_at(&self, module: ModuleId, node: NodeId) -> Option<&DeclEntry> {
        let key = NodeKey {
            pkg: self.pkg_spec.clone(),
            module,
            node,
        };
        self.decl(&key)
    }

    /// A free-function declaration's source node by its key.
    pub(crate) fn fn_node(
        &self,
        key: &NodeKey,
    ) -> Option<InFile<rut_ast::Handle<rut_ast::FnNode>>> {
        self.decl(key)?;
        let any = rut_ast::AnyHandle {
            kind: key.node.kind,
            idx: key.node.idx,
        };
        any.downcast::<rut_ast::FnNode>()
            .map(|h| InFile::new(key.module, h))
    }

    pub(crate) fn push_decl(&mut self, d: DeclEntry) {
        let slot = self.decls.len();
        let prev = self.decl_index.insert(d.key.clone(), slot);
        debug_assert!(prev.is_none(), "duplicate declaration key in Build");
        self.decls.push(d);
    }

    pub(crate) fn decl_named(
        &self,
        scope: &PkgScope<'_>,
        m: ModuleId,
        name: IdentId,
        kind: DeclKind,
    ) -> Option<&DeclEntry> {
        let key = scope.key_in(m, name, kind)?;
        self.decl(&key)
    }

    pub(crate) fn decl_global(
        &self,
        scope: &PkgScope<'_>,
        name: IdentId,
        kind: DeclKind,
    ) -> Option<&DeclEntry> {
        let key = scope.key_global(name, kind)?;
        self.decl(&key)
    }

    pub(crate) fn data_in(
        &self,
        scope: &PkgScope<'_>,
        m: ModuleId,
        name: IdentId,
    ) -> Option<&DeclEntry> {
        self.decl_named(scope, m, name, DeclKind::Struct)
    }

    pub(crate) fn find_data(&self, scope: &PkgScope<'_>, name: IdentId) -> Option<&DeclEntry> {
        self.decl_global(scope, name, DeclKind::Struct)
    }

    pub(crate) fn enum_in(
        &self,
        scope: &PkgScope<'_>,
        m: ModuleId,
        name: IdentId,
    ) -> Option<&DeclEntry> {
        self.decl_named(scope, m, name, DeclKind::Enum)
    }

    pub(crate) fn find_enum(&self, scope: &PkgScope<'_>, name: IdentId) -> Option<&DeclEntry> {
        self.decl_global(scope, name, DeclKind::Enum)
    }

    pub(crate) fn iface_in(
        &self,
        scope: &PkgScope<'_>,
        m: ModuleId,
        name: IdentId,
    ) -> Option<&DeclEntry> {
        self.decl_named(scope, m, name, DeclKind::Interface)
    }

    pub(crate) fn find_iface(&self, scope: &PkgScope<'_>, name: IdentId) -> Option<&DeclEntry> {
        self.decl_global(scope, name, DeclKind::Interface)
    }

    pub(crate) fn alias_in(
        &self,
        scope: &PkgScope<'_>,
        m: ModuleId,
        name: IdentId,
    ) -> Option<&DeclEntry> {
        self.decl_named(scope, m, name, DeclKind::Alias)
    }

    pub(crate) fn find_alias(&self, scope: &PkgScope<'_>, name: IdentId) -> Option<&DeclEntry> {
        self.decl_global(scope, name, DeclKind::Alias)
    }

    pub(crate) fn fn_in(
        &self,
        scope: &PkgScope<'_>,
        m: ModuleId,
        name: IdentId,
    ) -> Option<InFile<rut_ast::Handle<rut_ast::FnNode>>> {
        let key = scope.key_in(m, name, DeclKind::Fn)?;
        self.decl(&key)?;
        let any = rut_ast::AnyHandle {
            kind: key.node.kind,
            idx: key.node.idx,
        };
        any.downcast::<rut_ast::FnNode>()
            .map(|h| InFile::new(key.module, h))
    }

    pub(crate) fn const_key_in(
        &self,
        scope: &PkgScope<'_>,
        m: ModuleId,
        name: IdentId,
    ) -> Option<NodeKey> {
        let key = scope.key_in(m, name, DeclKind::Const)?;
        self.decl(&key)?;
        Some(key)
    }

    pub(crate) fn intrinsic_fn_decl(
        &self,
        id: IdentId,
    ) -> Option<InFile<rut_ast::Handle<rut_ast::FnNode>>> {
        for entry in &self.decls {
            if entry.name.id != id {
                continue;
            }
            if !matches!(
                &entry.kind,
                DeclSpec::Function {
                    linkage: crate::vocab::Linkage::Intrinsic,
                    ..
                }
            ) {
                continue;
            }
            let any = rut_ast::AnyHandle {
                kind: entry.key.node.kind,
                idx: entry.key.node.idx,
            };
            if let Some(h) = any.downcast::<rut_ast::FnNode>() {
                return Some(InFile::new(entry.key.module, h));
            }
        }
        None
    }

    pub(crate) fn data_of_method(
        &self,
        scope: &PkgScope<'_>,
        mnode: InFile<rut_ast::Handle<rut_ast::MethodDeclNode>>,
    ) -> Option<&DeclEntry> {
        let key = scope.node_key(mnode.file, mnode.value.any());
        self.decls.iter().find(|d| match &d.kind {
            DeclSpec::Struct { methods, .. } => methods.iter().any(|mk| mk == &key),
            _ => false,
        })
    }

    pub(crate) fn record_impl(&mut self, ty: LocalTy, iface: LocalIface) {
        if !self.dispatch.type_impls.contains(&(ty, iface)) {
            self.dispatch.type_impls.push((ty, iface));
        }
    }

    pub(crate) fn fill_vtable(
        &mut self,
        ty: LocalTy,
        iface: LocalIface,
        slot: LocalSlot,
        body: LocalBody,
    ) {
        if let Some((_, _, fills)) = self
            .dispatch
            .vtables
            .iter_mut()
            .find(|(t, i, _)| *t == ty && *i == iface)
        {
            if let Some(e) = fills.iter_mut().find(|(s, _)| *s == slot) {
                e.1 = body;
            } else {
                fills.push((slot, body));
            }
        } else {
            self.dispatch.vtables.push((ty, iface, vec![(slot, body)]));
        }
    }

    pub(crate) fn set_disposal(&mut self, ty: LocalTy, body: LocalBody) {
        if let Some(e) = self.dispatch.disposals.iter_mut().find(|(t, _)| *t == ty) {
            e.1 = body;
        } else {
            self.dispatch.disposals.push((ty, body));
        }
    }

    pub(crate) fn dispatch(&self) -> &DispatchRows {
        &self.dispatch
    }

    pub(crate) fn put_templates(&mut self, tpls: Vec<Template>) {
        self.templates = tpls;
    }

    pub(crate) fn templates(&self) -> &[Template] {
        &self.templates
    }

    pub(crate) fn specializations(&self) -> &[Specialization] {
        &self.specializations
    }

    pub(crate) fn find_specialization(
        &self,
        generic: &NodeKey,
        type_args: &[TypeKey],
    ) -> Option<LocalBody> {
        self.specializations
            .iter()
            .find(|s| &s.generic == generic && s.type_args == type_args)
            .map(|s| s.body)
    }

    pub(crate) fn record_specialization(&mut self, spec: Specialization) {
        if self
            .find_specialization(&spec.generic, &spec.type_args)
            .is_none()
        {
            self.specializations.push(spec);
        }
    }

    pub(crate) fn undo_specialization(&mut self, generic: &NodeKey, type_args: &[TypeKey]) {
        self.specializations
            .retain(|s| &s.generic != generic || s.type_args != type_args);
    }

    pub(crate) fn enter_cycle(
        &mut self,
        decl: NodeKey,
        owner: Spec,
        diag: Diag,
    ) -> TcResult<CycleGuard> {
        let mut stack = self.cycle_stack.borrow_mut();
        if stack.contains(&decl) {
            drop(stack);
            self.err_diag(owner, diag);
            return Err(());
        }
        stack.push(decl.clone());
        drop(stack);
        Ok(CycleGuard {
            stack: self.cycle_stack.clone(),
            decl,
        })
    }

    pub(crate) fn put_body_ir(&mut self, key: BodyKey, ir: TypedIr) {
        self.body_irs.put(key, ir);
    }

    pub(crate) fn body_ir_entries(&self) -> impl Iterator<Item = (&BodyKey, &TypedIr)> + '_ {
        self.body_irs.entries()
    }

    pub(crate) fn body_ir(&self, key: &BodyKey) -> Option<&TypedIr> {
        self.body_irs.get(key)
    }

    pub(crate) fn take_body_ir(&mut self, key: &BodyKey) -> Option<TypedIr> {
        self.body_irs.take(key)
    }

    pub(crate) fn record_offers(&mut self, offers: Vec<(crate::vocab::Name, LocalBody)>) {
        self.program.set_offers(offers);
    }

    pub(crate) fn offers(&self) -> &[(crate::vocab::Name, LocalBody)] {
        self.program.offers()
    }

    pub(crate) fn offers_table(&self) -> Vec<(crate::vocab::Name, LocalBody)> {
        let mut out = Vec::new();
        for d in &self.decls {
            if !matches!(d.kind, DeclSpec::Function { offer: true, .. }) {
                continue;
            }
            let key = BodyKey::Node {
                node: d.key.clone(),
                type_args: Vec::new(),
            };
            if let Some(body) = self.body_of_key(&key) {
                out.push((d.name.clone(), body));
            }
        }
        out
    }

    pub(crate) fn bodies(&self) -> &[BodyEntry] {
        &self.final_bodies
    }

    /// Turn the keyed code slots into the contract's `BodyEntry` rows,
    /// and the code's const pool into keyed `PoolConst` rows.
    pub(crate) fn finalize(&mut self, _types: &Types) {
        let slots = self.program.bodies().to_vec();
        let keys = self.program.slot_listing();
        let mut bodies = Vec::with_capacity(slots.len());
        for (fid, slot) in slots.iter().enumerate() {
            let key = keys
                .get(fid)
                .and_then(|k| k.clone())
                .expect("every program code slot carries its BodyKey");
            bodies.push(BodyEntry {
                key,
                code: slot.clone(),
                site: self.program.slot_site(fid as u32),
            });
        }
        self.final_bodies = bodies;
    }
}

/// The compile's retained typed body IRs: an insertion-ordered vector
/// paired with a lockstep position index, so put/get/take are O(1) and
/// iteration stays in insertion order.
struct BodyIrStore {
    entries: Vec<(BodyKey, Option<TypedIr>)>,
    index: HashMap<BodyKey, usize>,
}

impl BodyIrStore {
    fn new() -> BodyIrStore {
        BodyIrStore {
            entries: Vec::new(),
            index: HashMap::new(),
        }
    }

    fn put(&mut self, key: BodyKey, ir: TypedIr) {
        if let Some(&slot) = self.index.get(&key) {
            self.entries[slot].1 = Some(ir);
        } else {
            let slot = self.entries.len();
            self.index.insert(key.clone(), slot);
            self.entries.push((key, Some(ir)));
        }
    }

    fn entries(&self) -> impl Iterator<Item = (&BodyKey, &TypedIr)> + '_ {
        self.entries
            .iter()
            .filter_map(|(key, ir)| ir.as_ref().map(|ir| (key, ir)))
    }

    fn get(&self, key: &BodyKey) -> Option<&TypedIr> {
        let &slot = self.index.get(key)?;
        self.entries.get(slot)?.1.as_ref()
    }

    fn take(&mut self, key: &BodyKey) -> Option<TypedIr> {
        let slot = self.index.remove(key)?;
        self.entries.get_mut(slot)?.1.take()
    }
}

/// The generic-instantiation cycle guard (RAII over the active stack).
pub(crate) struct CycleGuard {
    stack: std::rc::Rc<std::cell::RefCell<Vec<NodeKey>>>,
    decl: NodeKey,
}

impl Drop for CycleGuard {
    fn drop(&mut self) {
        let mut s = self.stack.borrow_mut();
        if let Some(pos) = s.iter().rposition(|k| k == &self.decl) {
            s.remove(pos);
        }
    }
}

/// The package's code sink: local body/const numbering.
pub(crate) struct ProgramCode {
    bodies: Vec<Option<BodyCode>>,
    offers: Vec<(crate::vocab::Name, LocalBody)>,
    key_slots: HashMap<BodyKey, u32>,
    slot_keys: Vec<Option<BodyKey>>,
    slot_sites: Vec<Option<BodySite>>,
}

impl ProgramCode {
    pub(crate) fn new() -> ProgramCode {
        ProgramCode {
            bodies: Vec::new(),
            offers: Vec::new(),
            key_slots: HashMap::new(),
            slot_keys: Vec::new(),
            slot_sites: Vec::new(),
        }
    }

    pub(crate) fn bodies(&self) -> &[Option<BodyCode>] {
        &self.bodies
    }

    pub(crate) fn write_body(&mut self, fid: u32, code: BodyCode) {
        self.bodies[fid as usize] = Some(code);
    }

    pub(crate) fn set_offers(&mut self, offers: Vec<(crate::vocab::Name, LocalBody)>) {
        self.offers = offers;
    }

    pub(crate) fn offers(&self) -> &[(crate::vocab::Name, LocalBody)] {
        &self.offers
    }

    pub(crate) fn slot_key(&mut self, key: &BodyKey, name: &str) -> (u32, bool) {
        if let Some(&f) = self.key_slots.get(key) {
            return (f, false);
        }
        let fid = self.push_func(name);
        self.key_slots.insert(key.clone(), fid);
        self.slot_keys[fid as usize] = Some(key.clone());
        (fid, true)
    }

    fn push_func(&mut self, _name: &str) -> u32 {
        let fid = self.bodies.len() as u32;
        self.bodies.push(None);
        self.slot_keys.push(None);
        self.slot_sites.push(None);
        fid
    }

    pub(crate) fn record_site(&mut self, fid: u32, site: BodySite) {
        let Some(slot) = self.slot_sites.get_mut(fid as usize) else {
            return;
        };
        if slot.is_none() {
            *slot = Some(site);
        }
    }

    pub(crate) fn slot_site(&self, fid: u32) -> Option<BodySite> {
        self.slot_sites.get(fid as usize).copied().flatten()
    }

    pub(crate) fn key_slot(&self, key: &BodyKey) -> Option<u32> {
        self.key_slots.get(key).copied()
    }

    pub(crate) fn slot_listing(&self) -> &[Option<BodyKey>] {
        &self.slot_keys
    }
}
