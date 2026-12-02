//! [`MemberView`] — a field, a method, or an enum member of a
//! [`TyView`]'s body.

use rut_ast::{AnyHandle, Ast, EnumMemberNode, FieldDeclNode, MethodDeclNode, ParamRef, Vis};

use super::{decl_src, doc_lines, sig_src, TyView};
use crate::world::ty::Ty;
use crate::world::File;

/// a member view — a field, a method, or an enum member of
/// [`TyView`]'s body
#[derive(Clone, Copy)]
pub(crate) struct MemberView<'a> {
    pub(crate) file: &'a File,
    /// the owning type decl
    pub(crate) ty: TyView<'a>,
    pub(crate) h: AnyHandle,
}

impl<'a> MemberView<'a> {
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
        nm!(FieldDeclNode);
        nm!(MethodDeclNode);
        nm!(EnumMemberNode);
        unreachable!("a member view addresses a member node")
    }

    /// verbatim source of the declaration (signature for methods) —
    /// modifiers included: the decl span starts at the member's first
    /// token
    pub(crate) fn src(&self) -> String {
        let ast = self.ast();
        let src = self.text();
        if let Some(d) = self.h.downcast::<FieldDeclNode>() {
            let d = d.get(ast);
            return decl_src(src, d.span);
        }
        if let Some(d) = self.h.downcast::<MethodDeclNode>() {
            let d = d.get(ast);
            return sig_src(src, ast, d.span, d.body);
        }
        if let Some(d) = self.h.downcast::<EnumMemberNode>() {
            let d = d.get(ast);
            return d.span.text(src).to_string();
        }
        unreachable!("a member view addresses a member node")
    }

    /// the declared type as written, `Self` resolved to the owning
    /// type's name — fields: the type; methods: the return (`None` =
    /// unwritten, i.e. `nil`-returning); enum members carry none. A
    /// `-> Self` method or a `Self`-typed field answers the declaring
    /// type (the view owns it) — receiver inference steps through the
    /// builder-chain rungs.
    pub(crate) fn ty(&self) -> Option<Ty> {
        let ast = self.ast();
        if let Some(d) = self.h.downcast::<FieldDeclNode>() {
            let d = d.get(ast);
            if d.ty.is_self() {
                return Some(Ty::named(self.ty.name()));
            }
            return Some(Ty::of(ast, d.ty));
        }
        if let Some(d) = self.h.downcast::<MethodDeclNode>() {
            let d = d.get(ast);
            if matches!(&d.ret, Some(r) if r.is_self()) {
                return Some(Ty::named(self.ty.name()));
            }
            return d.ret.map(|r| Ty::of(ast, r));
        }
        None
    }

    /// the declared visibility — the member-vis gate's dial (the
    /// member tier and the hover/definition door read it). Fields and
    /// methods read their modifier chain; enum members carry none.
    /// Unannotated → `Vis::Self_` — the compiler's module-private
    /// member default — EXCEPT on a crossing decl: the vis law
    /// ([`rut_ast::Linkage::forces_pub`]) states that a
    /// `Builtin`/`Host`-linked type's members are the engine's or
    /// embedder's own contract, public by construction, so the owning
    /// type's linkage answers for them (the healing law: a prelude
    /// `builtin class` member answers `Vis::Pub` at this door).
    pub(crate) fn vis(&self) -> Vis {
        let ast = self.ast();
        let spelled = |mods: &[rut_ast::ModifierNode]| -> Option<Vis> {
            mods.iter().find_map(rut_ast::ModifierNode::vis)
        };
        if let Some(d) = self.h.downcast::<FieldDeclNode>() {
            let d = d.get(ast);
            return spelled(&d.modifiers)
                .or_else(|| self.ty.linkage().forces_pub().then_some(Vis::Pub))
                .unwrap_or(Vis::Self_);
        }
        if let Some(d) = self.h.downcast::<MethodDeclNode>() {
            let d = d.get(ast);
            return spelled(&d.modifiers)
                .or_else(|| self.ty.linkage().forces_pub().then_some(Vis::Pub))
                .unwrap_or(Vis::Self_);
        }
        Vis::Self_
    }

    /// the `static` verdict, derived from the field's modifier nodes —
    /// the `::` completion tier's gate (methods are never static)
    pub(crate) fn is_static(&self) -> bool {
        let ast = self.ast();
        if let Some(d) = self.h.downcast::<FieldDeclNode>() {
            return d.get(ast).is_static();
        }
        false
    }

    /// does the member take a `self` receiver? The `::` versus `.`
    /// split: a method without `self` IS a type-method (`str::join`),
    /// offered under `T::` and never on a receiver.
    pub(crate) fn takes_self(&self) -> bool {
        let ast = self.ast();
        if let Some(d) = self.h.downcast::<MethodDeclNode>() {
            return matches!(d.get(ast).params.first(), Some(ParamRef::SelfParam(_)));
        }
        false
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
        dd!(FieldDeclNode);
        dd!(MethodDeclNode);
        dd!(EnumMemberNode);
        unreachable!("a member view addresses a member node")
    }

    pub(crate) fn span(&self) -> rut_lexer::span::Span {
        self.ast().span_of(self.h)
    }

    pub(crate) fn line(&self) -> u32 {
        1 + self.file.doc.line_of(self.span().lo)
    }
}
