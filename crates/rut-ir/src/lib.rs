//! rut-ir — what a program IS: the name table ([`sym`]), the
//! [`types`] table, typed bytecode [`ops`], the program IR
//! ([`program`]), the primitive-member lowering tables
//! ([`primitives`]), the [`binary`] value wire, the async frame
//! convention, scope ids. rut-compiler / rut-driver emit these;
//! rut-vm loads, verifies, and runs them; names are the one
//! vocabulary every stage shares.

pub mod async_frame;
pub mod binary;
pub mod id;
pub mod ops;
pub mod primitives;
pub mod program;
pub mod sym;
pub mod types;

pub use id::{local_of, pack, scope_of, ScopeId, BOOT_SCOPE};
pub use sym::{IdentId, Interner};
pub use types::{PrimTy, RutType, TyKind, TypeId, TypeTable};
