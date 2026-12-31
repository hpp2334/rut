//! Array-literal reference ownership: an `[ref, ..]` literal's elements
//! must stay alive after the creating frame exits (the temps' references
//! end there; the array's own references — released by the release walk's
//! element collection — must be real). Regression: `ArrLit` used to copy
//! the element slots into the raw block WITHOUT retaining them, so any
//! element read after the literal's creating frame returned resolved a
//! recycled arena slot.

mod common;
use common as rut_vm;
/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compile(src: &str) -> common::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

fn run_main(src: &str) -> i32 {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run")
}

/// The literal's element temps die at `make`'s return; reading `a[0]`
/// afterwards must still see the minted value (pre-fix: the element cell
/// was freed under the array and the slot reused by the churn between).
#[test]
fn arr_lit_element_outlives_creating_frame() {
    let v = run_main(
        r#"
        struct Box { v: int64; }
        function make() -> [Box] {
          return [Box { v: 11int64 }, Box { v: 22int64 }];
        }
        offer function main() -> int32 {
          let a = make();
          // churn: force arena recycling so a stale slot would be reused
          let j1 = Box { v: 100int64 };
          let j2 = Box { v: 101int64 };
          let j3 = Box { v: 102int64 };
          let j4 = Box { v: 103int64 };
          return ((a[0].v + a[1].v) + (j1.v + j2.v + j3.v + j4.v) - 406int64) as int32;
        }
        "#,
    );
    assert_eq!(v, 33);
}

/// The closure flavor: the array is captured, the element read happens
/// inside the closure invoked after `make`'s frame is long gone — the
/// mutation-closure shape from the tur investigation.
#[test]
fn arr_lit_element_in_late_closure() {
    let v = run_main(
        r#"
        struct Box { v: int64; }
        function make() -> [Box] {
          return [Box { v: 5 }, Box { v: 6 }];
        }
        offer function main() -> int32 {
          let a = make();
          let f = function (x: int64) -> int64 {
            return a[x as int32].v;
          };
          let churn = Box { v: 0 };
          churn = Box { v: 1 };
          return (f(0) + f(1)) as int32;
        }
        "#,
    );
    assert_eq!(v, 11);
}

/// Interface dispatch on an element-loaded value after the creating frame
/// exits — the `no impl for interface slot N on <recycled type>` shape.
#[test]
fn arr_lit_element_interface_dispatch_after_exit() {
    let v = run_main(
        r#"
        interface Get { function get(self) -> int64; }
        struct Box implement Get { v: int64; 
 public function get(self) -> int64 { return self.v; } }
        function make() -> [Box] {
          return [Box { v: 40 }, Box { v: 2 }];
        }
        offer function main() -> int32 {
          let a = make();
          let f = function () -> int64 {
            let g: Get = a[0];
            return g.get();
          };
          return f() as int32;
        }
        "#,
    );
    assert_eq!(v, 40);
}

/// Str elements are ref cells too — the same law on the str lane.
#[test]
fn arr_lit_str_element_after_exit() {
    let v = run_main(
        r#"
        function make() -> [string] {
          return ["alpha", "beta"];
        }
        offer function main() -> int32 {
          let a = make();
          let f = function () -> int64 {
            return (a[0].length() + a[1].length()) as int64;
          };
          return f() as int32;
        }
        "#,
    );
    assert_eq!(v, 9);
}

/// The erasure box's seal type must follow the GENERIC argument: a u64
/// boxed inside a generic body must unbox as u64 (not the erased i64
/// default) — the reactive `source<u64>` stamp lane depends on it.
#[test]
fn generic_box_seal_follows_type_argument() {
    let v = run_main(
        r#"
        function wrap<T>(v: T) -> opaque {
          return opaque(v);
        }
        offer function main() -> int32 {
          let b = wrap::<uint64>(7uint64);
          let x = unopaque::<uint64>(b);
          let c = wrap::<int64>(9int64);
          let y = unopaque::<int64>(c);
          return (x as int64 + y) as int32;
        }
        "#,
    );
    assert_eq!(v, 16);
}
