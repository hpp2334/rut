//! The portable wasm feature allowlist.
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
