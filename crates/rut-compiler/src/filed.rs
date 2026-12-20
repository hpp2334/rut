//! The filed-node law's wrapper: whatever the compiler keeps past the
//! walk of one file rides [`InFile`] — the value UNDER its
//! [`ModuleFileId`]. A filed node is read through ITS file's tree
//! ([`InFile::get`]), never through the walk's `Ctx::ast()`; a bare
//! handle, span or name stays a local of the walk in progress and is
//! filed under the current file by `Ctx::at` / `Ctx::name_at` at its
//! mint.

use rut_ast::{ExprRef, Handle, ItemRef, NodeStore, TyRef};

use crate::session::files::{ModuleFileId, ModuleFileSpan, ModuleFiles};

/// A value FILED under its module file — the compiler's one wrapper.
/// Whatever outlives the walk of one file rides this; a filed node is
/// read through ITS file's tree, never through `Ctx::ast()`. `FnKey`
/// and `SigKey` carry it so two files' equal arena indices stay two
/// keys.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct InFile<T> {
    /// the module file the value was minted in — row `i` of the
    /// package's [`ModuleFiles`]
    pub(crate) file: ModuleFileId,
    /// the value itself (a node handle, a range, a row's payload)
    pub(crate) value: T,
}

impl<T> InFile<T> {
    /// file a value minted in `file` — the file taken from the walk:
    /// the per-file loop's variable, a filed parent's `.file`, or a
    /// saved outer file
    pub(crate) fn new(file: ModuleFileId, value: T) -> Self {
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

impl<T: NodeStore> InFile<Handle<T>> {
    /// the node, read through its own file's tree
    pub(crate) fn get(self, files: &ModuleFiles) -> &T {
        self.value.get(files.ast(self.file))
    }

    /// the node's own range, filed
    pub(crate) fn span(self, files: &ModuleFiles) -> ModuleFileSpan {
        let sp = self.value.span(files.ast(self.file));
        InFile::new(self.file, sp)
    }
}

impl InFile<ItemRef> {
    /// the slot value's own range, filed
    pub(crate) fn span(self, files: &ModuleFiles) -> ModuleFileSpan {
        let sp = self.value.span(files.ast(self.file));
        InFile::new(self.file, sp)
    }
}

impl InFile<TyRef> {
    /// the slot value's own range, filed
    pub(crate) fn span(self, files: &ModuleFiles) -> ModuleFileSpan {
        let sp = self.value.span(files.ast(self.file));
        InFile::new(self.file, sp)
    }
}

impl InFile<ExprRef> {
    /// the slot value's own range, filed
    pub(crate) fn span(self, files: &ModuleFiles) -> ModuleFileSpan {
        let sp = self.value.span(files.ast(self.file));
        InFile::new(self.file, sp)
    }
}
