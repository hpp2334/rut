//! One path segment — the record expr paths, type paths, and pattern
//! paths share. Dotted access is a `FieldNode`, never a path segment.

use crate::ast::ty::TyRef;
use crate::Name;

/// one `::`-separated path segment, generic args included — shared by
/// expr paths, type paths, and pattern paths. Dotted access is a
/// `FieldNode`, never a path segment.
#[derive(Clone, Debug)]
pub struct PathSeg {
    /// the segment ident and its own token span (recorded at the match
    /// site — the classifier's position recovery used to token-walk
    /// for it)
    pub name: Name,
    /// generic arguments — type slots (interpolation references carry
    /// empty generics)
    pub generics: Vec<TyRef>,
}
