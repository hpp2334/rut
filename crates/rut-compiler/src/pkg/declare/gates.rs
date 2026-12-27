//! The declaration stage's gates: `offer` crossings, the boundary
//! rule, and the module consts' load-time law.

use super::*;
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
        emit: &mut dyn TypeAsker,
        types: &mut Types,
        build: &mut Build,
    ) {
        // collect the current offer rows from Build in declaration order
        let offers: Vec<(crate::keyed::NodeKey, rut_ir::Name, InFile<Handle<FnNode>>)> = build
            .decls()
            .iter()
            .filter_map(|d| match &d.kind {
                crate::keyed::DeclSpec::Function { offer: true, .. } => {
                    let any = rut_ast::AnyHandle {
                        kind: d.key.node.kind,
                        idx: d.key.node.idx,
                    };
                    let h = any.downcast::<rut_ast::FnNode>()?;
                    Some((d.key.clone(), d.name.clone(), InFile::new(d.key.module, h)))
                }
                _ => None,
            })
            .collect();
        let mut seen: std::collections::HashMap<IdentId, (ModuleId, ModuleFileSpan)> =
            std::collections::HashMap::new();
        for (_, name, node) in &offers {
            let sp = node.span(self.files());
            let home = self.mod_of(sp);
            match seen.get(&name.id).cloned() {
                Some((first_mod, _)) => build.err(
                    sp,
                    format!(
                        "duplicate `offer function` `{}` — the offer function in module `{}` ({}) already spells it; the host calls offer functions by name",
                        name.text,
                        self.modules().name(first_mod),
                        self.modules().module_path(first_mod),
                    ),
                ),
                None => {
                    seen.insert(name.id, (home, sp));
                }
            }
        }
        for (key, name, node) in offers {
            // the offer still exists only if it has not been poisoned by
            // an earlier generic refusal
            let still_offer = build.decl(&key).is_some_and(|d| {
                matches!(d.kind, crate::keyed::DeclSpec::Function { offer: true, .. })
            });
            if !still_offer {
                continue;
            }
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
                if let Some(e) = build.decl_mut(&key) {
                    if let crate::keyed::DeclSpec::Function { offer, .. } = &mut e.kind {
                        *offer = false;
                    }
                }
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
                if types.is_err(ty) {
                    continue;
                }
                if !self.crosses_boundary(types, ty) {
                    build.err(
                        self.at_any(m, p.any()),
                        format!(
                            "`offer function {fname}`: parameter `{}` is `{}` — only primitives, `str`, `nil`, `bytes`, `?T` over those, anonymous tuples of crossable types, and `opaque` cross the host boundary",
                            self.spelling(m, pd.get(self.ast(m)).name),
                            emit.ty_label(self, types, ty)
                        ),
                    );
                }
            }
            if let Some(r) = fd.ret {
                let ty = types.resolve(build, self, names, emit, m, r, &[], None);
                if types.is_err(ty) {
                    continue;
                }
                if !self.crosses_boundary(types, ty) {
                    build.err(
                        self.at_any(m, r.any()),
                        format!(
                            "`offer function {fname}` returns `{}` — only primitives, `str`, `nil`, `bytes`, `?T` over those, anonymous tuples of crossable types, and `opaque` cross the host boundary",
                            emit.ty_label(self, types, ty)
                        ),
                    );
                }
            }
        }
    }

    pub(crate) fn compile_module_consts(
        &mut self,
        names: &mut Interner,
        emit: &mut dyn TypeAsker,
        types: &mut Types,
        build: &mut Build,
    ) -> Vec<(crate::keyed::NodeKey, TypeId, crate::keyed::ConstValue)> {
        let mut out = Vec::new();
        let mut entries: Vec<(ModuleId, IdentId, crate::keyed::NodeKey)> = Vec::new();
        for m in self.files().modules() {
            for &it in self.files().items(m) {
                if let ItemRef::ModuleConst(h) = it {
                    let d = h.get(self.ast(m));
                    let key = self.node_key(m, it.any());
                    entries.push((m, d.name.ident, key));
                }
            }
        }
        for (_m, name, key) in entries {
            let Some(item) = self.const_item(&key) else {
                continue;
            };
            let d = item.get(self.files()).clone();
            let sp = item.span(self.files());
            let decl_ast = self.files().ast(item.file);
            // the load-time law is the exports fold's (`const_lit_bits`):
            // a literal, or its exact bit-level negation (the sign flip
            // — `-inf` and `-0.0` included)
            let lit_is_load_time = match d.init {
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
                continue;
            }
            let ty_id = match d.ty {
                Some(t) => types.resolve(build, self, names, emit, item.file, t, &[], None),
                None => const_lit_default_ty(decl_ast, d.init),
            };
            let mut value = const_lit_value(decl_ast, d.init);
            if ty_id == TY_F32 {
                if let crate::keyed::ConstValue::Float(bits) = value {
                    value = crate::keyed::ConstValue::Float(
                        (f64::from_bits(bits) as f32 as f64).to_bits(),
                    );
                }
            }
            let _ = name;
            out.push((key, ty_id, value));
        }
        out
    }
}

/// The type an unannotated module const's literal gives: suffix honored,
/// no suffix `i32` for integers and `f64` for floats.
fn const_lit_default_ty(ast: &rut_ast::Ast, e: ExprRef) -> TypeId {
    match e {
        ExprRef::Lit(h) => match &h.get(ast).lit {
            Lit::Int(_, sfx) => sfx.map(int_suffix_ty).unwrap_or(TY_I32),
            Lit::Float(_, sfx) => sfx.map(float_suffix_ty).unwrap_or(TY_F64),
            Lit::Str(_) | Lit::RawStr(_) => TY_STR,
            Lit::Bool(_) => TY_BOOL,
            Lit::Nil => TY_NIL,
        },
        ExprRef::Unary(h) => {
            let n = h.get(ast);
            if n.op == UnOp::Neg {
                const_lit_default_ty(ast, n.expr)
            } else {
                TY_ERR
            }
        }
        _ => TY_ERR,
    }
}

/// The literal's value as the const row stores it; a negation flips a
/// float's sign bit (exact at the bit level, `-inf`/`-0.0` included).
fn const_lit_value(ast: &rut_ast::Ast, e: ExprRef) -> crate::keyed::ConstValue {
    use crate::keyed::ConstValue;
    match e {
        ExprRef::Lit(h) => match &h.get(ast).lit {
            Lit::Int(v, _) => ConstValue::Int(*v as i64),
            Lit::Float(bits, _) => ConstValue::Float(*bits),
            Lit::Str(s) | Lit::RawStr(s) => ConstValue::Str(s.clone().into()),
            Lit::Bool(b) => ConstValue::Bool(*b),
            Lit::Nil => ConstValue::Int(0),
        },
        ExprRef::Unary(h) => {
            let n = h.get(ast);
            match (n.op, const_lit_value(ast, n.expr)) {
                (UnOp::Neg, ConstValue::Float(bits)) => {
                    ConstValue::Float((-f64::from_bits(bits)).to_bits())
                }
                (_, v) => v,
            }
        }
        _ => ConstValue::Int(0),
    }
}
