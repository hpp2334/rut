# rut-hashbrown (vendored hashbrown 0.15.5)

Origin: crates.io `hashbrown` 0.15.5
(<https://github.com/rust-lang/hashbrown>), licensed MIT OR Apache-2.0.

The `rut-runtime` crate uses `hashbrown::HashTable` with the explicit
`HeapAlloc` (`allocator-api2::alloc::Allocator`) and **no** `alloc` crate
(a global allocator is forbidden in the no_std runtime). This directory is
the pinned upstream 0.15.5 source with the minimal no-`alloc` patch:

- `src/lib.rs`: removed `extern crate alloc;`; `TryReserveError::AllocError`
  carries `core::alloc::Layout` instead of `alloc::alloc::Layout`.
- `src/raw/mod.rs`: `Layout` comes from `core::alloc::Layout`; the
  `Fallibility::Infallible` allocation-error branch is `unreachable!()`
  because `HeapAlloc::allocate` never returns `Err` (it traps on OOM).
- `src/raw/alloc.rs`: `Layout` comes from `core::alloc::Layout`; only
  `allocator_api2::alloc::Allocator` is re-exported and a private,
  never-used `Global` stub implements `Allocator` so unused default
  generic parameters compile.
- `Cargo.toml`: package renamed `rut-hashbrown` (lib name stays
  `hashbrown`), version pinned `0.15.5`, `allocator-api2` dependency pinned
  `=0.2.22` with `default-features = false` (no `alloc` feature), and the
  `alloc` / `std` features and optional non-runtime dependencies removed.

No other upstream behavior is changed.
