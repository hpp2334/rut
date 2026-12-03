// the async/await landing: the legality diagnostics and the
// open-surface story. Every pinned message is the contract; the
// no-launcher mode proves ruling 8 (users may write their own
// launchers — the engine knows none of these names).

use std::collections::BTreeMap;

use rut_driver::Mode;

fn graph_diags(src: &str) -> Vec<rut_lexer::diag::Diag> {
    let program = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
    )
    .expect("the async pair walks")
    .pkgs()
    .iter()
    .cloned()
    .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
    .pkg(
        rut_driver::Pkg::builder("app", src, Mode::Impl)
            .manifest(rut_driver::Manifest::lib("app", &["futures"]))
            .build(),
    )
    .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .entrypoint("app")
        .build()
        .compile()
        .unwrap();
    compiled.graph.diags
}

fn diags_of(src: &str) -> Vec<String> {
    graph_diags(src).iter().map(|d| d.msg.clone()).collect()
}

fn one_diag(src: &str) -> String {
    let d = diags_of(src);
    assert_eq!(d.len(), 1, "expected exactly one diagnostic, got {d:?}");
    d[0].clone()
}

#[test]
fn await_outside_an_async_fn_diagnoses() {
    let msg = one_diag(
        r#"
use futures::sleep;

entry fn main() -> nil {
    await sleep(5);
}
"#,
    );
    assert!(msg.contains("`await` outside an async fn"), "got: {msg}");
}

#[test]
fn await_on_a_non_future_diagnoses() {
    let msg = one_diag(
        r#"
async fn work() -> nil {
    await 7;
}

entry fn main() -> nil {
    work();
}
"#,
    );
    assert!(msg.contains("`await` needs a Future"), "got: {msg}");
    assert!(msg.contains("i32"), "got: {msg}");
}

#[test]
fn await_on_a_user_type_diagnoses() {
    // futures are engine-minted only: awaiting a user class value
    // diagnoses with the frame law — the record is a raw frame type
    // that cannot surface, and the awaitable is the async CALL's
    // `Future<T>`, never the argument
    let msg = one_diag(
        r#"
class NotWoven {
    n: i32 = 0;
}

async fn work(f: NotWoven) -> nil {
    await f;
}

entry fn main() -> nil {
    work(NotWoven { });
}
"#,
    );
    assert!(
        msg.contains("`await` needs a `Future<..>`")
            && msg.contains("`NotWoven` is a raw frame type and cannot surface anymore")
            && msg.contains("the call's `Future<T>` is the awaitable"),
        "got: {msg}"
    );
}

#[test]
fn await_on_the_receipt_diagnoses_with_the_join_law() {
    let msg = one_diag(
        r#"
use futures::{ launch_future, LaunchedFutureHandle };

async fn work() -> nil { }

async fn awaiter(h: LaunchedFutureHandle<nil>) -> nil {
    await h;
}

entry fn main() -> nil {
    awaiter(launch_future(work()));
}
"#,
    );
    assert!(
        msg.contains("cannot `await` a LaunchedFutureHandle")
            && msg.contains("cannot be re-launched"),
        "got: {msg}"
    );
}

#[test]
fn relaunching_the_receipt_is_a_type_error() {
    // ruling 6: `launch_future(launch_future(f))` — the receipt is not
    // a Future; the arrow fails to type, never a runtime check
    let msg = one_diag(
        r#"
use futures::launch_future;

async fn work() -> nil { }

entry fn main() -> nil {
    launch_future(launch_future(work()));
}
"#,
    );
    assert!(
        msg.contains("cannot infer type parameter `T` of `launch_future`"),
        "got: {msg}"
    );
}

#[test]
fn an_async_fn_never_spells_the_cx_parameter() {
    // the resume context is INJECTED as `cx` — a spelled parameter of
    // that name diagnoses (the parameter list carries ordinary values);
    // the refusal is a declaration-level law, so it sits at the
    // declaration's span, never at the call that reached it
    let src = r#"
async fn work(cx: i32) -> nil { }

entry fn main() -> nil {
    work(7);
}
"#;
    let ds = graph_diags(src);
    assert_eq!(ds.len(), 1, "expected exactly one diagnostic, got {ds:?}");
    assert!(
        ds[0]
            .msg
            .contains("an async fn's parameters are ordinary values")
            && ds[0]
                .msg
                .contains("the resume context is injected as `cx`, never spelled"),
        "got: {ds:?}"
    );
    // at the declaration's span — the parameter rides the decl
    let needle = "async fn work(cx: i32) -> nil { }";
    let lo = src.find(needle).expect("the declaration") as u32;
    let hi = lo + needle.len() as u32;
    assert!(
        ds[0].span.lo >= lo && ds[0].span.hi <= hi,
        "the refusal must sit at the declaration: {:?} vs {lo}..{hi}",
        ds[0].span
    );
}

#[test]
fn runcontext_has_no_other_members() {
    let msg = one_diag(
        r#"
use core::{ RunContext };

async fn work() -> nil {
    let x = cx.bogus();
}

entry fn main() -> nil {
    work();
}
"#,
    );
    assert!(
        msg.contains("`RunContext` has no method `bogus`"),
        "got: {msg}"
    );
}

// ---- law 2: a declaration-level refusal fires at the declaration,
// call or no call. The two weave refusals sit at fn registration now,
// and an async METHOD is refused dead like a called one.

#[test]
fn a_generic_async_fn_refuses_at_its_declaration() {
    // the weave's generic refusal lives at registration now: a generic
    // async fn refuses whether or not anything ever calls it
    let src = "async fn g<T>(x: T) -> T { return x; }\n\
               entry fn main() -> nil { }\n";
    let ds = graph_diags(src);
    assert_eq!(ds.len(), 1, "expected exactly one diagnostic, got {ds:?}");
    assert!(
        ds[0]
            .msg
            .contains("generic async fns are not woven in this build"),
        "got: {ds:?}"
    );
    // at the declaration's span
    let needle = "async fn g<T>(x: T) -> T { return x; }";
    let lo = src.find(needle).expect("the declaration") as u32;
    let hi = lo + needle.len() as u32;
    assert!(
        ds[0].span.lo >= lo && ds[0].span.hi <= hi,
        "the refusal must sit at the declaration: {:?} vs {lo}..{hi}",
        ds[0].span
    );
}

#[test]
fn a_spelled_cx_parameter_refuses_at_its_declaration() {
    // the spelled-`cx` law needs no call site: the fn below is
    // call-site-shaped (a trait-object parameter — no root reaches it
    // uncalled) and refused all the same, at registration
    let src = "interface Num { fn m(self) -> i32; }\n\
               class WI(i32);\n\
               impl WI { pub fn m(self) -> i32 { return self.inner; } }\n\
               async fn work(cx: Num) -> nil { }\n\
               entry fn main() { }\n";
    let ds = graph_diags(src);
    assert_eq!(ds.len(), 1, "expected exactly one diagnostic, got {ds:?}");
    assert!(
        ds[0]
            .msg
            .contains("an async fn's parameters are ordinary values")
            && ds[0]
                .msg
                .contains("the resume context is injected as `cx`, never spelled"),
        "got: {ds:?}"
    );
    // at the declaration's span — the parameter rides the decl
    let needle = "async fn work(cx: Num) -> nil { }";
    let lo = src.find(needle).expect("the declaration") as u32;
    let hi = lo + needle.len() as u32;
    assert!(
        ds[0].span.lo >= lo && ds[0].span.hi <= hi,
        "the refusal must sit at the declaration: {:?} vs {lo}..{hi}",
        ds[0].span
    );
}

#[test]
fn a_dead_async_method_refuses_at_its_declaration() {
    // law 3: an async METHOD is refused, dead or called — the private
    // method below is no root-skipped body anymore, so the compile
    // lane's own refusal fires without a call site
    let src = "class Wob { n: i32 }\n\
               impl Wob {\n\
               \x20   async fn tick(self) -> nil { }\n\
               }\n\
               entry fn main() -> nil { }\n";
    let ds = graph_diags(src);
    assert_eq!(ds.len(), 1, "expected exactly one diagnostic, got {ds:?}");
    assert!(
        ds[0]
            .msg
            .contains("async methods are not woven in this build"),
        "got: {ds:?}"
    );
    // at the declaration's span
    let needle = "async fn tick(self) -> nil { }";
    let lo = src.find(needle).expect("the declaration") as u32;
    let hi = lo + needle.len() as u32;
    assert!(
        ds[0].span.lo >= lo && ds[0].span.hi <= hi,
        "the refusal must sit at the declaration: {:?} vs {lo}..{hi}",
        ds[0].span
    );
}

#[test]
fn a_dead_pub_async_method_refuses_at_its_declaration() {
    // the pub half: an exported async method roots eagerly — for the
    // refusal only (the surface rows still carry no async method)
    let src = "class Wob { n: i32 }\n\
               impl Wob {\n\
               \x20   pub async fn tick(self) -> nil { }\n\
               }\n\
               entry fn main() -> nil { }\n";
    let ds = graph_diags(src);
    assert_eq!(ds.len(), 1, "expected exactly one diagnostic, got {ds:?}");
    assert!(
        ds[0]
            .msg
            .contains("async methods are not woven in this build"),
        "got: {ds:?}"
    );
    // at the declaration's span
    let needle = "pub async fn tick(self) -> nil { }";
    let lo = src.find(needle).expect("the declaration") as u32;
    let hi = lo + needle.len() as u32;
    assert!(
        ds[0].span.lo >= lo && ds[0].span.hi <= hi,
        "the refusal must sit at the declaration: {:?} vs {lo}..{hi}",
        ds[0].span
    );
}

// ---- the open surface: users may write their own launchers ----

#[test]
fn a_user_launcher_over_the_same_future_surface() {
    // a minimal private launcher, typed by the SAME core surface: the
    // engine's standard set is untouched, the receipt is a user class,
    // and the driving API is the engine half the user's row binds to
    let engine = rut_driver::Pkg::host_surface(
        "my_engine",
        include_str!("../../../rut/async_host/src/engine.d.rut"),
        "engine.d.rut",
        BTreeMap::new(),
    )
    .expect("engine surface")
    .build();
    let src = r#"
use core::{ Future };
use my_engine::{ __launch };

class MyHandle {
    f: ?Future<nil>;
}

fn launch(f: Future<nil>) -> MyHandle {
    __launch(opaque(f));
    return MyHandle { f: f };
}

async fn tick() -> nil { }

entry fn main() -> nil {
    launch(tick());
}
"#;
    let compiled = rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(engine)
                .pkg(
                    rut_driver::Pkg::builder("app", src, Mode::Impl)
                        .manifest(rut_driver::Manifest::lib("app", &["my_engine"]))
                        .build(),
                )
                .build(),
        )
        .entrypoint("app")
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {:?}",
        compiled.graph.diags
    );
}

/// The element-erased `Future<T>` class row must keep its element's
/// optionality: `Future<(u32, ?str)>` is NOT `Future<(u32, str)>`.
/// Name text collapses a boot optional into its element, so the
/// instantiation identity is the ledger `(owner, decl, args)` — compared
/// structurally. The nullable answer must not compile into the
/// non-nullable parameter (the collapsed form used to compile and then
/// abort at runtime on `nil.len()`).
#[test]
fn nullable_future_answer_does_not_widen_to_non_nullable() {
    let ds = diags_of(
        r#"
use core::{ Future };
use futures::{ select_all, completer, Completer, launch_future };

async fn drive_plain(f: Future<(u32, str)>) -> i32 {
    let v = await f;
    return v.1.len();
}

entry fn main() -> nil {
    let (fa, da) = completer<?str>();
    let s = select_all([fa]);
    launch_future(drive_plain(s));
    let ok = da.resolve(nil);
}
"#,
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`Future<(u32, ?str)>`")
                && d.contains("`Future<(u32, str)>` expected")),
        "the nullable element is distinct from the non-nullable one: {ds:?}"
    );
}

/// The positive control: the matching nullable parameter compiles.
#[test]
fn nullable_future_answer_matches_its_own_element() {
    let ds = diags_of(
        r#"
use core::{ Future };
use futures::{ select_all, completer, Completer, launch_future };

async fn drive_nullable(f: Future<(u32, ?str)>) -> i32 {
    let v = await f;
    if (v.1 == nil) { return 0; }
    return 1;
}

entry fn main() -> nil {
    let (fa, da) = completer<?str>();
    let s = select_all([fa]);
    launch_future(drive_nullable(s));
    let ok = da.resolve(nil);
}
"#,
    );
    assert!(ds.is_empty(), "matching nullability compiles: {ds:?}");
}
