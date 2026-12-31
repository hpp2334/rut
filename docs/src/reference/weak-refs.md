# Weak references and the cycle collector

Reference counting frees an object when its strong count reaches zero
([the Rc heap](rc-heap.md)). A strong cycle never reaches zero — so
**strong cycles leak until the engine session is torn down**. rut states
this as a rule instead of hiding it behind a collector: the heap stays
trivially simple, destructors stay exactly deterministic, and `Weak<T>`
gives the two shapes that cause accidental cycles — back-pointers and
caches — a first-struct answer.

## Cycle policy

| Rule | Content |
|---|---|
| No collector | No mark bits, no colors, no pauses beyond destructor chains. What leaks leaks wholly and predictably. |
| Resource holders | Structs holding resources (`[disposal]` members, host boxes) must **not** participate in strong cycles. |
| Back-pointers | Parent/child and observer shapes take a `Weak` back-pointer. |
| Pure-data cycles | Harmless — memory only, freed wholesale at teardown. |
| Lints | The compiler may warn on obvious self-reference (a value stored into its own field through a handle path); general cycle detection stays out of scope. |

Cycles are possible through ordinary struct fields (`next: ?Node`
back-pointers) as well as through collections.

## `Weak<T>`

`Weak<T>` is a builtin `intrinsic struct`; the compiler synthesizes its
hidden `opaque` slot (field 0), which holds the weak side cell — the
referent's slot word, **unretained**: a weak never
keeps anything alive, and a path through a `Weak` does not close a
strong cycle.

`Weak` is builtin's exported surface: spell
`import { Weak } from "builtin";` to bring the struct in
([builtin and the packages](packages.md)). A bare `Weak` does not
compile — the diagnostic is
`` `Weak` is not in scope — `import { Weak } from "builtin"` ``.

```rut
import { Weak } from "builtin";
import { Logger } from "ink";

struct Node {
    value: u32;
    next: ?Node;          // strong — keeps the tail alive


    public function new(value: u32) -> Self { return Self { value: value, next: nil }; }
}


function use_node(n: Node) {
    let log = Logger::new("t");
    let value2 = n.value; log.info(f"node {value2}");
}

offer function main() {
    let n = Node::new(1);
    let w = Weak::new(n);        // Weak<Node>; T infers from n
    let b = w.upgrade();        // ?Node — a live handle
    if (b != nil) {
        use_node(b!);           // the guard idiom — inside it, no trap
    }
}
```

```text
node 1
```

### Construction — `Weak::new(v)`

- Construction is a **struct method**; there is no type bound. `T` may
  be any type — `Weak<i32>` compiles — and validation checks the
  descriptor before the handle: a non-reference descriptor (a primitive,
  a `function` value, a non-cell type — even for value `0`) traps
  `Invalid` with
  ``Weak::new needs a reference type — `i32` is not one`` (naming the
  type); a nil value traps `Weak::new: nil has no cell to watch`; a
  bogus positive handle traps `Weak::new: invalid value handle`.
- Works over **any cell**: a struct, `[T]`, enum, `str`,
  `bytes`, a user `opaque` box, or a host box.
- `Weak::new(nil)` traps `Invalid` with `Weak::new: nil has no cell to watch`.
- **`Weak::new(v)` consumes the argument's temporary** and nulls its
  register (the engine's one consuming op): the weak observes the
  *binding's* lifetime, never a temporary's. The temporary's reference is
  released at the end of the statement's evaluation region, so
  `Weak::new(make())` watches a referent that dies at that statement's
  end — `upgrade()` answers `nil`. Bind the value first:

  ```rut
  import { Weak } from "builtin";
  import { Logger } from "ink";

  struct Payload { public n: i32; }

  function make() -> Payload { return Payload { n: 1 }; }

  offer function main() {
      let log = Logger::new("t");
      let v = make();
      let w = Weak::new(v);  // watches the binding v — lives as long as v does
      let v2 = w.upgrade() != nil; log.info(f"{v2}");
  }
  ```

  ```text
  true
  ```

- Two `Weak::new(v)` of one `v` are distinct boxes; `==` on weak boxes is
  identity, and two weaks of the same referent are not equal to each
  other.

### Upgrade — `w.upgrade() -> ?T`

- A dead-check plus retain: a live referent is retained into a fresh
  `?T` handle; a dead one answers the **null slot** — true `nil`, never a
  box containing nil.
- On `Weak<?U>` (legal) the answer is `??U` — the sticky-`?` law
  ([by-reference and nullable](by-reference-and-nullable.md)).
- `upgrade()` is a `Weak` member: a dead referent answers `nil`, never a
  runtime trap; a non-weak receiver resolves its own member set (or does
  not typecheck).

## Deterministic ordering

Every owned non-persistent reference temporary is released at the end of
the evaluation region that consumed it — a statement body, an
`if`/`while`/`for` condition or header, a `when` scrutinee, a block tail,
a return expression — and early `break`/`continue`/`return` drops the
active regions first. Persistent bindings, parameters, captures and async
state slots are not temporaries. When that release is a referent's last
strong reference, its death **nulls every weak box before anything that
runs user code** — before the dispose pin, before payload teardown. A
dispose body that calls `upgrade()` sees `nil`, with no window:

```rut
import { DisposalContext, Weak } from "builtin";

struct Node  { child: ?Node; }
struct Child { back: ?Weak<Node>; 

    [disposal] function release(self, cx: DisposalContext) {
        // the parent's death released self through the field walk,
        // and the parent's weak list was nulled before any of that
        // user code ran — the back-pointer reads nil from in here:
        if (self.back.upgrade() == nil) { /* always taken here */ }
    }
}   // the observer's weak back-pointer

```

Weak references are **not** destructors — they observe; they never run
code. They exist for caches, observers, and back-pointers.

## Leak reporting

- **rc discipline** is asserted in debug builds: retain/release pairing,
  no underflow, no double destruction.
- **Static data is immortal and unweakable**: a `Weak` observing a static
  address (a `str` literal cell) yields `nil`. Composite/bytes literals
  allocate fresh heap cells and behave like any other cell.
- **Session teardown**: a terminal reset drops and recreates the guest
  Store/Memory/Table, so the whole runtime heap — cycles included — dies
  with the memory. There is no per-object shutdown sweep in the shipped
  surface.
- The host can read live heap usage at any time
  (`HostEngine::heap_used()`, [resource limits](resource-limits.md)).

Status: the `Weak<T>` surface above is shipped; a per-type shutdown leak
report is a future diagnostics tier, not a current API.

If real code ever demands more, a collector could return only as a
separate, opt-in module — the heap assumes nothing of it today.
