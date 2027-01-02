//! [`FnView`] — a fn view: a free fn (a crossing `host function` row
/// included — one node per kind, the linkage rides the modifier
/// chain), or a type-body method (the owner derives from the parent
/// struct decl).
use rut_ast::{AnyHandle, Ast, FnNode, Linkage, MethodDeclNode, ParamRef, StructNode, Vis};

use super::{doc_lines, param_names, sig_src};
use crate::world::ty::Ty;
use crate::world::File;

/// a fn view — a free fn (a crossing `host function` row included) or a
/// body method (the owner derives from the parent type decl)
#[derive(Clone, Copy)]
pub(crate) struct FnView<'a> {
    pub(crate) file: &'a File,
    pub(crate) h: AnyHandle,
}

impl<'a> FnView<'a> {
    fn ast(&self) -> &'a Ast {
        self.file.doc.ast()
    }

    fn text(&self) -> &'a str {
        self.file.doc.src()
    }

    pub(crate) fn name(&self) -> &'a str {
        let doc = &self.file.doc;
        let ast = doc.ast();
        macro_rules! nm {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return doc.text(d.get(ast).name.span);
                }
            };
        }
        nm!(FnNode);
        nm!(MethodDeclNode);
        unreachable!("a fn view addresses a fn node")
    }

    /// the name's interner id — the door the id compares ride (the
    /// one-way interner law: text is the span read above). The world's
    /// one table gives every file's spelling the same id, so this
    /// answers the cross-file compares.
    pub(crate) fn ident(&self) -> rut_ast::IdentId {
        let ast = self.ast();
        macro_rules! id {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return d.get(ast).name.ident;
                }
            };
        }
        id!(FnNode);
        id!(MethodDeclNode);
        unreachable!("a fn view addresses a fn node")
    }

    /// verbatim signature source
    pub(crate) fn src(&self) -> String {
        let ast = self.ast();
        let src = self.text();
        if let Some(d) = self.h.downcast::<FnNode>() {
            let d = d.get(ast);
            return sig_src(src, ast, d.span, d.body);
        }
        if let Some(d) = self.h.downcast::<MethodDeclNode>() {
            let d = d.get(ast);
            return sig_src(src, ast, d.span, d.body);
        }
        unreachable!("a fn view addresses a fn node")
    }

    /// the declared return as written, `Self` resolved to the owning
    /// impl's target (`None` = unwritten); inferred-type hovers read
    /// it for call initializers. A body method's `-> Self` answers
    /// `owner()` — the receiver's own type, the builder-chain law
    /// (every std builder rung is `-> Self` style); a free fn's `Self`
    /// names nothing (owner is `None`) and renders the written word.
    /// Surface rows answer like every other decl — the v1 "inference
    /// does not ride the host boundary" ruling is REVERSED (the
    /// written ret is the crossing's contract; `src()` already
    /// rendered it verbatim in hovers, and the Future family types
    /// through it).
    pub(crate) fn ret(&self) -> Option<Ty> {
        let doc = &self.file.doc;
        let ast = doc.ast();
        if let Some(d) = self.h.downcast::<MethodDeclNode>() {
            let d = d.get(ast);
            if matches!(&d.ret, Some(r) if r.is_self()) {
                let o = self.owner_ident()?;
                return Some(Ty::named(o, self.owner()?));
            }
            return d.ret.map(|r| Ty::of(self.file, r));
        }
        macro_rules! wr {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return d.get(ast).ret.map(|r| Ty::of(self.file, r));
                }
            };
        }
        wr!(FnNode);
        unreachable!("a fn view addresses a fn node")
    }

    /// spelled `async`? — the call lanes' Future-wrap rule keys on it
    /// (the engine's sugar law: a call to an `async` fn answers
    /// `Future<R>`, an `async { }` block mints `Future<T>`)
    pub(crate) fn is_async(&self) -> bool {
        let ast = self.ast();
        macro_rules! ay {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return d.get(ast).is_async();
                }
            };
        }
        ay!(FnNode);
        ay!(MethodDeclNode);
        unreachable!("a fn view addresses a fn node")
    }

    /// the spelled linkage — `Plain` / `Host` / `Intrinsic`; a body
    /// method answers `Plain` (the grammar spells no linkage on members)
    pub(crate) fn linkage(&self) -> Linkage {
        let ast = self.ast();
        if let Some(d) = self.h.downcast::<FnNode>() {
            return d.get(ast).linkage();
        }
        Linkage::Plain
    }

    /// the declared generic parameters, in order (`T`, `U` in
    /// `fn f<T, U>(..)`) — the call-site substitution's variable list,
    /// as the tree's own ids (the ids compare; the world's one table
    /// makes a parameter's id global, so a written `T` at a call site
    /// binds the declared one).
    pub(crate) fn generics(&self) -> Vec<rut_ast::IdentId> {
        let ast = self.ast();
        macro_rules! gs {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return d.get(ast).generics.iter().map(|n| n.ident).collect();
                }
            };
        }
        gs!(FnNode);
        gs!(MethodDeclNode);
        unreachable!("a fn view addresses a fn node")
    }

    /// does the callee take a `self` receiver? Its `param_tys` slot is
    /// the leading `None` a call site's zip rides out (the args never
    /// include the receiver)
    pub(crate) fn takes_self(&self) -> bool {
        let ast = self.ast();
        macro_rules! sf {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return matches!(d.get(ast).params.first(), Some(ParamRef::SelfParam(_)));
                }
            };
        }
        sf!(FnNode);
        sf!(MethodDeclNode);
        unreachable!("a fn view addresses a fn node")
    }

    /// the declared parameter types, positional (`self` renders `None`
    /// — it types as the receiver, never a substitutable text; an
    /// undeclared param renders `None` too). The call-site lanes zip
    /// these against the args' inferred texts
    pub(crate) fn param_tys(&self) -> Vec<Option<Ty>> {
        let ast = self.ast();
        macro_rules! pt {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return d
                        .get(ast)
                        .params
                        .iter()
                        .map(|p| match p {
                            ParamRef::Param(ph) => ph.get(ast).ty.map(|t| Ty::of(self.file, t)),
                            _ => None, // `self` / `mut self` / a damaged slot
                        })
                        .collect();
                }
            };
        }
        pt!(FnNode);
        pt!(MethodDeclNode);
        unreachable!("a fn view addresses a fn node")
    }

    /// declared parameter names in order, `self` excluded
    pub(crate) fn params(&self) -> Vec<String> {
        let doc = &self.file.doc;
        let ast = doc.ast();
        macro_rules! ps {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return param_names(doc, &d.get(ast).params);
                }
            };
        }
        ps!(FnNode);
        ps!(MethodDeclNode);
        unreachable!("a fn view addresses a fn node")
    }

    /// the declared parameter names with the receiver in place — the
    /// unbound member call (`T::m(recv, ..)`) prices its arguments
    /// positionally, so `self` is argument 1
    pub(crate) fn params_unbound(&self) -> Vec<String> {
        let doc = &self.file.doc;
        let ast = doc.ast();
        macro_rules! pu {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return d
                        .get(ast)
                        .params
                        .iter()
                        .map(|p| match p {
                            ParamRef::Param(ph) => doc.text(ph.get(ast).name.span).to_string(),
                            ParamRef::SelfParam(_) => "self".to_string(),
                            ParamRef::Error(_) => String::new(),
                        })
                        .collect();
                }
            };
        }
        pu!(FnNode);
        pu!(MethodDeclNode);
        unreachable!("a fn view addresses a fn node")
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
        dd!(FnNode);
        dd!(MethodDeclNode);
        unreachable!("a fn view addresses a fn node")
    }

    /// the declared visibility — the member-vis gate reads it (impl
    /// methods carry their member vis, module-private when unannotated
    /// — the compiler's member default)
    pub(crate) fn vis(&self) -> Vis {
        let ast = self.ast();
        if let Some(d) = self.h.downcast::<FnNode>() {
            return d.get(ast).vis();
        }
        if let Some(d) = self.h.downcast::<MethodDeclNode>() {
            return d.get(ast).vis().unwrap_or(Vis::Self_);
        }
        unreachable!("a fn view addresses a fn node")
    }

    /// the owning type decl's name (`Circle` — a body method renders
    /// like the type's own surface), `None` for a free fn. DERIVED
    /// from the tree: the parent of a body method IS its type decl.
    pub(crate) fn owner(&self) -> Option<String> {
        let doc = &self.file.doc;
        let ast = doc.ast();
        self.h.downcast::<MethodDeclNode>()?;
        let parent = self.file.index.parent(self.h)?;
        if let Some(d) = parent.downcast::<StructNode>() {
            return Some(doc.text(d.get(ast).name.span).to_string());
        }
        None
    }

    /// the owner's interner id — the id compare rides this (the
    /// owner-matched method sweep keys the owner against the type's
    /// own name across files). `None` for a free fn, like
    /// [`FnView::owner`].
    pub(crate) fn owner_ident(&self) -> Option<rut_ast::IdentId> {
        let ast = self.ast();
        self.h.downcast::<MethodDeclNode>()?;
        let parent = self.file.index.parent(self.h)?;
        let d = parent.downcast::<StructNode>()?;
        Some(d.get(ast).name.ident)
    }

    pub(crate) fn span(&self) -> rut_ast::lexer::span::Span {
        self.ast().span_of(self.h)
    }

    pub(crate) fn line(&self) -> u32 {
        1 + self.file.doc.line_of(self.span().lo)
    }
}
