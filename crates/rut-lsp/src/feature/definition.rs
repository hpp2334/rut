//! Go-to-definition and go-to-type-definition — the feature doors
//! over the unified walk. One classification
//! ([`crate::resolve::cursor`]) and one walk
//! ([`crate::resolve::walk::resolve`]) answer what the caret names as
//! [`crate::resolve::Def`]s; this module locates them
//! ([`crate::resolve::Def::location`]) and carries the survey §3.3's
//! honesty rules:
//!
//! * a miss is an empty vector; multiple hits come back as multiple
//!   locations — the LSP-native candidate list (a peek), never a
//!   wrong silent jump;
//! * **the one-name silence**: a name the file binds twice by
//!   distinct bindings — a one-name violation the checker refuses —
//!   jumps NOWHERE at a use site and at every bare-name spelling the
//!   binding layer cannot resolve (never a pick between them; the
//!   hover lists the candidates). Decl sites answer before the gate —
//!   a file the law refuses still jumps the decl under the cursor to
//!   ITSELF;
//! * un-imported names answer NOTHING (the file-scope law —
//!   sibling modules may share a name, so a name the file neither
//!   declares nor imports is no jump, never a foreign decl);
//! * no visibility checking on the spelling lanes (the engine's
//!   `pub(super)`/`pub(pkg)` rules gate the use lanes inside the
//!   walk); generics resolve at the head.
//!
//! The silence gate ([`definition_silent`]) is the one law's
//! definition-side half — `references` rides it at the same cursor
//! kinds for its query AND every scanned site (a refused name counts
//! nothing, on either side of the query).

use crate::resolve::cursor::{Cursor, ImportAt};
use crate::resolve::ty_infer::QualHit;
use crate::resolve::{one_name_refused, MemberHit, MemberTarget};
use crate::world::{File, FileId, World};

use rut_ast::ImportNode;

use crate::resolve::DefLocation;

// ---- definition ----

/// `textDocument/definition` — the ident at `pos` to its declaration.
/// Empty when nothing resolves (keywords, unknown names, primitives
/// with no surface decl).
///
/// The resolver family's mounted-flavored door: the mounted-over-embed
/// preference is the pick policy INSIDE the walk (`prefer_mounted` —
/// a real store mount outranks the embedded prelude).
/// The plan's declaration flavor (`get_declaration`) is consciously
/// superseded — the wire this face serves spells no
/// `textDocument/declaration` request (the three-lane ABI is frozen),
/// so the door has no caller; the pick policy's single decision point
/// makes the inverted walk a local change when one arrives.
pub fn definition(w: &World, file: FileId, pos: u32) -> Vec<DefLocation> {
    let c = crate::resolve::cursor::cursor(w, file, pos);
    let defs = crate::resolve::walk::resolve(w, file, &c);
    // the one-name law's silence (see the module doc)
    if definition_silent(w, file, pos, &c) {
        return Vec::new();
    }
    defs.iter().map(|d| d.location(w)).collect()
}

/// the one-name law's silence for definition, at today's logical
/// points (by cursor kind): a use leaf the file binds twice, and a
/// bare name the binding layer cannot resolve beside a second
/// distinct binding. Decl sites answered before the gate (the walk's
/// `Decl` arm) — never silenced. `references` rides the same gate on
/// its query and on every scanned site.
pub(crate) fn definition_silent(w: &World, file: FileId, pos: u32, c: &Cursor) -> bool {
    let d = w.file(file);
    let ast = d.doc.ast();
    match c {
        Cursor::Import {
            node,
            at: ImportAt::Name(i),
        } => {
            let uh = node
                .downcast::<ImportNode>()
                .expect("an import cursor rides an import node");
            let ud = uh.get(ast);
            let rut_ast::ImportClause::Named(names) = &ud.clause else {
                return false;
            };
            let Some(row) = names.get(*i) else {
                return false;
            };
            let local = row.alias.unwrap_or(row.name);
            one_name_refused(w, file, local.ident)
        }
        // a record-literal label names a field, never a binding; the
        // one-name gate must not silence it
        Cursor::Name {
            field_of: Some(_), ..
        } => false,
        Cursor::Name { id, .. } => {
            rut_ast::resolve_binding(d.doc.bindings(), pos, *id).is_none()
                && one_name_refused(w, file, *id)
        }
        _ => false,
    }
}

/// `textDocument/typeDefinition` — the survey prices this cheap and it
/// is: resolve the expression's type head (the receiver rules — member
/// declared types, binding types, module consts), then jump to that
/// type's declaration. The same classification, one step further: a
/// member position resolves the member's declared type; every other
/// position keys the name lanes on the cursor's own recorded name and
/// locates the type head's targets
/// ([`crate::resolve::walk::type_targets`]).
pub fn get_type_definition(w: &World, file: FileId, pos: u32) -> Vec<DefLocation> {
    let doc = w.file(file);
    let c = crate::resolve::cursor::cursor(w, file, pos);
    // the fence residue and the Self spellings name no declaration
    if matches!(c, Cursor::Nothing | Cursor::Selfy { .. }) {
        return Vec::new();
    }
    // member position: the member's DECLARED type — `w.item` (a
    // `?Circle` field) jumps to the `Circle` decl; a resolved receiver
    // is final (the use-gate law)
    let member_node = match &c {
        Cursor::Member {
            node,
            name: Some(_),
            ..
        } => Some(*node),
        Cursor::Path {
            node,
            segs,
            at,
            is_ty: _,
        } if at + 1 == segs.len() => Some(*node),
        _ => None,
    };
    if let Some(h) = member_node {
        match crate::resolve::member(w, file, pos, h) {
            MemberHit::Found(target) => {
                let ty = match &target {
                    MemberTarget::StructMember(m)
                    | MemberTarget::PrimitiveMember(m)
                    | MemberTarget::EnumMember(m)
                    | MemberTarget::IfaceMember(m) => m.ty(),
                    MemberTarget::Method(f) => f.ret(),
                };
                return locate_ty_head(w, file, ty.and_then(|t| t.head_ident()));
            }
            MemberHit::None => return Vec::new(),
            MemberHit::UnknownReceiver => {} // fall through
        }
    }
    // the name lanes key on the cursor's own recorded name (a member
    // position names no bare name — the member token is not a
    // name-lane key)
    let Some(n) = cursor_name(w, file, &c) else {
        return Vec::new();
    };
    let name = doc.doc.text(n.span).to_string();
    // a type token: its own declaration (definition's answer). A type
    // the one-name law refuses — beside a same-named decl or leaf —
    // answers definition's way: its own decl site is ITSELF, every
    // other spelling of the name jumps nowhere (never a pick between
    // the bindings)
    if crate::doc::is_cap(&name) || crate::doc::is_primitive_ty(&name) {
        if one_name_refused(w, file, n.ident) {
            return match &c {
                // the decl under the cursor is itself (a name position
                // carries no decl site — an honest [])
                Cursor::Decl(d) => vec![d.location(w)],
                _ => Vec::new(),
            };
        }
        if let Some(defs) = crate::resolve::walk::type_targets(w, file, n.ident) {
            return defs.iter().map(|d| d.location(w)).collect();
        }
        if crate::doc::is_primitive_ty(&name) {
            return Vec::new();
        }
    }
    // locals / module consts — their type head's declaration
    if let Some(b) = rut_ast::resolve_binding(doc.doc.bindings(), pos, n.ident) {
        let files: Vec<&File> = w.chain(file).map(|id| w.file(id)).collect();
        let qual = |segs: &[rut_ast::IdentId], is_ty: bool| -> Option<QualHit> {
            let scope = crate::resolve::qualified_scope(w, file, segs, is_ty)?;
            let t = scope.types.first()?;
            Some(if is_ty {
                QualHit::Ty(crate::world::ty::Ty::named(t.ident(), t.name().to_string()))
            } else {
                QualHit::Fn(scope.fns.into_iter().next()?)
            })
        };
        return locate_ty_head(
            w,
            file,
            crate::resolve::ty_infer::binding_ty(doc, &files, b, &qual)
                .and_then(|t| t.head_ident()),
        );
    }
    locate_ty_head(
        w,
        file,
        crate::resolve::ty_infer::module_const_ty(files_of(w, file), n.ident)
            .and_then(|t| t.head_ident()),
    )
}

/// the computed head's locations — `type_targets`' defs located (an
/// absent head is an empty answer, never a wrong jump)
fn locate_ty_head(w: &World, file: FileId, head: Option<rut_ast::IdentId>) -> Vec<DefLocation> {
    head.and_then(|h| crate::resolve::walk::type_targets(w, file, h))
        .map(|defs| defs.iter().map(|d| d.location(w)).collect())
        .unwrap_or_default()
}

/// the name the cursor's classification rode — the name lanes' key
/// for typeDefinition, as the tree's own `Name` (the id keys the
/// binding resolve, the span renders the text). A member position
/// names no bare name (the member token is not a name-lane key); a
/// use edge neither. Every arm's data comes from the cursor's own
/// file (the classification derives it there — the Binding row's
/// decl ident is the row's own document's span, the queried file in
/// every reachable cursor), so the caller reads the span on the
/// queried file's document — never an id through a foreign interner.
fn cursor_name(w: &World, file: FileId, c: &Cursor) -> Option<rut_ast::Name> {
    let ast = w.file(file).doc.ast();
    match c {
        Cursor::Decl(d) => match d {
            crate::resolve::Def::Node { node, .. } => crate::resolve::def::decl_ident(ast, *node)
                .map(|(id, sp)| rut_ast::Name {
                    ident: id,
                    span: sp,
                }),
            crate::resolve::Def::Binding { file: bf, row } => {
                let b = &w.file(*bf).doc.bindings()[*row];
                Some(b.name)
            }
            crate::resolve::Def::Module { .. } => None,
        },
        Cursor::Name { id, span, .. } => Some(rut_ast::Name {
            ident: *id,
            span: *span,
        }),
        Cursor::Path { node, at, .. } => Some(crate::resolve::cursor::path_seg(ast, *node, *at)),
        Cursor::Member { .. } | Cursor::Import { .. } | Cursor::Selfy { .. } | Cursor::Nothing => {
            None
        }
    }
}

/// the query chain as a plain file window — the inference pass's
/// shape (the queried file first, the world after)
fn files_of(w: &World, file: FileId) -> Vec<&File> {
    w.chain(file).map(|id| w.file(id)).collect()
}
