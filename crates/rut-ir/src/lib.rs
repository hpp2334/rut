//! rut-ir — what a program IS: the name table ([`sym`]), the [`types`]
//! table, typed bytecode [`ops`], the [`program`] artifact and its
//! [`surface`] vocabulary, the ambient [`prim`] member tables, the
//! [`wire`] (the RUTC value encoding), the async frame convention, scope
//! ids. rut-lir / rut-driver emit these; rut-vm loads, verifies, and
//! runs them; names are the one vocabulary every stage shares.

pub mod async_frame;
pub mod id;
pub mod ops;
pub mod prim;
pub mod program;
pub mod surface;
pub mod sym;
pub mod types;
pub mod wire;

pub use id::{local_of, pack, scope_of, ScopeId, BOOT_SCOPE};
pub use sym::{IdentId, Interner};
pub use types::{PrimTy, RutType, TyKind, TypeId, TypeTable};
