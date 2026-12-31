//! The walk's flow capsule: the module the walk reads (the one
//! current file, and it never outlives the walk), the span the walk
//! arms its diagnostics with, and the nesting depth
//! (`descend`/`ascend`) — one sealed file (BC2).

use super::*;
use rut_ast::lexer::span::MAX_DEPTH;

/// The walk's flow state: `module` is the module the walk's bare
/// handles, names and positions file under (the body's one current
/// file — the scope's doors take it as an argument), `span` the
/// current statement/expression's position (each dispatch arm sets it
/// before typechecking), and `depth` the AST nesting
/// (`descend`/`ascend`).
pub(crate) struct Flow {
    module: ModuleId,
    span: ModuleFileSpan,
    depth: u32,
}

impl Flow {
    /// The flow, born in the module its body's decl was declared in
    /// (the walk's first current file), armed with `at`.
    pub(crate) fn at(at: ModuleFileSpan, module: ModuleId) -> Flow {
        Flow {
            module,
            span: at,
            depth: 0,
        }
    }

    /// the module the walk's bare handles and names file under —
    /// the argument to every scope read door
    pub(crate) fn module(&self) -> ModuleId {
        self.module
    }

    pub(crate) fn span(&self) -> ModuleFileSpan {
        self.span
    }

    pub(crate) fn set_span(&mut self, sp: ModuleFileSpan) {
        self.span = sp;
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// The nesting depth's gate: `descend` before each nested
    /// statement/expression/block compile, `ascend` after — past the
    /// shared `MAX_DEPTH` the walk diagnoses (`nesting too deep`,
    /// once per package compile) and refuses.
    pub(crate) fn descend(&mut self) -> bool {
        self.flow.depth += 1;
        if self.flow.depth > MAX_DEPTH {
            let at = self
                .flow
                .span
                .range(self.flow.span.value.lo, self.flow.span.value.lo + 1);
            self.compile.report_nesting_too_deep(at);
            return false;
        }
        true
    }
    pub(crate) fn ascend(&mut self) {
        self.flow.depth -= 1;
    }

    /// Run `f` with the walk reading module `m`: a callee's window (an
    /// inlined body, a signature read in its decl's file) — the walk's
    /// one way to change module. The saved module never leaks: the
    /// restore is this door's own tail, on either path out (the leak
    /// the scope's cursor carried dies here — nothing holds this state
    /// but the walk in progress, and the caller names the module per
    /// question everywhere else).
    pub(crate) fn in_module<T>(&mut self, m: ModuleId, f: impl FnOnce(&mut Self) -> T) -> T {
        let saved = std::mem::replace(&mut self.flow.module, m);
        let out = f(self);
        self.flow.module = saved;
        out
    }

    // ---- the walk's own file: the arguments the scope's doors take ----

    /// the module the walk is in — its bare handles, names and
    /// positions file under it (Flow's own state; the scope keeps no
    /// cursor)
    pub(crate) fn module(&self) -> ModuleId {
        self.flow.module()
    }

    /// the tree of the module the walk is in — THE read door for a
    /// bare handle
    pub(crate) fn ast(&self) -> &'a Ast {
        self.compile.scope.ast(self.flow.module())
    }

    /// a typed handle's own range, filed under the walk's module
    pub(crate) fn at<T: NodeStore>(&self, h: Handle<T>) -> ModuleFileSpan {
        self.compile.scope.at(self.flow.module(), h)
    }

    /// a slot-enum value's own range, filed under the walk's module
    pub(crate) fn at_any(&self, h: AnyHandle) -> ModuleFileSpan {
        self.compile.scope.at_any(self.flow.module(), h)
    }

    /// a tree name's own range, filed under the walk's module
    pub(crate) fn name_at(&self, n: rut_ast::Name) -> ModuleFileSpan {
        self.compile.scope.name_at(self.flow.module(), n)
    }

    /// a source name's spelling, sliced from the walk's file — a
    /// name of ANOTHER file's tree goes through
    /// [`PkgScope::spelling`](crate::pkg::scope::PkgScope::spelling)
    /// with that file
    pub(crate) fn spelling(&self, n: rut_ast::Name) -> &str {
        self.compile.scope.spelling(self.flow.module(), n)
    }

    /// a source name paired with its spelling as an IR row label
    pub(crate) fn ir_name(&self, n: rut_ast::Name) -> crate::vocab::Name {
        self.compile.scope.ir_name(self.flow.module(), n)
    }

    /// a param slot's annotation, read through the walk's tree — a
    /// callee's param goes through [`FnCompiler::param_ty_in`]
    pub(crate) fn param_ty(&self, p: ParamRef) -> Option<TyRef> {
        self.compile.scope.param_ty(self.flow.module(), p)
    }
}
