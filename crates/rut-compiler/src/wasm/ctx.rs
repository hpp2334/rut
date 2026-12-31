//! Descriptor/static-data context for the wasm backend: the linked
//! global type table plus compiler-synthesized descriptors (binding
//! cells, closures, async state records), static string cells, trace
//! metadata, host demand rows and table targets.

use std::collections::{BTreeMap, HashMap};

use crate::vocab::types::{PrimTy, TyKind, TypeId, BOOT_LEN};
use rut_abi::shape::{self, LeafId, Shape};

use crate::keyed::BodyKey;
use crate::link::{Linked, LinkedBodyCode};
use crate::wasm::plan::state_record_size;
use crate::wasm::HostDemandRow;

#[derive(Clone, Debug)]
pub(crate) struct FieldD {
    pub(crate) name: String,
    pub(crate) ty: TypeId,
    pub(crate) flags: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct Desc {
    pub(crate) name: String,
    pub(crate) kind: u32,
    pub(crate) flags: u32,
    pub(crate) fields: Vec<FieldD>,
    pub(crate) members: Vec<(String, i64)>,
    pub(crate) elem: TypeId,
    pub(crate) key: TypeId,
    pub(crate) val: TypeId,
    pub(crate) layout_size: u32,
    pub(crate) ty_kind: Option<TyKind>,
}

#[derive(Clone, Debug)]
pub(crate) struct TraceSiteMeta {
    pub(crate) fn_id: u32,
    pub(crate) call_site_id: u32,
    pub(crate) line: u32,
    pub(crate) col: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct TraceFnMeta {
    pub(crate) name: String,
    pub(crate) module_path: String,
    pub(crate) line: u32,
    pub(crate) col: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct HostImport {
    pub(crate) demand: HostDemandRow,
    pub(crate) params: Vec<TypeId>,
    pub(crate) inner_ret: TypeId,
    pub(crate) is_async: bool,
}

pub(crate) struct Ctx<'a> {
    pub(crate) linked: &'a Linked,
    pub(crate) descs: Vec<Desc>,
    pub(crate) closure_cache: HashMap<BodyKey, (TypeId, Vec<TypeId>)>,
    pub(crate) strings: BTreeMap<String, u32>,
    pub(crate) string_order: Vec<String>,
    pub(crate) trace_fns: Vec<TraceFnMeta>,
    pub(crate) trace_sites: Vec<TraceSiteMeta>,
    pub(crate) site_ids: HashMap<(u32, u32, u32), u32>,
    pub(crate) body_ids: HashMap<BodyKey, u32>,
    pub(crate) host_imports: Vec<HostImport>,
    pub(crate) host_by_body: HashMap<BodyKey, usize>,
    pub(crate) next_site_id: u32,
    pub(crate) async_poll_ids: HashMap<BodyKey, u32>,
    pub(crate) next_poll_id: u32,
    pub(crate) program_name: String,
    pub(crate) has_builtin: bool,
    pub(crate) disposal_ctx_ty: Option<TypeId>,
    pub(crate) map_entry_cache: Option<(TypeId, TypeId)>,
}

impl<'a> Ctx<'a> {
    pub(crate) fn new(linked: &'a Linked) -> Result<Ctx<'a>, crate::wasm::EmitError> {
        let mut descs = Vec::with_capacity(linked.types.rows.len());
        for (i, row) in linked.types.rows.iter().enumerate() {
            if i < BOOT_LEN as usize {
                descs.push(boot_desc(i));
            } else {
                descs.push(desc_of_type(&row.name.text, row.kind.clone()));
            }
        }
        let mut body_ids = HashMap::new();
        let mut trace_fns = Vec::with_capacity(linked.bodies.len());
        for (i, body) in linked.bodies.iter().enumerate() {
            body_ids.insert(body.key.clone(), i as u32);
            match &body.code {
                LinkedBodyCode::Rut { name, ir, .. } => {
                    let (line, col) = ir.pos.first().copied().unwrap_or((1, 1));
                    trace_fns.push(TraceFnMeta {
                        name: name.to_string(),
                        module_path: body.module_path.to_string(),
                        line,
                        col,
                    });
                }
                LinkedBodyCode::Host { .. } => trace_fns.push(TraceFnMeta {
                    name: String::new(),
                    module_path: body.module_path.to_string(),
                    line: 0,
                    col: 0,
                }),
            }
        }
        let mut ctx = Ctx {
            linked,
            descs,
            closure_cache: HashMap::new(),
            strings: BTreeMap::new(),
            string_order: Vec::new(),
            trace_fns,
            trace_sites: Vec::new(),
            site_ids: HashMap::new(),
            body_ids,
            host_imports: Vec::new(),
            host_by_body: HashMap::new(),
            next_site_id: 1,
            async_poll_ids: HashMap::new(),
            next_poll_id: 1,
            program_name: linked.name.clone(),
            has_builtin: false,
            disposal_ctx_ty: None,
            map_entry_cache: None,
        };
        // locate builtin marker and DisposalContext row
        ctx.has_builtin = linked.numbers.keys().any(|s| s.pkg() == "builtin");
        ctx.disposal_ctx_ty = linked
            .types
            .rows
            .iter()
            .position(|r| r.name.id == rut_ast::sym::DISPOSAL_CONTEXT)
            .map(|i| TypeId::from_bits(i as u32));

        // host rows: user host bodies carry a demand; builtins do not.
        let mut seen: HashMap<u32, HostDemandRow> = HashMap::new();
        for body in &linked.bodies {
            let LinkedBodyCode::Host {
                params,
                ret,
                demand: Some(demand),
                ..
            } = &body.code
            else {
                continue;
            };
            if let Some(prev) = seen.get(&demand.binding_id) {
                if prev != demand {
                    return Err(crate::wasm::EmitError::new(format!(
                        "host binding id collision h{:08x}: `{}:{}:{}` (row_hash {:016x}) and `{}:{}:{}` (row_hash {:016x})",
                        demand.binding_id,
                        prev.package_name,
                        prev.module_path,
                        prev.leaf,
                        prev.row_hash,
                        demand.package_name,
                        demand.module_path,
                        demand.leaf,
                        demand.row_hash
                    )));
                }
            }
            seen.insert(demand.binding_id, demand.clone());
            let inner_ret = if demand.is_async {
                ret_inner_async(*ret, linked).ok_or_else(|| {
                    crate::wasm::EmitError::new(format!(
                        "async host row `{}` has no Future answer type",
                        demand.leaf
                    ))
                })?
            } else {
                *ret
            };
            let idx = ctx.host_imports.len();
            ctx.host_by_body.insert(body.key.clone(), idx);
            ctx.host_imports.push(HostImport {
                demand: demand.clone(),
                params: params.clone(),
                inner_ret,
                is_async: demand.is_async,
            });
        }
        Ok(ctx)
    }

    pub(crate) fn resolve_key(&self, key: &crate::keyed::TypeKey) -> Option<TypeId> {
        if let crate::keyed::TypeKey::Fixed(id) = key {
            return Some(*id);
        }
        if let Some(id) = self.linked.type_ids.get(key) {
            return Some(*id);
        }
        if let crate::keyed::TypeKey::Opt(inner) = key {
            if let crate::keyed::TypeKey::Fixed(e) = &**inner {
                if let Some(id) = crate::vocab::types::opt_row(*e) {
                    return Some(id);
                }
            }
        }
        None
    }

    pub(crate) fn kind(&self, ty: TypeId) -> Option<&TyKind> {
        let idx = ty.as_bits() as usize;
        if idx < self.linked.types.rows.len() {
            return Some(&self.linked.types.rows[idx].kind);
        }
        self.descs.get(idx).and_then(|d| d.ty_kind.as_ref())
    }

    pub(crate) fn is_ref(&self, ty: TypeId) -> bool {
        match self.kind(ty) {
            Some(TyKind::Nil)
            | Some(TyKind::Prim(_))
            | Some(TyKind::Err)
            | Some(TyKind::Param { .. }) => return false,
            Some(_) => return true,
            None => {}
        }
        let idx = ty.as_bits();
        if idx < BOOT_LEN {
            // boot rows: Nil/Err and primitives are non-ref; 12+ refs
            return idx >= 12 && idx != 18;
        }
        // compiler-synthesized descriptors (binding cells, closures, async
        // state records) are all ref-counted heap records
        self.descs
            .get(idx as usize)
            .is_some_and(|d| matches!(d.kind, 12..=22))
    }

    pub(crate) fn type_name(&self, ty: TypeId) -> String {
        let idx = ty.as_bits() as usize;
        if idx < self.linked.types.rows.len() {
            return self.linked.types.rows[idx].name.text.to_string();
        }
        self.descs
            .get(idx)
            .map(|d| d.name.clone())
            .unwrap_or_default()
    }

    pub(crate) fn opt_elem(&self, ty: TypeId) -> Option<TypeId> {
        match self.kind(ty) {
            Some(TyKind::Opt { elem }) => Some(*elem),
            _ => None,
        }
    }

    pub(crate) fn map_kv(&self, ty: TypeId) -> Option<(TypeId, TypeId)> {
        match self.kind(ty) {
            Some(TyKind::Map { key, val }) => Some((*key, *val)),
            _ => None,
        }
    }

    pub(crate) fn struct_fields(&self, ty: TypeId) -> Option<Vec<TypeId>> {
        match self.kind(ty) {
            Some(TyKind::Struct { fields }) => Some(fields.iter().map(|f| f.ty).collect()),
            _ => None,
        }
    }

    pub(crate) fn prim(&self, ty: TypeId) -> Option<PrimTy> {
        match self.kind(ty) {
            Some(TyKind::Prim(p)) => Some(*p),
            _ => None,
        }
    }

    /// The inner type a keyed one-field capture cell row holds.
    pub(crate) fn cell_inner(&self, cell_ty: TypeId) -> Option<TypeId> {
        match self.kind(cell_ty) {
            Some(TyKind::Struct { fields }) if fields.len() == 1 => Some(fields[0].ty),
            _ => None,
        }
    }

    /// A synthetic closure record descriptor: field 0 is the table index,
    /// following fields are captured cell handles (ref-typed).
    pub(crate) fn closure_type(
        &mut self,
        key: &BodyKey,
        cap_cell_tys: &[TypeId],
    ) -> (TypeId, Vec<TypeId>) {
        if let Some((ty, caps)) = self.closure_cache.get(key) {
            return (*ty, caps.clone());
        }
        let id = TypeId::from_bits(self.descs.len() as u32);
        let mut fields = vec![FieldD {
            name: "table".into(),
            ty: TypeId::from_bits(3), // u32 boot row
            flags: 0,
        }];
        for (i, cty) in cap_cell_tys.iter().enumerate() {
            fields.push(FieldD {
                name: format!("cap{i}"),
                ty: *cty,
                flags: 0,
            });
        }
        self.descs.push(Desc {
            name: format!("Closure#{}", id.as_bits()),
            kind: 20,
            flags: 0,
            fields,
            members: Vec::new(),
            elem: TypeId::from_bits(0),
            key: TypeId::from_bits(0),
            val: TypeId::from_bits(0),
            layout_size: 0,
            ty_kind: None,
        });
        self.closure_cache
            .insert(key.clone(), (id, cap_cell_tys.to_vec()));
        (id, cap_cell_tys.to_vec())
    }

    /// A synthetic async state record descriptor: state-word header, an
    /// `init_bits` bitset wide enough for every state ref field, then the
    /// live-across-await fields as raw 8-byte slots with manual field drop.
    pub(crate) fn state_type(&mut self, init_bits: u32, fields: u32) -> TypeId {
        let id = TypeId::from_bits(self.descs.len() as u32);
        self.descs.push(Desc {
            name: format!("State#{}", id.as_bits()),
            kind: 18,
            flags: rut_abi::static_data::type_flag::MANUAL_FIELD_DROP,
            fields: Vec::new(),
            members: Vec::new(),
            elem: TypeId::from_bits(0),
            key: TypeId::from_bits(0),
            val: TypeId::from_bits(0),
            layout_size: state_record_size(init_bits, fields),
            ty_kind: None,
        });
        id
    }

    pub(crate) fn ensure_string(&mut self, s: &str) -> u32 {
        if let Some(&a) = self.strings.get(s) {
            return a;
        }
        let id = self.string_order.len() as u32;
        self.string_order.push(s.to_string());
        self.strings.insert(s.to_string(), u32::MAX);
        id
    }

    pub(crate) fn next_site(&mut self, fn_id: u32, line: u32, col: u32) -> u32 {
        if let Some(&id) = self.site_ids.get(&(fn_id, line, col)) {
            return id;
        }
        let id = self.next_site_id;
        self.next_site_id += 1;
        self.site_ids.insert((fn_id, line, col), id);
        self.trace_sites.push(TraceSiteMeta {
            fn_id,
            call_site_id: id,
            line,
            col,
        });
        id
    }

    pub(crate) fn poll_id(&mut self, key: &BodyKey) -> u32 {
        if let Some(&id) = self.async_poll_ids.get(key) {
            return id;
        }
        let id = self.next_poll_id;
        self.next_poll_id += 1;
        self.async_poll_ids.insert(key.clone(), id);
        id
    }

    /// The reflect entry descriptors (`Value`, pair, array) the runtime
    /// `value_entries` helper scans for. Reuses linked types when present
    /// (the builtin tree declares them); otherwise synthesizes the three
    /// descriptors so map iteration needs no program-provided reflection
    /// type names.
    pub(crate) fn map_entry_tys(&mut self) -> (TypeId, TypeId) {
        if let Some(v) = self.map_entry_cache {
            return v;
        }
        let mut value = None;
        for (i, d) in self.descs.iter().enumerate() {
            if d.kind == 18 && d.fields.len() == 1 && d.name == "Value" {
                value = Some(TypeId::from_bits(i as u32));
                break;
            }
        }
        let value = match value {
            Some(v) => v,
            None => {
                let id = TypeId::from_bits(self.descs.len() as u32);
                self.descs.push(Desc {
                    name: "Value".into(),
                    kind: 18,
                    flags: 0,
                    fields: vec![FieldD {
                        name: "0".into(),
                        ty: TypeId::from_bits(13),
                        flags: 1,
                    }],
                    members: Vec::new(),
                    elem: TypeId::from_bits(0),
                    key: TypeId::from_bits(0),
                    val: TypeId::from_bits(0),
                    layout_size: 8,
                    ty_kind: None,
                });
                id
            }
        };
        let mut pair = None;
        for (i, d) in self.descs.iter().enumerate() {
            if d.kind == 18
                && d.fields.len() == 2
                && d.fields[0].ty == value
                && d.fields[1].ty == value
            {
                pair = Some(TypeId::from_bits(i as u32));
                break;
            }
        }
        let pair = match pair {
            Some(p) => p,
            None => {
                let id = TypeId::from_bits(self.descs.len() as u32);
                self.descs.push(Desc {
                    name: "(Value, Value)".into(),
                    kind: 18,
                    flags: 0,
                    fields: vec![
                        FieldD {
                            name: "0".into(),
                            ty: value,
                            flags: 1,
                        },
                        FieldD {
                            name: "1".into(),
                            ty: value,
                            flags: 1,
                        },
                    ],
                    members: Vec::new(),
                    elem: TypeId::from_bits(0),
                    key: TypeId::from_bits(0),
                    val: TypeId::from_bits(0),
                    layout_size: 16,
                    ty_kind: None,
                });
                id
            }
        };
        let mut arr = None;
        for (i, d) in self.descs.iter().enumerate() {
            if d.kind == 15 && d.elem == pair {
                arr = Some(TypeId::from_bits(i as u32));
                break;
            }
        }
        let arr = match arr {
            Some(a) => a,
            None => {
                let id = TypeId::from_bits(self.descs.len() as u32);
                self.descs.push(Desc {
                    name: "[(Value, Value)]".into(),
                    kind: 15,
                    flags: 0,
                    fields: Vec::new(),
                    members: Vec::new(),
                    elem: pair,
                    key: TypeId::from_bits(0),
                    val: TypeId::from_bits(0),
                    layout_size: 0,
                    ty_kind: None,
                });
                id
            }
        };
        self.map_entry_cache = Some((pair, arr));
        (pair, arr)
    }

    /// Convert a runtime type id into its crossing shape.
    pub(crate) fn shape_of(&self, ty: TypeId) -> Result<Shape, crate::wasm::EmitError> {
        let mut nodes = Vec::new();
        self.shape_nodes(ty, &mut nodes, 0)?;
        shape_from_nodes(&nodes).ok_or_else(|| {
            crate::wasm::EmitError::new(format!(
                "type `{}` is not a crossing shape",
                self.type_name(ty)
            ))
        })
    }

    fn shape_nodes(
        &self,
        ty: TypeId,
        out: &mut Vec<shape::Node>,
        depth: usize,
    ) -> Result<(), crate::wasm::EmitError> {
        if depth > 16 {
            return Err(crate::wasm::EmitError::new("host shape nested too deep"));
        }
        match self.kind(ty) {
            Some(TyKind::Nil) => out.push(shape::Node::Elem(shape::TypeId::from_bits(0))),
            Some(TyKind::Prim(p)) => {
                out.push(shape::Node::Elem(shape::TypeId::from_bits(match p {
                    PrimTy::U8 => 1,
                    PrimTy::U16 => 2,
                    PrimTy::U32 => 3,
                    PrimTy::U64 => 4,
                    PrimTy::I8 => 5,
                    PrimTy::I16 => 6,
                    PrimTy::I32 => 7,
                    PrimTy::I64 => 8,
                    PrimTy::F32 => 9,
                    PrimTy::F64 => 10,
                    PrimTy::Bool => 11,
                })))
            }
            Some(TyKind::Str) => out.push(shape::Node::Elem(shape::TY_STR)),
            Some(TyKind::Bytes) => out.push(shape::Node::Elem(shape::TY_BYTES)),
            Some(TyKind::Opaque) => out.push(shape::Node::Elem(shape::TY_OPAQUE)),
            Some(TyKind::Opt { elem }) => {
                out.push(shape::Node::Opt);
                self.shape_nodes(*elem, out, depth + 1)?;
            }
            Some(TyKind::Array { elem }) => {
                out.push(shape::Node::Array);
                self.shape_nodes(*elem, out, depth + 1)?;
            }
            Some(TyKind::Map { key, val }) => {
                out.push(shape::Node::Map);
                self.shape_nodes(*key, out, depth + 1)?;
                self.shape_nodes(*val, out, depth + 1)?;
            }
            Some(TyKind::Struct { fields }) => {
                if self.linked.types.rows[ty.as_bits() as usize].name.id != rut_ast::sym::TUPLE {
                    return Err(crate::wasm::EmitError::new(format!(
                        "type `{}` is not a crossing shape",
                        self.type_name(ty)
                    )));
                }
                out.push(shape::Node::Tuple(fields.len() as u8));
                for f in fields {
                    self.shape_nodes(f.ty, out, depth + 1)?;
                }
            }
            _ => {
                return Err(crate::wasm::EmitError::new(format!(
                    "type `{}` is not a crossing shape",
                    self.type_name(ty)
                )));
            }
        }
        Ok(())
    }
}

fn ret_inner_async(ret: TypeId, linked: &Linked) -> Option<TypeId> {
    match linked.types.kind(ret) {
        TyKind::Future { elem } => Some(*elem),
        _ => None,
    }
}

fn boot_desc(i: usize) -> Desc {
    let leaf = LeafId::from_id(shape::TypeId::from_bits(i as u32));
    let mut d = Desc {
        name: leaf.map(|l| l.name().to_string()).unwrap_or_default(),
        kind: 0,
        flags: 0,
        fields: Vec::new(),
        members: Vec::new(),
        elem: TypeId::from_bits(0),
        key: TypeId::from_bits(0),
        val: TypeId::from_bits(0),
        layout_size: 0,
        ty_kind: None,
    };
    match i {
        0 | 18 => d.kind = 0,
        1..=11 => {
            d.kind = match i {
                1 => 6,  // u8
                2 => 7,  // u16
                3 => 8,  // u32
                4 => 9,  // u64
                5 => 2,  // i8
                6 => 3,  // i16
                7 => 4,  // i32
                8 => 5,  // i64
                9 => 10, // f32
                10 => 11,
                _ => 1, // bool
            };
        }
        12 => d.kind = 12,
        13 => d.kind = 21,
        14 => d.kind = 13,
        15 => {
            d.kind = 14;
            d.elem = TypeId::from_bits(12);
        }
        16 => {
            d.kind = 14;
            d.elem = TypeId::from_bits(14);
        }
        17 => {
            d.kind = 14;
            d.elem = TypeId::from_bits(13);
        }
        19..=29 => {
            d.kind = 14;
            d.elem = TypeId::from_bits(i as u32 - 18);
        }
        _ => {}
    }
    d
}

fn desc_of_type(name: &str, kind: TyKind) -> Desc {
    let mut d = Desc {
        name: name.to_string(),
        kind: 0,
        flags: 0,
        fields: Vec::new(),
        members: Vec::new(),
        elem: TypeId::from_bits(0),
        key: TypeId::from_bits(0),
        val: TypeId::from_bits(0),
        layout_size: 0,
        ty_kind: Some(kind.clone()),
    };
    match kind {
        TyKind::Nil | TyKind::Err | TyKind::Param { .. } => d.kind = 0,
        TyKind::Prim(p) => {
            d.kind = match p {
                PrimTy::Bool => 1,
                PrimTy::I8 => 2,
                PrimTy::I16 => 3,
                PrimTy::I32 => 4,
                PrimTy::I64 => 5,
                PrimTy::U8 => 6,
                PrimTy::U16 => 7,
                PrimTy::U32 => 8,
                PrimTy::U64 => 9,
                PrimTy::F32 => 10,
                PrimTy::F64 => 11,
            }
        }
        TyKind::Str => d.kind = 12,
        TyKind::Bytes => d.kind = 13,
        TyKind::Opt { elem } => {
            d.kind = 14;
            d.elem = elem;
        }
        TyKind::Array { elem } => {
            d.kind = 15;
            d.elem = elem;
        }
        TyKind::Map { key, val } => {
            d.kind = 16;
            d.key = key;
            d.val = val;
        }
        TyKind::Enum { members } => {
            d.kind = 17;
            d.members = members
                .into_iter()
                .map(|(n, v)| (n.text.to_string(), v))
                .collect();
        }
        TyKind::Struct { fields } => {
            d.kind = 18;
            d.layout_size = fields.len() as u32 * 8;
            d.fields = fields
                .into_iter()
                .map(|f| FieldD {
                    flags: (if f.vis == crate::vocab::types::FieldVis::Pub {
                        1
                    } else {
                        0
                    }) | (if f.is_const { 2 } else { 0 }),
                    name: f.name.text.to_string(),
                    ty: f.ty,
                })
                .collect();
        }
        TyKind::IfaceObj { .. } => d.kind = 19,
        TyKind::Fn { .. } => d.kind = 20,
        TyKind::Opaque => d.kind = 21,
        TyKind::Future { elem } => {
            d.kind = 22;
            d.elem = elem;
        }
    }
    d
}

fn shape_from_nodes(nodes: &[shape::Node]) -> Option<Shape> {
    let mut at = 0usize;
    let s = parse_shape(nodes, &mut at)?;
    (at == nodes.len()).then_some(s)
}

fn parse_shape(nodes: &[shape::Node], at: &mut usize) -> Option<Shape> {
    let node = *nodes.get(*at)?;
    *at += 1;
    match node {
        shape::Node::Elem(id) => Some(Shape::elem(id)),
        shape::Node::Opt => Some(Shape::opt(parse_shape(nodes, at)?)),
        shape::Node::Future => Some(Shape::future(parse_shape(nodes, at)?)),
        shape::Node::Array => Some(Shape::array(parse_shape(nodes, at)?)),
        shape::Node::Map => {
            let key = parse_shape(nodes, at)?;
            let val = parse_shape(nodes, at)?;
            Some(Shape::map(key, val))
        }
        shape::Node::Tuple(n) => {
            let mut parts = Vec::with_capacity(n as usize);
            for _ in 0..n {
                parts.push(parse_shape(nodes, at)?);
            }
            Some(Shape::tuple(&parts))
        }
    }
}

/// Static data image builder.
pub(crate) struct StaticImage {
    pub(crate) bytes: Vec<u8>,
    pub(crate) end: u32,
}

pub(crate) fn build_static(
    ctx: &mut Ctx<'_>,
    table_index: &dyn Fn(&crate::wasm::plan::TableTarget) -> Option<u32>,
) -> Result<StaticImage, crate::wasm::EmitError> {
    use rut_abi::static_data::*;
    let base = rut_abi::layout::STATIC_BASE;
    // assign addresses to static string cells: 8-aligned, 32-byte header + bytes
    let align8 = |v: u32| (v + 7) & !7;

    // names pool: all descriptor/field/member names, trace fn names, program name
    let mut names: Vec<u8> = Vec::new();
    let mut name_offsets: HashMap<String, (u32, u32)> = HashMap::new();
    let intern_name = |s: &str, names: &mut Vec<u8>| -> (u32, u32) {
        let off = names.len() as u32;
        names.extend_from_slice(s.as_bytes());
        (off, s.len() as u32)
    };
    // pre-intern all names to know size (order deterministic: descriptors then trace fns then program)
    for d in &ctx.descs {
        let (o, l) = intern_name(&d.name, &mut names);
        name_offsets.insert(format!("t:{}", d.name), (o, l));
    }
    for f in ctx.descs.iter().flat_map(|d| d.fields.iter()) {
        let key = format!("f:{}", f.name);
        name_offsets
            .entry(key)
            .or_insert_with(|| intern_name(&f.name, &mut names));
    }
    for d in &ctx.descs {
        for (m, _) in &d.members {
            let key = format!("m:{}", m);
            name_offsets
                .entry(key)
                .or_insert_with(|| intern_name(m, &mut names));
        }
    }
    for f in &ctx.trace_fns {
        let key = format!("n:{}", f.name);
        name_offsets
            .entry(key)
            .or_insert_with(|| intern_name(&f.name, &mut names));
        let mkey = format!("p:{}", f.module_path);
        name_offsets
            .entry(mkey)
            .or_insert_with(|| intern_name(&f.module_path, &mut names));
    }
    let program_name_key = format!("n:{}", ctx.program_name);
    if !name_offsets.contains_key(&program_name_key) {
        let (o, l) = intern_name(&ctx.program_name, &mut names);
        name_offsets.insert(program_name_key.clone(), (o, l));
    }
    // string bytes for static string cells and message storage
    // First allocate all tables sizes then place them; simpler two-pass with computed offsets.
    let types_count = ctx.descs.len() as u32;
    let field_total: u32 = ctx.descs.iter().map(|d| d.fields.len() as u32).sum();
    let member_total: u32 = ctx.descs.iter().map(|d| d.members.len() as u32).sum();
    let trace_fn_count = ctx.trace_fns.len() as u32;
    let trace_site_count = ctx.trace_sites.len() as u32;
    let program_name_off_rel = name_offsets[&program_name_key].0;

    // allocate sections
    let mut at = base + STATIC_DATA_HEADER_BYTES as u32;
    let align = |v: u32, a: u32| (v + a - 1) & !(a - 1);
    at = align(at, 8);
    let types_off = at;
    at += types_count * TYPE_DESC_BYTES as u32;
    let fields_off = if field_total > 0 { align(at, 4) } else { 0 };
    if field_total > 0 {
        at = fields_off + field_total * FIELD_DESC_BYTES as u32;
    }
    let members_off = if member_total > 0 { align(at, 4) } else { 0 };
    if member_total > 0 {
        at = members_off + member_total * MEMBER_DESC_BYTES as u32;
    }
    let names_off = if names.is_empty() { 0 } else { align(at, 4) };
    if !names.is_empty() {
        at = names_off + names.len() as u32;
    }

    // vtable entries + descriptors: per type row
    // determine per-type entries list: (concrete body ret_ty (marker 0), body_id option)
    struct VtEntryDraft {
        iface_ty: u32,
        body: Option<u32>,
        ret_ty: u32,
    }
    // interface ordinal -> the interface-object TypeId the runtime's
    // reflect doors receive (`__builtin_typeof Shape` etc.).
    let mut iface_type_ids: HashMap<u32, u32> = HashMap::new();
    for (i, row) in ctx.linked.types.rows.iter().enumerate() {
        if let TyKind::IfaceObj { iface_id, .. } = &row.kind {
            iface_type_ids.entry(*iface_id).or_insert(i as u32);
        }
    }
    let mut vt_rows: Vec<(u32, u32)> = Vec::with_capacity(types_count as usize);
    let mut vt_entries: Vec<VtEntryDraft> = Vec::new();
    // map type id -> local slot order per implemented ifaces
    let mut iface_methods: Vec<(u32, u32)> = ctx.linked.iface_slots.clone();
    // iface_slots is list of (iface, method) in final global slot order
    for t in 0..types_count {
        let start = vt_entries.len() as u32;
        for (iface, method) in &iface_methods {
            let implemented = ctx
                .linked
                .type_impls
                .iter()
                .any(|&(ty, f)| ty.as_bits() == t && f == *iface);
            if !implemented {
                continue;
            }
            let global_slot = ctx
                .linked
                .iface_slots
                .iter()
                .position(|&(i, m)| i == *iface && m == *method)
                .unwrap_or(0) as u32;
            let body = ctx
                .linked
                .vtables
                .get(t as usize)
                .and_then(|row| row.get(global_slot as usize))
                .copied()
                .flatten();
            let ret_ty = body
                .and_then(|b| ctx.linked.bodies.get(b as usize))
                .and_then(|body| match &body.code {
                    LinkedBodyCode::Rut { ir, .. } => ctx.resolve_key(&ir.ret),
                    LinkedBodyCode::Host { .. } => None,
                })
                .map(|ty| ty.as_bits())
                .unwrap_or(0);
            let iface_ty = iface_type_ids.get(iface).copied().unwrap_or(u32::MAX);
            vt_entries.push(VtEntryDraft {
                iface_ty,
                body,
                ret_ty,
            });
            if let Some(b) = body {
                let _ = table_index(&crate::wasm::plan::TableTarget::Interface(b));
            }
        }
        // A marker interface has no methods; keep one zero-thunk entry so
        // declared conformance remains readable from the static row.
        let mut impls: Vec<u32> = ctx
            .linked
            .type_impls
            .iter()
            .filter(|&&(ty, _)| ty.as_bits() == t)
            .map(|&(_, iface)| iface)
            .collect();
        impls.sort_unstable();
        impls.dedup();
        for iface in impls {
            let marker = ctx
                .linked
                .ifaces
                .get(iface as usize)
                .is_some_and(|d| d.methods.is_empty());
            if marker {
                let iface_ty = iface_type_ids.get(&iface).copied().unwrap_or(u32::MAX);
                vt_entries.push(VtEntryDraft {
                    iface_ty,
                    body: None,
                    ret_ty: 0,
                });
            }
        }
        let count = vt_entries.len() as u32 - start;
        vt_rows.push((start, count));
    }
    iface_methods.clear();
    let vtables_off = if types_count > 0 { align(at, 4) } else { 0 };
    if types_count > 0 {
        at = vtables_off + types_count * VTABLE_DESC_BYTES as u32;
    }
    let vt_entries_off = if !vt_entries.is_empty() {
        align(at, 4)
    } else {
        0
    };
    if !vt_entries.is_empty() {
        at = vt_entries_off + vt_entries.len() as u32 * VTABLE_ENTRY_BYTES as u32;
    }
    let trace_fns_off = if trace_fn_count > 0 { align(at, 4) } else { 0 };
    if trace_fn_count > 0 {
        at = trace_fns_off + trace_fn_count * TRACE_FN_DESC_BYTES as u32;
    }
    let trace_sites_off = if trace_site_count > 0 {
        align(at, 4)
    } else {
        0
    };
    if trace_site_count > 0 {
        at = trace_sites_off + trace_site_count * TRACE_SITE_DESC_BYTES as u32;
    }
    // string pool: static string cells (header+bytes) each 8-aligned
    at = align8(at);
    let str_pool_off = if ctx.string_order.is_empty() { 0 } else { at };
    let mut str_addrs: Vec<u32> = Vec::with_capacity(ctx.string_order.len());
    for s in &ctx.string_order {
        let cell = align8(at);
        str_addrs.push(cell);
        let len = s.len() as u32;
        at = cell + (rut_abi::static_data::CELL_HEADER_BYTES as u32) + len;
    }
    at = align8(at);
    let str_pool_len = if str_pool_off == 0 {
        0
    } else {
        at - str_pool_off
    };
    let static_end = at;
    // fill string map
    for (s, addr) in ctx.strings.iter_mut() {
        if let Some(idx) = ctx.string_order.iter().position(|x| x == s) {
            *addr = str_addrs[idx];
        }
    }
    let mut img = vec![0u8; (static_end - base) as usize];
    let put32 = |img: &mut Vec<u8>, addr: u32, v: u32| {
        let o = (addr - base) as usize;
        img[o..o + 4].copy_from_slice(&v.to_le_bytes());
    };
    let put64 = |img: &mut Vec<u8>, addr: u32, v: i64| {
        let o = (addr - base) as usize;
        img[o..o + 8].copy_from_slice(&v.to_le_bytes());
    };
    // header
    put32(&mut img, base, STATIC_DATA_MAGIC);
    put32(&mut img, base + 4, STATIC_DATA_VERSION);
    put32(&mut img, base + 8, types_count);
    put32(&mut img, base + 12, types_off);
    put32(&mut img, base + 16, field_total);
    put32(&mut img, base + 20, fields_off);
    put32(&mut img, base + 24, member_total);
    put32(&mut img, base + 28, members_off);
    put32(&mut img, base + 32, names.len() as u32);
    put32(&mut img, base + 36, names_off);
    put32(&mut img, base + 40, types_count);
    put32(&mut img, base + 44, vtables_off);
    put32(&mut img, base + 48, trace_fn_count);
    put32(&mut img, base + 52, trace_fns_off);
    put32(&mut img, base + 56, trace_site_count);
    put32(&mut img, base + 60, trace_sites_off);
    put32(&mut img, base + 64, str_pool_len);
    put32(&mut img, base + 68, str_pool_off);
    put32(&mut img, base + 72, 0);
    put32(&mut img, base + 76, name_offsets[&program_name_key].1);
    put32(
        &mut img,
        base + 80,
        if names_off != 0 {
            names_off + program_name_off_rel
        } else {
            0
        },
    );
    put32(&mut img, base + 84, vt_entries.len() as u32);
    put32(&mut img, base + 88, vt_entries_off);
    put32(&mut img, base + 92, 0);
    // copy names
    if names_off != 0 {
        let o = (names_off - base) as usize;
        img[o..o + names.len()].copy_from_slice(&names);
    }
    // fields and members
    let mut field_cursor = 0u32;
    let mut member_cursor = 0u32;
    for (ti, d) in ctx.descs.iter().enumerate() {
        let da = types_off + ti as u32 * TYPE_DESC_BYTES as u32;
        let (no, nl) = name_offsets[&format!("t:{}", d.name)];
        put32(&mut img, da, no);
        put32(&mut img, da + 4, nl);
        put32(&mut img, da + 8, d.kind);
        let mut flags = d.flags;
        let disposal_table = ctx
            .linked
            .disposal_impls
            .get(ti)
            .and_then(|x| *x)
            .and_then(|b| table_index(&crate::wasm::plan::TableTarget::Disposal(b)));
        if let Some(di) = disposal_table {
            flags |= type_flag::DISPOSAL;
            put32(&mut img, da + 56, di);
        } else {
            put32(&mut img, da + 56, 0);
        }
        put32(&mut img, da + 12, flags);
        put32(&mut img, da + 16, field_cursor);
        put32(&mut img, da + 20, d.fields.len() as u32);
        put32(&mut img, da + 24, member_cursor);
        put32(&mut img, da + 28, d.members.len() as u32);
        put32(&mut img, da + 32, d.elem.as_bits());
        put32(&mut img, da + 36, d.key.as_bits());
        put32(&mut img, da + 40, d.val.as_bits());
        put32(&mut img, da + 44, d.layout_size);
        put32(&mut img, da + 48, 0);
        put32(&mut img, da + 52, 0);
        put32(&mut img, da + 60, 0);
        for f in &d.fields {
            let fa = fields_off + field_cursor * FIELD_DESC_BYTES as u32;
            let (fo, fl) = name_offsets[&format!("f:{}", f.name)];
            put32(&mut img, fa, fo);
            put32(&mut img, fa + 4, fl);
            put32(&mut img, fa + 8, f.ty.as_bits());
            put32(&mut img, fa + 12, f.flags);
            field_cursor += 1;
        }
        for (m, val) in &d.members {
            let ma = members_off + member_cursor * MEMBER_DESC_BYTES as u32;
            let (mo, ml) = name_offsets[&format!("m:{}", m)];
            put32(&mut img, ma, mo);
            put32(&mut img, ma + 4, ml);
            put64(&mut img, ma + 8, *val);
            member_cursor += 1;
        }
    }
    // vtables
    for (ti, (start, count)) in vt_rows.iter().enumerate() {
        let va = vtables_off + ti as u32 * VTABLE_DESC_BYTES as u32;
        put32(&mut img, va, ti as u32);
        put32(&mut img, va + 4, *start);
        put32(&mut img, va + 8, *count);
        put32(&mut img, va + 12, 0);
    }
    for (i, e) in vt_entries.iter().enumerate() {
        let ea = vt_entries_off + i as u32 * VTABLE_ENTRY_BYTES as u32;
        let thunk = e
            .body
            .and_then(|b| table_index(&crate::wasm::plan::TableTarget::Interface(b)))
            .unwrap_or(0);
        put32(&mut img, ea, e.iface_ty);
        put32(&mut img, ea + 4, thunk);
        put32(&mut img, ea + 8, e.ret_ty);
        put32(&mut img, ea + 12, 0);
    }
    // trace fns
    for (i, f) in ctx.trace_fns.iter().enumerate() {
        let fa = trace_fns_off + i as u32 * TRACE_FN_DESC_BYTES as u32;
        let (no, nl) = name_offsets[&format!("n:{}", f.name)];
        put32(&mut img, fa, no);
        put32(&mut img, fa + 4, nl);
        put32(&mut img, fa + 8, f.line);
        put32(&mut img, fa + 12, f.col);
        let (mo, ml) = name_offsets[&format!("p:{}", f.module_path)];
        put32(&mut img, fa + 16, mo);
        put32(&mut img, fa + 20, ml);
    }
    for (i, s) in ctx.trace_sites.iter().enumerate() {
        let sa = trace_sites_off + i as u32 * TRACE_SITE_DESC_BYTES as u32;
        put32(&mut img, sa, s.line);
        put32(&mut img, sa + 4, s.col);
        put32(&mut img, sa + 8, s.fn_id);
        put32(&mut img, sa + 12, s.call_site_id);
    }
    // static string cells
    for (i, s) in ctx.string_order.iter().enumerate() {
        let cell = str_addrs[i];
        put32(&mut img, cell, rut_abi::static_data::CELL_MAGIC);
        put32(
            &mut img,
            cell + 4,
            rut_abi::static_data::CELL_REFCOUNT_IMMORTAL,
        );
        put32(&mut img, cell + 8, shape::TY_STR.as_bits()); // 12
        put32(&mut img, cell + 12, 1); // CellKind::Str
        put32(&mut img, cell + 16, 0);
        put32(&mut img, cell + 20, s.len() as u32);
        put32(&mut img, cell + 24, 0);
        put32(&mut img, cell + 28, 0);
        let o = (cell - base) as usize + CELL_HEADER_BYTES;
        img[o..o + s.len()].copy_from_slice(s.as_bytes());
    }
    Ok(StaticImage {
        bytes: img,
        end: static_end,
    })
}
