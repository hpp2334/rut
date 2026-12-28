//! Thunk signatures and guest funcref-table conventions.
//!
//! The runtime owns no funcref-table entries and never grows the table;
//! the guest fills `0..table_size` and descriptors carry guest-owned table
//! indices. Table index 0 is reserved for "none" (a cleared release thunk
//! clears its index to 0). The guest poll selector (`rut_poll`) is a
//! `br_table` dispatch in guest code, never a table entry.

use crate::sig::{Sig, Val};

pub const THUNK_INDEX_NONE: u32 = 0;

/// `OfferAdapter(args_ptr:i32, args_len:i32) -> i32 packet_ptr`
pub const OFFER_ADAPTER: Sig = Sig::new(&[Val::I32, Val::I32], Some(Val::I32));
/// `release(state_ptr:i32) -> ()`
pub const RELEASE: Sig = Sig::void(&[Val::I32]);
/// `disposal(value_ptr:i32) -> ()`
pub const DISPOSAL: Sig = Sig::void(&[Val::I32]);
/// `interface(args_ptr:i32, args_len:i32) -> i32 packet_ptr` (uniform
/// interface-method adapter over packed packets).
pub const INTERFACE_METHOD: Sig = Sig::new(&[Val::I32, Val::I32], Some(Val::I32));
/// Generated guest poll function signature `(fut:i32, state_ptr:i32) -> i32`.
pub const POLL_FN: Sig = Sig::new(&[Val::I32, Val::I32], Some(Val::I32));
/// Guest `rut_poll(poll_fn_idx:i32, fut_handle:i32, state_ptr:i32) -> i32`.
pub const POLL_SELECTOR_EXPORT: &str = "rut_poll";
pub const POLL_SELECTOR: Sig = Sig::new(&[Val::I32, Val::I32, Val::I32], Some(Val::I32));

/// Exact thunk signature table (name + signature) used by descriptors and
/// the validator.
#[derive(Clone, Copy, Debug)]
pub struct ThunkSig {
    pub name: &'static str,
    pub sig: Sig,
}

pub const THUNK_SIGS: &[ThunkSig] = &[
    ThunkSig {
        name: "offer_adapter",
        sig: OFFER_ADAPTER,
    },
    ThunkSig {
        name: "release",
        sig: RELEASE,
    },
    ThunkSig {
        name: "disposal",
        sig: DISPOSAL,
    },
    ThunkSig {
        name: "interface_method",
        sig: INTERFACE_METHOD,
    },
    ThunkSig {
        name: "poll_fn",
        sig: POLL_FN,
    },
    ThunkSig {
        name: "poll_selector",
        sig: POLL_SELECTOR,
    },
];
