;; rut-runtime glue: shared memory/table imports, exported fuel globals,
;; fuel-exhausted trap bridge, thunk trampolines and the stackless
;; terminal_fault helper (direct imported fatal_trap + unreachable).
(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 0 funcref))
  (import "rut:engine" "fatal_trap" (func $fatal_trap (param i32)))
  (import "rut:engine" "fuel_exhausted" (func $fuel_exhausted))

  ;; Exported mutable i64 fuel globals: unbounded sentinel -1 /
  ;; telemetry 0. The host writes them defensively before init.
  (global $__fuel (export "__fuel") (mut i64) (i64.const -1))
  (global $__fuel_used (export "__fuel_used") (mut i64) (i64.const 0))

  (type $thunk1 (func (param i32)))
  (type $iface (func (param i32 i32) (result i32)))

  ;; Internal fuel accessors (resolved internally at merge; stripped from
  ;; final exports). Keeps the Rust core free of wasm data imports.
  (func (export "__rut_fuel_get") (result i64)
    global.get $__fuel)
  (func (export "__rut_fuel_set") (param $v i64)
    local.get $v
    global.set $__fuel)
  (func (export "__rut_fuel_used_get") (result i64)
    global.get $__fuel_used)
  (func (export "__rut_fuel_used_set") (param $v i64)
    local.get $v
    global.set $__fuel_used)

  ;; Stackless terminal fault: no Rust stack, exempt from guard insertion.
  ;; Internal export lets the build merger locate it; stripped from the
  ;; final artifact export set.
  (func $terminal_fault (export "__rut_terminal_fault") (param $kind i32)
    local.get $kind
    call $fatal_trap
    unreachable)

  ;; Internal fuel-exhausted bridge: call the engine hook then trap. The
  ;; core's exported `rut_runtime_fuel_exhausted` writes the terminal
  ;; packet first, then calls this hook.
  (func (export "__rut_fuel_exhausted")
    call $fuel_exhausted
    unreachable)

  ;; Guest table thunk trampoline: call_indirect (i32)->() at guest table
  ;; index `idx` with `arg` (release / interface thunks).
  (func $__rut_call_thunk1 (export "__rut_call_thunk1") (param $idx i32) (param $arg i32)
    local.get $arg
    local.get $idx
    call_indirect (type $thunk1))

  ;; Guest table interface adapter trampoline: (args_ptr,args_len)->i32.
  (func $__rut_call_iface (export "__rut_call_iface") (param $idx i32) (param $args_ptr i32) (param $args_len i32) (result i32)
    local.get $args_ptr
    local.get $args_len
    local.get $idx
    call_indirect (type $iface))
)
