//! The core lockstep gate: `rut/core/core.d.rut` is the
//! declarative form of the compiler's prelude surface
//! (`rut_core::binary::Surface::core`), and the two must agree — same
//! engine builtin types, same engine-woven builtins, same
//! compiler-lowered functions. The whole prelude is `builtin` (the
//! engine implements it): core declares NO `host`
//! surface — that is exclusively the embedder's. The file's own contract
//! says the surface is kept TRUE to the implementation; this test makes
//! it enforced, not aspirational.

use rut_ast::parser::{parse_with_recover, Mode};
use rut_ast::{ExprRef, ItemRef, Linkage, Lit, MethodRef};

const CORE_DECL: &str = include_str!("../../../rut/core/src/core.d.rut");

/// The collected core-decl name surfaces, for the lockstep assertions.
type DeclSurfaces = (
    Vec<(String, bool)>,
    Vec<(String, bool)>,
    Vec<String>,
    Vec<(String, Vec<String>)>,
    Vec<(String, String, u64)>,
);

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

/// The names core.d.rut declares: (builtin fns, builtin types, plain
/// traits) + the numeric-method table (prim → method names) the
/// integer primitives declare on their OWN `builtin primitive` bodies.
/// The fn/type name lists carry each decl's ambient bit (`true` —
/// `prelude builtin`, `false` — `pub builtin`) so the lockstep can
/// check VISIBILITY AGREEMENT against `Surface::core`'s rows. The
/// `int_prims` set (the numeric table's receivers, derived from the
/// surface) routes a primitive body to the numeric comparison;
/// `str`/`bytes` stay doc-surface.
fn declared_names(int_prims: &std::collections::BTreeSet<String>) -> DeclSurfaces {
    let doc = parse_with_recover(CORE_DECL.to_string(), Mode::Decl);
    assert!(
        doc.ast().is_clean(),
        "core.d.rut must parse cleanly: {:?}",
        doc.ast().errors()
    );
    let ast = doc.ast();
    let mut builtin_fns = Vec::new();
    let mut builtin_types = Vec::new();
    let mut plain_ifaces = Vec::new();
    let mut prim_methods = Vec::new();
    let mut core_consts = Vec::new();
    for it in ast.root().items(ast) {
        match it {
            ItemRef::Fn(h) => {
                let d = h.get(ast);
                assert!(
                    matches!(d.linkage(), Linkage::Builtin { .. }),
                    "the prelude's fns are all engine-lowered"
                );
                assert!(
                    d.generics.is_empty() || !matches!(d.linkage(), Linkage::Host),
                    "crossing signatures are concrete"
                );
                let ambient = matches!(d.linkage(), Linkage::Builtin { ambient: true });
                builtin_fns.push((ast.name(d.name.ident).to_string(), ambient));
            }
            ItemRef::Class(h) => {
                let d = h.get(ast);
                let n = ast.name(d.name.ident).to_string();
                // `str`/`bytes` are language primitives — their
                // member contracts are doc surface, not registered natives
                if !rut_ast::parser::is_primitive_ty(&n) {
                    builtin_types.push((n, d.ambient()));
                }
            }
            ItemRef::Primitive(h) => {
                let d = h.get(ast);
                let n = ast.name(d.name.ident).to_string();
                if int_prims.contains(&n) {
                    // the integer width declares its numeric methods on
                    // its OWN body — the rows ride the native_impls
                    // comparison
                    let names = d
                        .members
                        .iter()
                        .filter_map(|&m| match m {
                            MethodRef::Method(mh) => {
                                Some(ast.name(mh.get(ast).name.ident).to_string())
                            }
                            MethodRef::Error(_) => None,
                        })
                        .collect();
                    prim_methods.push((n, names));
                } else if rut_ast::parser::is_primitive_ty(&n) {
                    // `str`/`bytes` are language primitives — their
                    // member contracts are doc surface, not registered
                    // natives (exactly that pair: any other
                    // primitive-named body would silently duck the
                    // numeric comparison)
                    assert!(
                        n == "str" || n == "bytes",
                        "a primitive body outside the numeric table must be the doc-surface pair, got {n}"
                    );
                } else {
                    builtin_types.push((n, d.ambient()));
                }
            }
            ItemRef::Interface(h) => {
                plain_ifaces.push(ast.name(h.get(ast).name.ident).to_string());
            }
            // core's declared consts: `pub const NAN: f64 = nan;` —
            // the surface-const law's declaration form. The lockstep
            // compares `(name, type, bits)` against `Surface::core`'s
            // const rows.
            ItemRef::ModuleConst(h) => {
                let mc = h.get(ast);
                let name = ast.name(mc.name.ident).to_string();
                let ty = mc
                    .ty
                    .map(|t| match t {
                        rut_ast::TyRef::Path(th) => th
                            .get(ast)
                            .segs
                            .iter()
                            .map(|s| ast.name(s.name.ident))
                            .collect::<Vec<_>>()
                            .join("::"),
                        _ => "<nested>".to_string(),
                    })
                    // an unannotated const infers off its float literal
                    .unwrap_or_else(|| "f64".to_string());
                let bits = match mc.init {
                    ExprRef::Lit(lh) => match &lh.get(ast).lit {
                        Lit::Float(b, _) => *b,
                        l => panic!("core's const is a float literal, got {l:?}"),
                    },
                    e => panic!("core's const is a float literal, got {e:?}"),
                };
                core_consts.push((name, ty, bits));
            }
            // `host fn`/`host struct` are the embedder's surface — a
            // toolchain decl file may not spell them
            other => panic!("core declares an embedder surface item: {other:?}"),
        }
    }
    (
        builtin_fns,
        builtin_types,
        plain_ifaces,
        prim_methods,
        core_consts,
    )
}

#[test]
fn core_decl_matches_the_compilers_surface() {
    let surface = rut_core::binary::Surface::core();
    // the numeric table's receivers, by name — the ONE set that routes
    // a primitive body to the native_impls comparison
    let prim_name = |t: rut_core::types::TypeId| -> String {
        use rut_core::types::*;
        match t {
            TY_I8 => "i8",
            TY_I16 => "i16",
            TY_I32 => "i32",
            TY_I64 => "i64",
            TY_U8 => "u8",
            TY_U16 => "u16",
            TY_U32 => "u32",
            TY_U64 => "u64",
            _ => panic!("non-int prim in native_impls: {t:?}"),
        }
        .to_string()
    };
    let int_prims: std::collections::BTreeSet<String> = surface
        .native_impls
        .iter()
        .map(|(t, _, _)| prim_name(*t))
        .collect();
    let (builtin_fns, builtin_types, plain_ifaces, prim_methods, decl_consts) =
        declared_names(&int_prims);

    // builtin types: the decl's `builtin` decls are exactly the native
    // types — name AND ambient bit (the decl spelling vs the row)
    let mut decl_types = builtin_types;
    decl_types.sort();
    let mut surf_types: Vec<(String, bool)> = surface
        .native_types
        .iter()
        .map(|(n, _, a)| (surface.names.name(*n).to_string(), *a))
        .collect();
    surf_types.sort();
    assert_eq!(
        decl_types, surf_types,
        "core.d.rut builtin decls == Surface::core native_types"
    );

    // the trait ERA is gone (the structural-interfaces fork): the decl
    // carries no trait rows, the surface registers no native traits
    // (the row kind is deleted), and the prelude declares no
    // `interface` either — the library form lives in packages
    // (JsonSerialize in json, IntoFlow in flow)
    assert!(
        surface.ifaces.is_empty(),
        "the native trait row kind is gone — Surface::core crosses no interfaces"
    );
    assert!(
        plain_ifaces.is_empty(),
        "no plain `interface` in the prelude (the library form lives in packages — JsonSerialize in json)"
    );

    // functions: the decl's builtin fns are exactly the compiler-lowered
    // native fns (name AND ambient bit) — all of them
    // (own/downcast/panic/str/bytes — `assert` left the surface: it is
    // plain rut code over `panic` now, pinned by tests/ambient.rs; the
    // bare spelling is an ordinary unknown name)
    let mut decl_fns = builtin_fns;
    decl_fns.sort();
    let mut surf_fns: Vec<(String, bool)> = surface
        .native_fns
        .iter()
        .map(|(n, a)| (surface.names.name(*n).to_string(), *a))
        .collect();
    surf_fns.sort();
    assert_eq!(
        decl_fns, surf_fns,
        "core.d.rut builtin fns == Surface::core native_fns"
    );

    // numeric methods: the decl's integer primitive bodies carry
    // exactly the numeric-method table — same prims, same method
    // names per prim
    //
    let mut decl_impls: Vec<(String, Vec<String>)> = prim_methods;
    for (_, ms) in &mut decl_impls {
        ms.sort();
    }
    decl_impls.sort();
    let mut by_prim: std::collections::BTreeMap<String, Vec<String>> = Default::default();
    for (t, n, _) in &surface.native_impls {
        by_prim
            .entry(prim_name(*t))
            .or_default()
            .push(surface.names.name(*n).to_string());
    }
    let surf_impls: Vec<(String, Vec<String>)> = by_prim
        .into_iter()
        .map(|(p, mut ms)| {
            ms.sort();
            (p, ms)
        })
        .collect();
    assert_eq!(
        decl_impls, surf_impls,
        "core.d.rut primitive bodies == Surface::core native_impls"
    );

    // consts: `NAN` is core's one const — the decl's `pub const`
    // rows are exactly Surface::core's consts, name + type + bits
    let mut decl_consts = decl_consts;
    decl_consts.sort();
    let mut surf_consts: Vec<(String, String, u64)> = surface
        .consts
        .iter()
        .map(|c| {
            assert_eq!(c.ty, rut_core::types::TY_F64, "core's const is f64");
            (
                surface.names.name(c.name).to_string(),
                "f64".to_string(),
                c.bits,
            )
        })
        .collect();
    surf_consts.sort();
    assert_eq!(
        decl_consts, surf_consts,
        "core.d.rut consts == Surface::core consts"
    );
    assert_eq!(surf_consts.len(), 1, "core's consts are exactly [NAN]");
    assert_eq!(surf_consts[0].2, f64::NAN.to_bits());
}

#[test]
fn retired_names_are_ordinary_unknown_names() {
    // `Option` retired in v1.1: the name is an ordinary identifier now,
    // with or without the use statement — a bare spelling falls to the
    // plain unknown-name diagnostic, exactly like a never-existing
    // name. (The LIVE builtin names are ambient now —
    // builtin-surface — see tests/ambient.rs.) The use-spelled shape is
    // the validated-must-bind law's (plan10 phase 2): a leaf that binds
    // nothing errors AT THE USE LINE — the ordinary nothing-binds
    // message, no retired-name special case anywhere.
    let out = compiled(
        "app_main",
        "entry fn main() -> i32 { let x = Option.some(1); return 0; }\n",
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("unknown name `Option`")),
        "diags: {:?}",
        out.diags
    );

    let out = compiled(
        "app_main",
        "use core::{ Option };\n\
                 entry fn main() -> i32 { let x = Option.some(1); return 0; }\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("`Option` is not part of `core`'s exported surface")),
        "diags: {:?}",
        out.diags
    );
}

#[test]
fn string_join_is_not_part_of_cores_surface() {
    // the free fn is gone: `string_join` is not an export, so a use
    // that names it is refused at the use line itself (the
    // validated-must-bind law)
    let out = compiled(
        "app_main",
        "use core::{ string_join };\n\
         entry fn main() -> i32 { return 0; }\n",
    );
    assert!(
        out.diags.iter().any(|d| d
            .msg
            .contains("`string_join` is not part of `core`'s exported surface")),
        "diags: {:?}",
        out.diags
    );
}

/// `assert` left the core surface (the builtin's removal): it is plain
/// rut code the business writes over `panic`. The law that outlives the
/// removal table's deletion: a module's own `fn assert` resolves,
/// compiles, and works (a failing condition traps with the given
/// message through the user fn's `panic`), while the bare unresolved
/// spelling is an ordinary unknown function.
fn compile_with_core(src: &str) -> rut_driver::GraphOutput {
    compiled("app_main", src)
}

fn vm_for(src: &str) -> rut_vm::interp::Vm {
    let out = compile_with_core(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

#[test]
fn own_assert_helper_still_resolves() {
    // the helper compiles and answers at run time: a failing condition
    // traps with the CALLER's message, kind `Panic` (the user fn's
    // abort — there is no `Assert` trap kind anymore). The gated
    // `panic` rides the file's use (the ambient-vocabulary law)
    let err = vm_for(
        "use core::{ panic };\n\
         fn assert(c: bool, m: str) { if (!c) { panic(m); } }\n\
         fn check(total: i32) { assert(total == 42, \"checksum failed\"); }\n\
         entry fn main() -> i32 { check(7); return 0; }\n",
    )
    .call::<_, i32>("main", ())
    .expect_err("the failing assert must trap");
    assert_eq!(err.kind, rut_vm::TrapKind::Panic);
    assert_eq!(err.msg, "checksum failed");

    // the passing side stays silent
    let v = vm_for(
        "use core::{ panic };\n\
         fn assert(c: bool, m: str) { if (!c) { panic(m); } }\n\
         entry fn main() -> i32 { assert(1 == 1, \"never\"); return 5; }\n",
    )
    .call::<_, i32>("main", ())
    .expect("run");
    assert_eq!(v, 5);
}

/// The unresolved bare spelling — NO local helper — is an ordinary
/// unknown function, exactly like a never-existing name.
#[test]
fn unresolved_assert_is_an_ordinary_unknown_fn() {
    let out = compile_with_core("entry fn main() -> i32 { assert(1 == 1, \"fine\"); return 0; }\n");
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("unknown function `assert`")),
        "the bare assert miss carries the plain unknown-fn diag: {:?}",
        out.diags
    );
    assert!(
        out.program.is_none(),
        "the unresolved spelling must not compile"
    );
}

/// The numeric-conversion CALL spellings (`i32(x)` …) retired with the
/// `as` cast: the names are ordinary identifiers now, and the call
/// falls to the plain unknown-function diagnostic (pinned: `i32` is a
/// type, never a fn).
#[test]
fn numeric_conversion_call_is_an_ordinary_unknown_fn() {
    let out = compile_with_core("entry fn main() -> i32 { return i32(5); }\n");
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("unknown function `i32`")),
        "i32(x) falls to the plain unknown-fn diag: {:?}",
        out.diags
    );
    assert!(
        out.program.is_none(),
        "the unresolved spelling must not compile"
    );
}

/// Twin of the assert pin: a module's OWN
/// `StrBuf`-named class resolves, compiles, and works — retired names
/// are ordinary identifiers, so a user type may take the retired name.
#[test]
fn own_strbuf_named_type_still_resolves() {
    let out = compile_with_core(
        "class StrBuf {\n    n: i32;\n}\n\
         impl StrBuf {\n    pub fn new() -> Self { return Self { n: 0 }; }\n\
         \x20   pub fn push(self, k: i32) { self.n += k; }\n\
         \x20   pub fn len(self) -> i32 { return self.n; }\n}\n\
         entry fn main() -> i32 { let b = StrBuf::new(); b.push(4); return b.len(); }\n",
    );
    assert!(
        out.diags.is_empty(),
        "{:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    let flat = rut_core::link::flatten(out.program.expect("linked program"));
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
    assert_eq!(vm.call::<_, i32>("main", ()).expect("run"), 4);
}

/// VISIBILITY AGREEMENT, spelled out per row: each decl's
/// `Linkage::Builtin { ambient }` matches the ambient bit on its
/// `Surface::core()` row (checked set-wise by the lockstep above); this
/// pin fixes the phase's intent — the gated native types are the
/// opt-in snapshot family (`StackTrace` WITH `capture_stacktrace`),
/// `Weak`, `DisposalContext`, and the closed async pair
/// (`Future`/`RunContext`), and EVERY fn row is gated
/// (`pub builtin` — the ambient-vocabulary law: ambient is vocabulary,
/// gated `pub` is action; the codec family
/// `encode_utf8`/`decode_utf8`/`decode_utf8_lossy`, `panic`,
/// `capture_stacktrace`), and the interface table is
/// EMPTY (the prelude crosses no library interface). A future row
/// flips only with a deliberate test update.
#[test]
fn the_gated_rows_are_the_action_family() {
    let surface = rut_core::binary::Surface::core();
    for (name, _, ambient) in &surface.native_types {
        let expected = matches!(
            surface.names.name(*name),
            "StackTrace" | "Weak" | "DisposalContext" | "Future" | "RunContext"
        );
        assert_eq!(
            !*ambient,
            expected,
            "native type `{}`: ambient bit",
            surface.names.name(*name)
        );
    }
    assert!(
        surface.ifaces.is_empty(),
        "the prelude crosses no interfaces (the row kind is a library concern)"
    );
    for (name, ambient) in &surface.native_fns {
        assert!(
            !*ambient,
            "native fn `{}`: every core fn is gated (the ambient-vocabulary law)",
            surface.names.name(*name)
        );
    }
}
