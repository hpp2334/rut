//! The compiler→package seam: the ONE minimal input contract.
//!
//! The package model (`rut-driver`'s `package` module) owns every package
//! fact — parsed module documents, the package name table, dependency heads,
//! declared capability keys, provenance and the engine marker. `rut-compiler`
//! consumes that model through this trait with static dispatch (`P:
//! PackageInput`); it never sees raw source text, manifests, versions or
//! identity strings.

use rut_ast::Doc;
use rut_ast::Interner;

use crate::key::Spec;

/// The compiler's complete package input contract. Implemented by the
/// package model and consumed with static dispatch (`P: PackageInput`).
pub trait PackageInput {
    /// The validated package key (name + content hash); never parsed here.
    fn spec(&self) -> &Spec;
    /// The parsed module documents + package-relative module paths.
    /// Order is the loader's; the compiler sorts/validates by module name.
    fn modules(&self) -> impl Iterator<Item = (&str, &Doc)> + '_;
    /// The package's own name table the docs were parsed into.
    fn names(&self) -> &Interner;
    /// Declared dependency heads (manifest `deps` keys); names only.
    fn deps(&self) -> impl Iterator<Item = &str> + '_;
    /// Root-only dev-dependency heads (`dev-deps` keys).
    fn dev_deps(&self) -> impl Iterator<Item = &str> + '_;
    /// Declared language capability keys (`builtin` true keys: `reflect`).
    fn capabilities(&self) -> impl Iterator<Item = &str> + '_;
    fn declared_by(&self) -> Option<&Spec>;
    fn engine_builtin(&self) -> bool;
}
