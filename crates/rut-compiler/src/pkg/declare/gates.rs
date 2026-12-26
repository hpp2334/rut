//! The declaration stage's gates: `offer` crossings, the boundary
//! rule, and the module consts' load-time law.

use super::*;
use crate::graph::Emitter;
use crate::module_tree::ModuleId;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::Types;
use rut_ir::Interner;

impl PkgScope<'_> {
    /// The crossing rule: what an `offer function` signature may
    /// carry. Primitives, `str`, `nil`, `bytes` (the binary buffer),
    /// `?T` over crossable, anonymous tuples of crossable types — and
    /// `Opaque`, the host-held box: the ONE cell shape an embedder may
    /// keep and pass back. Every other cell (`TodoList`, `Vec<Todo>`,
    /// a trait object, `Vec<u8>` itself, …) stays inside the VM.
    pub(crate) fn crosses_boundary(&self, types: &Types, ty: TypeId) -> bool {
        types.table().crosses_boundary(ty)
    }

    /// Compile-time enforcement of the crossing rule on every `offer function`
    ///: a bad surface is a source diagnostic with span and
    /// parameter name — never a runtime "cannot call" surprise.
    pub(crate) fn check_offers(
        &mut self,
        names: &mut Interner,
        emit: &mut Emitter<'_>,
        types: &mut Types,
        build: &mut Build,
    ) {
        // THE OFFER GATE (conservative on NAME, not count): the host
        // calls offer functions BY NAME, so one program may spell many
        // differently-named offers (the digest examples' dispatcher
        // surface) — but a NAME spelled by two sibling files'
        // offers is ambiguous. Every second spelling of an offer
        // NAME errors at its own span, citing the first's file.
        // While the compile-key boundary holds, this gate is
        // REDUNDANT with the conservative cross-file function gate
        // (collect's pass-2 function arm): two sibling `offer
        // function main`s already produce that gate's "duplicate
        // function `main`" beside this one's "duplicate `offer
        // function` `main`". It becomes the sole refusal for the
        // shape exactly when that boundary opens (the function keys
        // carry their file).
        let mut seen: std::collections::HashMap<IdentId, (ModuleId, ModuleFileSpan)> =
            std::collections::HashMap::new();
        let offers: Vec<(rut_ir::Name, InFile<Handle<FnNode>>)> = self.offer_nodes_of().to_vec();
        for (name, node) in offers {
            let sp = node.span(self.files());
            let home = self.mod_of(sp);
            match seen.get(&name.id).cloned() {
                Some((first_mod, _)) => build.err(
                    sp,
                    format!(
                        "duplicate `offer function` `{}` — the offer function in module `{}` ({}) already spells it; the host calls offer functions by name",
                        name.text,
                        self.modules().key(first_mod),
                        self.modules().record(first_mod),
                    ),
                ),
                None => {
                    seen.insert(name.id, (home, sp));
                }
            }
        }
        let offers = self.offers().to_vec();
        for name in offers {
            let Some((_, node)) = self
                .offer_nodes_of()
                .iter()
                .find(|(n, _)| n.id == name.id)
                .map(|(_, node)| (name.clone(), *node))
            else {
                continue;
            };
            // the offer's signature resolves in its own module —
            // the filed decl's own file
            let m = node.file;
            let fd = node.get(self.files()).clone();
            let fname = name.text.to_string();
            if !fd.generics.is_empty() {
                build.err(
                    node.span(self.files()),
                    format!(
                        "`offer function {fname}` cannot be generic — the offered signature is one concrete shape"
                    ),
                );
                // the refusal poisons what it refuses: the body's
                // generics can never bind at root time (subst is empty),
                // so compiling it as a root is noise by construction —
                // the name leaves the offer list and rides nothing
                // downstream. The SIGNATURE refusals below do NOT
                // poison: a bad param/ret type leaves the body
                // compilable and its true diags landing (phase 3's law,
                // pinned in diag_once.rs).
                self.remove_offer(name.id);
                continue;
            }
            for p in &fd.params {
                let ParamRef::Param(pd) = *p else {
                    continue;
                };
                let Some(t) = pd.get(self.ast(m)).ty else {
                    continue;
                };
                let ty = types.resolve(build, self, names, emit, m, t, &[], None);
                // the quiet-audit law: a failing signature already
                // diagnosed at resolution — the crossing verdict on the
                // poison row would read as a false second error
                if types.is_err(ty) {
                    continue;
                }
                if !self.crosses_boundary(types, ty) {
                    build.err(
                        self.at_any(m, p.any()),
                        format!(
                            "`offer function {fname}`: parameter `{}` is `{}` — only primitives, `str`, `nil`, `bytes`, `?T` over those, anonymous tuples of crossable types, and `opaque` cross the host boundary",
                            self.spelling(m, pd.get(self.ast(m)).name),
                            types.name(ty)
                        ),
                    );
                }
            }
            if let Some(r) = fd.ret {
                let ty = types.resolve(build, self, names, emit, m, r, &[], None);
                // the quiet-audit law (see the param lane): the poison
                // signature skips the crossing verdict
                if types.is_err(ty) {
                    continue;
                }
                if !self.crosses_boundary(types, ty) {
                    build.err(
                        self.at_any(m, r.any()),
                        format!(
                            "`offer function {fname}` returns `{}` — only primitives, `str`, `nil`, `bytes`, `?T` over those, anonymous tuples of crossable types, and `opaque` cross the host boundary",
                            types.name(ty)
                        ),
                    );
                }
            }
        }
    }

    pub(crate) fn compile_module_consts(&mut self, build: &mut Build) {
        let entries: Vec<ModuleConstRow> = self.module_consts_of().to_vec();
        for (_, ty, init, _) in entries {
            let sp = init.span(self.files());
            // the initializer is the DECL's file's node — read through
            // its own file's tree, wherever this walk's scope points
            let decl_ast = self.files().ast(init.file);
            // the load-time law is the exports fold's (`const_lit_bits`):
            // a literal, or its exact bit-level negation (the sign flip
            // — `-inf` and `-0.0` included)
            let lit_is_load_time = match init.value {
                ExprRef::Lit(lh) => matches!(
                    lh.get(decl_ast).lit,
                    Lit::Int(..) | Lit::Float(..) | Lit::Str(_) | Lit::Bool(_)
                ),
                ExprRef::Unary(h) => {
                    let n = h.get(decl_ast);
                    n.op == UnOp::Neg
                        && matches!(
                            n.expr,
                            ExprRef::Lit(lh) if matches!(lh.get(decl_ast).lit, Lit::Float(..))
                        )
                }
                _ => false,
            };
            if !lit_is_load_time {
                build.err(
                    sp,
                    "module `const` initializers must be load-time expressions — literals only in this build",
                );
            }
            let _ = ty;
        }
    }
}
