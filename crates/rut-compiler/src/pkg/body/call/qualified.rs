//! The qualified call: a namespace-walk head (`layout::mk(..)`) and the dep-namespace lane.

use crate::pkg::body::*;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::TcResult;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// The unified qualified CALL (`layout::mk(..)`, `a::c::Type::member(..)`):
    /// `segs` is the receiver path, `name` the trailing member. The head
    /// names a namespace this file imported; each further segment walks
    /// namespace re-export children until one names a TYPE of the walked
    /// module — the static form (`Type::member(..)`) — or the walk
    /// exhausts and `name` is the leaf (a function, or the namespace's
    /// type-call). Every crossing runs the visibility predicate.
    /// `None` = the head is not a namespace — the caller's ordinary arms
    /// carry on. `member_span` is the trailing member's name span (the
    /// static form's member-stage miss sits there).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    pub(crate) fn compile_qualified_call(
        &mut self,
        segs: &[PathSeg],
        name: IdentId,
        member_name: rut_ast::Name,
        generics: &[TyRef],
        args: &[ExprRef],
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
        member_span: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        if segs.is_empty() || !segs[0].generics.is_empty() {
            return None; // generics on a non-namespace segment: not a namespace path
        }
        let from = self.module();
        let Some(mut m) = self.pkg_scope.resolve_ns_head(from, segs[0].name) else {
            // the dep-namespace lane: a namespace a dep `import` bound
            // (`import * as math from "calc"`) — `math::sqrt(x)`
            return self.compile_dep_mod_call(
                segs,
                name,
                member_name,
                generics,
                args,
                expected,
                sp,
                member_span,
            );
        };
        for (i, seg) in segs.iter().enumerate().skip(1) {
            // a namespace child extends the walk — the crossing predicate
            // gates each step (the re-export edge's own tier)
            if let Some((child, vis)) = self
                .pkg_scope
                .modules()
                .namespace_child(m, self.spelling(seg.name))
            {
                if !self.pkg_scope.vis_crosses(from, m, vis) {
                    self.build.err(
                        sp,
                        format!(
                            "`{}::{}(..)` — {}",
                            self.pkg_scope.modules().name(m),
                            self.spelling(seg.name),
                            self.pkg_scope
                                .vis_hint(self.spelling(seg.name), from, m, vis)
                        ),
                    );
                    return Some(Err(()));
                }
                m = child;
                continue;
            }
            // a non-namespace segment ends the chain — only as the LAST
            // receiver segment, the walked module's static form
            // (`Type::member(..)`)
            if i != segs.len() - 1 {
                self.build.err(
                    sp,
                    format!(
                        "`{}` is not a namespace under `{}` — only namespace re-exports extend a qualified path",
                        self.spelling(seg.name),
                        self.pkg_scope.modules().name(m)
                    ),
                );
                return Some(Err(()));
            }
            let vis = if let Some(d) = self.build.data_in(self.pkg_scope, m, seg.name.ident) {
                d.vis
            } else if let Some(e) = self.build.enum_in(self.pkg_scope, m, seg.name.ident) {
                e.vis
            } else {
                self.build.err(
                    sp,
                    format!(
                        "`{}` is not declared in `{}` ({})",
                        self.spelling(seg.name),
                        self.pkg_scope.modules().name(m),
                        self.pkg_scope.modules().module_path(m),
                    ),
                );
                return Some(Err(()));
            };
            if !self.pkg_scope.vis_crosses(from, m, vis) {
                self.build.err(
                    sp,
                    format!(
                        "`{}.{}(..)` — {}",
                        self.pkg_scope.modules().name(m),
                        self.spelling(seg.name),
                        self.pkg_scope
                            .vis_hint(self.spelling(seg.name), from, m, vis)
                    ),
                );
                return Some(Err(()));
            }
            return Some(self.compile_static_call(
                seg.name.ident,
                seg.name,
                seg.generics.clone(),
                name,
                member_name,
                generics.to_vec(),
                args.to_vec(),
                expected,
                sp,
                // the walked type's segment, and the trailing member's
                self.name_at(seg.name),
                member_span,
            ));
        }
        // the whole receiver walked as namespaces: `name` is the leaf
        let m_key = self.pkg_scope.modules().name(m);
        let found = self.build.fn_in(self.pkg_scope, m, name).is_some()
            || self.build.data_in(self.pkg_scope, m, name).is_some()
            || self.build.enum_in(self.pkg_scope, m, name).is_some()
            || self.build.const_key_in(self.pkg_scope, m, name).is_some();
        if !found {
            // S8 — the leaf-miss names where the name lives and the
            // import that binds it
            let msg = match self.pkg_scope.decl_home(name) {
                Some(home) => {
                    let home_key = self.pkg_scope.modules().name(home);
                    let spec = if home_key.is_empty() {
                        "@".to_string()
                    } else {
                        format!("@/{home_key}")
                    };
                    format!(
                        "`{}` is not declared in `{m_key}` — it lives in `{}` — import it: `import {{ {} }} from \"{spec}\"`",
                        self.spelling(member_name),
                        self.pkg_scope.modules().module_path(home),
                        self.spelling(member_name),
                    )
                }
                None => format!(
                    "`{}` is not declared in `{m_key}`",
                    self.spelling(member_name),
                ),
            };
            self.build.err(sp, msg);
            return Some(Err(()));
        }
        let mtext = self.spelling(member_name).to_string();
        let vis_gate = |scope: &PkgScope, label: &str, vis: Vis| -> Option<String> {
            if scope.vis_crosses(from, m, vis) {
                None
            } else {
                Some(format!(
                    "`{m_key}::{label}` — {}",
                    scope.vis_hint(label, from, m, vis)
                ))
            }
        };
        if let Some(fnode) = self.build.fn_in(self.pkg_scope, m, name) {
            if let Some(msg) = vis_gate(
                self.pkg_scope,
                &mtext,
                fnode.get(self.pkg_scope.files()).vis(),
            ) {
                self.build.err(sp, msg);
                return Some(Err(()));
            }
            // the walked namespace's own module resolves the free-function call
            let g = generics.to_vec();
            return Some(self.compile_free_fn_call(m, member_name, g, args.to_vec(), expected, sp));
        }
        if let Some(d) = self.build.data_in(self.pkg_scope, m, name) {
            if let Some(msg) = vis_gate(self.pkg_scope, &mtext, d.vis) {
                self.build.err(sp, msg);
                return Some(Err(()));
            }
            // the type-call miss — a struct has no call form
            self.build.err(sp, format!(
                "`{0}` is not callable — construct through a struct method (`{0}::new(..)`) or a record literal (`{0} {{ .. }}`) where every field is visible",
                self.spelling(member_name)
            ));
            return Some(Err(()));
        }
        if let Some(e) = self.build.enum_in(self.pkg_scope, m, name) {
            if let Some(msg) = vis_gate(self.pkg_scope, &mtext, e.vis) {
                self.build.err(sp, msg);
                return Some(Err(()));
            }
            self.build.err(
                sp,
                format!(
                    "`{}` is an enum — construct a member: `{}.Member`",
                    self.spelling(member_name),
                    self.spelling(member_name)
                ),
            );
            return Some(Err(()));
        }
        // a module const is a constant, not a callable
        if let Some(key) = self.build.const_key_in(self.pkg_scope, m, name) {
            if let Some(entry) = self.build.decl(&key).cloned() {
                if let Some(msg) = vis_gate(self.pkg_scope, &mtext, entry.vis) {
                    self.build.err(sp, msg);
                    return Some(Err(()));
                }
            }
            self.build.err(
                sp,
                format!(
                    "`{}` is a constant — it takes no arguments",
                    self.spelling(member_name)
                ),
            );
            return Some(Err(()));
        }
        None
    }

    /// The dep-namespace call lane (`math::sqrt(x)`): the head names a
    /// namespace of a dep — a namespace this file's `import` bound.
    /// Interior segments walk the namespace rows' children; the leaf
    /// compiles as the namespace's exported function (a concrete row,
    /// or a generic row's mirror instantiation). `None` = the head
    /// names no dep namespace (the caller's ladder carries on — the
    /// S7 refusal stays that ladder's own).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    fn compile_dep_mod_call(
        &mut self,
        segs: &[PathSeg],
        name: IdentId,
        member_name: rut_ast::Name,
        generics: &[TyRef],
        args: &[ExprRef],
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
        member_span: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        let mut m = self
            .pkg_scope
            .find_foreign_mod(self.module(), segs[0].name.ident)?;
        // the gated tombstone on the head surface itself (the namespace
        // is a capability this unit never declared)
        if let Some(key) = m.gated {
            self.build.err(sp, crate::pkg::scope::gate_msg(key));
            return Some(Err(()));
        }
        // the qualified spelling folds exactly like the bare one
        // (`builtin::ty::is_same_type<T, U>(..)`)
        if let Some(r) = self.fold_is_same_type(name, generics, sp) {
            return Some(r);
        }
        let walked = |up_to: usize| -> String {
            segs[..up_to]
                .iter()
                .map(|s| self.spelling(s.name).to_string())
                .collect::<Vec<_>>()
                .join("::")
        };
        for (i, seg) in segs.iter().enumerate().skip(1) {
            if let Some(child) = m.children.get(&seg.name.ident).cloned() {
                // the gated tombstone: the child is a capability
                // surface this unit never declared — the row names
                // its key here, and the gate message renders from it
                if let Some(key) = child.gated {
                    self.build.err(sp, crate::pkg::scope::gate_msg(key));
                    return Some(Err(()));
                }
                m = child;
                continue;
            }
            // a non-namespace segment ends the chain — only as the LAST
            // receiver segment, the walked namespace's static type form
            // (`reflect::Value::of(..)`)
            if i != segs.len() - 1 {
                self.build.err(
                    sp,
                    format!(
                        "`{}` is not a namespace of `{}` — only namespace re-exports extend a namespace path",
                        self.spelling(seg.name),
                        walked(i)
                    ),
                );
                return Some(Err(()));
            }
            let btext = self.spelling(seg.name).to_string();
            let mtext = self.spelling(member_name).to_string();
            if let Some(g) = m.generic_types.get(&seg.name.ident).cloned() {
                return Some(self.static_foreign_generic_member(
                    g,
                    seg.name.ident,
                    &seg.generics,
                    name,
                    generics,
                    args.to_vec(),
                    expected,
                    sp,
                    member_span,
                    &btext,
                    &mtext,
                ));
            }
            if let Some(&t) = m.types.get(&seg.name.ident) {
                return Some(self.static_foreign_data_member(
                    t,
                    seg.name.ident,
                    name,
                    generics,
                    args.to_vec(),
                    sp,
                    member_span,
                    &btext,
                    &mtext,
                ));
            }
            self.build.err(
                sp,
                format!(
                    "`{}` is not a namespace of `{}` — only namespace re-exports extend a namespace path",
                    self.spelling(seg.name),
                    walked(i)
                ),
            );
            return Some(Err(()));
        }
        let path = walked(segs.len());
        // the generic-intrinsic intercept rides FIRST (the launcher's
        // `completer` is generic): the row lowers from the compiler's
        // table, never a Call at its bodyless stub
        if let Some(gf) = m.generic_fns.get(&name).cloned() {
            if gf.is_intrinsic {
                return Some(self.compile_foreign_generic_fn_call(
                    name,
                    &gf,
                    generics.to_vec(),
                    args.to_vec(),
                    expected,
                    sp,
                ));
            }
        }
        if let Some(ef) = m.fns.get(&name).cloned() {
            // the v36 intrinsic gate: a used intrinsic free function
            // lowers from the compiler's one-home table
            if ef.is_intrinsic {
                if let Some(r) = self.lower_intrinsic_free(name, generics, args, sp) {
                    return Some(r);
                }
                self.build
                    .err(sp, format!("`{}` has no intrinsic lowering", ef.name.text));
                return Some(Err(()));
            }
            // the async splits (the free-call lane's): a host future's
            // mint over the `__start` cell; a crossed rut-owned export
            // is an ordinary `make_future` over the linked body
            if ef.is_async {
                if ef.host.is_some() {
                    return Some(crate::pkg::body::asyncfn::host::compile_host_async_call(
                        self, name, &ef, args, expected, sp,
                    ));
                }
                if args.len() != ef.params.len() {
                    self.build.err(
                        sp,
                        format!(
                            "call arity: {} args for {} params",
                            args.len(),
                            ef.params.len()
                        ),
                    );
                    return Some(Err(()));
                }
                for (i, a) in args.iter().enumerate() {
                    let t = match self.compile_expr(*a, Some(ef.params[i])) {
                        Ok(t) => t,
                        Err(()) => return Some(Err(())),
                    };
                    if !self.widens(t, ef.params[i]) {
                        self.build.err(
                            self.at_any(a.any()),
                            format!(
                                "argument {} is `{}`, `{}` expected",
                                i + 1,
                                self.ty_name(t),
                                self.ty_name(ef.params[i])
                            ),
                        );
                    }
                }
                let decl = match self.foreign_decl(ef.decl.clone(), &ef.name.text, sp) {
                    Ok(d) => d,
                    Err(()) => return Some(Err(())),
                };
                self.recorder.note_target(crate::keyed::CallTarget::Free {
                    decl,
                    type_args: Vec::new(),
                });
                self.recorder.note_async(true);
                return Some(Ok(crate::pkg::body::asyncfn::call::make_future(
                    self, ef.ret,
                )));
            }
            if !generics.is_empty() {
                self.build.err(
                    sp,
                    format!(
                        "`{path}::{}` is an imported function and takes no type arguments",
                        self.spelling(segs[segs.len() - 1].name)
                    ),
                );
                return Some(Err(()));
            }
            if args.len() != ef.params.len() {
                self.build.err(
                    sp,
                    format!(
                        "call arity: {} args for {} params",
                        args.len(),
                        ef.params.len()
                    ),
                );
                return Some(Err(()));
            }
            for (i, a) in args.iter().enumerate() {
                let t = match self.compile_expr(*a, Some(ef.params[i])) {
                    Ok(t) => t,
                    Err(()) => return Some(Err(())),
                };
                if !self.widens(t, ef.params[i]) {
                    self.build.err(
                        self.at_any(a.any()),
                        format!(
                            "argument {} is `{}`, `{}` expected",
                            i + 1,
                            self.ty_name(t),
                            self.ty_name(ef.params[i])
                        ),
                    );
                }
            }
            let decl = match self.foreign_decl(ef.decl.clone(), &ef.name.text, sp) {
                Ok(d) => d,
                Err(()) => return Some(Err(())),
            };
            if ef.host.is_some() {
                self.recorder.note_target(crate::keyed::CallTarget::Host {
                    decl,
                    type_args: Vec::new(),
                    is_async: false,
                });
            } else {
                self.recorder.note_target(crate::keyed::CallTarget::Free {
                    decl,
                    type_args: Vec::new(),
                });
            }
            self.recorder.note_async(false);
            return Some(Ok(ef.ret));
        }
        if let Some(gf) = m.generic_fns.get(&name).cloned() {
            // the row was laid eagerly at bind (`lay_tree_generic_fns`
            // under this file's site) — a body never binds; the owner-
            // side lookup reads the per-file table
            return Some(self.compile_foreign_generic_fn_call(
                name,
                &gf,
                generics.to_vec(),
                args.to_vec(),
                expected,
                sp,
            ));
        }
        let crossable_const = m
            .decls
            .get(&name)
            .and_then(|key| {
                if key.pkg == *self.pkg_scope.own_spec() {
                    self.build.decl(key)
                } else {
                    self.inputs.data(&key.pkg).and_then(|d| d.decl(key))
                }
            })
            .is_some_and(|entry| match &entry.kind {
                crate::keyed::DeclSpec::Const { ty, value } => {
                    crate::keyed::const_crossable(ty, value)
                }
                _ => false,
            });
        if crossable_const {
            self.build.err(
                sp,
                format!(
                    "`{path}::{}` is a constant — it takes no arguments",
                    self.spelling(segs[segs.len() - 1].name)
                ),
            );
            return Some(Err(()));
        }
        // S9: the leaf is not exported by the walked namespace's file
        let ns = path.replace("::", ".");
        let leaf = self.spelling(member_name);
        let file = m
            .module_path
            .clone()
            .map(|f| f.to_string())
            .unwrap_or_else(|| ns.clone());
        self.build.err(
            sp,
            format!("`{ns}.{leaf}` — `{leaf}` is not exported by `{file}`"),
        );
        Some(Err(()))
    }
}
