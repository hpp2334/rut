//! Body typechecking — the walk resolves and infers types and records
//! the typed IR; lowering is the other half (`pkg/lower`).

use crate::filed::InFile;
use crate::graph::CompileInputs;
use crate::host::HostRows;
use crate::module_tree::ModuleId;
use crate::pkg::build::Build;
use crate::pkg::lower::AskCtx;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{BodyNode, BodySpec, TcResult, Types};
use crate::session::files::ModuleFileSpan;
use rut_ast::*;
use rut_ir::ops::*;
use rut_ir::sym;
use rut_ir::types::*;
use rut_ir::Interner;
use std::collections::HashMap;

mod assign;
pub(crate) mod asyncfn;
mod block;
mod call;
mod closure;
mod compile;
use self::compile as body_compile;
pub(crate) use body_compile::field_init_ir;
mod expr;
pub(crate) mod flow;
mod fn_value;
mod fstr;
mod generic;
// crate-internal (never public — `pkg::body::intrinsic::api` is sealed)
mod fn_scope;
pub(crate) mod intrinsic;
mod lit;
mod r#loop;
mod member;
mod ops;
mod path;
mod record;
pub(crate) mod recorder;
mod slice;
mod stmt;
mod tyenv;
mod when;
mod widen;

pub(crate) use flow::Flow;
use fn_scope::FnScope;
pub(crate) use recorder::Recorder;
use tyenv::{TyEnv, TyEnvIn};

pub(crate) struct FnCompiler<'a, 'b> {
    /// the binding table: the scope stack of locals — level 0 of the
    /// scope chain, sealed in `body/fn_scope.rs`
    fn_scope: FnScope,
    /// the package's name world, levels 1–4 — a body READS it, by
    /// shared borrow (an `import` is a root item, so level 1 is finished
    /// before the first body — a body never binds; the borrow checker
    /// is the proof). Every question takes the module it asks in —
    /// the walk's own (Flow's), never a cursor on the scope.
    pkg_scope: &'b PkgScope<'a>,
    /// the type rows: identity, layout, instantiations — they grow
    /// while bodies compile
    types: &'b mut Types,
    /// the compile sink: the diagnostics, the instantiation queue and
    /// the check's scratch state — appended through `pkg::build`'s
    /// doors onto the program it borrows (`pkg/build.rs`)
    build: &'b mut Build<'a>,
    /// the compile's table (a copy of the package's) — a parameter of
    /// every door that interns or looks a name up (two compiles intern
    /// at once)
    names: &'b mut Interner,
    /// the compile's inputs (dependencies' compiled data)
    inputs: &'b CompileInputs,
    /// the package's host rows (family synthesis)
    hosts: &'b mut HostRows,
    /// the type environment: the body's frame — the return type, the
    /// `Self` type, the substitution, the owner struct and the two
    /// bound tables — sealed in `body/tyenv.rs`
    env: TyEnv,
    /// the walk's flow state: the module the walk reads (the one
    /// current file), the span the walk arms its diagnostics with, and
    /// the expression nesting depth — sealed in `flow.rs`
    flow: Flow,
    /// the typed-IR recorder: the walk's second output
    recorder: Recorder,
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// The one type-name door over the keyed label law (K18).
    pub(crate) fn ty_name(&self, ty: TypeId) -> String {
        crate::pkg::label::ty_name_of(self.pkg_scope, self.inputs, self.types, ty)
    }
    /// A declared type's base label through the one label law.
    pub(crate) fn type_label_text(&self, id: rut_ir::IdentId) -> String {
        crate::pkg::label::type_text_of(self.pkg_scope, self.inputs, self.build, self.types, id)
            .unwrap_or_default()
    }

    /// A declared method's label on its struct (or a carried inherent /
    /// interface member's label).
    pub(crate) fn method_label_text(&self, data: rut_ir::IdentId, name: rut_ir::IdentId) -> String {
        if let Some(d) = self.build.find_data(self.pkg_scope, data) {
            if let crate::keyed::DeclSpec::Struct { methods, .. } = &d.kind {
                for mk in methods {
                    if let Some(m) = self.build.decl(mk) {
                        if m.name.id == name {
                            return m.name.text.to_string();
                        }
                    }
                }
            }
        }
        self.pkg_scope
            .foreign_inherents()
            .iter()
            .find_map(|ih| {
                ih.methods
                    .iter()
                    .find(|m| m.name.id == name)
                    .map(|m| m.name.text.to_string())
            })
            .or_else(|| {
                self.types.ifaces().iter().find_map(|f| {
                    f.methods
                        .iter()
                        .find(|m| m.name.id == name)
                        .map(|m| m.name.text.to_string())
                })
            })
            .unwrap_or_default()
    }

    /// A body compiler over the package scope, type rows and build sink:
    /// the environment of the body about to compile, and the span the
    /// walk starts at. The walk reads module `m` — its decl's own file.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        pkg_scope: &'b PkgScope<'a>,
        types: &'b mut Types,
        build: &'b mut Build<'a>,
        names: &'b mut Interner,
        inputs: &'b CompileInputs,
        hosts: &'b mut HostRows,
        env: TyEnv,
        at: ModuleFileSpan,
        m: ModuleId,
    ) -> FnCompiler<'a, 'b> {
        FnCompiler {
            fn_scope: FnScope::new(),
            pkg_scope,
            types,
            build,
            names,
            inputs,
            hosts,
            env,
            flow: Flow::at(at, m),
            recorder: Recorder::new(),
        }
    }
}

/// The parent compiler's state saved across a nested body's typecheck.
pub(super) struct ChildSave {
    env: TyEnv,
    flow: Flow,
    recorder: Recorder,
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Push a child body frame over the parent's: fresh env, flow and
    /// recorder, plus a child `FnScope` frame linked to the parent.
    pub(super) fn enter_child(
        &mut self,
        env: TyEnv,
        at: ModuleFileSpan,
        module: ModuleId,
    ) -> ChildSave {
        let save = ChildSave {
            env: std::mem::replace(&mut self.env, env),
            flow: std::mem::replace(&mut self.flow, Flow::at(at, module)),
            recorder: std::mem::replace(&mut self.recorder, Recorder::new()),
        };
        self.fn_scope.push_child();
        save
    }

    /// Pop the child frame and restore the parent's env, flow and
    /// recorder; answers the child's finished recorder's state.
    pub(super) fn leave_child(&mut self, save: ChildSave) -> Recorder {
        self.fn_scope.pop_child();
        let child = std::mem::replace(&mut self.recorder, save.recorder);
        self.env = save.env;
        self.flow = save.flow;
        child
    }

    /// Turn a child recorder into a finished typed IR rooted at its last
    /// recorded node.
    pub(super) fn finish_child_ir(
        &self,
        recorder: Recorder,
        ret_ty: TypeId,
    ) -> Option<crate::typed::TypedIr> {
        let params = recorder.take_params_ref();
        let body = recorder.last_node()?;
        let ret_key = self.types.key_of(ret_ty);
        Some(recorder.finish(params, ret_key, body, self.pkg_scope))
    }

    /// Finish this compiler's recorder into a typed IR rooted at its last
    /// recorded node.
    pub(super) fn into_ir(self, ret_ty: TypeId) -> Option<crate::typed::TypedIr> {
        let ret_key = self.types.key_of(ret_ty);
        let params = self.recorder.take_params_ref();
        let body = self.recorder.last_node()?;
        Some(self.recorder.finish(params, ret_key, body, self.pkg_scope))
    }
}
