//! The filed-node law's wrapper: whatever the compiler keeps past the
//! walk of one file rides [`InFile`] — the value UNDER its
//! [`ModuleId`]. A filed node is read through ITS module's tree
//! ([`InFile::get`]), never through an ambient current-file cursor; a
//! bare handle, span or name stays a local of the walk in progress and
//! is filed under its module (`InFile::new(m, ..)`; `PkgScope::at` /
//! `PkgScope::name_at`) at its mint.

use rut_ast::{ExprRef, Handle, ItemRef, NodeStore, TyRef};

use crate::identity::Spec;
use crate::module_tree::ModuleId;
use crate::session::files::{ModuleFileSpan, PkgFiles};

/// A value FILED under its module — the compiler's one wrapper.
/// Whatever outlives the walk of one file rides this; a filed node is
/// read through ITS module's tree, never through an ambient cursor. `FnKey`
/// and `SigKey` carry it so two files' equal arena indices stay two
/// keys.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct InFile<T> {
    /// the module the value was minted in — node `i` of the package's
    /// module tree, row `i` of its [`PkgFiles`] map
    pub(crate) file: ModuleId,
    /// the value itself (a node handle, a range, a row's payload)
    pub(crate) value: T,
}

impl<T> InFile<T> {
    /// file a value minted in `file` — the file taken from the walk:
    /// the per-file loop's variable, a filed parent's `.file`, or a
    /// saved outer file
    pub(crate) fn new(file: ModuleId, value: T) -> Self {
        InFile { file, value }
    }

    /// re-file the payload, keeping the file
    pub(crate) fn map<U>(self, f: impl FnOnce(T) -> U) -> InFile<U> {
        InFile {
            file: self.file,
            value: f(self.value),
        }
    }
}

/// A declaration: `(Spec, ModId, node)` — a value filed under its module
/// (`InFile`) and its package. Two packages' equal (module, index) pairs
/// stay two keys, as `InFile` keeps two files' equal indices two keys.
/// The key of every body, instantiation, signature and parameter row
/// (L7): a key names its declaration, never its spelling.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct InPkg<T> {
    /// the package the declaration belongs to — its own spec, taken
    /// from the scope in hand at the mint (`PkgScope::in_pkg`)
    pub(crate) pkg: Spec,
    /// the declaration, filed under its module
    pub(crate) at: InFile<T>,
}

impl<T> InPkg<T> {
    /// re-file the payload, keeping the package and the file
    pub(crate) fn map<U>(self, f: impl FnOnce(T) -> U) -> InPkg<U> {
        InPkg {
            pkg: self.pkg,
            at: self.at.map(f),
        }
    }
}

impl<T: NodeStore> InPkg<Handle<T>> {
    /// the node, read through its own module's tree
    pub(crate) fn get<'f>(&self, files: &'f PkgFiles) -> &'f T {
        self.at.get(files)
    }
}

impl<T: NodeStore> InFile<Handle<T>> {
    /// the node, read through its own module's tree
    pub(crate) fn get(self, files: &PkgFiles) -> &T {
        self.value.get(files.ast(self.file))
    }

    /// the node's own range, filed
    pub(crate) fn span(self, files: &PkgFiles) -> ModuleFileSpan {
        let sp = self.value.span(files.ast(self.file));
        InFile::new(self.file, sp)
    }
}

impl InFile<ItemRef> {
    /// the slot value's own range, filed
    pub(crate) fn span(self, files: &PkgFiles) -> ModuleFileSpan {
        let sp = self.value.span(files.ast(self.file));
        InFile::new(self.file, sp)
    }
}

impl InFile<TyRef> {
    /// the slot value's own range, filed
    pub(crate) fn span(self, files: &PkgFiles) -> ModuleFileSpan {
        let sp = self.value.span(files.ast(self.file));
        InFile::new(self.file, sp)
    }
}

impl InFile<ExprRef> {
    /// the slot value's own range, filed
    pub(crate) fn span(self, files: &PkgFiles) -> ModuleFileSpan {
        let sp = self.value.span(files.ast(self.file));
        InFile::new(self.file, sp)
    }
}
