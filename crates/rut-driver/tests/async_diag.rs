// the async/await landing: the legality diagnostics and the
// open-surface story. Every pinned message is the contract; the
// no-launcher mode proves ruling 8 (users may write their own
// launchers — the engine knows none of these names).

fn graph_diags(src: &str) -> Vec<rut_ast::lexer::diag::Diag> {
    let program = rut_native::dir_pkgs(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rut/futures"),
    )
    .expect("the async pair walks")
    .pkgs()
    .iter()
    .cloned()
    .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
    .pkg(
        rut_driver::Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", &["futures"]))
            .build(),
    )
    .root("app")
    .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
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
import { sleep } from "futures";

offer function main() -> nil {
    await sleep(5);
}
"#,
    );
    assert!(
        msg.contains("`await` outside an async function"),
        "got: {msg}"
    );
}

#[test]
fn await_on_a_non_future_diagnoses() {
    let msg = one_diag(
        r#"
async function work() -> nil {
    await 7;
}

offer function main() -> nil {
    work();
}
"#,
    );
    assert!(msg.contains("`await` needs a Future"), "got: {msg}");
    assert!(msg.contains("i32"), "got: {msg}");
}

#[test]
fn await_on_a_user_type_diagnoses() {
    // futures are engine-minted only: awaiting a user struct value
    // diagnoses with the plain not-a-Future verdict. The kind law
    // (the frame family is `TyKind::AsyncFrame`, never a record's
    // name) — a user struct is a `Struct`, not a raw frame, so the
    // frame-law message belongs to the engine's own rows alone; no
    // source spelling can reach it (`#` is unspellable)
    let msg = one_diag(
        r#"
struct NotWoven {
    n: i32 = 0;
}

async function work(f: NotWoven) -> nil {
    await f;
}

offer function main() -> nil {
    work(NotWoven { });
}
"#,
    );
    assert!(
        msg.contains("`await` needs a Future") && msg.contains("`NotWoven` is not one"),
        "got: {msg}"
    );
}

#[test]
fn await_on_the_receipt_diagnoses_with_the_join_law() {
    let msg = one_diag(
        r#"
import { launch_future, LaunchedFutureHandle } from "futures";

async function work() -> nil { }

async function awaiter(h: LaunchedFutureHandle<nil>) -> nil {
    await h;
}

offer function main() -> nil {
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
import { launch_future } from "futures";

async function work() -> nil { }

offer function main() -> nil {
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
fn an_async_fn_parameter_named_cx_is_an_ordinary_value() {
    // law 2: no binding is injected into an async body — `cx` is an
    // ordinary free name, and an async fn parameter may be called `cx`
    let src = r#"
async function work(cx: i32) -> i32 { return cx + 1; }

offer function main() -> nil {
    work(7);
}
"#;
    let ds = graph_diags(src);
    assert!(
        ds.is_empty(),
        "an async fn parameter named `cx` is an ordinary value: {ds:?}"
    );
}

#[test]
fn an_async_body_has_no_cx_binding() {
    // `cx` is an ordinary free name — inside an async body it resolves
    // like any other unbound identifier, and the miss is the ordinary
    // unknown-name diagnostic, not a coined cx message
    let with_cx = one_diag(
        r#"
async function work() -> nil {
    let x = cx.bogus();
}

offer function main() -> nil {
    work();
}
"#,
    );
    let with_other = one_diag(
        r#"
async function work() -> nil {
    let x = nosuchname.bogus();
}

offer function main() -> nil {
    work();
}
"#,
    );
    let cx_named = with_cx.replace("cx", "nosuchname");
    assert_eq!(
        cx_named, with_other,
        "the miss is the ordinary unknown-name diag"
    );
}

#[test]
fn use_builtin_run_context_is_an_unknown_import() {
    // the RunContext type is gone from builtin's surface — the import
    // misses exactly like any other name builtin never declared, and
    // no message is coined for it
    let run_context =
        one_diag("import { RunContext } from \"builtin\";\noffer function main() -> nil { }\n");
    let no_such =
        one_diag("import { ZzNoSuch } from \"builtin\";\noffer function main() -> nil { }\n");
    assert_eq!(
        run_context.replace("RunContext", "ZzNoSuch"),
        no_such,
        "the import miss is the ordinary unknown-import diag"
    );
}

// ---- law 2: a declaration-level refusal fires at the declaration,
// call or no call. The generic refusal sits at fn registration now,
// and an async METHOD is refused dead like a called one.

#[test]
fn a_generic_async_fn_refuses_at_its_declaration() {
    // the weave's generic refusal lives at registration now: a generic
    // async fn refuses whether or not anything ever calls it
    let src = "async function g<T>(x: T) -> T { return x; }\n\
               offer function main() -> nil { }\n";
    let ds = graph_diags(src);
    assert_eq!(ds.len(), 1, "expected exactly one diagnostic, got {ds:?}");
    assert!(
        ds[0]
            .msg
            .contains("generic async functions are not woven in this build"),
        "got: {ds:?}"
    );
    // at the declaration's span
    let needle = "async function g<T>(x: T) -> T { return x; }";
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
    let src = "struct Wob { n: i32 ;\n\n               \x20   async function tick(self) -> nil { }\n               }\n                              offer function main() -> nil { }\n";
    let ds = graph_diags(src);
    assert_eq!(ds.len(), 1, "expected exactly one diagnostic, got {ds:?}");
    assert!(
        ds[0]
            .msg
            .contains("async methods are not woven in this build"),
        "got: {ds:?}"
    );
    // at the declaration's span
    let needle = "async function tick(self) -> nil { }";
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
    let src = "struct Wob { n: i32 ;\n\n               \x20   public async function tick(self) -> nil { }\n               }\n                              offer function main() -> nil { }\n";
    let ds = graph_diags(src);
    assert_eq!(ds.len(), 1, "expected exactly one diagnostic, got {ds:?}");
    assert!(
        ds[0]
            .msg
            .contains("async methods are not woven in this build"),
        "got: {ds:?}"
    );
    // at the declaration's span
    let needle = "public async function tick(self) -> nil { }";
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
    // engine's standard set is untouched, the receipt is a user struct,
    // and the driving API is the engine half the user's row binds to
    // the launcher rows spelled inline — the open surface: the engine
    // knows none of these names, the pkg's own rows are the launcher
    let engine = rut_driver::Pkg::builder(
        "my_engine",
        "export host async function __launch(f: opaque) -> opaque;\n",
    )
    .build();
    let src = r#"
import { Future } from "builtin";
import { __launch } from "my_engine";

struct MyHandle {
    f: ?Future<nil>;
}

function launch(f: Future<nil>) -> MyHandle {
    __launch(opaque(f));
    return MyHandle { f: f };
}

async function tick() -> nil { }

offer function main() -> nil {
    launch(tick());
}
"#;
    let compiled = rut_driver::Session::builder()
        .bundle(
            rut_driver::Bundle::builder()
                .pkg(engine)
                .pkg(
                    rut_driver::Pkg::builder("app", src)
                        .manifest(rut_driver::Manifest::lib("app", &["my_engine"]))
                        .build(),
                )
                .root("app")
                .build(),
        )
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {:?}",
        compiled.graph.diags
    );
}

/// The element-erased `Future<T>` struct row must keep its element's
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
import { Future } from "builtin";
import { select_all, completer, Completer, launch_future } from "futures";

async function drive_plain(f: Future<(u32, str)>) -> i32 {
    let v = await f;
    return v.1.len();
}

offer function main() -> nil {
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
import { Future } from "builtin";
import { select_all, completer, Completer, launch_future } from "futures";

async function drive_nullable(f: Future<(u32, ?str)>) -> i32 {
    let v = await f;
    if (v.1 == nil) { return 0; }
    return 1;
}

offer function main() -> nil {
    let (fa, da) = completer<?str>();
    let s = select_all([fa]);
    launch_future(drive_nullable(s));
    let ok = da.resolve(nil);
}
"#,
    );
    assert!(ds.is_empty(), "matching nullability compiles: {ds:?}");
}
