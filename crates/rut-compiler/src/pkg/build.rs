//! What ONE package compile owns while it runs: its diagnostics, its
//! local code sink, its declaration rows, the template closure and its
//! dispatch rows. Private fields; every question and write is a door.

use rut_ast::lexer::diag::Diag;
use rut_ir::program::{ConstVal, FuncCode};
use rut_ir::types::{TypeId, TY_NIL};
use rut_ir::IdentId;
use std::collections::HashMap;

use crate::filed::InFile;
use crate::graph::OwnedDiag;
use crate::identity::Spec;
use crate::keyed::{
    BodyEntry, BodyKey, ConstKey, ConstValue, DeclEntry, DeclSpec, DispatchRows, LocalBody,
    LocalConst, LocalIface, LocalSlot, LocalTy, NodeKey, PoolConst, Specialization, Template,
    TypeKey,
};
use crate::module_tree::ModuleId;
use crate::pkg::scope::{DeclKind, PkgScope};
use crate::pkg::state::{TcResult, Types};
use crate::session::files::{ModuleFileSpan, PkgFiles};
use crate::session::Pkg;
use crate::typed::TypedIr;

/// One package compile's owned state.
pub(crate) struct Build<'a> {
    files: &'a PkgFiles,
    pkg_spec: Spec,
    diags: Vec<OwnedDiag>,
    scratch_insts: HashMap<(IdentId, Vec<TypeId>), TypeId>,
    /// this package's own code sink (local body/const numbering)
    program: ProgramCode,
    decls: Vec<DeclEntry>,
    templates: Vec<Template>,
    specializations: Vec<Specialization>,
    body_irs: Vec<(BodyKey, TypedIr)>,
    dispatch: DispatchRows,
    cycle_stack: std::rc::Rc<std::cell::RefCell<Vec<NodeKey>>>,
    /// finalised rows read by `pkg::data::snapshot`
    final_bodies: Vec<BodyEntry>,
    final_consts: Vec<PoolConst>,
}

impl<'a> Build<'a> {
    pub(crate) fn over(pkg: &'a Pkg) -> Build<'a> {
        Build {
            files: &pkg.files,
            pkg_spec: pkg.spec.clone(),
            diags: Vec::new(),
            scratch_insts: HashMap::new(),
            program: ProgramCode::new(),
            decls: Vec::new(),
            templates: Vec::new(),
            specializations: Vec::new(),
            body_irs: Vec::new(),
            dispatch: DispatchRows::default(),
            cycle_stack: std::rc::Rc::new(std::cell::RefCell::new(Vec::new())),
            final_bodies: Vec::new(),
            final_consts: Vec::new(),
        }
    }

    pub(crate) fn host_sig(&self, key: &str) -> Option<(Vec<TypeId>, TypeId)> {
        self.program.host_sig(key)
    }

    pub(crate) fn scratch_inst_of(&self, decl: IdentId, args: &[TypeId]) -> Option<TypeId> {
        self.scratch_insts.get(&(decl, args.to_vec())).copied()
    }

    pub(crate) fn record_scratch_inst(&mut self, decl: IdentId, args: Vec<TypeId>, ty: TypeId) {
        self.scratch_insts.insert((decl, args), ty);
    }

    pub(crate) fn record_host_sig(&mut self, key: Box<str>, sig: (Vec<TypeId>, TypeId)) {
        self.program.record_host_sig(key, sig);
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
        self.diags.push(OwnedDiag { pkg, diag });
    }

    pub(crate) fn diags(&self) -> &[OwnedDiag] {
        &self.diags
    }

    pub(crate) fn append_diags(&mut self, rows: Vec<OwnedDiag>) {
        self.diags.extend(rows);
    }

    pub(crate) fn extend_diags(&mut self, rows: impl IntoIterator<Item = Diag>) {
        let pkg = self.pkg_spec.clone();
        self.diags.extend(rows.into_iter().map(|diag| OwnedDiag {
            pkg: pkg.clone(),
            diag,
        }));
    }

    pub(crate) fn take_diags(&mut self) -> Vec<OwnedDiag> {
        std::mem::take(&mut self.diags)
    }

    pub(crate) fn truncate_diags(&mut self, mark: usize) {
        self.diags.truncate(mark);
    }

    // ---- code ----

    pub(crate) fn body_slot(&mut self, key: BodyKey) -> LocalBody {
        let name = match &key {
            BodyKey::Node { node, .. } => format!("body@{:?}:{}", node.node.kind, node.node.idx),
            BodyKey::HostFamily { of, .. } => format!("host@{:?}:{}", of.node.kind, of.node.idx),
            BodyKey::EngineNative(id) => format!("native@{}", id.0),
        };
        let fid = self.program.slot_key(&key, &name).0;
        LocalBody(fid)
    }

    pub(crate) fn define_body(&mut self, key: BodyKey, code: FuncCode) -> LocalBody {
        let slot = self.body_slot(key);
        self.program.write_body(slot.0, code);
        slot
    }

    pub(crate) fn body_of_key(&self, key: &BodyKey) -> Option<LocalBody> {
        self.program.key_slot(key).map(LocalBody)
    }

    pub(crate) fn konst(&mut self, v: ConstVal) -> LocalConst {
        self.program.konst(v)
    }

    pub(crate) fn konst_module(&mut self, decl: NodeKey, v: ConstVal) -> LocalConst {
        self.program.konst_module(decl, v)
    }

    // ---- declarations / templates / dispatch / body IR ----

    pub(crate) fn put_decls(&mut self, decls: Vec<DeclEntry>) {
        self.decls = decls;
    }

    pub(crate) fn decls(&self) -> &[DeclEntry] {
        &self.decls
    }

    pub(crate) fn decl(&self, key: &NodeKey) -> Option<&DeclEntry> {
        self.decls.iter().find(|d| &d.key == key)
    }

    pub(crate) fn decl_mut(&mut self, key: &NodeKey) -> Option<&mut DeclEntry> {
        self.decls.iter_mut().find(|d| &d.key == key)
    }

    pub(crate) fn push_decl(&mut self, d: DeclEntry) {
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
        scope: &PkgScope<'_>,
        id: IdentId,
    ) -> Option<InFile<rut_ast::Handle<rut_ast::FnNode>>> {
        let _ = scope;
        for entry in &self.decls {
            if entry.name.id != id {
                continue;
            }
            if !matches!(
                &entry.kind,
                DeclSpec::Function {
                    linkage: rut_ir::program::Linkage::Intrinsic,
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
        if let Some((_, slot)) = self.body_irs.iter_mut().find(|(k, _)| *k == key) {
            *slot = ir;
        } else {
            self.body_irs.push((key, ir));
        }
    }

    pub(crate) fn body_ir_entries(&self) -> &[(BodyKey, TypedIr)] {
        &self.body_irs
    }

    pub(crate) fn body_ir(&self, key: &BodyKey) -> Option<&TypedIr> {
        self.body_irs
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, ir)| ir)
    }

    pub(crate) fn record_offers(&mut self, offers: Vec<(rut_ir::Name, LocalBody)>) {
        self.program.set_offers(offers);
    }

    pub(crate) fn offers(&self) -> &[(rut_ir::Name, LocalBody)] {
        self.program.offers()
    }

    pub(crate) fn offers_table(&self) -> Vec<(rut_ir::Name, LocalBody)> {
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

    pub(crate) fn consts(&self) -> &[PoolConst] {
        &self.final_consts
    }

    /// Turn the keyed code slots into the contract's `BodyEntry` rows,
    /// and the code's const pool into keyed `PoolConst` rows.
    pub(crate) fn finalize(&mut self, types: &Types) {
        let funcs = self.program.funcs().to_vec();
        let keys = self.program.slot_listing();
        let mut bodies = Vec::with_capacity(funcs.len());
        for (fid, fc) in funcs.iter().enumerate() {
            let key = keys
                .get(fid)
                .and_then(|k| k.clone())
                .expect("every program code slot carries its BodyKey");
            let defined = self.program.slot_defined(fid);
            bodies.push(BodyEntry {
                key,
                code: defined.then(|| fc.clone()),
            });
        }
        self.final_bodies = bodies;
        let mut consts = Vec::new();
        for (key, c) in self.program.const_list() {
            let value = match c {
                ConstVal::I64(v) => ConstValue::Int(*v),
                ConstVal::F64(f) => ConstValue::Float(f.to_bits()),
                ConstVal::Bool(b) => ConstValue::Bool(*b),
                ConstVal::Str(s) => ConstValue::Str(s.clone().into()),
                ConstVal::TypeId(t) => ConstValue::Type(types.key_of(*t)),
            };
            let key = match key {
                Some(k) => k.clone(),
                None => ConstKey::Value(value.clone()),
            };
            consts.push(PoolConst { key, value });
        }
        self.final_consts = consts;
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
    funcs: Vec<FuncCode>,
    consts: Vec<(Option<ConstKey>, ConstVal)>,
    host_sigs: HashMap<Box<str>, (Vec<TypeId>, TypeId)>,
    offers: Vec<(rut_ir::Name, LocalBody)>,
    key_slots: HashMap<BodyKey, u32>,
    slot_keys: Vec<Option<BodyKey>>,
    slot_defined: Vec<bool>,
}

impl ProgramCode {
    pub(crate) fn new() -> ProgramCode {
        ProgramCode {
            funcs: Vec::new(),
            consts: Vec::new(),
            host_sigs: HashMap::new(),
            offers: Vec::new(),
            key_slots: HashMap::new(),
            slot_keys: Vec::new(),
            slot_defined: Vec::new(),
        }
    }

    pub(crate) fn host_sig(&self, key: &str) -> Option<(Vec<TypeId>, TypeId)> {
        self.host_sigs.get(key).cloned()
    }

    pub(crate) fn record_host_sig(&mut self, key: Box<str>, sig: (Vec<TypeId>, TypeId)) {
        self.host_sigs.insert(key, sig);
    }

    pub(crate) fn funcs(&self) -> &[FuncCode] {
        &self.funcs
    }

    pub(crate) fn write_body(&mut self, fid: u32, fc: FuncCode) {
        let i = fid as usize;
        self.funcs[i] = fc;
        if i < self.slot_defined.len() {
            self.slot_defined[i] = true;
        }
    }

    pub(crate) fn konst(&mut self, v: ConstVal) -> LocalConst {
        if let Some(i) = self.consts.iter().position(|(k, c)| k.is_none() && *c == v) {
            return LocalConst(i as u32);
        }
        self.consts.push((None, v));
        LocalConst(self.consts.len() as u32 - 1)
    }

    pub(crate) fn konst_module(&mut self, decl: NodeKey, v: ConstVal) -> LocalConst {
        let key = ConstKey::Module(decl);
        if let Some(i) = self
            .consts
            .iter()
            .position(|(k, _)| k.as_ref() == Some(&key))
        {
            return LocalConst(i as u32);
        }
        self.consts.push((Some(key), v));
        LocalConst(self.consts.len() as u32 - 1)
    }

    pub(crate) fn const_list(&self) -> &[(Option<ConstKey>, ConstVal)] {
        &self.consts
    }

    pub(crate) fn set_offers(&mut self, offers: Vec<(rut_ir::Name, LocalBody)>) {
        self.offers = offers;
    }

    pub(crate) fn offers(&self) -> &[(rut_ir::Name, LocalBody)] {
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

    fn push_func(&mut self, name: &str) -> u32 {
        let fid = self.funcs.len() as u32;
        self.funcs.push(FuncCode {
            name: name.into(),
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
        self.slot_keys.push(None);
        self.slot_defined.push(false);
        fid
    }

    pub(crate) fn key_slot(&self, key: &BodyKey) -> Option<u32> {
        self.key_slots.get(key).copied()
    }

    pub(crate) fn slot_listing(&self) -> &[Option<BodyKey>] {
        &self.slot_keys
    }

    pub(crate) fn slot_defined(&self, fid: usize) -> bool {
        self.slot_defined.get(fid).copied().unwrap_or(false)
    }
}
