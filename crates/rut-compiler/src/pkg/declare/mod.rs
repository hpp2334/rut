//! The declaration stage: the package's own items enter the checker's
//! tables — collection (the passes over the root items) and the member
//! walk (`members`).

mod collect;
mod gates;
mod members;

use rut_ast::*;
use rut_ir::sym;
use rut_ir::types::*;

use crate::filed::InFile;
use crate::module_tree::ModuleId;
use crate::session::files::ModuleFileSpan;

use crate::graph::Emitter;
use crate::pkg::build::Build;
use crate::pkg::scope::PkgScope;
use crate::pkg::scope::{AliasDecl, DataDecl, EnumDecl, FieldRow, IfaceDeclInfo, ModuleConstRow};
use crate::session::Pkg;
use rut_ir::Interner;
// `Inst` — the checker's instantiation record; named explicitly so it
// outranks `rut_ir::types::Inst` (both globs export a name of the spelling)
use crate::pkg::state::Inst;
use crate::pkg::state::*;

/// The declaration stage's one door: the scope fills (the four
/// collection passes over the root items) and the two gates beside it
/// run — the `offer function` crossings and the module consts' load-time
/// law. The scope is complete when this returns (level 1's bindings
/// were laid at bind; an `import` is a root item — the first body starts
/// after this).
pub(crate) fn all(
    _pkg: &Pkg,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    scope: &mut PkgScope<'_>,
    types: &mut Types,
    build: &mut Build<'_, '_>,
) -> TcResult<()> {
    scope.collect(names, emit, types, build);
    scope.check_offers(names, emit, types, build);
    scope.compile_module_consts(build);
    Ok(())
}
