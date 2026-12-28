//! The portable wasm feature allowlist and pinned rustc feature flags.
//!
//! Runtime, guest and provider wasm modules all use the same portable
//! feature set: MVP + mutable-globals + sign-ext + bulk-memory +
//! multi-value. Reference types, nontrapping float-to-int, SIMD, threads,
//! atomics, GC, exceptions, tail calls, extended const and memory64 are
//! refused.

/// The allowed optional wasm features (in canonical order).
pub const ALLOWED_FEATURES: &[&str] =
    &["mutable-globals", "sign-ext", "bulk-memory", "multi-value"];

/// Explicitly refused features (documentation and validator tests).
pub const FORBIDDEN_FEATURES: &[&str] = &[
    "reference-types",
    "nontrapping-fptoint",
    "simd",
    "relaxed-simd",
    "threads",
    "gc",
    "exception-handling",
    "tail-call",
    "extended-const",
    "memory64",
    "multi-memory",
    "component-model",
];

/// Exact `-C target-feature=...` string pinned for every wasm artifact
/// build (runtime core, guest modules and wasm providers).
pub const WASM_TARGET_FEATURES: &str =
    "+bulk-memory,+mutable-globals,+sign-ext,+multivalue,-reference-types,-nontrapping-fptoint,-simd128,-relaxed-simd,-tail-call,-extended-const,-atomics,-relaxed-atomics";

/// The common rustc flags for all portable wasm modules.
pub const COMMON_RUSTC_FLAGS: &[&str] = &[
    "-C",
    "target-cpu=mvp",
    "-C",
    "debuginfo=0",
    "-C",
    "strip=symbols",
    "-C",
    "link-arg=--no-entry",
];

/// Guest/runtime link flags: import the shared memory, own no memory/table.
pub const IMPORT_MEMORY_FLAGS: &[&str] = &["-C", "link-arg=--import-memory"];

/// Runtime core linker flags (stack-first Rust stack at 0..0x80000).
pub const RUNTIME_LINK_FLAGS: &[&str] = &[
    "-C",
    "link-arg=--import-memory=rut:memory,memory",
    "-C",
    "link-arg=--no-entry",
    "-C",
    "link-arg=--stack-first",
    "-C",
    "link-arg=-zstack-size=0x80000",
    "-C",
    "link-arg=--global-base=524288",
];

/// Provider wasm link flags: own exported memory with a 2 GiB maximum.
pub const PROVIDER_LINK_FLAGS: &[&str] = &[
    "-C",
    "link-arg=--no-entry",
    "-C",
    "link-arg=--max-memory=2147483648",
    "-C",
    "link-arg=--strip-all",
];
