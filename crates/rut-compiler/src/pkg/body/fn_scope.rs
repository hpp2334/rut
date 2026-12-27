//! The binding table: the scope chain of locals a body binds — one
//! sealed file (BC2). `FnScope` — the body's OWN level (level 0 of the
//! scope chain; the package's outer levels live in `PkgScope`). A
//! lambda or async block pushes a child frame over a parent link; a
//! miss at the root is the caller's fallthrough to `PkgScope::lookup`.
//! Every direct binding enters through `bind`; a block's scope is
//! `mark`/`unwind`.

use super::*;
use crate::keyed::BindingId;
use crate::typed::LocalRef;

#[derive(Clone)]
pub(crate) struct Local {
    name: rut_ir::Name,
    /// the binding's ordinal in its body's bind order
    binding: BindingId,
    ty: TypeId,
    /// the shallow const law's opt-out: `true` only when the head
    /// spelled `const` — the binding itself may not be reassigned,
    /// writes through it stay legal
    is_const: bool,
    /// origin counting: the concrete types a trait-typed
    /// binding is known to hold. Single origin ⇒ static dispatch;
    /// empty ⇒ unknown/multiple ⇒ vtable. Only direct constructions
    /// (a widening let, a copied binding, a specialized parameter)
    /// populate it — conservative by construction.
    origins: Vec<TypeId>,
}

impl Local {
    pub(crate) fn ty(&self) -> TypeId {
        self.ty
    }
    pub(crate) fn is_const(&self) -> bool {
        self.is_const
    }
}

struct Frame {
    locals: Vec<Local>,
    poisoned: std::collections::HashSet<rut_ir::IdentId>,
    /// the next binding ordinal — one counter per frame, in bind order
    bindings: u32,
}

impl Frame {
    fn new() -> Frame {
        Frame {
            locals: Vec::new(),
            poisoned: std::collections::HashSet::new(),
            bindings: 0,
        }
    }

    fn next_binding(&mut self) -> BindingId {
        let binding = BindingId(self.bindings);
        self.bindings += 1;
        binding
    }
}

/// The binding table: the scope chain of locals. `frames` is this
/// file's; questions and writes go through the doors. The poisoned
/// names ride beside each frame: a binding whose `let` FAILED (sibling
/// recovery) poisons its name — a later statement's use of one fails
/// SILENTLY, the real cause already on the diag list, a second
/// diagnostic ("unknown name") reading as a false error for a name the
/// programmer plainly declared. Block-scoped: the block loops poison on
/// a failed `let` and unpoison at exit, so shadowing and lifetimes stay
/// exact.
pub(crate) struct FnScope {
    frames: Vec<Frame>,
}

impl FnScope {
    pub(crate) fn new() -> FnScope {
        FnScope {
            frames: vec![Frame::new()],
        }
    }

    /// Push a child frame (a lambda or async block body) over the
    /// current one.
    pub(crate) fn push_child(&mut self) {
        self.frames.push(Frame::new());
    }

    /// Pop the child frame pushed last.
    pub(crate) fn pop_child(&mut self) {
        if self.frames.len() > 1 {
            self.frames.pop();
        }
    }

    fn current(&self) -> &Frame {
        self.frames.last().expect("FnScope always has a root frame")
    }

    fn current_mut(&mut self) -> &mut Frame {
        self.frames
            .last_mut()
            .expect("FnScope always has a root frame")
    }

    /// Poison a name — a binding whose `let` statement failed. `true`
    /// when the name was not poisoned already (the caller records it
    /// for the block's exit).
    pub(crate) fn poison(&mut self, name: rut_ir::IdentId) -> bool {
        self.current_mut().poisoned.insert(name)
    }

    /// Drop one poison addition (a block scope exits).
    pub(crate) fn unpoison(&mut self, name: rut_ir::IdentId) {
        self.current_mut().poisoned.remove(&name);
    }

    /// The poisoned-binding check: `true` when `name` names a binding
    /// whose `let` statement failed.
    pub(crate) fn is_poisoned(&self, name: rut_ir::IdentId) -> bool {
        self.current().poisoned.contains(&name)
    }

    /// A block's lower mark: the table's length now — `unwind` rolls
    /// back to it (BC7: a block's scope is `mark`/`unwind`).
    pub(crate) fn mark(&self) -> usize {
        self.current().locals.len()
    }

    /// Roll the table back to a `mark` (a block's scope pop, a failed
    /// statement's partial-scope rollback).
    pub(crate) fn unwind(&mut self, mark: usize) {
        self.current_mut().locals.truncate(mark);
    }

    /// Pop exactly `n` bindings, in reverse bind order (the for..of
    /// loop's exit: the loop bound exactly what it pops).
    pub(crate) fn unbind(&mut self, n: usize) {
        let locals = &mut self.current_mut().locals;
        for _ in 0..n {
            locals.pop();
        }
    }

    /// The binding a name resolves to — last-bound first in the frame
    /// in hand, then its parent, and so on; answers the ancestor ref
    /// (`up` = frames above the body in hand) beside the found `Local`.
    pub(crate) fn lookup(&self, name: IdentId) -> Option<(LocalRef, &Local)> {
        for (up, frame) in self.frames.iter().rev().enumerate() {
            if let Some(l) = frame.locals.iter().rev().find(|l| l.name.id == name) {
                return Some((
                    LocalRef {
                        up: up as u32,
                        binding: l.binding,
                    },
                    l,
                ));
            }
        }
        None
    }

    /// The origin set of a binding (origin counting): the concrete
    /// types a trait-typed local is known to hold. Empty =
    /// unknown/multiple.
    pub(crate) fn origins_of(&self, name: IdentId) -> Vec<TypeId> {
        self.lookup(name)
            .map(|(_, l)| l.origins.clone())
            .unwrap_or_default()
    }

    /// Record a binding's origins after a write: a concrete value pins
    /// the origin; a trait-typed value from an untracked source erases
    /// it (branch merges, cross-function values — conservative).
    pub(crate) fn set_origins(&mut self, name: IdentId, origins: Vec<TypeId>) {
        for frame in self.frames.iter_mut().rev() {
            if let Some(l) = frame.locals.iter_mut().rev().find(|l| l.name.id == name) {
                l.origins = origins;
                return;
            }
        }
    }

    /// Bind in the current frame.
    pub(crate) fn bind(
        &mut self,
        name: rut_ir::Name,
        ty: TypeId,
        is_const: bool,
        origins: Vec<TypeId>,
    ) -> BindingId {
        let frame = self.current_mut();
        let binding = frame.next_binding();
        frame.locals.push(Local {
            name,
            binding,
            ty,
            is_const,
            origins,
        });
        binding
    }

    /// Locals added since a mark, as `(binding, name, ty)`.
    pub(crate) fn locals_since(&self, mark: usize) -> Vec<(BindingId, rut_ir::Name, TypeId)> {
        self.current().locals[mark..]
            .iter()
            .map(|l| (l.binding, l.name.clone(), l.ty))
            .collect()
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Bind a local in the body's frame and record its typed-IR row.
    pub(crate) fn bind_local(
        &mut self,
        name: rut_ir::Name,
        ty: TypeId,
        is_const: bool,
        origins: Vec<TypeId>,
    ) -> crate::keyed::BindingId {
        let binding = self.fn_scope.bind(name.clone(), ty, is_const, origins);
        self.recorder
            .bind(binding, name, self.compile.types.key_of(ty));
        binding
    }
}
