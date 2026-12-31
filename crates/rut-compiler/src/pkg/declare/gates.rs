//! The declaration stage's gates: `offer` crossings, the boundary
//! rule, and the module consts' load-time law.

use super::*;
use crate::module_tree::ModuleId;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::Types;
use crate::pkg::Compile;

impl PkgScope<'_> {
    /// The crossing rule: what an `offer function` signature may
    /// carry. Primitives, `string`, `boolean`, `nil`, `bytes` (the binary buffer),
    /// `?T` over crossable, anonymous tuples of crossable types — and
    /// `Opaque`, the host-held box: the ONE cell shape an embedder may
    /// keep and pass back. Every other cell (`TodoList`, `Vec<Todo>`,
    /// a trait object, `Vec<u8>` itself, …) stays inside the VM.
    pub(crate) fn crosses_boundary(&self, types: &Types, ty: TypeId) -> bool {
        types.table().crosses_boundary(ty)
    }
}

/// The type an unannotated module const's literal gives: suffix honored,
/// no suffix `int32` for integers and `float64` for floats.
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

/// One declaration's name list, collected before any diagnostic is
/// emitted (the AST borrow ends before the gate mutates `Build`).
struct DeclNames {
    m: ModuleId,
    kind: &'static str,
    owner: String,
    names: Vec<rut_ast::Name>,
}

fn param_names(ast: &rut_ast::Ast, params: &[ParamRef]) -> Vec<rut_ast::Name> {
    params
        .iter()
        .filter_map(|p| match *p {
            ParamRef::Param(ph) => Some(ph.get(ast).name),
            _ => None,
        })
        .collect()
}

fn push_method_groups(
    groups: &mut Vec<DeclNames>,
    scope: &PkgScope<'_>,
    m: ModuleId,
    ast: &rut_ast::Ast,
    owner: &str,
    methods: &[MethodRef],
) {
    let mut names = Vec::new();
    let mut decls: Vec<(String, Vec<rut_ast::Name>, Vec<rut_ast::Name>)> = Vec::new();
    for method in methods {
        let MethodRef::Method(mh) = *method else {
            continue;
        };
        let md = mh.get(ast);
        names.push(md.name);
        decls.push((
            format!("{owner}.{}", scope.spelling(m, md.name)),
            md.generics.clone(),
            param_names(ast, &md.params),
        ));
    }
    groups.push(DeclNames {
        m,
        kind: "method",
        owner: owner.to_string(),
        names,
    });
    for (method_owner, generics, params) in decls {
        groups.push(DeclNames {
            m,
            kind: "generic parameter",
            owner: method_owner.clone(),
            names: generics,
        });
        groups.push(DeclNames {
            m,
            kind: "parameter",
            owner: method_owner,
            names: params,
        });
    }
}

impl Compile<'_> {
    /// Claim one name in a declaration's own namespace: `true` = the
    /// name was already present and a duplicate diagnostic was emitted.
    pub(crate) fn check_unique_names(
        &mut self,
        m: ModuleId,
        kind: &str,
        owner: &str,
        seen: &mut Vec<rut_ast::IdentId>,
        name: rut_ast::Name,
        sp: crate::session::files::ModuleFileSpan,
    ) -> bool {
        if seen.contains(&name.ident) {
            let msg = format!(
                "duplicate {kind} `{}` on `{owner}`",
                self.scope.spelling(m, name)
            );
            self.build.err(sp, msg);
            return true;
        }
        seen.push(name.ident);
        false
    }

    /// The declaration-uniqueness gate: every declaration's own name
    /// list holds each identifier at most once. Runs before any
    /// declaration table is built; `true` = clean.
    pub(crate) fn check_declaration_uniqueness(&mut self) -> bool {
        let mut groups: Vec<DeclNames> = Vec::new();
        for m in self.scope.files().modules() {
            let ast = self.scope.ast(m);
            for &it in self.scope.files().items(m) {
                match it {
                    ItemRef::Fn(h) => {
                        let fd = h.get(ast);
                        let owner = self.scope.spelling(m, fd.name).to_string();
                        groups.push(DeclNames {
                            m,
                            kind: "generic parameter",
                            owner: owner.clone(),
                            names: fd.generics.clone(),
                        });
                        groups.push(DeclNames {
                            m,
                            kind: "parameter",
                            owner,
                            names: param_names(ast, &fd.params),
                        });
                    }
                    ItemRef::Struct(h) => {
                        let sd = h.get(ast);
                        let owner = self.scope.spelling(m, sd.name).to_string();
                        groups.push(DeclNames {
                            m,
                            kind: "generic parameter",
                            owner: owner.clone(),
                            names: sd.generics.clone(),
                        });
                        groups.push(DeclNames {
                            m,
                            kind: "field",
                            owner: owner.clone(),
                            names: sd
                                .fields
                                .iter()
                                .filter_map(|f| match *f {
                                    FieldRef::Field(fh) => Some(fh.get(ast).name),
                                    FieldRef::Error(_) => None,
                                })
                                .collect(),
                        });
                        push_method_groups(&mut groups, &self.scope, m, ast, &owner, &sd.methods);
                    }
                    ItemRef::Interface(h) => {
                        let id = h.get(ast);
                        let owner = self.scope.spelling(m, id.name).to_string();
                        groups.push(DeclNames {
                            m,
                            kind: "generic parameter",
                            owner: owner.clone(),
                            names: id.generics.clone(),
                        });
                        push_method_groups(&mut groups, &self.scope, m, ast, &owner, &id.methods);
                    }
                    ItemRef::Enum(h) => {
                        let ed = h.get(ast);
                        let owner = self.scope.spelling(m, ed.name).to_string();
                        groups.push(DeclNames {
                            m,
                            kind: "enum variant",
                            owner,
                            names: ed
                                .members
                                .iter()
                                .filter_map(|member| match *member {
                                    MemberRef::Member(mh) => Some(mh.get(ast).name),
                                    MemberRef::Error(_) => None,
                                })
                                .collect(),
                        });
                    }
                    ItemRef::Primitive(h) => {
                        let pd = h.get(ast);
                        let owner = self.scope.spelling(m, pd.name).to_string();
                        push_method_groups(&mut groups, &self.scope, m, ast, &owner, &pd.members);
                    }
                    _ => {}
                }
            }
        }
        let mut clean = true;
        for group in groups {
            let mut seen: Vec<rut_ast::IdentId> = Vec::new();
            for name in group.names {
                let sp = self.scope.name_at(group.m, name);
                if self.check_unique_names(group.m, group.kind, &group.owner, &mut seen, name, sp) {
                    clean = false;
                }
            }
        }
        clean
    }

    pub(crate) fn compile_module_consts(
        &mut self,
    ) -> Vec<(crate::keyed::NodeKey, TypeId, crate::keyed::ConstValue)> {
        let mut out = Vec::new();
        let mut entries: Vec<(ModuleId, IdentId, crate::keyed::NodeKey)> = Vec::new();
        for m in self.scope.files().modules() {
            for &it in self.scope.files().items(m) {
                if let ItemRef::ModuleConst(h) = it {
                    let d = h.get(self.scope.ast(m));
                    let key = self.scope.node_key(m, it.any());
                    entries.push((m, d.name.ident, key));
                }
            }
        }
        for (_m, name, key) in entries {
            let Some(item) = self.scope.const_item(&key) else {
                continue;
            };
            let d = item.get(self.scope.files()).clone();
            let sp = item.span(self.scope.files());
            let decl_ast = self.scope.files().ast(item.file);
            // the load-time law is the exports fold's (`const_lit_bits`):
            // a literal, or its exact bit-level negation (the sign flip
            // — `-inf` and `-0.0` included)
            let lit_is_load_time = match d.init {
                ExprRef::Lit(lh) => matches!(
                    lh.get(decl_ast).lit,
                    Lit::Int(..) | Lit::Float(..) | Lit::Str(_) | Lit::RawStr(_) | Lit::Bool(_)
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
                self.build.err(
                    sp,
                    "module `const` initializers must be load-time expressions — literals only in this build",
                );
                continue;
            }
            let ty_id = match d.ty {
                Some(t) => self.resolve_type(item.file, t, &[], None),
                None => const_lit_default_ty(decl_ast, d.init),
            };
            let value = match (const_lit_value(decl_ast, d.init), ty_id) {
                (crate::keyed::ConstValue::Float(bits), TY_F32) => {
                    crate::keyed::ConstValue::Float((f64::from_bits(bits) as f32).to_bits() as u64)
                }
                (crate::keyed::ConstValue::Float(bits), TY_F64) => {
                    crate::keyed::ConstValue::Float(bits)
                }
                (crate::keyed::ConstValue::Int(v), TY_F32) => {
                    crate::keyed::ConstValue::Float((v as f64 as f32).to_bits() as u64)
                }
                (crate::keyed::ConstValue::Int(v), TY_F64) => {
                    crate::keyed::ConstValue::Float((v as f64).to_bits())
                }
                (other, _) => other,
            };
            let _ = name;
            out.push((key, ty_id, value));
        }
        out
    }

    /// Compile-time enforcement of the crossing rule on every `offer function`
    ///: a bad surface is a source diagnostic with span and
    /// parameter name — never a runtime "cannot call" surprise.
    pub(crate) fn check_offers(&mut self) {
        // collect the current offer rows from Build in declaration order
        let offers: Vec<(
            crate::keyed::NodeKey,
            crate::vocab::Name,
            InFile<Handle<FnNode>>,
        )> = self
            .build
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
            let sp = node.span(self.scope.files());
            let home = self.scope.mod_of(sp);
            match seen.get(&name.id).cloned() {
                Some((first_mod, _)) => self.build.err(
                    sp,
                    format!(
                        "duplicate `offer function` `{}` — the offer function in module `{}` ({}) already spells it; the host calls offer functions by name",
                        name.text,
                        self.scope.modules().name(first_mod),
                        self.scope.modules().module_path(first_mod),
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
            let still_offer = self.build.decl(&key).is_some_and(|d| {
                matches!(d.kind, crate::keyed::DeclSpec::Function { offer: true, .. })
            });
            if !still_offer {
                continue;
            }
            let m = node.file;
            let fd = node.get(self.scope.files()).clone();
            let fname = name.text.to_string();
            if !fd.generics.is_empty() {
                self.build.err(
                    node.span(self.scope.files()),
                    format!(
                        "`offer function {fname}` cannot be generic — the offered signature is one concrete shape"
                    ),
                );
                if let Some(e) = self.build.decl_mut(&key) {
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
                let Some(t) = pd.get(self.scope.ast(m)).ty else {
                    continue;
                };
                let ty = self.resolve_type(m, t, &[], None);
                if self.types.is_err(ty) {
                    continue;
                }
                if !self.scope.crosses_boundary(&self.types, ty) {
                    self.build.err(
                        self.scope.at_any(m, p.any()),
                        format!(
                            "`offer function {fname}`: parameter `{}` is `{}` — only primitives, `string`, `boolean`, `nil`, `bytes`, `opaque`, `[T]`, `map<K, V>`, `?T` over those, and anonymous tuples of crossable types cross the host boundary",
                            self.scope.spelling(m, pd.get(self.scope.ast(m)).name),
                            self.ty_name(ty).text
                        ),
                    );
                }
            }
            if let Some(r) = fd.ret {
                let ty = self.resolve_type(m, r, &[], None);
                if self.types.is_err(ty) {
                    continue;
                }
                if !self.scope.crosses_boundary(&self.types, ty) {
                    self.build.err(
                        self.scope.at_any(m, r.any()),
                        format!(
                            "`offer function {fname}` returns `{}` — only primitives, `string`, `boolean`, `nil`, `bytes`, `opaque`, `[T]`, `map<K, V>`, `?T` over those, and anonymous tuples of crossable types cross the host boundary",
                            self.ty_name(ty).text
                        ),
                    );
                }
            }
        }
    }
}
