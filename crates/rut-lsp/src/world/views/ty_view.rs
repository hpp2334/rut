//! [`TyView`] — a type decl view (struct/interface/enum/primitive/alias),
//! plus the member-list bridges (`fields_of`/
//! `methods_of`) that fan its child lists into [`MemberView`] rows.

use rut_ast::{
    AliasNode, AnyHandle, Ast, EnumNode, FieldRef, InterfaceNode, Linkage, MemberRef, MethodRef,
    PrimitiveNode, StructNode, Vis,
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
        let doc = &self.file.doc;
        let ast = doc.ast();
        macro_rules! nm {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return doc.text(d.get(ast).name.span);
                }
            };
        }
        nm!(StructNode);
        nm!(InterfaceNode);
        nm!(EnumNode);
        nm!(PrimitiveNode);
        nm!(AliasNode);
        unreachable!("a type view addresses a type decl node")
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
        id!(StructNode);
        id!(InterfaceNode);
        id!(EnumNode);
        id!(PrimitiveNode);
        id!(AliasNode);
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
        f!(StructNode, TyForm::Struct);
        f!(InterfaceNode, TyForm::Interface);
        f!(EnumNode, TyForm::Enum);
        f!(PrimitiveNode, TyForm::Primitive);
        f!(AliasNode, TyForm::Alias);
        unreachable!("a type view addresses a type decl node")
    }

    /// the spelled linkage — `Plain` / `Host` / `Intrinsic`
    /// (host rows are fns only; every boot primitive is intrinsic by
    /// law). DERIVED from the modifier chain at read; the link-free
    /// kinds answer `Plain` (the grammar spells no linkage on them)
    pub(crate) fn linkage(&self) -> Linkage {
        if self.h.is::<PrimitiveNode>() {
            return Linkage::Intrinsic;
        }
        let ast = self.ast();
        macro_rules! lk {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return d.get(ast).linkage();
                }
            };
        }
        lk!(StructNode);
        Linkage::Plain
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
    /// no visibility).
    pub(crate) fn vis(&self) -> Vis {
        if self.h.is::<PrimitiveNode>() {
            return Vis::Pub;
        }
        let ast = self.ast();
        macro_rules! v {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return d.get(ast).vis();
                }
            };
        }
        v!(StructNode);
        v!(InterfaceNode);
        v!(EnumNode);
        v!(AliasNode);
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
        dd!(StructNode);
        dd!(InterfaceNode);
        dd!(EnumNode);
        dd!(PrimitiveNode);
        dd!(AliasNode);
        unreachable!("a type view addresses a type decl node")
    }

    /// the declared generic parameters in order (`K`, `V` for the
    /// `map` primitive, `T` for a generic struct) — the receiver-side
    /// substitution env's variable list, as the tree's own ids (the
    /// ids compare; a parameter is spelled once per decl, and the
    /// world's one table makes its id global). A kind that declares
    /// none answers empty.
    pub(crate) fn generics(&self) -> Vec<rut_ast::IdentId> {
        let ast = self.ast();
        macro_rules! gs {
            ($t:ty) => {
                if let Some(d) = self.h.downcast::<$t>() {
                    return d.get(ast).generics.iter().map(|n| n.ident).collect();
                }
            };
        }
        gs!(StructNode);
        gs!(InterfaceNode);
        gs!(PrimitiveNode);
        Vec::new()
    }

    pub(crate) fn span(&self) -> rut_ast::lexer::span::Span {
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
