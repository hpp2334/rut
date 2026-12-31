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

mod common;

use rut_host::HostEngine as _;

fn compile_graph(modules: &[(&str, &str)]) -> rut_driver::CompiledRun {
    let mut program = rut_driver::Bundle::builder();
    // the hand world declares loosely: every pkg names every other
    // (the law bounds uses by declarations, never declarations by
    // uses — this suite's subject is scope collisions, not nameability)
    for (spec, src) in modules {
        let heads = common::imported_heads(src);
        let head_refs: Vec<&str> = heads.iter().map(String::as_str).collect();
        program = program.pkg(
            rut_driver::Pkg::builder(spec, src)
                .manifest(rut_driver::Manifest::lib(spec, &head_refs))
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
    assert!(g.diags().is_empty(), "{}", g.render_diags());
    g
}

fn run_offer(compiled: rut_driver::CompiledRun, offer: &str) -> i32 {
    let cache = common::test_module_cache();
    let mut engine = common::build_engine(
        &cache,
        compiled,
        rut_host::ProviderPolicy::new(),
        1_000_000,
        Some(4 * 1024 * 1024),
    );
    let out: i32 = engine.call_offer(offer, ()).expect("the offer runs");
    common::drive_idle(&mut engine).expect("drive to idle");
    out
}

const FUT: &str = "\
// the row exporter both exports share: a generic holder struct, a
// generic constructor function (its `#T` placeholder row interns at the TOP of
// this table — past any sparse seed run), and filler rows so the table
// is wide enough for the collision to bite at real locals. `demo`
// instantiates Hold<int32> IN this unit, so the exporter's own exports
// carries the concrete row — every consumer spelling Hold<int32> dedups
// onto the exporter-scoped id, which is what puts fut-scope rows in the
// app's mirror requests.
export interface Held<T> { function get(self) -> T; }
export struct Hold<T> {
  v: T;
  tag: int32;

  public function of(v: T) -> Self { return Self { v: v, tag: 1 }; }
  public function get(self) -> T { return self.v; }
  public function tag(self) -> int32 { return self.tag; }
}
export struct Pad {
  n: int32;

  public function of(n: int32) -> Self { return Self { n: n }; }
  public function n(self) -> int32 { return self.n; }
}
export function wrap<T>(v: T) -> Hold<T> { return Hold::of(v); }
export function pad(n: int32) -> Pad { return Pad::of(n); }
export function demo() -> int32 { let h: Hold<int32> = wrap(7); return h.get(); }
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
offer function main() -> int32 {
    // the mirror-request shape: the app requests the kit's generic with a
    // FUT-scope argument — the request's descriptor closure seeds fut rows
    // into the kit's reseed
    let h: Hold<int32> = wrap(7);
    let via_kit: Hold<int32> = passthrough::<Hold<int32>>(h);
    // the kit's own generic body calls fut's generic function — compiled from
    // the SEEDED kit program, its substitution reads a fut local
    let r: Hold<int32> = rewrap::<int32>(5);
    // fut's own exports, direct: the full block the kit also carries
    let direct: Hold<int32> = wrap(9);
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
