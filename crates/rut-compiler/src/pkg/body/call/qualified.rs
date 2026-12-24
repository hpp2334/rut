//! The qualified call: a mod-walk head (`layout::mk(..)`, `pkg::a::Type::member(..)`) and the dep-module lane.

use crate::pkg::body::*;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::TcResult;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    /// The unified qualified CALL (`layout::mk(3)`, `pkg::a::five()`,
    /// `a::c::Circle::area(..)`): `segs` is the receiver path, `name` the
    /// trailing member. The head names a child `mod` of the current
    /// module or of an ancestor (nearest scope wins; the unit's own
    /// pkg name names the root); each further segment walks child mods
    /// until one names a TYPE of the walked module — the static form
    /// (`Type::member(..)`) — or the walk exhausts and `name` is the
    /// leaf (a fn, or the module's type-call). Every crossing runs the
    /// visibility predicate. `None` = the head is not a module — the
    /// caller's ordinary arms carry on. `member_span` is the trailing
    /// member's name span (the static form's member-stage miss sits
    /// there).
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
            return None; // generics on a non-module segment: not a mod path
        }
        let from = self.module();
        let Some(mut m) = self.pkg_scope.resolve_mod_head(from, segs[0].name) else {
            // the dep-module lane: a module a `use` bound (`use
            // calc::{ math }`) or a declared dep's pkg-name root —
            // `math::sqrt(x)` / `calc::math::sqrt(x)`
            return self.compile_dep_mod_call(segs, name, generics, args, expected, sp);
        };
        for (i, seg) in segs.iter().enumerate().skip(1) {
            // a child mod extends the walk
            if let Some((child, _)) = self.pkg_scope.modules().child(m, self.spelling(seg.name)) {
                m = child;
                continue;
            }
            // a non-mod segment ends the chain — only as the LAST
            // receiver segment, the walked module's static form
            // (`Type::member(..)`)
            if i != segs.len() - 1 {
                self.build.err(
                    sp,
                    format!(
                        "`{}` is not a module under `{}` — only `mod` children extend a qualified path",
                        self.spelling(seg.name),
                        self.pkg_scope.modules().key(m)
                    ),
                );
                return Some(Err(()));
            }
            let vis = if let Some(d) = self.pkg_scope.data_in(m, seg.name.ident) {
                d.vis
            } else if let Some(e) = self.pkg_scope.enum_in(m, seg.name.ident) {
                e.vis
            } else {
                self.build.err(
                    sp,
                    format!(
                        "`{}` is not declared in module `{}` ({})",
                        self.spelling(seg.name),
                        self.pkg_scope.modules().key(m),
                        self.pkg_scope.modules().display(m),
                    ),
                );
                return Some(Err(()));
            };
            if !self.pkg_scope.vis_crosses(from, m, vis) {
                self.build.err(
                    sp,
                    format!(
                        "`{}.{}(..)` — {}",
                        self.pkg_scope.modules().key(m),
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
        // the whole receiver walked as mods: `name` is the leaf
        let m_key = self.pkg_scope.modules().key(m);
        let found = self.pkg_scope.fn_in(m, name).is_some()
            || self.pkg_scope.data_in(m, name).is_some()
            || self.pkg_scope.enum_in(m, name).is_some()
            || self.pkg_scope.const_in(m, name).is_some();
        if !found {
            let msg = match self.pkg_scope.decl_home(name) {
                Some(home) => format!(
                    "`{}` is not declared in module `{m_key}` ({}) — it lives in module `{}`",
                    self.spelling(member_name),
                    self.pkg_scope.modules().display(m),
                    self.pkg_scope.modules().key(home),
                ),
                None => format!(
                    "`{}` is not declared in module `{m_key}` ({})",
                    self.spelling(member_name),
                    self.pkg_scope.modules().display(m),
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
        if let Some(fnode) = self.pkg_scope.fn_in(m, name) {
            if let Some(msg) = vis_gate(
                self.pkg_scope,
                &mtext,
                fnode.get(self.pkg_scope.files()).vis(),
            ) {
                self.build.err(sp, msg);
                return Some(Err(()));
            }
            // names are package-unique: the ordinary free-fn call
            let g = generics.to_vec();
            return Some(self.compile_free_fn_call(member_name, g, args.to_vec(), expected, sp));
        }
        if let Some(d) = self.pkg_scope.data_in(m, name) {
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
        if let Some(e) = self.pkg_scope.enum_in(m, name) {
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
        if self.pkg_scope.const_in(m, name).is_some() {
            if let Some((_, _, _, lvis)) = self.pkg_scope.const_in(m, name) {
                if let Some(msg) = vis_gate(self.pkg_scope, &mtext, lvis) {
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

    /// The dep-module call lane (`math::sqrt(x)`, `calc::math::sqrt(x)`):
    /// the head names a module of a dep — either a module THIS file's
    /// `use` bound (`use calc::{ math }`) or the pkg-name root of a
    /// declared tree-carrying dep (ambient). Interior segments walk
    /// `pub mod` children; the leaf compiles as the module's exported
    /// fn (a concrete row, or a generic row's mirror instantiation).
    /// `None` = the head names no dep module (the caller's ladder
    /// carries on — the used-pkg refusal stays that ladder's own).
    fn compile_dep_mod_call(
        &mut self,
        segs: &[PathSeg],
        name: IdentId,
        generics: &[TyRef],
        args: &[ExprRef],
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        let mut m = self
            .pkg_scope
            .find_foreign_mod(self.module(), segs[0].name.ident)?;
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
            match m.children.get(&seg.name.ident).cloned() {
                Some(child) => {
                    // the gated tombstone: the child is a capability
                    // surface this unit never declared — the row names
                    // its key here, and the gate message renders from it
                    if let Some(key) = child.gated {
                        self.build.err(sp, crate::pkg::scope::gate_msg(key));
                        return Some(Err(()));
                    }
                    m = child;
                }
                None => {
                    self.build.err(
                        sp,
                        format!(
                            "`{}` is not a module of `{}` — only `pub mod` children extend a dep module path",
                            self.spelling(seg.name),
                            walked(i)
                        ),
                    );
                    return Some(Err(()));
                }
            }
        }
        let path = walked(segs.len());
        if let Some(ef) = m.fns.get(&name).cloned() {
            // the async rows ride the same weaves the free-call lane
            // runs (a host future, or a crossed woven export)
            if ef.is_async {
                if ef.host.is_some() {
                    return Some(crate::pkg::body::asyncfn::host::compile_host_async_call(
                        self, name, &ef, args, expected, sp,
                    ));
                }
                return Some(
                    crate::pkg::body::asyncfn::start::compile_crossed_async_call(
                        self, name, &ef, args, expected, sp,
                    ),
                );
            }
            if !generics.is_empty() {
                self.build.err(
                    sp,
                    format!(
                        "`{path}::{}` takes no type arguments",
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
            let mut aregs = Vec::new();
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
                            self.types.name(t),
                            self.types.name(ef.params[i])
                        ),
                    );
                }
                aregs.push(self.code.last_reg());
            }
            let dst = if ef.ret == TY_NIL {
                None
            } else {
                Some(self.new_reg(ef.ret))
            };
            {
                let (argv_off, argc) = self.pool_args(&aregs);
                self.emit(
                    Op::Call {
                        func: ef.func,
                        argv_off,
                        argc,
                        dst: opt_reg(dst),
                    },
                    sp,
                );
            }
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
        if m.consts.contains_key(&name) {
            self.build.err(
                sp,
                format!(
                    "`{path}::{}` is a constant — it takes no arguments",
                    self.spelling(segs[segs.len() - 1].name)
                ),
            );
            return Some(Err(()));
        }
        self.build.err(
            sp,
            format!(
                "`{}` is not exported by the dep module `{path}` — a module's exports are its `pub` names only",
                self.spelling(segs[segs.len() - 1].name)
            ),
        );
        Some(Err(()))
    }
}
