//! The seed-attach scope-collision law: a reseed's seed rows never move
//! a base a carried block already registered.
//!
//! The downstream shape (the tur kit): TWO exports share a dependency —
//! the kit (`kit`) and the app both `use` the row exporter (`fut`), and
//! the app's mirror requests for the kit's generics carry FUT-scope
//! argument rows. The kit's reseed attaches those rows as a seed block
//! under the fut scope — and the old attach MOVED the base: the kit's
//! table already carried fut's FULL exports block (registered when the
//! kit bound fut's exports), and the sparse seed run (only the requested
//! locals, padding shells in the gaps) re-registered the same scope over
//! it — last writer wins. Every fut id the kit spells re-densified
//! through the sparse run: locals past its end panicked
//! (`type_at` index out of bounds, mid-reseed), locals inside it hit a
//! padding shell — a silent wrong-row dispatch. The pinned shape asserts
//! both directions land on the right rows after the reseed, twice (the
//! repeat-load shape: two independent compiles, two VM instances).

use std::rc::Rc;

fn compile_graph(modules: &[(&str, &str)]) -> rut_ir::program::Program {
    let mut program = rut_driver::Bundle::builder();
    // the hand world declares loosely: every pkg names every other
    // (the law bounds uses by declarations, never declarations by
    // uses — this suite's subject is scope collisions, not nameability)
    for (spec, src) in modules {
        let heads: Vec<&str> = modules
            .iter()
            .map(|(s, _)| *s)
            .filter(|s| *s != *spec)
            .collect();
        program = program.pkg(
            rut_driver::Pkg::builder(spec, src)
                .manifest(rut_driver::Manifest::lib(spec, &heads))
                .build(),
        );
    }
    let (root, _) = modules.last().expect("root");
    let program = program.root(root);
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile the graph");
    assert!(
        g.graph.diags.is_empty(),
        "{}",
        g.graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    g.graph.program.expect("program")
}

fn run_offer(prog: rut_ir::program::Program, offer: &str) -> i32 {
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call(offer, ()).expect("the offer runs")
}

const FUT: &str = "\
// the row exporter both exports share: a generic holder struct, a
// generic constructor function (its `#T` placeholder row interns at the TOP of
// this table — past any sparse seed run), and filler rows so the table
// is wide enough for the collision to bite at real locals. `demo`
// instantiates Hold<i32> IN this unit, so the exporter's own exports
// carries the concrete row — every consumer spelling Hold<i32> dedups
// onto the exporter-scoped id, which is what puts fut-scope rows in the
// app's mirror requests.
export interface Held<T> { function get(self) -> T; }
export struct Hold<T> {
  v: T;
  tag: i32;

  public function of(v: T) -> Self { return Self { v: v, tag: 1 }; }
  public function get(self) -> T { return self.v; }
  public function tag(self) -> i32 { return self.tag; }
}
export struct Pad {
  n: i32;

  public function of(n: i32) -> Self { return Self { n: n }; }
  public function n(self) -> i32 { return self.n; }
}
export function wrap<T>(v: T) -> Hold<T> { return Hold::of(v); }
export function pad(n: i32) -> Pad { return Pad::of(n); }
export function demo() -> i32 { let h: Hold<i32> = wrap(7); return h.get(); }
";

const KIT: &str = "\
// the kit's exports take FUT-typed generics (the app's
// mirror requests then spell fut-scope rows), and its own generic body
// calls fut's generic function — the substitution that re-densifies a fut id
// when the reseeded bodies compile.
import { Hold, wrap } from \"fut\";
export function passthrough<T>(x: T) -> T { return x; }
export function rewrap<T>(v: T) -> Hold<T> { return wrap(v); }
";

const APP: &str = "\
import { Held, Hold, wrap } from \"fut\";
import { passthrough, rewrap } from \"kit\";
offer function main() -> i32 {
    // the mirror-request shape: the app requests the kit's generic with a
    // FUT-scope argument — the request's descriptor closure seeds fut rows
    // into the kit's reseed
    let h: Hold<i32> = wrap(7);
    let via_kit: Hold<i32> = passthrough<Hold<i32>>(h);
    // the kit's own generic body calls fut's generic function — compiled from
    // the SEEDED kit program, its substitution reads a fut local
    let r: Hold<i32> = rewrap<i32>(5);
    // fut's own exports, direct: the full block the kit also carries
    let direct: Hold<i32> = wrap(9);
    return via_kit.get() * 100 + r.get() * 10 + direct.get();
}
";

#[test]
fn a_reseeds_seed_rows_never_move_a_carried_blocks_base() {
    let prog = compile_graph(&[("fut", FUT), ("kit", KIT), ("app", APP)]);
    // 7*100 + 5*10 + 9 — every dispatch landed on the row its exports
    // spelled, the kit's own rows and fut's alike
    assert_eq!(
        run_offer(prog, "main"),
        759,
        "both exports dispatch correctly after the reseed"
    );
}

#[test]
fn the_shared_scope_survives_a_repeat_load() {
    // the multi-instance shape: an independent compile + VM per load —
    // no state may survive that redirects one load's rows through
    // another's
    for i in 0..2 {
        let prog = compile_graph(&[("fut", FUT), ("kit", KIT), ("app", APP)]);
        assert_eq!(
            run_offer(prog, "main"),
            759,
            "load {i}: both exports dispatch correctly after the reseed"
        );
    }
}
