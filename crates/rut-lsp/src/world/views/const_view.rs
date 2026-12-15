//! [`ConstView`] — a module-scope `const` view.

use rut_ast::{AnyHandle, Ast, ExprRef, ModuleConstNode, Vis};

use super::doc_lines;
use crate::world::ty::Ty;
use crate::world::File;

/// a module-scope `const` view
#[derive(Clone, Copy)]
pub(crate) struct ConstView<'a> {
    pub(crate) file: &'a File,
    pub(crate) h: AnyHandle,
}

impl<'a> ConstView<'a> {
    fn ast(&self) -> &'a Ast {
        self.file.doc.ast()
    }

    pub(crate) fn name(&self) -> &'a str {
        let n = &self
            .h
            .downcast::<ModuleConstNode>()
            .expect("a const view")
            .get(self.ast())
            .name;
        self.file.doc.text(n.span)
    }

    /// the name's interner id — the door the id compares ride (the
    /// one-way interner law: text is the span read above). The world's
    /// one table gives every file's spelling the same id, so this
    /// answers the cross-file compares.
    pub(crate) fn ident(&self) -> rut_ast::IdentId {
        self.h
            .downcast::<ModuleConstNode>()
            .expect("a const view")
            .get(self.ast())
            .name
            .ident
    }

    pub(crate) fn name_span(&self) -> Option<rut_ast::lexer::span::Span> {
        Some(
            self.h
                .downcast::<ModuleConstNode>()
                .expect("a const view")
                .get(self.ast())
                .name
                .span,
        )
    }

    /// the declared annotation, as written — the WRITTEN `ty` when the
    /// decl carries one. The inferred-initializer arm lives one layer
    /// down, in the resolver (`resolve::module_const_ty`) — the
    /// view names no layer above `world`.
    pub(crate) fn annotated(&self) -> Option<Ty> {
        let ast = self.ast();
        let d = self
            .h
            .downcast::<ModuleConstNode>()
            .expect("a const view")
            .get(ast);
        d.ty.map(|t| Ty::of(self.file, t))
    }

    /// the initializer expression, as written (the resolver prices the
    /// annotation-less arm against it)
    pub(crate) fn init(&self) -> ExprRef {
        self.h
            .downcast::<ModuleConstNode>()
            .expect("a const view")
            .get(self.ast())
            .init
    }

    /// verbatim decl slice, through the initializer (the decl's own
    /// `;` — the exact-span law), trimmed of trailing space only
    pub(crate) fn src(&self) -> String {
        let span = self.span();
        let src = self.file.doc.src();
        src[span.lo as usize..span.hi as usize]
            .trim_end()
            .to_string()
    }

    pub(crate) fn doc_lines(&self) -> Vec<String> {
        let d = self
            .h
            .downcast::<ModuleConstNode>()
            .expect("a const view")
            .get(self.ast());
        doc_lines(self.file.doc.src(), &d.doc)
    }

    /// the declared visibility — the position-path completion's tier
    /// gate reads it (`pub(pkg)`/`pub(super)` are not `pub`)
    pub(crate) fn vis(&self) -> Vis {
        self.h
            .downcast::<ModuleConstNode>()
            .expect("a const view")
            .get(self.ast())
            .vis()
    }

    pub(crate) fn span(&self) -> rut_ast::lexer::span::Span {
        self.ast().span_of(self.h)
    }

    pub(crate) fn line(&self) -> u32 {
        1 + self.file.doc.line_of(self.span().lo)
    }
}
