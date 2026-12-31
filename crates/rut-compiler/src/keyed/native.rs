//! The fixed compiler-intrinsic table: the engine's host-backed and
//! inline-lowered intrinsic rows, keyed by well-known symbols. Pure data;
//! `pkg/body/intrinsic/api.rs` reads it at the call site.

use rut_ast::sym;
use rut_ast::IdentId;
use std::collections::HashMap;
use std::sync::LazyLock;

use super::key::{NativeId, TypeKey};
use crate::vocab::types::{TY_I32, TY_NIL, TY_OPAQUE};

/// How one intrinsic row lowers at the call site.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NativeShape {
    /// a receiver method: read the hidden slot 0, call the host row.
    SlotHost,
    /// a static capture: the host row answers an `opaque` box, mint the
    /// declared return type around slot 0.
    Mint,
    /// a static `Weak::new(v)`: box the argument, call the host row,
    /// mint the declared return type.
    MintFromArg,
    /// an instance `Weak::upgrade`: read slot 0, call the host row for a
    /// `?opaque`, then `downcast<T>` (nil stays nil).
    SlotDowncast,
    /// a free function: the op sequence lives in `lower_intrinsic_free`.
    Free,
}

/// The row's lowering class.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum IntrinsicClass {
    HostBacked,
    InlineLowered,
}

/// One intrinsic table row. `host` is the VM registration suffix under
/// `builtin::` (empty for an inline-lowered free row).
pub(crate) struct NativeEntry {
    pub(crate) id: NativeId,
    pub(crate) owner: Option<IdentId>,
    pub(crate) name: IdentId,
    pub(crate) host: &'static str,
    pub(crate) params: Vec<TypeKey>,
    pub(crate) ret: TypeKey,
    pub(crate) shape: NativeShape,
    pub(crate) class: IntrinsicClass,
}

pub(crate) struct NativeTable {
    entries: Vec<NativeEntry>,
    by_symbol: HashMap<(Option<IdentId>, IdentId), u32>,
}

impl NativeTable {
    pub(crate) fn get() -> &'static NativeTable {
        static TABLE: LazyLock<NativeTable> = LazyLock::new(NativeTable::build);
        &TABLE
    }

    fn build() -> NativeTable {
        use IntrinsicClass::*;
        use NativeShape::*;
        let rows: &[(
            Option<IdentId>,
            IdentId,
            &'static str,
            NativeShape,
            IntrinsicClass,
        )] = &[
            // ---- StackTrace ----
            (
                Some(sym::STACK_TRACE),
                sym::CAPTURE,
                "capture_stacktrace",
                Mint,
                HostBacked,
            ),
            (
                Some(sym::STACK_TRACE),
                sym::LEN,
                "trace_len",
                SlotHost,
                HostBacked,
            ),
            (
                Some(sym::STACK_TRACE),
                sym::NAME,
                "trace_name",
                SlotHost,
                HostBacked,
            ),
            (
                Some(sym::STACK_TRACE),
                sym::LINE,
                "trace_line",
                SlotHost,
                HostBacked,
            ),
            (
                Some(sym::STACK_TRACE),
                sym::COL,
                "trace_col",
                SlotHost,
                HostBacked,
            ),
            (
                Some(sym::STACK_TRACE),
                sym::RENDER,
                "trace_render",
                SlotHost,
                HostBacked,
            ),
            // ---- Weak ----
            (
                Some(sym::WEAK),
                sym::NEW,
                "weak_new",
                MintFromArg,
                HostBacked,
            ),
            (
                Some(sym::WEAK),
                sym::UPGRADE,
                "weak_upgrade",
                SlotDowncast,
                HostBacked,
            ),
            // ---- launcher family ----
            (None, sym::LAUNCH, "", Free, InlineLowered),
            (None, sym::ABORT, "", Free, InlineLowered),
            (None, sym::SLEEP, "", Free, InlineLowered),
            (None, sym::RACE2, "", Free, InlineLowered),
            (None, sym::RACE_ALL, "", Free, InlineLowered),
            (None, sym::COMPLETER, "", Free, InlineLowered),
            (None, sym::RESOLVE, "", Free, InlineLowered),
            // ---- free codec family ----
            (None, sym::PANIC, "", Free, InlineLowered),
            (None, sym::ENCODE_UTF8, "", Free, InlineLowered),
            (None, sym::DECODE_UTF8, "", Free, InlineLowered),
            (None, sym::DECODE_UTF8_LOSSY, "", Free, InlineLowered),
        ];
        let entries: Vec<NativeEntry> = rows
            .iter()
            .enumerate()
            .map(|(i, &(owner, name, host, shape, class))| {
                let (params, ret) = match host {
                    "capture_stacktrace" => (vec![], TypeKey::Fixed(TY_OPAQUE)),
                    "trace_len" | "trace_line" | "trace_col" => {
                        (vec![TypeKey::Fixed(TY_OPAQUE)], TypeKey::Fixed(TY_I32))
                    }
                    "trace_name" | "trace_render" | "weak_new" => {
                        (vec![TypeKey::Fixed(TY_OPAQUE)], TypeKey::Fixed(TY_OPAQUE))
                    }
                    "weak_upgrade" => (
                        vec![TypeKey::Fixed(TY_OPAQUE)],
                        TypeKey::Opt(Box::new(TypeKey::Fixed(TY_OPAQUE))),
                    ),
                    "" => (vec![], TypeKey::Fixed(TY_NIL)),
                    _ => (vec![], TypeKey::Fixed(TY_NIL)),
                };
                NativeEntry {
                    id: NativeId(i as u32),
                    owner,
                    name,
                    host,
                    params,
                    ret,
                    shape,
                    class,
                }
            })
            .collect();
        let mut by_symbol: HashMap<(Option<IdentId>, IdentId), u32> = HashMap::new();
        for e in &entries {
            by_symbol.insert((e.owner, e.name), e.id.0);
        }
        NativeTable { entries, by_symbol }
    }

    pub(crate) fn lookup(&self, owner: Option<IdentId>, name: IdentId) -> Option<&NativeEntry> {
        let id = *self.by_symbol.get(&(owner, name))?;
        self.entries.get(id as usize)
    }

    pub(crate) fn entry(&self, id: NativeId) -> Option<&NativeEntry> {
        self.entries.get(id.0 as usize)
    }
}
