#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rut_abi::layout::*;
use rut_abi::static_data::*;
use wasmi::{
    Caller, Engine, Error, Func, Linker, Memory, MemoryType, Module, Ref, RefType, Store, Table,
    TableType, TypedFunc, Val,
};

pub const RUNTIME_WASM: &[u8] = include_bytes!("../../artifacts/rut_runtime.wasm");

pub struct StaticData {
    pub bytes: Vec<u8>,
    pub static_end: u32,
}

#[derive(Clone)]
struct TypeRow {
    name: String,
    kind: TypeKind,
    flags: u32,
    field_start: u32,
    field_count: u32,
    member_start: u32,
    member_count: u32,
    elem_ty: u32,
    key_ty: u32,
    val_ty: u32,
    layout_size: u32,
    disposal_idx: u32,
    release_idx: u32,
}

#[derive(Clone)]
struct FieldRow {
    name: String,
    ty: u32,
    flags: u32,
}

#[derive(Clone)]
struct MemberRow {
    name: String,
    value: i64,
}

#[derive(Clone)]
struct TraceFnRow {
    name: String,
    line: u32,
    col: u32,
}

#[derive(Clone)]
struct TraceSiteRow {
    line: u32,
    col: u32,
    fn_id: u32,
    call_site: u32,
}

#[derive(Clone)]
struct VtableRow {
    iface_ty: u32,
    entry_start: u32,
    entry_count: u32,
    flags: u32,
}

#[derive(Clone)]
struct VtableEntryRow {
    iface_slot: u32,
    thunk_idx: u32,
    ret_ty: u32,
    flags: u32,
}

pub struct StaticBuilder {
    types: Vec<TypeRow>,
    fields: Vec<FieldRow>,
    members: Vec<MemberRow>,
    vtables: Vec<VtableRow>,
    vtable_entries: Vec<VtableEntryRow>,
    trace_fns: Vec<TraceFnRow>,
    trace_sites: Vec<TraceSiteRow>,
    program_name: String,
}

impl StaticBuilder {
    pub fn new() -> Self {
        let mut b = StaticBuilder {
            types: Vec::new(),
            fields: Vec::new(),
            members: Vec::new(),
            vtables: Vec::new(),
            vtable_entries: Vec::new(),
            trace_fns: Vec::new(),
            trace_sites: Vec::new(),
            program_name: "app".into(),
        };
        // boot rows 0..=29
        let boot: [(TypeKind, u32); 30] = [
            (TypeKind::Nil, 0),
            (TypeKind::U8, 0),
            (TypeKind::U16, 0),
            (TypeKind::U32, 0),
            (TypeKind::U64, 0),
            (TypeKind::I8, 0),
            (TypeKind::I16, 0),
            (TypeKind::I32, 0),
            (TypeKind::I64, 0),
            (TypeKind::F32, 0),
            (TypeKind::F64, 0),
            (TypeKind::Bool, 0),
            (TypeKind::Str, 0),
            (TypeKind::Opaque, 0),
            (TypeKind::Bytes, 0),
            (TypeKind::Optional, 12),
            (TypeKind::Optional, 14),
            (TypeKind::Optional, 13),
            (TypeKind::Nil, 0),
            (TypeKind::Optional, 1),
            (TypeKind::Optional, 2),
            (TypeKind::Optional, 3),
            (TypeKind::Optional, 4),
            (TypeKind::Optional, 5),
            (TypeKind::Optional, 6),
            (TypeKind::Optional, 7),
            (TypeKind::Optional, 8),
            (TypeKind::Optional, 9),
            (TypeKind::Optional, 10),
            (TypeKind::Optional, 11),
        ];
        for (kind, elem) in boot {
            b.types.push(TypeRow {
                name: String::new(),
                kind,
                flags: 0,
                field_start: 0,
                field_count: 0,
                member_start: 0,
                member_count: 0,
                elem_ty: elem,
                key_ty: 0,
                val_ty: 0,
                layout_size: 0,
                disposal_idx: 0,
                release_idx: 0,
            });
        }
        b
    }

    pub fn set_program_name(&mut self, name: &str) {
        self.program_name = name.into();
    }

    pub fn add_record(&mut self, name: &str, fields: &[(&str, u32)]) -> u32 {
        let field_start = self.fields.len() as u32;
        for (n, ty) in fields {
            self.fields.push(FieldRow {
                name: (*n).into(),
                ty: *ty,
                flags: field_flag::PUBLIC,
            });
        }
        self.push_type(TypeRow {
            name: name.into(),
            kind: TypeKind::Struct,
            flags: 0,
            field_start,
            field_count: fields.len() as u32,
            member_start: 0,
            member_count: 0,
            elem_ty: 0,
            key_ty: 0,
            val_ty: 0,
            layout_size: fields.len() as u32 * 8,
            disposal_idx: 0,
            release_idx: 0,
        })
    }

    pub fn add_record_with(
        &mut self,
        name: &str,
        fields: &[(&str, u32, u32)],
        flags: u32,
        disposal_idx: u32,
        release_idx: u32,
    ) -> u32 {
        let field_start = self.fields.len() as u32;
        for (n, ty, fl) in fields {
            self.fields.push(FieldRow {
                name: (*n).into(),
                ty: *ty,
                flags: *fl,
            });
        }
        self.push_type(TypeRow {
            name: name.into(),
            kind: TypeKind::Struct,
            flags,
            field_start,
            field_count: fields.len() as u32,
            member_start: 0,
            member_count: 0,
            elem_ty: 0,
            key_ty: 0,
            val_ty: 0,
            layout_size: fields.len() as u32 * 8,
            disposal_idx,
            release_idx,
        })
    }

    pub fn add_array(&mut self, name: &str, elem: u32) -> u32 {
        self.push_type(TypeRow {
            name: name.into(),
            kind: TypeKind::Array,
            flags: 0,
            field_start: 0,
            field_count: 0,
            member_start: 0,
            member_count: 0,
            elem_ty: elem,
            key_ty: 0,
            val_ty: 0,
            layout_size: 0,
            disposal_idx: 0,
            release_idx: 0,
        })
    }

    pub fn add_map(&mut self, name: &str, key: u32, val: u32) -> u32 {
        self.push_type(TypeRow {
            name: name.into(),
            kind: TypeKind::Map,
            flags: 0,
            field_start: 0,
            field_count: 0,
            member_start: 0,
            member_count: 0,
            elem_ty: 0,
            key_ty: key,
            val_ty: val,
            layout_size: 0,
            disposal_idx: 0,
            release_idx: 0,
        })
    }

    pub fn add_enum(&mut self, name: &str, members: &[(&str, i64)]) -> u32 {
        let member_start = self.members.len() as u32;
        for (n, v) in members {
            self.members.push(MemberRow {
                name: (*n).into(),
                value: *v,
            });
        }
        self.push_type(TypeRow {
            name: name.into(),
            kind: TypeKind::Enum,
            flags: 0,
            field_start: 0,
            field_count: 0,
            member_start,
            member_count: members.len() as u32,
            elem_ty: 0,
            key_ty: 0,
            val_ty: 0,
            layout_size: 0,
            disposal_idx: 0,
            release_idx: 0,
        })
    }

    pub fn add_opt(&mut self, name: &str, elem: u32) -> u32 {
        self.push_type(TypeRow {
            name: name.into(),
            kind: TypeKind::Optional,
            flags: 0,
            field_start: 0,
            field_count: 0,
            member_start: 0,
            member_count: 0,
            elem_ty: elem,
            key_ty: 0,
            val_ty: 0,
            layout_size: 0,
            disposal_idx: 0,
            release_idx: 0,
        })
    }

    pub fn add_vtable(&mut self, iface_ty: u32, entries: &[(u32, u32)]) -> u32 {
        let entry_start = self.vtable_entries.len() as u32;
        for (i, (thunk_idx, ret_ty)) in entries.iter().enumerate() {
            self.vtable_entries.push(VtableEntryRow {
                iface_slot: i as u32,
                thunk_idx: *thunk_idx,
                ret_ty: *ret_ty,
                flags: 0,
            });
        }
        let id = self.vtables.len() as u32;
        self.vtables.push(VtableRow {
            iface_ty,
            entry_start,
            entry_count: entries.len() as u32,
            flags: 0,
        });
        id
    }

    pub fn add_trace_fn(&mut self, name: &str, line: u32, col: u32) -> u32 {
        let id = self.trace_fns.len() as u32;
        self.trace_fns.push(TraceFnRow {
            name: name.into(),
            line,
            col,
        });
        id
    }

    pub fn add_trace_site(&mut self, line: u32, col: u32, fn_id: u32, call_site: u32) -> u32 {
        let id = self.trace_sites.len() as u32;
        self.trace_sites.push(TraceSiteRow {
            line,
            col,
            fn_id,
            call_site,
        });
        id
    }

    fn push_type(&mut self, row: TypeRow) -> u32 {
        let id = self.types.len() as u32;
        self.types.push(row);
        id
    }

    pub fn build(self) -> StaticData {
        let mut names: Vec<u8> = Vec::new();
        let intern = |names: &mut Vec<u8>, s: &str| -> (u32, u32) {
            let off = names.len() as u32;
            names.extend_from_slice(s.as_bytes());
            (off, s.len() as u32)
        };
        let mut type_names = Vec::new();
        for t in &self.types {
            type_names.push(intern(&mut names, &t.name));
        }
        let mut field_names = Vec::new();
        for f in &self.fields {
            field_names.push(intern(&mut names, &f.name));
        }
        let mut member_names = Vec::new();
        for m in &self.members {
            member_names.push(intern(&mut names, &m.name));
        }
        let mut trace_fn_names = Vec::new();
        for t in &self.trace_fns {
            trace_fn_names.push(intern(&mut names, &t.name));
        }
        let (prog_off, prog_len) = intern(&mut names, &self.program_name);

        let header_len = STATIC_DATA_HEADER_BYTES as u32;
        let types_off = STATIC_BASE + header_len;
        let types_len = self.types.len() as u32 * TYPE_DESC_BYTES as u32;
        let fields_off = types_off + types_len;
        let fields_len = self.fields.len() as u32 * FIELD_DESC_BYTES as u32;
        let members_off = fields_off + fields_len;
        let members_len = self.members.len() as u32 * MEMBER_DESC_BYTES as u32;
        let names_off = members_off + members_len;
        let trace_fns_off = names_off + names.len() as u32;
        let trace_fns_len = self.trace_fns.len() as u32 * TRACE_FN_DESC_BYTES as u32;
        let trace_sites_off = trace_fns_off + trace_fns_len;
        let trace_sites_len = self.trace_sites.len() as u32 * TRACE_SITE_DESC_BYTES as u32;
        let vtables_off = trace_sites_off + trace_sites_len;
        let vtables_len = self.vtables.len() as u32 * VTABLE_DESC_BYTES as u32;
        let vt_entries_off = vtables_off + vtables_len;
        let vt_entries_len = self.vtable_entries.len() as u32 * VTABLE_ENTRY_BYTES as u32;
        let total = (vt_entries_off + vt_entries_len - STATIC_BASE) as usize;
        let mut bytes = vec![0u8; total];

        let put_u32 = |bytes: &mut Vec<u8>, abs: u32, v: u32| {
            let at = (abs - STATIC_BASE) as usize;
            bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
        };
        // header
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::MAGIC as u32,
            STATIC_DATA_MAGIC,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::VERSION as u32,
            STATIC_DATA_VERSION,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::TYPE_COUNT as u32,
            self.types.len() as u32,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::TYPES_OFF as u32,
            types_off,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::FIELD_COUNT as u32,
            self.fields.len() as u32,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::FIELDS_OFF as u32,
            fields_off,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::MEMBER_COUNT as u32,
            self.members.len() as u32,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::MEMBERS_OFF as u32,
            members_off,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::NAME_BYTES_LEN as u32,
            names.len() as u32,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::NAMES_OFF as u32,
            names_off,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::TRACE_FN_COUNT as u32,
            self.trace_fns.len() as u32,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::TRACE_FNS_OFF as u32,
            trace_fns_off,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::TRACE_SITE_COUNT as u32,
            self.trace_sites.len() as u32,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::TRACE_SITES_OFF as u32,
            trace_sites_off,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::PROGRAM_NAME_OFF as u32,
            names_off + prog_off,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::PROGRAM_NAME_LEN as u32,
            prog_len,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::VTABLE_COUNT as u32,
            self.vtables.len() as u32,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::VTABLES_OFF as u32,
            vtables_off,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::VTABLE_ENTRY_COUNT as u32,
            self.vtable_entries.len() as u32,
        );
        put_u32(
            &mut bytes,
            STATIC_BASE + header_offset::VTABLE_ENTRIES_OFF as u32,
            vt_entries_off,
        );

        for (i, t) in self.types.iter().enumerate() {
            let a = types_off + i as u32 * TYPE_DESC_BYTES as u32;
            put_u32(&mut bytes, a, type_names[i].0);
            put_u32(&mut bytes, a + 4, type_names[i].1);
            put_u32(&mut bytes, a + 8, t.kind as u32);
            put_u32(&mut bytes, a + 12, t.flags);
            put_u32(&mut bytes, a + 16, t.field_start);
            put_u32(&mut bytes, a + 20, t.field_count);
            put_u32(&mut bytes, a + 24, t.member_start);
            put_u32(&mut bytes, a + 28, t.member_count);
            put_u32(&mut bytes, a + 32, t.elem_ty);
            put_u32(&mut bytes, a + 36, t.key_ty);
            put_u32(&mut bytes, a + 40, t.val_ty);
            put_u32(&mut bytes, a + 44, t.layout_size);
            put_u32(&mut bytes, a + 48, 0);
            put_u32(&mut bytes, a + 52, 0);
            put_u32(&mut bytes, a + 56, t.disposal_idx);
            put_u32(&mut bytes, a + 60, t.release_idx);
        }
        for (i, f) in self.fields.iter().enumerate() {
            let a = fields_off + i as u32 * FIELD_DESC_BYTES as u32;
            put_u32(&mut bytes, a, field_names[i].0);
            put_u32(&mut bytes, a + 4, field_names[i].1);
            put_u32(&mut bytes, a + 8, f.ty);
            put_u32(&mut bytes, a + 12, f.flags);
        }
        for (i, m) in self.members.iter().enumerate() {
            let a = members_off + i as u32 * MEMBER_DESC_BYTES as u32;
            put_u32(&mut bytes, a, member_names[i].0);
            put_u32(&mut bytes, a + 4, member_names[i].1);
            bytes[(a + 8 - STATIC_BASE) as usize..(a + 16 - STATIC_BASE) as usize]
                .copy_from_slice(&m.value.to_le_bytes());
        }
        let names_at = (names_off - STATIC_BASE) as usize;
        bytes[names_at..names_at + names.len()].copy_from_slice(&names);
        for (i, t) in self.trace_fns.iter().enumerate() {
            let a = trace_fns_off + i as u32 * TRACE_FN_DESC_BYTES as u32;
            put_u32(&mut bytes, a, trace_fn_names[i].0);
            put_u32(&mut bytes, a + 4, trace_fn_names[i].1);
            put_u32(&mut bytes, a + 8, t.line);
            put_u32(&mut bytes, a + 12, t.col);
        }
        for (i, s) in self.trace_sites.iter().enumerate() {
            let a = trace_sites_off + i as u32 * TRACE_SITE_DESC_BYTES as u32;
            put_u32(&mut bytes, a + trace_site_offset::LINE as u32, s.line);
            put_u32(&mut bytes, a + trace_site_offset::COL as u32, s.col);
            put_u32(&mut bytes, a + trace_site_offset::FN_ID as u32, s.fn_id);
            put_u32(
                &mut bytes,
                a + trace_site_offset::CALL_SITE as u32,
                s.call_site,
            );
        }
        for (i, v) in self.vtables.iter().enumerate() {
            let a = vtables_off + i as u32 * VTABLE_DESC_BYTES as u32;
            put_u32(&mut bytes, a, v.iface_ty);
            put_u32(&mut bytes, a + 4, v.entry_start);
            put_u32(&mut bytes, a + 8, v.entry_count);
            put_u32(&mut bytes, a + 12, v.flags);
        }
        for (i, e) in self.vtable_entries.iter().enumerate() {
            let a = vt_entries_off + i as u32 * VTABLE_ENTRY_BYTES as u32;
            put_u32(&mut bytes, a, e.iface_slot);
            put_u32(&mut bytes, a + 4, e.thunk_idx);
            put_u32(&mut bytes, a + 8, e.ret_ty);
            put_u32(&mut bytes, a + 12, e.flags);
        }
        let end = align_up(STATIC_BASE + total as u32, 16);
        StaticData {
            bytes,
            static_end: end,
        }
    }
}

#[derive(Default)]
pub struct Hooks {
    pub fatal_kinds: Vec<i32>,
    pub fuel_exhausted: u32,
    pub opaque_refs: BTreeMap<i32, i32>,
    pub opaque_drops: Vec<i32>,
    pub host_future_status: i32,
    pub host_future_len: i64,
    pub host_future_packet: Vec<u8>,
    pub host_future_cancel: Vec<i32>,
    pub host_future_release: Vec<i32>,
    pub host_result_status: i32,
    pub host_result_len: i64,
    pub host_result_packet: Vec<u8>,
    pub host_result_read_ret: i32,
    pub host_result_release: Vec<i32>,
    pub iface_calls: Vec<(i32, Vec<u8>)>,
    pub iface_ret: i32,
}

pub struct Harness {
    pub store: Store<()>,
    pub memory: Memory,
    pub table: Table,
    pub hooks: Arc<Mutex<Hooks>>,
    pub instance: wasmi::Instance,
    pub static_end: u32,
}

impl Harness {
    pub fn new(static_data: &StaticData, heap_limit: Option<u64>) -> Harness {
        let data = static_data;
        let engine = Engine::default();
        let module = Module::new(&engine, RUNTIME_WASM).expect("runtime module compiles");
        let mut store = Store::new(&engine, ());
        let initial = initial_pages(data.static_end);
        let max = max_pages(data.static_end, heap_limit);
        let memory =
            Memory::new(&mut store, MemoryType::new(initial, Some(max))).expect("memory created");
        let table = Table::new(
            &mut store,
            TableType::new(RefType::Func, 4, Some(4)),
            Ref::default_for_ty(RefType::Func),
        )
        .expect("table created");
        let table_handle = table;
        let hooks = Arc::new(Mutex::new(Hooks {
            host_future_status: -1,
            host_future_len: -1,
            host_result_status: -1,
            host_result_len: -1,
            host_result_read_ret: 1,
            ..Hooks::default()
        }));
        let mut linker: Linker<()> = Linker::new(&engine);
        linker.define("rut:memory", "memory", memory).unwrap();
        linker.define("rut:table", "table", table_handle).unwrap();

        let h = hooks.clone();
        linker
            .func_wrap("rut:engine", "fuel_exhausted", move || {
                Hooks::guard(&h).fuel_exhausted += 1;
            })
            .unwrap();
        let h = hooks.clone();
        linker
            .func_wrap("rut:engine", "fatal_trap", move |kind: i32| {
                let mut g = Hooks::guard(&h);
                g.fatal_kinds.push(kind);
            })
            .unwrap();
        let h = hooks.clone();
        linker
            .func_wrap("rut:engine", "opaque_retain", move |handle: i32| -> i32 {
                if handle <= 0 {
                    return -1;
                }
                let mut g = Hooks::guard(&h);
                let e = g.opaque_refs.entry(handle).or_insert(0);
                *e += 1;
                0
            })
            .unwrap();
        let h = hooks.clone();
        linker
            .func_wrap("rut:engine", "opaque_drop", move |handle: i32| -> i32 {
                if handle <= 0 {
                    return -1;
                }
                let mut g = Hooks::guard(&h);
                g.opaque_drops.push(handle);
                g.opaque_refs.remove(&handle);
                0
            })
            .unwrap();
        let h = hooks.clone();
        linker
            .func_wrap(
                "rut:engine",
                "host_future_cancel",
                move |handle: i32| -> i32 {
                    if handle <= 0 {
                        return -1;
                    }
                    Hooks::guard(&h).host_future_cancel.push(handle);
                    0
                },
            )
            .unwrap();
        let h = hooks.clone();
        linker
            .func_wrap(
                "rut:engine",
                "host_future_status",
                move |_handle: i32| -> i32 { Hooks::guard(&h).host_future_status },
            )
            .unwrap();
        let h = hooks.clone();
        linker
            .func_wrap(
                "rut:engine",
                "host_future_len",
                move |_handle: i32| -> i64 { Hooks::guard(&h).host_future_len },
            )
            .unwrap();
        let h = hooks.clone();
        let mem = memory;
        linker
            .func_wrap(
                "rut:engine",
                "host_future_read",
                move |mut caller: Caller<'_, ()>, handle: i32, dst: i32, len: i32| -> i32 {
                    if handle <= 0 {
                        return -1;
                    }
                    let packet = Hooks::guard(&h).host_future_packet.clone();
                    if packet.is_empty() {
                        return -1;
                    }
                    if dst <= 0 || len < packet.len() as i32 {
                        return -2;
                    }
                    let _ = mem.write(&mut caller, dst as usize, &packet);
                    0
                },
            )
            .unwrap();
        let h = hooks.clone();
        linker
            .func_wrap("rut:engine", "host_future_release", move |handle: i32| {
                Hooks::guard(&h).host_future_release.push(handle);
            })
            .unwrap();
        let h = hooks.clone();
        linker
            .func_wrap(
                "rut:engine",
                "host_result_status",
                move |_token: i32| -> i32 { Hooks::guard(&h).host_result_status },
            )
            .unwrap();
        let h = hooks.clone();
        linker
            .func_wrap("rut:engine", "host_result_len", move |_token: i32| -> i64 {
                Hooks::guard(&h).host_result_len
            })
            .unwrap();
        let h = hooks.clone();
        let mem = memory;
        linker
            .func_wrap(
                "rut:engine",
                "host_result_read",
                move |mut caller: Caller<'_, ()>, token: i32, dst: i32, len: i32| -> i32 {
                    if token <= 0 {
                        return -1;
                    }
                    let g = Hooks::guard(&h);
                    if g.host_result_read_ret != 0 {
                        return g.host_result_read_ret;
                    }
                    let packet = g.host_result_packet.clone();
                    drop(g);
                    if dst <= 0 || len < packet.len() as i32 {
                        return -2;
                    }
                    let _ = mem.write(&mut caller, dst as usize, &packet);
                    0
                },
            )
            .unwrap();
        let h = hooks.clone();
        linker
            .func_wrap("rut:engine", "host_result_release", move |token: i32| {
                Hooks::guard(&h).host_result_release.push(token);
            })
            .unwrap();
        let instance = linker
            .instantiate_and_start(&mut store, &module)
            .expect("runtime instantiates");
        memory
            .write(&mut store, STATIC_BASE as usize, &data.bytes)
            .unwrap();
        let init = instance
            .get_typed_func::<(i32, i64), ()>(&store, "rut_runtime_init")
            .unwrap();
        let limit = heap_limit.map(clamp_heap_limit_i64).unwrap_or(0);
        init.call(&mut store, (data.static_end as i32, limit))
            .expect("runtime_init ok");
        Harness {
            store,
            memory,
            table: table_handle,
            hooks,
            instance,
            static_end: data.static_end,
        }
    }

    pub fn func<A, R>(&self, name: &str) -> TypedFunc<A, R>
    where
        A: wasmi::WasmParams,
        R: wasmi::WasmResults,
    {
        self.instance
            .get_typed_func::<A, R>(&self.store, name)
            .unwrap_or_else(|e| panic!("missing export {name}: {e}"))
    }

    pub fn call<A, R>(&mut self, name: &str, args: A) -> Result<R, Error>
    where
        A: wasmi::WasmParams,
        R: wasmi::WasmResults,
    {
        let f = self.func::<A, R>(name);
        f.call(&mut self.store, args)
    }

    pub fn read_u32(&self, addr: u32) -> u32 {
        let mut b = [0u8; 4];
        self.memory
            .read(&self.store, addr as usize, &mut b)
            .unwrap();
        u32::from_le_bytes(b)
    }
    pub fn write_u32(&mut self, addr: u32, v: u32) {
        self.memory
            .write(&mut self.store, addr as usize, &v.to_le_bytes())
            .unwrap();
    }
    pub fn read_i64(&self, addr: u32) -> i64 {
        let mut b = [0u8; 8];
        self.memory
            .read(&self.store, addr as usize, &mut b)
            .unwrap();
        i64::from_le_bytes(b)
    }
    pub fn read_bytes(&self, addr: u32, len: usize) -> Vec<u8> {
        let mut v = vec![0u8; len];
        self.memory
            .read(&self.store, addr as usize, &mut v)
            .unwrap();
        v
    }
    pub fn write_bytes(&mut self, addr: u32, bytes: &[u8]) {
        self.memory
            .write(&mut self.store, addr as usize, bytes)
            .unwrap();
    }
    pub fn global_i64(&self, name: &str) -> i64 {
        let g = self.instance.get_global(&self.store, name).unwrap();
        match g.get(&self.store) {
            Val::I64(v) => v,
            other => panic!("global {name} = {other:?}"),
        }
    }
    pub fn set_global_i64(&mut self, name: &str, v: i64) {
        let g = self.instance.get_global(&self.store, name).unwrap();
        g.set(&mut self.store, Val::I64(v)).unwrap();
    }
    pub fn hooks(&self) -> std::sync::MutexGuard<'_, Hooks> {
        self.hooks.lock().unwrap()
    }

    pub fn set_table_fn1(&mut self, index: u32, cb: impl Fn(i32) + Send + Sync + 'static) {
        let f = Func::wrap(&mut self.store, move |arg: i32| cb(arg));
        self.table
            .set(&mut self.store, index as u64, Ref::Func(f.into()))
            .unwrap();
    }

    /// Install an interface-method adapter at `index` that records the
    /// staged packed-args buffer `(args_len, bytes)` and returns
    /// `Hooks::iface_ret`.
    pub fn set_table_iface(&mut self, index: u32) {
        let hooks = self.hooks.clone();
        let memory = self.memory;
        let f = Func::wrap(
            &mut self.store,
            move |caller: Caller<'_, ()>, args_ptr: i32, args_len: i32| -> i32 {
                if args_ptr > 0 && args_len >= 0 {
                    let mut buf = vec![0u8; args_len as usize];
                    if memory.read(&caller, args_ptr as usize, &mut buf).is_ok() {
                        let mut g = Hooks::guard(&hooks);
                        g.iface_calls.push((args_ptr, buf));
                        return g.iface_ret;
                    }
                }
                0
            },
        );
        self.table
            .set(&mut self.store, index as u64, Ref::Func(f.into()))
            .unwrap();
    }
}

impl Hooks {
    fn guard(h: &Arc<Mutex<Hooks>>) -> std::sync::MutexGuard<'_, Hooks> {
        h.lock().unwrap()
    }
}
