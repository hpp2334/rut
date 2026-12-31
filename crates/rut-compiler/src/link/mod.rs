//! The Linker: the only place a program id is minted (K4).

#[path = "label.rs"]
mod glabel;

pub(crate) use glabel::GraphLabels;

use std::collections::HashMap;

use crate::vocab::types::{opt_row, TyKind, TypeId, TypeTable, BOOT_LEN};
use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ast::Interner;

use crate::graph::{DiagLabels, ProgramGraph};
use crate::identity::Spec;
use crate::keyed::{
    kind_in_names, label_with_memo as type_label_memo, BodyCode, BodyKey, DispatchRows, IfaceDesc,
    IfaceKey, IfaceMethod, LabelMemo, LabelNames, LocalBody, LocalIface, LocalSlot, LocalTy,
    PkgCompiledData, PkgIndex, TypeKey,
};
use crate::session::{HostBindings, HostKey};
use crate::typed::TypedIr;

/// One linked body row: retained typed IR or a host-row entry.
#[derive(Clone, Debug)]
pub(crate) enum LinkedBodyCode {
    Rut {
        name: Box<str>,
        ir: TypedIr,
        params: Vec<TypeId>,
        ret: TypeId,
    },
    Host {
        host_key: HostKey,
        params: Vec<TypeId>,
        ret: TypeId,
        demand: Option<crate::wasm::HostDemandRow>,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct LinkedBody {
    pub(crate) key: BodyKey,
    /// The body's display file key: package label for the root module,
    /// `label/module-name` for a child (the same key `diag_file` spells).
    pub(crate) module_path: Box<str>,
    pub(crate) code: LinkedBodyCode,
}

/// The compiler-private linked program: global type/interface/dispatch
/// tables plus retained typed bodies. The wasm backend consumes this
/// directly; no executable IR artifact exists.
#[derive(Clone, Debug)]
pub(crate) struct Linked {
    pub(crate) name: String,
    pub(crate) types: TypeTable,
    pub(crate) ifaces: Vec<IfaceDesc>,
    pub(crate) iface_ids: HashMap<IfaceKey, u32>,
    pub(crate) iface_slots: Vec<(u32, u32)>,
    pub(crate) type_impls: Vec<(TypeId, u32)>,
    pub(crate) vtables: Vec<Vec<Option<u32>>>,
    pub(crate) disposal_impls: Vec<Option<u32>>,
    pub(crate) offers: Vec<(String, u32)>,
    pub(crate) bodies: Vec<LinkedBody>,
    pub(crate) numbers: HashMap<Spec, Numbering>,
    pub(crate) type_ids: HashMap<TypeKey, TypeId>,
}

/// How one package's local ids map onto the program's ids.
#[derive(Clone, Debug)]
pub(crate) struct Numbering {
    pub(crate) types: Vec<Option<TypeId>>,
    pub(crate) bodies: Vec<u32>,
    pub(crate) ifaces: Vec<Option<u32>>,
    pub(crate) slots: Vec<u32>,
}

/// The Linker capsule: the compiled graph, the label rule and the one
/// link-local name table every laid `Name` is re-minted into.
pub(crate) struct Linker<'w> {
    graph: &'w ProgramGraph<'w>,
    labels: &'w DiagLabels,
    bindings: &'w HostBindings,
    names: Interner,
}

impl<'w> Linker<'w> {
    fn new(
        graph: &'w ProgramGraph<'w>,
        labels: &'w DiagLabels,
        bindings: &'w HostBindings,
    ) -> Linker<'w> {
        Linker {
            graph,
            labels,
            bindings,
            names: Interner::default(),
        }
    }

    pub(crate) fn link(
        graph: &'w ProgramGraph<'w>,
        root: &Spec,
        labels: &'w DiagLabels,
        bindings: &'w HostBindings,
    ) -> Result<Linked, Vec<Diag>> {
        Linker::new(graph, labels, bindings).run(root)
    }

    fn packages(&self) -> Vec<(Spec, &'w PkgCompiledData)> {
        self.graph
            .compiled()
            .map(|(spec, data)| (spec.clone(), data))
            .collect()
    }

    fn run(mut self, root: &Spec) -> Result<Linked, Vec<Diag>> {
        let packages = self.packages();
        let indexed: HashMap<Spec, PkgIndex> = packages
            .iter()
            .map(|(spec, data)| (spec.clone(), data.index()))
            .collect();
        let glabels = GraphLabels::new(self.graph);
        let boot = TypeTable::boot();
        let mut type_ids: HashMap<TypeKey, TypeId> = HashMap::new();
        for i in 0..BOOT_LEN {
            let id = TypeId::from_bits(i);
            match boot.kind(id) {
                TyKind::Opt { elem } => {
                    type_ids.insert(TypeKey::Opt(Box::new(TypeKey::Fixed(*elem))), id);
                }
                _ => {
                    type_ids.insert(TypeKey::Fixed(id), id);
                }
            }
        }
        let mut iface_ids: HashMap<IfaceKey, u32> = HashMap::new();
        let mut body_ids: HashMap<BodyKey, u32> = HashMap::new();
        let mut numbers: HashMap<Spec, Numbering> = HashMap::new();
        for (spec, data) in &packages {
            let slot_count: usize = data
                .ifaces
                .iter()
                .filter(|i| !i.key.mentions_generic_param())
                .map(|i| i.desc.methods.len())
                .sum();
            numbers.insert(
                spec.clone(),
                Numbering {
                    types: vec![None; data.types.len()],
                    bodies: vec![u32::MAX; data.bodies.len()],
                    ifaces: vec![None; data.ifaces.len()],
                    slots: vec![0; slot_count],
                },
            );
        }

        // ---- pass 1: assign every closed key an id ----
        let mut type_first: Vec<(TypeKey, Spec, usize)> = Vec::new();
        let mut next_type = BOOT_LEN;
        for (spec, data) in &packages {
            let mut open: Vec<bool> = data
                .types
                .iter()
                .map(|e| e.key.mentions_generic_param())
                .collect();
            loop {
                let mut changed = false;
                for (i, entry) in data.types.iter().enumerate() {
                    if open[i] {
                        continue;
                    }
                    if kind_is_open(data, &open, &entry.kind) {
                        open[i] = true;
                        changed = true;
                    }
                }
                if !changed {
                    break;
                }
            }
            for (i, entry) in data.types.iter().enumerate() {
                if open[i] {
                    continue;
                }
                let id = if let Some(&id) = type_ids.get(&entry.key) {
                    id
                } else if let Some(id) = boot_key_id(&entry.key) {
                    type_ids.insert(entry.key.clone(), id);
                    id
                } else {
                    let id = TypeId::from_bits(next_type);
                    next_type += 1;
                    type_ids.insert(entry.key.clone(), id);
                    type_first.push((entry.key.clone(), spec.clone(), i));
                    id
                };
                if let Some(nums) = numbers.get_mut(spec) {
                    nums.types[i] = Some(id);
                }
            }
        }
        let mut iface_first: Vec<(IfaceKey, Spec, usize)> = Vec::new();
        for (spec, data) in &packages {
            for (i, entry) in data.ifaces.iter().enumerate() {
                if entry.key.mentions_generic_param() {
                    continue;
                }
                let id = if let Some(&id) = iface_ids.get(&entry.key) {
                    id
                } else {
                    let id = iface_first.len() as u32;
                    iface_ids.insert(entry.key.clone(), id);
                    iface_first.push((entry.key.clone(), spec.clone(), i));
                    id
                };
                if let Some(nums) = numbers.get_mut(spec) {
                    nums.ifaces[i] = Some(id);
                }
            }
        }
        let mut kept: Vec<(BodyKey, Spec, usize)> = Vec::new();
        let mut pending: Vec<(BodyKey, Spec, usize)> = Vec::new();
        let mut next_body = 0u32;
        for (spec, data) in &packages {
            let open_body: Vec<bool> = data
                .bodies
                .iter()
                .map(|b| b.key.mentions_generic_param())
                .collect();
            for (i, b) in data.bodies.iter().enumerate() {
                let bkey = b.key().clone();
                // A template/placeholder body (one that still names an
                // open GenericParam row) never ships: only closed
                // specializations become program bodies.
                if open_body[i] {
                    continue;
                }
                if let Some(&fid) = body_ids.get(&bkey) {
                    if let Some(nums) = numbers.get_mut(spec) {
                        nums.bodies[i] = fid;
                    }
                } else if b.code.is_some() {
                    let fid = next_body;
                    next_body += 1;
                    body_ids.insert(bkey.clone(), fid);
                    kept.push((bkey, spec.clone(), i));
                    if let Some(nums) = numbers.get_mut(spec) {
                        nums.bodies[i] = fid;
                    }
                } else {
                    pending.push((bkey, spec.clone(), i));
                }
            }
        }
        let mut diags: Vec<Diag> = Vec::new();
        for (key, spec, i) in pending {
            if let Some(&fid) = body_ids.get(&key) {
                if let Some(nums) = numbers.get_mut(&spec) {
                    nums.bodies[i] = fid;
                }
            } else {
                let target = body_target(&key, &indexed, self.labels);
                let data = indexed
                    .get(&spec)
                    .map(|idx| idx.data())
                    .expect("pending body package is compiled");
                match data.bodies[i].site {
                    Some(site) => {
                        let module_name =
                            crate::mods::ModuleEdges::name_of(data.module_path(site.module));
                        let file =
                            crate::graph::diag_file(self.labels.package_label(&spec), &module_name);
                        diags.push(
                            Diag::new(site.span, format!("no compiled body for {target}"))
                                .in_file(file),
                        );
                    }
                    None => diags.push(Diag::new(
                        Span::new(0, 0),
                        format!(
                            "no compiled body for {target} (referenced by package `{}`)",
                            self.labels.package_label(&spec)
                        ),
                    )),
                }
            }
        }
        if !diags.is_empty() {
            return Err(diags);
        }

        // ---- slots: final iface order and per-package offsets ----
        let mut final_slots: Vec<(u32, u32)> = Vec::new();
        let mut iface_start: HashMap<u32, u32> = HashMap::new();
        for (id, (key, spec, local)) in iface_first.iter().enumerate() {
            let data = indexed
                .get(spec)
                .map(|idx| idx.data())
                .expect("iface source package");
            let count = data.ifaces[*local].desc.methods.len() as u32;
            iface_start.insert(id as u32, final_slots.len() as u32);
            for m in 0..count {
                final_slots.push((id as u32, m));
            }
            let _ = key;
        }
        for (_spec, data) in &packages {
            let spec = &data.spec;
            let Some(nums) = numbers.get_mut(spec) else {
                continue;
            };
            let mut offset = 0usize;
            for (i, entry) in data.ifaces.iter().enumerate() {
                if entry.key.mentions_generic_param() {
                    continue;
                }
                let count = entry.desc.methods.len() as u32;
                let final_id = nums.ifaces[i].unwrap_or(0);
                let start = *iface_start.get(&final_id).unwrap_or(&0);
                for k in 0..count {
                    if offset + k as usize >= nums.slots.len() {
                        break;
                    }
                    nums.slots[offset + k as usize] = start + k;
                }
                offset += count as usize;
            }
        }

        // ---- pass 2: lay rows from the first package that showed the key ----
        let mut type_table = TypeTable::boot();
        let mut label_memo = LabelMemo::new();
        for (key, spec, local) in &type_first {
            let idx = indexed.get(spec).expect("type source package");
            let data = idx.data();
            let nums = numbers.get(spec).expect("numbering");
            let entry = &data.types[*local];
            debug_assert!(idx
                .type_entry(&entry.key)
                .is_some_and(|e| std::ptr::eq(e, entry)));
            let mut kind = entry.kind.clone();
            kind.map_ids(&|t| map_type(nums, t), &|iface| map_iface(nums, iface));
            let name = link_name(
                &type_label_memo(key, &glabels, &mut label_memo),
                &mut self.names,
            );
            let kind = kind_in_names(&kind, &mut self.names);
            type_table
                .rows
                .push(crate::vocab::types::RutType { name, kind });
            let _ = entry.key;
        }
        let mut ifaces: Vec<IfaceDesc> = Vec::new();
        for (key, spec, local) in &iface_first {
            let idx = indexed.get(spec).expect("iface source package");
            let data = idx.data();
            let entry = idx.iface(key).unwrap_or(&data.ifaces[*local]);
            let desc = &entry.desc;
            let crate::keyed::IfaceBase::Ident(base) = &desc.base;
            let name = link_name(&glabels.iface_label(key, &mut label_memo), &mut self.names);
            let args = desc
                .args
                .iter()
                .filter_map(|k| resolve_key(k, &type_ids))
                .collect();
            let methods = desc
                .methods
                .iter()
                .map(|m| {
                    debug_assert!(m.params.len() >= usize::from(m.takes_self));
                    IfaceMethod {
                        name: link_name(&m.name, &mut self.names),
                        params: m
                            .params
                            .iter()
                            .filter_map(|k| resolve_key(k, &type_ids))
                            .collect(),
                        ret: resolve_key(&m.ret, &type_ids).unwrap_or(crate::vocab::types::TY_NIL),
                    }
                })
                .collect();
            ifaces.push(IfaceDesc {
                name,
                base: link_name(base, &mut self.names),
                args,
                generics: desc.generics,
                methods,
            });
            let _ = key;
        }
        let mut bodies: Vec<LinkedBody> = Vec::new();
        for (key, spec, _local) in &kept {
            let idx = indexed.get(spec).expect("body source package");
            let data = idx.data();
            let nums = numbers.get(spec).expect("numbering");
            let body_index = idx.body(key).expect("kept body is indexed");
            let src = data.bodies[body_index.0 as usize]
                .code
                .as_ref()
                .expect("kept has code");
            let code = match src {
                BodyCode::Rut(rb) => LinkedBodyCode::Rut {
                    name: rb.name.clone(),
                    ir: rb.ir.clone(),
                    params: rb.params.iter().map(|&t| map_type(nums, t)).collect(),
                    ret: map_type(nums, rb.ret),
                },
                BodyCode::Host(hb) => {
                    let record = data.host_rows.iter().find(|r| &r.key == key);
                    let demand = match record {
                        Some(r) => {
                            let package = data.spec.clone();
                            let package_name = package.pkg().to_string();
                            let module_path = r.module_path.to_string();
                            let leaf = r.leaf.to_string();
                            let type_params = r.type_params as u32;
                            let (row_hash, expected_binding) = crate::host::demand_ids(
                                &package,
                                &package_name,
                                &module_path,
                                &leaf,
                                type_params,
                                &r.params_shapes,
                                r.ret_shape,
                                r.is_async,
                            );
                            let binding_id = match self.bindings.id(&hb.host_key) {
                                Some(id) if id.as_bits() == expected_binding => id.as_bits(),
                                Some(id) => {
                                    return Err(vec![Diag::new(
                                        Span::new(0, 0),
                                        format!(
                                            "host row `{leaf}` binding id h{:08x} disagrees with its RowHash identity h{:08x}",
                                            id.as_bits(),
                                            expected_binding
                                        ),
                                    )])
                                }
                                None => {
                                    return Err(vec![Diag::new(
                                        Span::new(0, 0),
                                        format!(
                                            "host row `{leaf}` has no computed binding id in the host binding table"
                                        ),
                                    )])
                                }
                            };
                            Some(crate::wasm::HostDemandRow {
                                package,
                                package_name,
                                module_path,
                                leaf,
                                row_hash,
                                binding_id,
                                type_params,
                                params: r.params_shapes.clone(),
                                ret: r.ret_shape,
                                is_async: r.is_async,
                            })
                        }
                        None => None,
                    };
                    LinkedBodyCode::Host {
                        host_key: hb.host_key.clone(),
                        params: hb.params.iter().map(|&t| map_type(nums, t)).collect(),
                        ret: map_type(nums, hb.ret),
                        demand,
                    }
                }
            };
            let BodyKey::Node { node, .. } = &key;
            let module_name = crate::mods::ModuleEdges::name_of(data.module_path(node.module));
            let module_path =
                crate::graph::diag_file(self.labels.package_label(spec), &module_name);
            bodies.push(LinkedBody {
                key: key.clone(),
                module_path: module_path.into_boxed_str(),
                code,
            });
        }
        let mut offers: Vec<(String, u32)> = Vec::new();
        for (_spec, data) in &packages {
            let nums = numbers.get(&data.spec).expect("numbering");
            for (name, body) in &data.offers {
                let local = body.0 as usize;
                if let Some(&fid) = nums.bodies.get(local) {
                    offers.push((name.text.to_string(), fid));
                }
            }
        }

        // ---- dispatch tables ----
        let mut type_impls: Vec<(TypeId, u32)> = Vec::new();
        let ntypes = type_table.rows.len();
        let nslots = final_slots.len();
        let mut vtables: Vec<Vec<Option<u32>>> = vec![vec![None; nslots]; ntypes];
        let mut disposals: Vec<Option<u32>> = vec![None; ntypes];
        for (_spec, data) in &packages {
            let nums = numbers.get(&data.spec).expect("numbering");
            let dispatch: &DispatchRows = &data.dispatch;
            for &(LocalTy(t), LocalIface(i)) in &dispatch.type_impls {
                let t = map_ty_raw(nums, t);
                let iface = map_iface_raw(nums, i);
                if !type_impls.contains(&(t, iface)) {
                    type_impls.push((t, iface));
                }
            }
            for (LocalTy(t), LocalIface(i), fills) in &dispatch.vtables {
                let t = map_ty_raw(nums, *t);
                let iface = map_iface_raw(nums, *i);
                for &(LocalSlot(s), LocalBody(b)) in fills {
                    let slot = nums.slots.get(s as usize).copied().unwrap_or(0);
                    let fid = nums.bodies.get(b as usize).copied().unwrap_or(0);
                    if (t.as_bits() as usize) < ntypes
                        && (slot as usize) < nslots
                        && vtables[t.as_bits() as usize][slot as usize].is_none()
                    {
                        vtables[t.as_bits() as usize][slot as usize] = Some(fid);
                    }
                }
                if !type_impls.contains(&(t, iface)) {
                    type_impls.push((t, iface));
                }
            }
            for &(LocalTy(t), LocalBody(b)) in &dispatch.disposals {
                let t = map_ty_raw(nums, t);
                let fid = nums.bodies.get(b as usize).copied().unwrap_or(0);
                if (t.as_bits() as usize) < ntypes && disposals[t.as_bits() as usize].is_none() {
                    disposals[t.as_bits() as usize] = Some(fid);
                }
            }
        }
        type_impls.sort();
        type_impls.dedup();

        // L4: every host key is unique across all host rows.
        let mut seen_hosts: HashMap<HostKey, (Spec, BodyKey)> = HashMap::new();
        for (key, spec, local) in &kept {
            let data = indexed
                .get(spec)
                .map(|idx| idx.data())
                .expect("body source package");
            let BodyCode::Host(hb) = data.bodies[*local].code.as_ref().expect("kept has code")
            else {
                continue;
            };
            if let Some((first_spec, first_key)) = seen_hosts.get(&hb.host_key) {
                let shown = hb.host_key.display(data.module_path(hb.host_key.module));
                return Err(vec![Diag::new(
                    Span::new(0, 0),
                    format!(
                        "host key `{shown}` is bound twice: `{}` in `{}` and `{}` in `{}` (L4)",
                        key_desc(first_key),
                        self.labels.package_label(first_spec),
                        key_desc(key),
                        self.labels.package_label(spec),
                    ),
                )]);
            }
            seen_hosts.insert(hb.host_key.clone(), (spec.clone(), key.clone()));
        }

        // L2: every declared pair fills every slot of its interface.
        for &(ty, iface) in &type_impls {
            for (slot, &(row, _)) in final_slots.iter().enumerate() {
                if row != iface {
                    continue;
                }
                let filled = vtables
                    .get(ty.as_bits() as usize)
                    .and_then(|r| r.get(slot))
                    .is_some_and(|f| f.is_some());
                if !filled {
                    let tname = type_table
                        .try_type_at(ty)
                        .map(|r| r.name.text.to_string())
                        .unwrap_or_else(|| format!("#{ty}"));
                    let iname = ifaces
                        .get(iface as usize)
                        .map(|d| d.name.text.to_string())
                        .unwrap_or_else(|| format!("#{iface}"));
                    let mname = final_slots
                        .get(slot)
                        .and_then(|&(_, m)| {
                            ifaces.get(iface as usize).and_then(|d| {
                                d.methods.get(m as usize).map(|mm| mm.name.text.as_ref())
                            })
                        })
                        .unwrap_or("?");
                    return Err(vec![Diag::new(
                        Span::new(0, 0),
                        format!(
                            "declared `{tname}` as `{iname}`, but the fill for member `{mname}` (slot {slot}) is missing — the fill and the declaration must agree"
                        ),
                    )]);
                }
            }
        }

        Ok(Linked {
            name: self.labels.package_label(root).to_owned(),
            types: type_table,
            ifaces,
            iface_ids,
            iface_slots: final_slots,
            type_impls,
            vtables,
            disposal_impls: disposals,
            offers,
            bodies,
            numbers,
            type_ids,
        })
    }
}

/// Re-mint a `Name` into the link-local table: a well-known id is
/// universal in every table (N3) and answers itself; any other id is
/// re-interned from the spelling it carries.
fn link_name(name: &crate::vocab::Name, names: &mut Interner) -> crate::vocab::Name {
    if name.id.0 <= rut_ast::sym::RESOLVE.0 {
        return name.clone();
    }
    name.in_names(names)
}

fn kind_is_open(data: &PkgCompiledData, direct_open: &[bool], kind: &TyKind) -> bool {
    let open = std::cell::Cell::new(false);
    let mut k = kind.clone();
    k.map_ids(
        &|t| {
            if direct_open
                .get(t.as_bits() as usize)
                .copied()
                .unwrap_or(false)
            {
                open.set(true);
            }
            t
        },
        &|iface| {
            if data
                .ifaces
                .get(iface as usize)
                .is_some_and(|e| e.key.mentions_generic_param())
            {
                open.set(true);
            }
            iface
        },
    );
    open.get()
}

/// Spell a missing body's target: the target package's label, its module
/// name (when not the root), and the declaration leaf.
fn body_target(
    key: &BodyKey,
    indexed: &HashMap<Spec, PkgIndex<'_>>,
    labels: &DiagLabels,
) -> String {
    let BodyKey::Node { node, type_args } = key;
    let label = labels.package_label(&node.pkg);
    let pkg = if label.is_empty() {
        node.pkg.pkg()
    } else {
        label
    };
    let idx = indexed.get(&node.pkg);
    let module_name = idx
        .map(|idx| crate::mods::ModuleEdges::name_of(idx.data().module_path(node.module)))
        .unwrap_or_default();
    let decl = match idx.and_then(|idx| idx.decl(node)) {
        Some(entry) => entry.name.text.to_string(),
        None => format!("#{}", node.node.idx),
    };
    let mut out = pkg.to_string();
    if !module_name.is_empty() {
        out.push(':');
        out.push_str(&module_name);
    }
    out.push(':');
    out.push_str(&decl);
    if !type_args.is_empty() {
        out.push('<');
        out.push_str(&type_args.len().to_string());
        out.push('>');
    }
    format!("`{out}`")
}

fn key_desc(key: &BodyKey) -> String {
    match key {
        BodyKey::Node { node, type_args } => {
            format!(
                "node@{:?}:{}[{}]",
                node.pkg.pkg(),
                node.node.idx,
                type_args.len()
            )
        }
    }
}

fn boot_key_id(key: &TypeKey) -> Option<TypeId> {
    match key {
        TypeKey::Fixed(id) => Some(*id),
        TypeKey::Opt(inner) => match &**inner {
            TypeKey::Fixed(e) => opt_row(*e),
            _ => None,
        },
        _ => None,
    }
}

fn resolve_key(key: &TypeKey, type_ids: &HashMap<TypeKey, TypeId>) -> Option<TypeId> {
    if let Some(id) = boot_key_id(key) {
        return Some(id);
    }
    type_ids.get(key).copied()
}

fn map_type(nums: &Numbering, local: TypeId) -> TypeId {
    let i = local.as_bits() as usize;
    match nums.types.get(i).and_then(|o| *o) {
        Some(id) => id,
        None if local.as_bits() < BOOT_LEN => local,
        None => panic!("type id {local} names no closed local row"),
    }
}

fn map_type_id(nums: &Numbering, local: TypeId) -> TypeId {
    map_type(nums, local)
}

fn map_ty_raw(nums: &Numbering, raw: u32) -> TypeId {
    map_type_id(nums, TypeId::from_bits(raw))
}

fn map_iface_raw(nums: &Numbering, raw: u32) -> u32 {
    nums.ifaces
        .get(raw as usize)
        .and_then(|o| *o)
        .unwrap_or(raw)
}

fn map_iface(nums: &Numbering, raw: u32) -> u32 {
    map_iface_raw(nums, raw)
}
