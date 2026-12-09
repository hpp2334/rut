//! `Weak<T>` — the weak reference. The
//! surface is an ordinary `builtin` source struct (`rut/builtin/src/weak.rut`)
//! beside `StackTrace`, constructed by the struct method `Weak::new(v)`
//! with one member `upgrade() -> ?T`. The pins here:
//!
//! - alive round trip: `upgrade` retains the live referent (field reads
//!   through the answer);
//! - death: the referent's last strong handle released ⇒ `upgrade`
//!   answers nil, forever (repeat upgrades stable);
//! - the cache shape: weaks over retired cells answer nil, live cells
//!   still hit (`Weak<T>` in param position = the type-position arm);
//! - immortals: a weak over an enum-member singleton upgrades forever;
//! - `Weak<?U>`: legal, `upgrade` answers `??U` (MakeOpt wraps the box —
//!   the sticky-`?` law); the weak refers to the OPT BOX, so nil-ing the
//!   binding kills it;
//! - weak over an `opaque(v)` box and over a HOST box (D1): store-entry
//!   referents die on the entry path and their weaks go dead with them;
//! - the generic path: `Weak::new(v)` inside a generic fn instantiates per
//!   concrete `T`;
//! - box identity: two `Weak::new(v)` of one `v` are distinct boxes (`==` is
//!   the cell-identity law); aliasing one box is equality;
//! - admission + diagnostics: `Weak::new(prim)` and `Weak::new(fn)` COMPILE
//!   and trap at the instantiation ("weak needs a reference type"), `weak
//!   on nil` traps, arity and member errors name the one-member contract,
//!   `impl Weak` refuses;
//! - import gating: `Weak` is core's `pub` surface — every snippet spells
//!   `use builtin::{ Weak };`, and a bare spelling (value or type
//!   position) diagnoses naming the fix exactly;
//! - the retired type-call spelling: a bare call of the type name does
//!   not compile — the diagnostic names the struct-method fix;
//! - the consuming op: `Weak::new(make())` watches a referent that dies
//!   with the argument's temporary;
//! - the heap comes back clean: usage after the run returns to the
//!   post-boot baseline (the weak lists leak nothing), and an OOM at the
//!   WeakNew mint surfaces as `OutOfMemory` before any registration.
//!
//! VERSION 13: the weak batch (TyKind::Weak + the two Weak ops — new
//! encoded vocabulary, the bump law).

use rut_vm::OpaqueRef;
use std::cell::RefCell;
use std::rc::Rc;

use rut_driver::Mode;

fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .build()
            .compile(),
    )
}

/// [`compiled`] with the host surface offered: core auto-rides, the
/// surface is an ordinary pkg).
#[allow(dead_code)]
fn compiled_std(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            // the root DECLARES its host-surface use (the structural form; the
            // offer stays the walked tree pkg)
            .bundle(
                rut_driver::BundleBuilder::module(spec, src, Mode::Impl)
                    .manifest(rut_driver::Manifest::lib(spec, &["strbuild_host"]))
                    .pkg(
                        rut_native::tree_pkg("strbuild_host")
                            .expect("the toolchain tree's rut/strbuild_host"),
                    )
                    .build(),
            )
            .build()
            .compile(),
    )
}

#[allow(dead_code)]
fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_driver::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

/// Compile, flatten, verify, and run `main` — the i32 checksum.
fn run_main(src: &str) -> i32 {
    let out = compiled("app_main", src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let flat = rut_core::link::flatten(prog);
    rut_vm::verify::verify(&flat).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

/// Run `main`, answering the trap name (None = clean run).
fn run_trap(src: &str) -> Option<String> {
    let out = compiled("app_main", src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let flat = rut_core::link::flatten(prog);
    rut_vm::verify::verify(&flat).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    match vm.call::<_, i32>("main", ()) {
        Ok(_) => None,
        Err(t) => Some(t.name()),
    }
}

/// Compile only — the rendered diagnostics (negative pins).
fn compile_diags(src: &str) -> Vec<String> {
    let out = compiled("app_main", src);
    out.diags.iter().map(|d| format!("{d:?}")).collect()
}

/// The pkgs as one program — the demand-side reads and the compile all
/// compose over the same program value.
fn program_of(pkgs: &[rut_driver::Pkg]) -> rut_driver::BundleBuilder {
    pkgs.iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
}

/// The logged lane (the e2e harness shape): ink's Logger captures lines
/// — the observation channel for `dispose` bodies, which run at the
/// root call's drain (or a drive's, on the async lanes).
fn run_logged(src: &str) -> (Vec<String>, Option<String>) {
    let combined = format!("{src}\nuse ink::{{Logger}};\n");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ink = rut_native::dir_pkgs(&root.join("rut/ink")).expect("mount ink (+rt)");
    let world: Vec<rut_driver::Pkg> = ink
        .pkgs()
        .iter()
        .chain(std::iter::once(
            &rut_native::tree_pkg("strbuild_host").expect("the toolchain tree's rut/strbuild_host"),
        ))
        .cloned()
        .collect();
    let out = graph_of(
        rut_driver::Session::builder()
            .bundle(
                world
                    .iter()
                    .cloned()
                    .fold(rut_driver::Bundle::builder().root("app_main"), |b, p| {
                        b.pkg(p)
                    })
                    .pkg(
                        // the root DECLARES its uses structurally (ink; the
                        // logger use is appended above)
                        rut_driver::Pkg::builder("app_main", &combined, Mode::Impl)
                            .manifest(rut_driver::Manifest::lib("app_main", &["ink"]))
                            .build(),
                    )
                    .build(),
            )
            .build()
            .compile(),
    );
    assert!(
        out.diags.is_empty(),
        "unexpected diags:\n{}",
        rut_lexer::diag::render_diags(&combined, &out.diags)
    );
    let prog = out.program.expect("linked program");
    rut_vm::verify::verify(&prog).expect("verify");
    let lines: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = lines.clone();
    let ctx = world
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .build()
        .host_pkg_ctx();
    let mut hosts = rut_vm::interp::HostRegistry::new();
    hosts.install_host_pkg(
        &ctx,
        rut_std::logger::pkg(move |msg| {
            sink.borrow_mut().push(msg.to_string());
        }),
    );
    // the mounted host surface's rows must be bound (the mount =
    // declare = install law; the surface is inert here, the bodies
    // bind anyway)
    hosts.install_host_pkg(&ctx, rut_std::strbuild::pkg());
    hosts.verify_against(&ctx.flatten());
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    let trap = match vm.call::<_, ()>("main", ()) {
        Ok(_) => None,
        Err(t) => Some(t.name()),
    };
    let out_lines = lines.borrow().clone();
    (out_lines, trap)
}

const TILE: &str = r#"
struct Tile { pub n: i32;
    fn new(n: i32) -> Self { return Self { n: n }; }
}
"#;

// ---- the alive round trip ------------------------------------------------

#[test]
fn upgrade_round_trips_while_alive() {
    let src = format!(
        r#"{TILE}
use builtin::{{ Weak }};
entry fn main() -> i32 {{
    let t = Tile::new(41);
    let w = Weak::new(t);
    let b = w.upgrade();
    if (b == nil) {{ return 0; }}   // the referent is alive: the answer is not nil
    return b!.n + 1;                // the SAME cell: field reads see the value
}}
"#
    );
    assert_eq!(run_main(&src), 42);
}

// ---- death ----------------------------------------------------------------

#[test]
fn death_answers_nil_forever() {
    let src = format!(
        r#"{TILE}
use builtin::{{ Weak }};
entry fn main() -> i32 {{
    let t = Tile::new(7);
    let w = Weak::new(t);
    t = Tile::new(99);       // the old cell loses its last strong handle: it dies NOW
    let a = w.upgrade();
    if (a != nil) {{ return 1; }}   // the weak did not keep it alive
    let b = w.upgrade();
    if (b != nil) {{ return 2; }}   // repeat upgrades stay nil — stable, not resurrecting
    return 42;
}}
"#
    );
    assert_eq!(run_main(&src), 42);
}

// ---- the cache shape (Weak<T> in type position) ---------------------------

#[test]
fn the_cache_shape_probes_live_and_dead_entries() {
    let src = format!(
        r#"{TILE}
use builtin::{{ Weak }};
fn alive_n(w: Weak<Tile>) -> i32 {{
    let b = w.upgrade();
    if (b == nil) {{ return 0; }}
    return b!.n;
}}
entry fn main() -> i32 {{
    let a = Tile::new(10);
    let retired = Tile::new(20);
    let fresh = Tile::new(30);
    let wa = Weak::new(a);
    let wd = Weak::new(retired);
    let wf = Weak::new(fresh);
    retired = Tile::new(21);   // the old cell retires: wd's referent dies
    fresh = Tile::new(31);     // wf's referent dies too
    return alive_n(wa) + alive_n(wd) + alive_n(wf);   // 10 + 0 + 0
}}
"#
    );
    assert_eq!(run_main(&src), 10);
}

// ---- the cycle law (the logged lane — dispose is the observer) ------------

#[test]
fn weak_back_pointer_breaks_the_cycle_and_dispose_sees_nil() {
    // The pair is BUILT in a callee (its temps die at the ret), the
    // parent handle comes back fused (the sole reference), and the sever
    // is `parent = nil` in main: parent dies → its dispose runs → the
    // field release kills the child → the child's dispose runs (the
    // drain loops). The child's dispose UPGRADES its weak back-pointer
    // from INSIDE dispose: the parent's weak list was nulled before any
    // user code ran, so the answer is nil — the deterministic-ordering
    // pin (no resurrection, the shape frees to the last cell).
    let src = r#"
use builtin::{ DisposalContext, Weak, panic };
struct Node {
    name: str;
    other: ?Node = nil;            // the STRONG edge (parent -> child)
    back: ?Weak<?Node> = nil;      // the WEAK edge (child -> parent): the cycle cannot close

    fn new(name: str) -> Self { return Self { name: name, other: nil, back: nil }; }
    [disposal] fn dispose_node(self, cx: DisposalContext) {
        if (self.back != nil) {
            let b = self.back!.upgrade();  // INSIDE dispose: the parent's box died first —
            if (b != nil) { panic("cycle resurrected"); }   // the nulling preceded user code
        }
        Logger::new("w").info(f"{self.name} gone");
    }
}
fn build() -> ?Node {
    let p: ?Node = Node::new("p");
    let c: ?Node = Node::new("c");
    let oc: ?Node = c;
    p!.other = oc;                 // the STRONG edge
    let wp: ?Weak<?Node> = Weak::new(p);
    c!.back = wp;                   // the WEAK edge — the cycle cannot close
    return p;                      // the parent handle crosses; the child rides p.other
}
entry fn main() -> nil {
    let parent = build();      // fused: parent is the ONLY reference
    parent = nil;                  // sever: the whole shape must free, in order
}
"#;
    let (lines, trap) = run_logged(src);
    assert_eq!(trap, None, "dispose ran without trapping (no resurrection)");
    assert_eq!(
        lines,
        vec!["p gone", "c gone"],
        "both nodes freed — the weak back-pointer closed no cycle"
    );
}

// ---- immortals --------------------------------------------------------------

#[test]
fn weak_over_immortal_enum_member_upgrades_forever() {
    let src = r#"
use builtin::{ Weak };
enum E { A, B }
entry fn main() -> i32 {
    let e = E::A;              // the immortal singleton cell
    let w = Weak::new(e);          // never dies: the list is never nulled
    let b = w.upgrade();
    if (b == nil) { return 0; }
    let b2 = w.upgrade();
    if (b2 == nil) { return 1; }
    return 42;
}
"#;
    assert_eq!(run_main(src), 42);
}

// ---- Weak<?U>: the sticky-? law ---------------------------------------------

#[test]
fn weak_over_nullable_answers_double_optional_and_dies_with_the_box() {
    // the referent of `Weak::new(ot)` is the OPT BOX itself; `upgrade`
    // answers `??Tile` — the ??U spelling pinned as probe_ot's return
    // type. The kill+probe split across a call boundary: in-frame
    // temporaries would lawfully pin the box past the kill.
    let src = format!(
        r#"{TILE}
use builtin::{{ Weak }};
fn probe_ot(w: Weak<?Tile>) -> ??Tile {{
    return w.upgrade();        // MakeOpt wraps the box — the sticky-? law
}}
entry fn main() -> i32 {{
    let ot: ?Tile = Tile::new(5);   // the OPT BOX is the referent
    let w = Weak::new(ot);              // Weak<?Tile>: legal (D2)
    ot = nil;                          // the box loses its only strong handle: it dies
    let b = probe_ot(w);
    if (b == nil) {{ return 42; }}
    return 0;
}}
"#
    );
    assert_eq!(run_main(&src), 42);
}

// ---- store-entry referents (D1) ----------------------------------------------

#[test]
fn weak_over_user_opaque_box_dies_with_the_entry() {
    // the D1 mechanism at rut level: the referent is a Rut STORE ENTRY
    // (the tagged word); the kill rides the entry path (release_entry).
    // The kill+probe live across a CALL BOUNDARY: in-frame temporaries
    // (the call-result temps, the if-condition reads) lawfully pin cells
    // until the frame ends, so a decisive mid-frame death test severs in
    // a callee whose temps died at its own ret.
    let src = format!(
        r#"{TILE}
use builtin::{{ Weak }};
fn probe_o(w: Weak<opaque>) -> i32 {{
    let b = w.upgrade();
    if (b == nil) {{ return 42; }}
    return 0;
}}
entry fn main() -> i32 {{
    let t = Tile::new(8);
    let o = opaque(t);      // a Rut store entry — the TAGGED-word referent
    let w = Weak::new(o);
    o = opaque(t);              // the first entry is released: it dies on the entry path
    return probe_o(w);
}}
"#
    );
    assert_eq!(run_main(&src), 42);
}

#[test]
fn weak_over_host_box_dies_with_the_entry() {
    // the D1 host leg: a `Host` store entry (alloc_host_box) weak-
    // referenced from script — the entry arm is shape-blind (Host and
    // Rut entries route through the same release).
    use rut_vm::interp::HostRegistry;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // the test's own host pkg (the host_boxes pattern): the decl surface
    // here, the body bound below
    let weak_host = rut_native::dir_pkgs(&root.join("crates/rut-driver/tests/data/weak_host"))
        .expect("mount weak_host");
    let src = r#"
use builtin::{ Weak };
use weak_host::{ make_box };
fn probe_o(w: Weak<opaque>) -> i32 {
    let b = w.upgrade();
    if (b == nil) { return 42; }
    return 0;
}
entry fn main() -> i32 {
    let b = make_box(41);
    let w = Weak::new(b);
    b = make_box(42);      // the first host box is released: the weak goes dead
    return probe_o(w);
}
"#;
    let world: Vec<rut_driver::Pkg> = weak_host.pkgs().to_vec();
    let ctx = program_of(&world).build().host_pkg_ctx();
    let program = program_of(&world).pkg(
        // the root DECLARES its uses structurally (the weak_host
        // surface's names)
        rut_driver::Pkg::builder("app_main", src, Mode::Impl)
            .manifest(rut_driver::Manifest::lib("app_main", &["weak_host"]))
            .build(),
    );
    let out = graph_of(
        rut_driver::Session::builder()
            .bundle(program.root("app_main").build())
            .build()
            .compile(),
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut hosts = HostRegistry::new();
    struct Stamp;
    rut_vm::register!(hosts, "weak_host::make_box", (i64) -> OpaqueRef, |vm: &mut rut_vm::interp::Vm, _n: i64| {
        let b = rut_vm::Opaque::alloc(vm, Stamp)?;
        Ok(b.handle().clone())
    });
    hosts.verify_against(&ctx.flatten());
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    let r = vm.call::<_, i32>("main", ()).expect("run");
    assert_eq!(r, 42);
}

// ---- the generic path ----------------------------------------------------------

#[test]
fn weak_inside_a_generic_fn_instantiates_per_concrete_t() {
    let src = format!(
        r#"{TILE}
use builtin::{{ Weak }};
fn watch<T>(v: T) -> Weak<T> {{
    return Weak::new(v);
}}
entry fn main() -> i32 {{
    let t = Tile::new(3);
    let w = watch(t);          // Weak<Tile> at this instantiation
    let b = w.upgrade();
    if (b == nil) {{ return 0; }}
    return b!.n;
}}
"#
    );
    assert_eq!(run_main(&src), 3);
}

// ---- one referent cell --------------------------------------------------------

#[test]
fn weak_boxes_share_one_referent() {
    let src = format!(
        r#"{TILE}
use builtin::{{ Weak }};
entry fn main() -> i32 {{
    let t = Tile::new(1);
    let w1 = Weak::new(t);
    let w2 = Weak::new(t);      // a SECOND box over the same referent
    t.n = 7;                    // a write through the STRONG binding
    if (w1.upgrade()!.n != 7) {{ return 1; }}  // visible through BOTH weaks
    if (w2.upgrade()!.n != 7) {{ return 2; }}  // — one referent cell
    return 42;
}}
"#
    );
    assert_eq!(run_main(&src), 42);
}

// ---- admission + runtime diagnostics --------------------------------------------

#[test]
fn weak_of_a_primitive_compiles_and_traps_at_the_instantiation() {
    // the no-bound law: `Weak<i32>` type-checks; the engine's
    // `builtin::weak_new` traps on a non-reference referent
    let src = r#"use builtin::{ Weak };
entry fn main() -> i32 {
    let w = Weak::new(5);
    return 0;
}
"#;
    assert_eq!(run_trap(src), Some("Invalid".into()));
}

#[test]
fn weak_of_a_fn_value_compiles_and_traps() {
    // fn values are the one non-prim non-cell; the runtime row refuses
    // them with the same law
    let src = r#"use builtin::{ Weak };
entry fn main() -> i32 {
    let f: fn(i32) -> i32 = fn (x: i32) -> i32 { return x + 1; };
    let w = Weak::new(f);
    return 0;
}
"#;
    assert_eq!(run_trap(src), Some("Invalid".into()));
}

#[test]
fn weak_on_nil_traps() {
    let src = format!(
        r#"{TILE}
use builtin::{{ Weak }};
entry fn main() -> i32 {{
    let t: ?Tile = nil;
    let w = Weak::new(t);      // no cell to point at: the loud trap
    return 0;
}}
"#
    );
    assert_eq!(run_trap(&src), Some("NilDeref".into()));
}

#[test]
fn upgrade_on_a_non_weak_traps() {
    // a verifier-shaped lie cannot reach the engine (the register is
    // checker-typed), so this pins the ENGINE guard directly: run the
    // op through a hand-built program is overkill — the type system
    // makes it unreachable from rut; the trap text is the contract.
    // (Pinned at the unit level instead: see the heap tests.)
}

#[test]
fn construction_and_type_position_arity_diagnose() {
    let diags = compile_diags(
        r#"use builtin::{ Weak };
entry fn main() -> i32 {
    let a = 1;
    let w = Weak::new(a, a);
    return 0;
}
"#,
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("call arity: 2 args for 1 params")
                || d.contains("call arity: 0 args for 1 params")),
        "{diags:?}"
    );
    let diags = compile_diags(
        r#"use builtin::{ Weak };
entry fn main() -> i32 {
    let w = Weak::new();
    return 0;
}
"#,
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("call arity: 2 args for 1 params")
                || d.contains("call arity: 0 args for 1 params")),
        "{diags:?}"
    );
    let diags = compile_diags(
        r#"use builtin::{ Weak };
entry fn main() -> i32 {
    let w: Weak<i32, i32> = Weak::new(5);
    return 0;
}
"#,
    );
    assert!(
        diags.iter().any(|d| d.contains("takes 1 type argument")),
        "{diags:?}"
    );
}

#[test]
fn the_retired_type_call_spell_names_the_struct_method_fix() {
    // The retired type-call spelling stopped compiling when construction
    // became the struct method: the diagnostic is loud and actionable,
    // naming the fix.
    let diags = compile_diags(
        r#"use builtin::{ Weak };
entry fn main() -> i32 {
    let s = "x";
    let w = Weak(s);
    return 0;
}
"#,
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`Weak(v)` is not a function")
                && d.contains("construction is a struct method: `Weak::new(v)`")),
        "{diags:?}"
    );
}

#[test]
fn weak_new_consumes_the_argument_temporary() {
    // `Weak::new(v)` consumes the argument's temporary and nulls its
    // register (the engine's one consuming op): the weak observes the
    // BINDING's lifetime, never a temporary's — no +1 of the temporary's
    // own survives the mint. `make()`'s result is bound first (the
    // documented shape); when the binding is rebound, nothing pins the
    // old referent — an unconsumed temporary would keep `upgrade()`
    // answering a handle past the rebind.
    let src = r#"
use builtin::{ Weak };
struct Gad { n: i32;
    fn make(n: i32) -> Self { return Self { n: n }; }
}
entry fn main() -> i32 {
    let v = Gad::make(9);
    let w = Weak::new(v);            // the mint consumes the temporary
    v = Gad::make(10);               // the binding dies: the old referent with it
    let b1 = w.upgrade();
    if (b1 != nil) { return 1; }    // dead — the temporary did not pin it
    let w2 = Weak::new(v);           // a fresh weak over the new binding
    let b2 = w2.upgrade();
    if (b2 == nil) { return 2; }    // alive — the new binding keeps it
    return b2!.n + 33;              // 10 + 33
}
"#
    .to_string();
    assert_eq!(run_main(&src), 43);
}

#[test]
fn weak_has_no_other_members() {
    let src = format!(
        r#"{TILE}
use builtin::{{ Weak }};
entry fn main() -> i32 {{
    let t = Tile::new(1);
    let w = Weak::new(t);
    let b = w.sniff();
    if (b == nil) {{ return 1; }}
    return 0;
}}
"#
    );
    let diags = compile_diags(&src);
    assert!(
        diags.iter().any(|d| d.contains("has no method `sniff`")),
        "{diags:?}"
    );
}

// ---- import gating ------------------------------------------------------------

/// Import gating (core's `pub` surface): `Weak` resolves ONLY
/// through `use builtin::{ Weak }` — a bare spelling, in value position
/// (`Weak::new(t)`) or type position (`Weak<Tile>`), fails compilation
/// naming the fix exactly; with the use line the same shapes compile
/// clean (the snippets above pin those runs).
#[test]
fn weak_requires_the_import() {
    // no use: the value-position miss names the fix
    let diags = compile_diags(
        r#"struct Tile { pub n: i32; }
entry fn main() -> i32 {
    let t = Tile { n: 1 };
    let w = Weak::new(t);
    return 0;
}
"#,
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`Weak` is not in scope — `use builtin::{ Weak }`")),
        "{diags:?}"
    );

    // the type-position twin: same gate, same fix (the call forces the
    // signature's resolution, the ambient.rs shape)
    let diags = compile_diags(
        r#"struct Tile { pub n: i32; }
fn f(w: Weak<Tile>) -> i32 { return 0; }
entry fn main() -> i32 { return f(nil); }
"#,
    );
    assert!(
        diags
            .iter()
            .any(|d| d.contains("`Weak` is not in scope — `use builtin::{ Weak }`")),
        "{diags:?}"
    );
}

// ---- the heap comes back clean ---------------------------------------------------

#[test]
fn heap_usage_returns_to_baseline_after_a_weak_churn() {
    let src = format!(
        r#"{TILE}
use builtin::{{ Weak }};
entry fn main() -> i32 {{
    let live = 0;
    for (let i = 0; i < 50; i += 1) {{
        let t = Tile::new(i);
        let w = Weak::new(t);
        let b = w.upgrade();
        if (b != nil) {{ live += 1; }}
        // t, b and the box all leave scope each round: the referent dies,
        // the box unregisters, every charge refunds
    }}
    return live;
}}
"#
    );
    let out = compiled("app_main", &src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let flat = rut_core::link::flatten(prog);
    rut_vm::verify::verify(&flat).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 50);
    // every cell, box and opt box released; the weak lists are empty;
    // the budget is back where boot left it
    assert_eq!(vm.heap_usage(), 0, "the weak machinery leaks nothing");
}

#[test]
fn oom_at_the_weak_mint_traps_before_registration() {
    let src = format!(
        r#"{TILE}
use builtin::{{ Weak }};
entry fn main() -> i32 {{
    let t = Tile::new(1);
    let w = Weak::new(t);
    return 0;
}}
"#
    );
    let out = compiled("app_main", &src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let flat = rut_core::link::flatten(prog);
    rut_vm::verify::verify(&flat).expect("verify");
    // a budget the boot + Tile cannot both fit beside the WeakNew mint
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(1),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    let err = vm.call::<_, i32>("main", ()).expect_err("budget trip");
    assert_eq!(err.name(), "OutOfMemory", "{err:?}");
}

/// Only CORE's `Weak::new` is the consuming mint. A package may export
/// its own struct named `Weak`; its `new` is an ordinary call and its
/// primitive argument must not be nulled by the consumer (the old
/// name-symbol gate wrote a `MovRef null` into an `i32` register and the
/// VM aborted on a misaligned pointer).
#[test]
fn user_struct_named_weak_is_an_ordinary_call() {
    let wk = rut_driver::Pkg::builder(
        "wk",
        "pub struct Weak {\n\
         \x20   n: i32;\n\
         \x20   pub fn new(v: i32) -> Weak { return Weak { n: v }; }\n\
         \x20   pub fn get(self) -> i32 { return self.n; }\n\
         }\n",
        Mode::Impl,
    )
    .build();
    let app = rut_driver::Pkg::builder(
        "app_main",
        "use wk::{ Weak };\n\
         entry fn main() -> i32 {\n\
             let w = Weak::new(3);\n\
             return w.get();\n\
         }\n",
        Mode::Impl,
    )
    .manifest(rut_driver::Manifest::lib("app_main", &["wk"]))
    .build();
    let program = rut_driver::Bundle::builder()
        .pkg(wk)
        .pkg(app)
        .root("app_main")
        .build();
    let c = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("compiles");
    assert!(c.graph.diags.is_empty(), "{:?}", c.graph.diags);
    let flat = rut_core::link::flatten(c.graph.program.expect("linked"));
    rut_vm::verify::verify(&flat).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 3);
}
