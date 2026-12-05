//! [`TyView`] — a type decl view (class/struct/interface/enum/
//! primitive/alias), plus the member-list bridges (`fields_of`/
//! `methods_of`) that fan its child lists into [`MemberView`] rows.

use rut_ast::{
    AliasNode, AnyHandle, Ast, ClassNode, EnumNode, FieldRef, InterfaceNode, Linkage, MemberRef,
    MethodRef, PrimitiveNode, StructNode, Vis,
};

use super::{decl_src, doc_lines, head_src, MemberView};
use crate::world::ty::TyForm;
use crate::world::File;

/// a type decl view — every fact derives from the node on read: the
/// head slice joins over the file's own text, the vis/ambient verdicts
/// ride the modifier chain, the members walk the node's child lists.
#[derive(Clone, Copy)]
pub(crate) struct TyView<'a> {
    pub(crate) file: &'a File,
    pub(crate) h: AnyHandle,
}

impl<'a> TyView<'a> {
    fn ast(&self) -> &'a Ast {
        self.file.doc.ast()
    }

    fn text(&self) -> &'a str {
        self.file.doc.src()
    }

    pub(crate) fn name(&self) -> &'a str {
        let ast = self.ast();
        macro_rules! nm {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return ast.name(d.get(ast).name.ident);
                }
            };
        }
        nm!(ClassNode);
        nm!(StructNode);
        nm!(InterfaceNode);
        nm!(EnumNode);
        nm!(PrimitiveNode);
        nm!(AliasNode);
        unreachable!("a type view addresses a type decl node")
    }

    pub(crate) fn form(&self) -> TyForm {
        macro_rules! f {
            ($t:ty, $v:expr) => {
                if self.h.is::<$t>() {
                    return $v;
                }
            };
        }
        f!(ClassNode, TyForm::Class);
        f!(StructNode, TyForm::Struct);
        f!(InterfaceNode, TyForm::Interface);
        f!(EnumNode, TyForm::Enum);
        f!(PrimitiveNode, TyForm::Primitive);
        f!(AliasNode, TyForm::Alias);
        unreachable!("a type view addresses a type decl node")
    }

    /// the spelled linkage — `Plain` / `Host` (`host struct`/`host
    /// class`); DERIVED from the modifier chain at read. The link-free
    /// kinds answer `Plain` (the grammar spells no linkage on them)
    pub(crate) fn linkage(&self) -> Linkage {
        let ast = self.ast();
        macro_rules! lk {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return d.get(ast).linkage();
                }
            };
        }
        lk!(ClassNode);
        lk!(StructNode);
        Linkage::Plain
    }

    /// the positional newtype spelling (`class Meters(f64);`) — the
    /// mint-line arm's gate: a newtype's only constructor is the
    /// compiler-provided mint, never a designated `[constructor]`
    /// member (the checker refuses one — its call surface already IS
    /// the construction)
    pub(crate) fn is_newtype(&self) -> bool {
        self.h
            .downcast::<ClassNode>()
            .is_some_and(|c| c.get(self.ast()).newtype)
    }

    /// the synthesized mint signature — `Meters(inner: f64) ->
    /// Meters`, `Box<T>(inner: T) -> Box<T>`: the positional newtype's
    /// compiler-provided constructor (`compile_newtype_ctor`: exactly
    /// one wrapped value, the wrapper back). The desugar names the
    /// field `inner` (the parser's synthesized shape — no source token
    /// spells it), the wrapped type joins over the OWNING document as
    /// written (a generic wrapper's binder spells the field `T`), and
    /// the class's own generics ride both sides. Source-less BY
    /// DESIGN: no ctor decl exists to slice (the LSP verbatim law
    /// renders inferred/semantic facts). `None` when the decl carries
    /// no field — a damaged shape mints no line, never a wrong one.
    pub(crate) fn mint_sig(&self) -> Option<String> {
        let f = self.fields().into_iter().next()?;
        let ast = self.ast();
        let generics: Vec<String> = self
            .h
            .downcast::<ClassNode>()
            .map(|c| {
                c.get(ast)
                    .generics
                    .iter()
                    .map(|&g| ast.name(g).to_string())
                    .collect()
            })
            .unwrap_or_default();
        let head = if generics.is_empty() {
            self.name().to_string()
        } else {
            format!("{}<{}>", self.name(), generics.join(", "))
        };
        Some(format!("{}({}: {}) -> {}", head, f.name(), f.ty()?, head))
    }

    /// the mint's parameter names — the desugared `inner` field (the
    /// sig-help pieces' alignment check rides it, one truth with
    /// [`TyView::mint_sig`])
    pub(crate) fn mint_params(&self) -> Vec<String> {
        self.fields()
            .into_iter()
            .next()
            .map(|f| vec![f.name().to_string()])
            .unwrap_or_default()
    }

    /// the decl head as WRITTEN — the verbatim `span × src` slice from
    /// the item's first token cut at the body's `{`; an alias slices
    /// through its own terminator
    pub(crate) fn head(&self) -> String {
        let ast = self.ast();
        let src = self.text();
        macro_rules! hs {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    let d = d.get(ast);
                    return head_src(src, d.span, d.body_span);
                }
            };
        }
        hs!(ClassNode);
        hs!(StructNode);
        hs!(InterfaceNode);
        hs!(EnumNode);
        hs!(PrimitiveNode);
        // `type X = A;` — the whole decl is the verbatim slice (target
        // as written, terminator trimmed); the head IS the decl text
        if let Some(d) = self.h.downcast::<AliasNode>() {
            return decl_src(src, d.get(ast).span);
        }
        unreachable!("a type view addresses a type decl node")
    }

    /// the declared visibility — the completion/hover tier gate reads
    /// it (`pub(pkg)`/`pub(super)` are not `pub`). A primitive is the
    /// ambient boot vocabulary and answers `Vis::Pub` by kind (it takes
    /// no visibility). THE VIS LAW, one accessor branch
    /// ([`Linkage::forces_pub`]): a crossing decl — `Host` linkage —
    /// answers `Vis::Pub` unless it spelled a narrower scope of its own;
    /// the embedder's own contract is public by construction.
    pub(crate) fn vis(&self) -> Vis {
        if self.h.is::<PrimitiveNode>() {
            return Vis::Pub;
        }
        let ast = self.ast();
        macro_rules! v {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    let d = d.get(ast);
                    return match d.vis() {
                        Vis::Self_ if d.linkage().forces_pub() => Vis::Pub,
                        v => v,
                    };
                }
            };
        }
        v!(ClassNode);
        v!(StructNode);
        macro_rules! pv {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return d.get(ast).vis();
                }
            };
        }
        pv!(InterfaceNode);
        pv!(EnumNode);
        pv!(AliasNode);
        unreachable!("a type view addresses a type decl node")
    }

    /// `pub` on the declaration — the completion tiers' names face
    /// offers pub rows only, while the INDEX itself stays unfiltered
    pub(crate) fn is_pub(&self) -> bool {
        self.vis() == Vis::Pub
    }

    /// the ambient verdict — a primitive binds in every compilation unit
    /// with no `use`, by KIND (the boot vocabulary). Every other type is
    /// import-gated surface.
    pub(crate) fn ambient(&self) -> bool {
        self.h.is::<PrimitiveNode>()
    }

    pub(crate) fn fields(&self) -> Vec<MemberView<'a>> {
        let ast = self.ast();
        let mut out = Vec::new();
        macro_rules! flds {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    out.extend(fields_of(self, &d.get(ast).fields));
                }
            };
        }
        flds!(ClassNode);
        flds!(StructNode);
        // an enum's members ride the fields list (the row-era shape:
        // `Color::Red` resolves through the member list)
        if let Some(d) = self.h.downcast::<EnumNode>() {
            for m in &d.get(ast).members {
                let MemberRef::Member(mh) = m else {
                    continue; // the recovery slot renders no row
                };
                out.push(MemberView {
                    file: self.file,
                    ty: *self,
                    h: mh.any(),
                });
            }
        }
        out
    }

    pub(crate) fn methods(&self) -> Vec<MemberView<'a>> {
        let ast = self.ast();
        let mut out = Vec::new();
        macro_rules! mths {
            ($t:ty, $list:ident) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    out.extend(methods_of(self, &d.get(ast).$list));
                }
            };
        }
        mths!(ClassNode, methods);
        mths!(StructNode, methods);
        mths!(InterfaceNode, methods);
        // the primitive's member contract rides its own list
        mths!(PrimitiveNode, members);
        out
    }

    pub(crate) fn doc_lines(&self) -> Vec<String> {
        let ast = self.ast();
        macro_rules! dd {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return doc_lines(self.text(), &d.get(ast).doc);
                }
            };
        }
        dd!(ClassNode);
        dd!(StructNode);
        dd!(InterfaceNode);
        dd!(EnumNode);
        dd!(PrimitiveNode);
        dd!(AliasNode);
        unreachable!("a type view addresses a type decl node")
    }

    /// the declared generic parameters in order (`K`, `V` for the
    /// `map` primitive, `T` for a generic class) — the receiver-side
    /// substitution env's variable list. A kind that declares none
    /// answers empty.
    pub(crate) fn generics(&self) -> Vec<String> {
        let ast = self.ast();
        macro_rules! gs {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return d
                        .get(ast)
                        .generics
                        .iter()
                        .map(|&g| ast.name(g).to_string())
                        .collect();
                }
            };
        }
        gs!(ClassNode);
        gs!(StructNode);
        gs!(InterfaceNode);
        gs!(PrimitiveNode);
        Vec::new()
    }

    pub(crate) fn span(&self) -> rut_lexer::span::Span {
        self.ast().span_of(self.h)
    }

    /// 1-based line of the declaration — the doc's own line geometry
    pub(crate) fn line(&self) -> u32 {
        1 + self.file.doc.line_of(self.span().lo)
    }
}

fn fields_of<'a>(ty: &TyView<'a>, fields: &[FieldRef]) -> Vec<MemberView<'a>> {
    fields
        .iter()
        .filter_map(|f| {
            let FieldRef::Field(h) = f else {
                return None; // the recovery slot renders no row
            };
            Some(MemberView {
                file: ty.file,
                ty: *ty,
                h: h.any(),
            })
        })
        .collect()
}

fn methods_of<'a>(ty: &TyView<'a>, methods: &[MethodRef]) -> Vec<MemberView<'a>> {
    methods
        .iter()
        .filter_map(|m| {
            let MethodRef::Method(h) = m else {
                return None; // the recovery slot renders no row
            };
            Some(MemberView {
                file: ty.file,
                ty: *ty,
                h: h.any(),
            })
        })
        .collect()
}
