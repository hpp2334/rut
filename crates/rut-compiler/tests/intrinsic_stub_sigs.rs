//! The stub-signature law's pin: a bodiless intrinsic member's signature
//! resolves under its instantiation's substitution, lowers to the runtime's
//! builtin exports, and mints no host demand row.

mod common;
use common::TestPkg;
use rut_compiler::{Compilation, Spec};

fn spec(name: &str, hash: u64) -> Spec {
    Spec::new(name, hash)
}

fn minimal_builtin() -> TestPkg {
    TestPkg::new(
        "builtin",
        1,
        "export intrinsic struct Future<T> {}\n\
         export intrinsic struct Weak<T> {\n\
         \x20   public function new(v: T) -> Weak<T>;\n\
         \x20   public function upgrade(self) -> ?T;\n\
         }\n\
         export intrinsic struct StackTrace {\n\
         \x20   public function capture() -> StackTrace;\n\
         \x20   public function length(self) -> int32;\n\
         \x20   public function name(self, i: int32) -> string;\n\
         \x20   public function line(self, i: int32) -> int32;\n\
         \x20   public function column(self, i: int32) -> int32;\n\
         \x20   public function render(self) -> string;\n\
         }\n",
    )
    .with_engine(true)
}

fn compile(src: &str) -> Compilation {
    let app = spec("test", 0);
    let pkgs = vec![minimal_builtin(), TestPkg::new("test", 0, src)];
    common::compile(&pkgs, &app)
}

fn wasm_contains(module: &[u8], needle: &str) -> bool {
    module.windows(needle.len()).any(|w| w == needle.as_bytes())
}

const TILE: &str = "struct Tile { public n: int32 = 0; }\n";

#[test]
fn a_generic_intrinsic_members_stub_resolves_under_its_substitution() {
    let out = compile("offer function main() -> int32 {\n    return 0;\n}\n");
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    let emitted = out.emit_wasm().expect("the linked program emits");
    assert!(emitted.offers.iter().any(|o| o.name == "main"));
    assert!(emitted.host_demands.is_empty());
}

#[test]
fn the_generic_path_instantiates_the_stub_per_concrete_type() {
    let src = format!(
        "{TILE}import {{ Weak }} from \"builtin\";\n\
         function watch<T>(v: T) -> Weak<T> {{\n\
         \x20   return Weak::new(v);\n\
         }}\n\
         offer function main() -> int32 {{\n\
         \x20   let t = Tile {{ n: 3 }};\n\
         \x20   let w = watch(t);\n\
         \x20   let b = w.upgrade();\n\
         \x20   if (b == nil) {{ return 0; }}\n\
         \x20   return b!.n;\n\
         }}\n"
    );
    let out = compile(&src);
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    let emitted = out.emit_wasm().expect("generic Weak specializes and emits");
    assert!(
        wasm_contains(&emitted.module, "rut_runtime_weak_new")
            && wasm_contains(&emitted.module, "rut_runtime_weak_upgrade"),
        "Weak rows lower to runtime builtin exports"
    );
    assert!(
        !wasm_contains(&emitted.module, "builtin:weak_new")
            && !wasm_contains(&emitted.module, "Weak$"),
        "no declaration-stub host label or row ships"
    );
    assert!(
        emitted.host_demands.is_empty(),
        "builtin intrinsic rows are excluded from host demands"
    );
}

#[test]
fn the_plain_intrinsic_member_lowers_to_its_engine_native_row() {
    let out = compile(
        "import { StackTrace } from \"builtin\";\n\
         offer function main() -> int32 {\n\
         \x20   let t = StackTrace::capture();\n\
         \x20   return t.length();\n\
         }\n",
    );
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    let emitted = out.emit_wasm().expect("StackTrace lowers and emits");
    assert!(
        wasm_contains(&emitted.module, "rut_runtime_stack_trace_capture")
            && wasm_contains(&emitted.module, "rut_runtime_stack_trace_length"),
        "StackTrace members lower to runtime builtin exports"
    );
    assert!(
        !wasm_contains(&emitted.module, "StackTrace$"),
        "no declaration-stub row ships"
    );
    assert!(emitted.host_demands.is_empty());
}
