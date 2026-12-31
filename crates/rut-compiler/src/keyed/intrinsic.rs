//! The compiler's intrinsic lowering view over the one canonical
//! `rut-abi::runtime::IntrinsicTable` catalog: the lowering-shape/class
//! policy and the compiler `TypeKey` view derived from each ABI row's
//! `FnSig`. No owner/leaf/export/signature list lives here — rows are
//! keyed by the ABI catalog's stable row id.

use crate::vocab::types::{TY_F32, TY_F64, TY_I32, TY_I64, TY_NIL};
use rut_abi::runtime::{IntrinsicRow, IntrinsicTable as AbiIntrinsicTable};
use rut_abi::sig::Val;
use rut_ast::sym::{self, IdentId};
use std::collections::HashMap;
use std::sync::LazyLock;

use super::key::{IntrinsicId, TypeKey};

/// How one intrinsic row lowers at the call site.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum IntrinsicCallShape {
    /// a receiver method: read the hidden slot 0, call the runtime row.
    SlotRuntime,
    /// a static capture: the runtime row answers an `opaque` box, mint the
    /// declared return type around slot 0.
    Mint,
    /// a static `Weak::new(v)`: box the argument, call the runtime row,
    /// mint the declared return type.
    MintFromArg,
    /// an instance `Weak::upgrade`: read slot 0, call the runtime row for
    /// a `?opaque`, then `downcast<T>` (nil stays nil).
    SlotDowncast,
    /// a free function: the op sequence lives in `lower_intrinsic`.
    Free,
}

/// The row's lowering class.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum IntrinsicClass {
    /// a runtime-backed builtin/reflect row.
    RuntimeBacked,
    /// a compiler-inlined free row (codec/panic sequence).
    InlineLowered,
    /// the Future/async launcher vocabulary.
    AsyncLauncher,
}

/// One compiler intrinsic entry. Most fields are the lowering view; the
/// ABI row reference owns the canonical owner/module/leaf/export/signature.
pub(crate) struct IntrinsicEntry {
    pub(crate) id: IntrinsicId,
    pub(crate) owner: Option<IdentId>,
    pub(crate) name: IdentId,
    pub(crate) runtime_leaf: &'static str,
    pub(crate) params: Vec<TypeKey>,
    pub(crate) ret: TypeKey,
    pub(crate) shape: IntrinsicCallShape,
    pub(crate) class: IntrinsicClass,
    pub(crate) abi: &'static IntrinsicRow,
}

impl IntrinsicEntry {
    /// The row's runtime export name (from the canonical ABI catalog).
    pub(crate) fn export(&self) -> Option<&'static str> {
        self.abi.runtime_export()
    }
}

pub(crate) struct IntrinsicTable {
    entries: Vec<IntrinsicEntry>,
    by_symbol: HashMap<(Option<IdentId>, IdentId), usize>,
    by_id: HashMap<u32, usize>,
    by_runtime_leaf: HashMap<&'static str, usize>,
}

impl IntrinsicTable {
    pub(crate) fn get() -> &'static IntrinsicTable {
        static TABLE: LazyLock<IntrinsicTable> = LazyLock::new(IntrinsicTable::build);
        &TABLE
    }

    fn build() -> IntrinsicTable {
        use IntrinsicCallShape::*;
        use IntrinsicClass::*;
        let abi = AbiIntrinsicTable::get();
        let rows: &[(
            Option<IdentId>,
            IdentId,
            u32,
            IntrinsicCallShape,
            IntrinsicClass,
        )] = &[
            // ---- StackTrace members ----
            (
                Some(sym::STACK_TRACE),
                sym::CAPTURE,
                30,
                Mint,
                RuntimeBacked,
            ),
            (
                Some(sym::STACK_TRACE),
                sym::LEN,
                31,
                SlotRuntime,
                RuntimeBacked,
            ),
            (
                Some(sym::STACK_TRACE),
                sym::NAME,
                32,
                SlotRuntime,
                RuntimeBacked,
            ),
            (
                Some(sym::STACK_TRACE),
                sym::LINE,
                33,
                SlotRuntime,
                RuntimeBacked,
            ),
            (
                Some(sym::STACK_TRACE),
                sym::COL,
                34,
                SlotRuntime,
                RuntimeBacked,
            ),
            (
                Some(sym::STACK_TRACE),
                sym::RENDER,
                35,
                SlotRuntime,
                RuntimeBacked,
            ),
            // ---- Weak members ----
            (Some(sym::WEAK), sym::NEW, 36, MintFromArg, RuntimeBacked),
            (
                Some(sym::WEAK),
                sym::UPGRADE,
                37,
                SlotDowncast,
                RuntimeBacked,
            ),
            // ---- launcher family (Future/async) ----
            (None, sym::LAUNCH, 47, Free, AsyncLauncher),
            (None, sym::ABORT, 48, Free, AsyncLauncher),
            (None, sym::SLEEP, 49, Free, AsyncLauncher),
            (None, sym::RACE2, 50, Free, AsyncLauncher),
            (None, sym::RACE_ALL, 51, Free, AsyncLauncher),
            (None, sym::COMPLETER, 52, Free, AsyncLauncher),
            (None, sym::RESOLVE, 53, Free, AsyncLauncher),
            // ---- free codec/panic family ----
            (None, sym::PANIC, 54, Free, InlineLowered),
            (None, sym::ENCODE_UTF8, 40, Free, InlineLowered),
            (None, sym::DECODE_UTF8, 41, Free, InlineLowered),
            (None, sym::DECODE_UTF8_LOSSY, 42, Free, InlineLowered),
        ];
        let entries: Vec<IntrinsicEntry> = rows
            .iter()
            .map(|&(owner, name, abi_id, shape, class)| {
                let abi_row = abi.rows().get(abi_id as usize).unwrap_or_else(|| {
                    panic!("compiler intrinsic row references missing ABI catalog row `{abi_id}`")
                });
                let (params, ret) = lowering_sig(abi_row);
                IntrinsicEntry {
                    id: IntrinsicId(abi_id),
                    owner,
                    name,
                    runtime_leaf: abi_row.leaf,
                    params,
                    ret,
                    shape,
                    class,
                    abi: abi_row,
                }
            })
            .collect();
        let mut by_symbol = HashMap::new();
        let mut by_id = HashMap::new();
        let mut by_runtime_leaf = HashMap::new();
        for (i, entry) in entries.iter().enumerate() {
            assert!(
                by_symbol.insert((entry.owner, entry.name), i).is_none(),
                "duplicate compiler intrinsic symbol"
            );
            assert!(
                by_id.insert(entry.id.0, i).is_none(),
                "duplicate compiler intrinsic row id"
            );
            assert!(
                by_runtime_leaf.insert(entry.runtime_leaf, i).is_none(),
                "duplicate compiler intrinsic runtime leaf"
            );
        }
        IntrinsicTable {
            entries,
            by_symbol,
            by_id,
            by_runtime_leaf,
        }
    }

    pub(crate) fn lookup(&self, owner: Option<IdentId>, name: IdentId) -> Option<&IntrinsicEntry> {
        let idx = *self.by_symbol.get(&(owner, name))?;
        self.entries.get(idx)
    }

    pub(crate) fn entry(&self, id: IntrinsicId) -> Option<&IntrinsicEntry> {
        let idx = *self.by_id.get(&id.0)?;
        self.entries.get(idx)
    }

    /// Find a compiler lowering entry by its ABI runtime leaf (the leaf a
    /// synthetic method body's `HostKey` carries).
    pub(crate) fn lookup_runtime_leaf(&self, leaf: &str) -> Option<&IntrinsicEntry> {
        let idx = *self.by_runtime_leaf.get(leaf)?;
        self.entries.get(idx)
    }
}

fn type_key_of_val(val: Val) -> TypeKey {
    TypeKey::Fixed(match val {
        Val::I32 => TY_I32,
        Val::I64 => TY_I64,
        Val::F32 => TY_F32,
        Val::F64 => TY_F64,
    })
}

/// The compiler `TypeKey` lowering view of one ABI row's `FnSig`.
fn lowering_sig(row: &IntrinsicRow) -> (Vec<TypeKey>, TypeKey) {
    let sig = row.entry.sig;
    let params = sig.params.iter().map(|&v| type_key_of_val(v)).collect();
    let ret = sig
        .ret
        .map(type_key_of_val)
        .unwrap_or(TypeKey::Fixed(TY_NIL));
    (params, ret)
}
