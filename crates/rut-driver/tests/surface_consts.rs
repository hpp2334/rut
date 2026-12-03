//! Surface consts (P1): a `.d.rut` surface's `const` rows fold into the
//! host body's const table — the literal-only law (D3: f64 typed or
//! inferred off a FLOAT LITERAL, `inf`/`-inf` included, negation
//! folded at the lowering; the surface computes nothing). One const,
//! one name: the rows bind BARE at the pkg's root, so a name spelled
//! twice — here or in a sibling module — is the loud refusal. (The
//! manifest's `consts` table is RETIRED: the grammar refuses the key
//! everywhere naming this spelling — one grammar, no lane
//! grandfathered.)

use std::collections::BTreeMap;

use rut_driver::{Mode, Pkg};

/// the PI family — calc_host's exact manifest numbers, now spelled on
/// the surface (typed, inferred, negated, and suffixed shapes all
/// fold)
const PI_SURFACE: &str = "\
pub host fn sqrt_f64(x: f64) -> f64;
pub const PI: f64 = 3.141592653589793;
pub const TAU = 6.283185307179586;
pub const SQRT_2: f64 = 1.4142135623730951;
pub const TWO: f64 = 2.0f64;
pub const NEG_E: f64 = -2.718281828459045;
";

const INF_SURFACE: &str = "\
pub const INFINITY: f64 = inf;
pub const NEG_INFINITY: f64 = -inf;
";

/// the host pkg lowered and named — the compose shape
fn host_pkg(surface: &str) -> Pkg {
    Pkg::host_surface("host_pkg", surface, "host_pkg.d.rut", BTreeMap::new())
        .expect("the surface lowers")
        .build()
}

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .build()
            .compile(),
    )
}

#[allow(dead_code)] // one suite in this file needs the bare lane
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

/// app + host as one offered world, compiled with a clean graph
fn compile_world(host: Pkg, app_src: &str) -> rut_driver::Compiled {
    let program = rut_driver::Bundle::builder()
        .pkg(host)
        .pkg(
            rut_driver::Pkg::builder("app", app_src, Mode::Impl)
                .manifest(rut_driver::Manifest::lib("app", &["host_pkg"]))
                .build(),
        )
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .entrypoint("app")
        .build()
        .compile()
        .expect("the world compiles");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled
            .graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
    );
    compiled
}

/// boot the linked program and call `main` — the run-behavior probe.
/// `hosts` carries the world's bound rows (a consts-only host pkg
/// binds none — the empty registry)
fn run_main(compiled: rut_driver::Compiled, hosts: rut_vm::interp::HostRegistry) -> i64 {
    let prog = std::rc::Rc::new(rut_core::link::flatten(
        compiled.graph.program.expect("linked"),
    ));
    let mut vm = rut_vm::interp::Vm::builder()
        .program(prog)
        .limits(rut_vm::interp::Limits::default())
        .hosts(hosts)
        .build()
        .expect("boot");
    vm.call("main", ()).expect("run")
}

#[test]
// The folded const ROWS (`(name, TY_F64, bits)`,
// `rows.len() == 5`, the per-name exact-bits/type pins) are reduced:
// the host body's const table is crate-internal post-seal (the merged
// link program's `surface` section is empty by law, and `Pkg` carries
// no row read). The RUNTIME pins below carry the same values end to
// end (the consumer compares each literal bit-exactly through the
// folded const).
fn surface_consts_fold_mount_compile_and_run() {
    // the PI-family shape: the surface rows fold, the consumer's
    // `pub use host_pkg::{ PI }` re-export binds them, and the values
    // assert AT RUNTIME
    let host = host_pkg(PI_SURFACE);
    let compiled = compile_world(
        host,
        concat!(
            "pub use host_pkg::{ PI, TAU, SQRT_2 };\n",
            "entry fn main() -> i64 {\n",
            "    if (PI == 3.141592653589793f64 && TAU == 6.283185307179586f64\n",
            "        && SQRT_2 == 1.4142135623730951f64) {\n",
            "        return 42;\n",
            "    }\n",
            "    return 0;\n",
            "}\n",
        ),
    );
    // the pkg is the calc_host shape — host ROWS beside the consts —
    // so the boot binds the declared row
    let mut hosts = rut_vm::interp::HostRegistry::new();
    rut_vm::register!(
        hosts,
        "host_pkg::sqrt_f64",
        (f64,) -> f64,
        |_vm: &mut rut_vm::interp::Vm, x: f64| x.sqrt()
    );
    assert_eq!(
        run_main(compiled, hosts),
        42,
        "the const values read at runtime"
    );
}

#[test]
fn inf_consts_fold_to_the_right_bits_and_run() {
    // `inf` is the infinity float literal (the ident fold) and `-inf`
    // its negation, folded AT THE LOWERING — the rows carry the exact
    // non-finite bits, and the consumer distinguishes the pair at
    // runtime (IEEE: inf compares above every finite, -inf below)
    let host = host_pkg(INF_SURFACE);
    let compiled = compile_world(
        host,
        concat!(
            "pub use host_pkg::{ INFINITY, NEG_INFINITY };\n",
            "entry fn main() -> i64 {\n",
            "    if (INFINITY > 1.7976931348623157e308f64\n",
            "        && NEG_INFINITY < -1.7976931348623157e308f64\n",
            "        && NEG_INFINITY == -INFINITY) {\n",
            "        return 7;\n",
            "    }\n",
            "    return 0;\n",
            "}\n",
        ),
    );
    assert_eq!(
        run_main(compiled, rut_vm::interp::HostRegistry::new()),
        7,
        "the non-finite pair reads at runtime"
    );
}

#[test]
fn non_literal_and_non_f64_consts_refuse_loudly() {
    // D3's law, every refusal shape: a non-literal initializer (the
    // untyped spelling too), a computed initializer, and every non-f64
    // type — each error names the law and the offender
    for (src, lead) in [
        ("pub const X: f64 = compute();", "const X"),
        ("pub const X = compute();", "const X"),
        ("pub const X: f64 = 1.0 + 2.0;", "const X"),
        ("pub const X: f32 = 1.0;", "const X: f32"),
        ("pub const X = 2.5f32;", "const X"),
        ("pub const X: i64 = 3;", "const X: i64"),
        ("pub const X: str = \"hi\";", "const X: str"),
        ("pub const X = 3;", "const X"),
        ("pub const X = \"hi\";", "const X"),
    ] {
        let err = Pkg::host_surface("t", src, "t.d.rut", BTreeMap::new())
            .err()
            .unwrap_or_else(|| panic!("{src} must refuse"));
        assert!(
            err.contains("a surface const is a FLOAT LITERAL (f64, `inf`/`-inf` allowed)"),
            "{src}: the error names the law: {err}"
        );
        assert!(
            err.contains("the surface computes nothing"),
            "{src}: the error names the no-compute clause: {err}"
        );
        assert!(
            err.contains(lead) && err.contains("t.d.rut"),
            "{src}: the error names the offender and the file: {err}"
        );
    }
}

#[test]
fn the_old_let_head_refuses_at_parse_naming_pub_const() {
    // the surface's one const spelling is `pub const`; the old `pub let`
    // head is a hard parse error naming the fix — no surface keeps it
    let err = Pkg::host_surface("t", "pub let PI: f64 = 3.14;\n", "t.d.rut", BTreeMap::new())
        .err()
        .unwrap_or_else(|| panic!("`pub let` does not parse"));
    assert!(
        err.contains("`pub const`"),
        "the one diagnostic names the surface spelling: {err}"
    );
}

#[test]
fn inf_literals_in_impl_code_compile_and_run() {
    // the ident fold is not decl-only: a tiny `entry fn main` USING
    // `inf`/`-inf` (annotated and bare — the literal carries f64
    // always, no f32-default question opens) compiles and runs
    let src = concat!(
        "entry fn main() -> i64 {\n",
        "    let a: f64 = inf;\n",
        "    let b = -inf;\n",
        "    if (a > 1.7976931348623157e308f64 && b < -1.7976931348623157e308f64) {\n",
        "        return 5;\n",
        "    }\n",
        "    return 0;\n",
        "}\n",
    );
    let out = compiled("main", src);
    assert!(
        out.diags.is_empty(),
        "{:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let flat = rut_core::link::flatten(
        rut_core::binary::decode(&rut_core::binary::encode(
            out.program.as_ref().expect("linked"),
        ))
        .expect("decode"),
    );
    rut_vm::verify::verify(&flat).expect("verify");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits::default())
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("boot");
    let got: i64 = vm.call("main", ()).expect("run");
    assert_eq!(got, 5, "-inf computes below every finite at runtime");
}

#[test]
fn nan_literal_compiles_and_runs() {
    // `nan` is the f64 NaN literal in expression position: `x != x`
    // is the IEEE NaN identity, and `-nan` is ordinary negation
    let src = concat!(
        "entry fn main() -> i64 {\n",
        "    let x = nan;\n",
        "    let y = -nan;\n",
        "    if (x != x && y != y) {\n",
        "        return 7;\n",
        "    }\n",
        "    return 0;\n",
        "}\n",
    );
    let out = compiled("main", src);
    assert!(
        out.diags.is_empty(),
        "{:?}",
        out.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );
    let flat = rut_core::link::flatten(
        rut_core::binary::decode(&rut_core::binary::encode(
            out.program.as_ref().expect("linked"),
        ))
        .expect("decode"),
    );
    rut_vm::verify::verify(&flat).expect("verify");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(rut_vm::interp::Limits::default())
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("boot");
    let got: i64 = vm.call("main", ()).expect("run");
    assert_eq!(got, 7, "NaN is not equal to itself at runtime");
}

#[test]
fn one_const_one_name_across_the_whole_pkg() {
    // the rows bind BARE at the pkg's root, so a name folds ONCE: a
    // second `let` of an already-folded name — in the same module or
    // a sibling — is the loud refusal
    let Err(err) = Pkg::host_surface(
        "h",
        "pub const PI: f64 = 3.141592653589793;\npub const PI: f64 = 3.14;\n",
        "h.d.rut",
        BTreeMap::new(),
    ) else {
        panic!("the duplicate refuses");
    };
    assert!(
        err.contains("PI") && err.contains("one const, one name"),
        "the refusal names the const and the law: {err}"
    );
    // across sibling modules: the root and a mounted child both
    // spelling `PI` refuse the same way
    let mut children = BTreeMap::new();
    children.insert(
        "net".to_string(),
        rut_driver::ModSource {
            path: "net".to_string(),
            vis: rut_ast::Vis::Pub,
            text: "pub const PI: f64 = 3.141592653589793;\n".to_string(),
            file: "mod.d.rut".to_string(),
        },
    );
    let Err(err) = Pkg::host_surface(
        "h",
        "pub mod net;\npub const PI: f64 = 3.141592653589793;\n",
        "h.d.rut",
        children,
    ) else {
        panic!("the sibling duplicate refuses");
    };
    assert!(
        err.contains("net/mod.d.rut") && err.contains("one const, one name"),
        "the refusal names the second site and the law: {err}"
    );
}
