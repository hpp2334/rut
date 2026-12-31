//! The binding table: the scope chain of locals a body binds — one
//! sealed file (BC2). `FnScope` — the body's OWN level (level 0 of the
//! scope chain; the package's outer levels live in `PkgScope`). A
//! `Frame` is a callable storage/reference level (the `LocalRef.up`
//! index and binding-id ordinal namespace); every `Frame` holds a stack
//! of lexical `Scope`s, each owning its `locals` and `poisoned` set. A
//! lambda or async block pushes a child frame over a parent link; a
//! miss at the root is the caller's fallthrough to `PkgScope::lookup`.
//! Every region enters and exits through `FnCompiler::with_scope`.

use super::*;
use crate::keyed::BindingId;
use crate::typed::LocalRef;

#[derive(Clone)]
pub(crate) struct Local {
    name: crate::vocab::Name,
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

/// One lexical visibility region inside a callable frame: the locals it
/// bound and the names of failed `let` declarations it owns until its
/// scope pops.
struct Scope {
    locals: Vec<Local>,
    poisoned: std::collections::HashSet<rut_ast::IdentId>,
}

impl Scope {
    fn new() -> Scope {
        Scope {
            locals: Vec::new(),
            poisoned: std::collections::HashSet::new(),
        }
    }
}

struct Frame {
    scopes: Vec<Scope>,
    /// the next binding ordinal — one counter per frame, in bind order
    bindings: u32,
}

impl Frame {
    fn new() -> Frame {
        Frame {
            scopes: vec![Scope::new()],
            bindings: 0,
        }
    }

    fn next_binding(&mut self) -> BindingId {
        let binding = BindingId(self.bindings);
        self.bindings += 1;
        binding
    }
}

/// The frame and scope depths a `with_scope` call entered at; used to
/// assert a balanced leave and pop the exact scope it pushed.
struct ScopeMark {
    frame_depth: usize,
    scope_depth: usize,
}

/// The binding table: the scope chain of locals. `frames` is this
/// file's; questions and writes go through the doors. Every frame holds
/// a stack of lexical scopes; a failed `let` poisons its name in the
/// innermost scope, so a later statement's use of one fails SILENTLY
/// (the real cause is already on the diag list) until that scope pops.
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

    /// Push a lexical scope on the current frame and answer its mark.
    fn enter_scope(&mut self) -> ScopeMark {
        let frame_depth = self.frames.len();
        self.current_mut().scopes.push(Scope::new());
        let scope_depth = self.current().scopes.len();
        ScopeMark {
            frame_depth,
            scope_depth,
        }
    }

    /// Pop the scope a mark entered, asserting the frame is still the
    /// one the scope opened on and the scope stack is balanced.
    fn leave_scope(&mut self, mark: ScopeMark) {
        assert_eq!(
            self.frames.len(),
            mark.frame_depth,
            "a lexical scope must leave on the frame it entered"
        );
        let frame = self.current_mut();
        assert_eq!(
            frame.scopes.len(),
            mark.scope_depth,
            "a lexical scope must leave at the depth it entered"
        );
        frame.scopes.pop();
    }

    /// Poison a name — a binding whose `let` statement failed — in the
    /// current frame's innermost lexical scope.
    pub(crate) fn poison(&mut self, name: rut_ast::IdentId) {
        self.current_mut()
            .scopes
            .last_mut()
            .expect("every frame has a root scope")
            .poisoned
            .insert(name);
    }

    /// The poisoned-binding check: `true` when `name` is poisoned in an
    /// active scope of the current frame.
    pub(crate) fn is_poisoned(&self, name: rut_ast::IdentId) -> bool {
        self.current()
            .scopes
            .iter()
            .rev()
            .any(|scope| scope.poisoned.contains(&name))
    }

    /// The binding a name resolves to — frames innermost→outer, scopes
    /// innermost→outer, locals reverse bind order; answers the ancestor
    /// ref (`up` = frames above the body in hand) beside the found
    /// `Local`.
    pub(crate) fn lookup(&self, name: IdentId) -> Option<(LocalRef, &Local)> {
        for (up, frame) in self.frames.iter().rev().enumerate() {
            for scope in frame.scopes.iter().rev() {
                if let Some(l) = scope.locals.iter().rev().find(|l| l.name.id == name) {
                    return Some((
                        LocalRef {
                            up: up as u32,
                            binding: l.binding,
                        },
                        l,
                    ));
                }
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
            for scope in frame.scopes.iter_mut().rev() {
                if let Some(l) = scope.locals.iter_mut().rev().find(|l| l.name.id == name) {
                    l.origins = origins;
                    return;
                }
            }
        }
    }

    /// Bind in the current frame's innermost scope.
    pub(crate) fn bind(
        &mut self,
        name: crate::vocab::Name,
        ty: TypeId,
        is_const: bool,
        origins: Vec<TypeId>,
    ) -> BindingId {
        let frame = self.current_mut();
        let binding = frame.next_binding();
        frame
            .scopes
            .last_mut()
            .expect("every frame has a root scope")
            .locals
            .push(Local {
                name,
                binding,
                ty,
                is_const,
                origins,
            });
        binding
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Enter a fresh lexical scope on the current frame, run `f`, and
    /// pop the scope on both `Ok` and `Err` (dropping its locals and
    /// poison wholesale).
    pub(crate) fn with_scope<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> TcResult<T>,
    ) -> TcResult<T> {
        let mark = self.fn_scope.enter_scope();
        let result = f(self);
        self.fn_scope.leave_scope(mark);
        result
    }

    /// Bind a local in the body's frame and record its typed-IR row.
    pub(crate) fn bind_local(
        &mut self,
        name: crate::vocab::Name,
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
