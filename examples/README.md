# rut examples — runnable projects

Four Cargo projects, four workspace members — runnable end to end on the
console through the manifest-declared provider lane:

| Project | Run | Demonstrates |
|---|---|---|
| [`00-todolist/`](00-todolist/) | `cargo run -p todolist` | an `offer function` surface over a rut `struct` — a self-contained CRUD demo rendered to a string |
| [`01-sort/`](01-sort/) | `cargo run -p sort` | sorting algorithms behind stateless `offer function`s over plain `string` state, with an `(string, string)` error channel |
| [`02-digest/`](02-digest/) | `cargo run -p digests` | byte-level codecs and hashes (MD5/SHA/base64/CRC/FNV), the host as test oracle, over the local `pkgs/json/rut` package |
| [`06-github-viewer-cli/`](06-github-viewer-cli/) | `cargo run -p rgh -- --repo=… --ref=… list` | `rgh` — a GitHub viewer whose brain is rut (`src/index.rut`, async over the `http` package): argv carving, CDN tree JSON decode and human-size formatting run in the guest core wasm; the embedder compiles the source zip, converts to `EngineInput`, applies the `ProviderPolicy`, calls `boot`, drives to idle, and exits with the brain's code |

Every example uses the source-only pipeline: the project is a package
directory with `rut.jsonc`, packed to a deterministic source zip, parsed
as a `Bundle`, compiled to one guest core-wasm module plus metadata, and
executed by the native wasmtime engine (`rut-host` + `rut-driver`).

## Provider packages

Host rows are implemented by package-local provider artifacts declared in
the package manifest's `host.providers` table (ABI v1). The repo's
production packages live under `pkgs/<name>/rut/` with their source crate
at `pkgs/<name>/host/` and committed artifacts under
`pkgs/<name>/rut/host/<channel>/…`:

- `ink` — `wasi` (`wasm32-wasip3` component over `wasi:cli`/`clocks`/`random`) and `web-wasm` (`browser:console`)
- `http` — `wasi` (`wasm32-wasip3` component over `wasi:http`/`cli`/`clocks`/`random`) and `web-wasm` (`browser:fetch`)
- `flow`, `json`, `sse` — pure rut source packages (no host rows, no crate)

The CLI template scaffolds per-package registry version rows (`0.2.0`,
canonical placeholder origin `https://registry.example`) pinned in
`rut.lock` format v2; `rut new` + `rut install` use the immutable
per-package registry release zips. Example 06 uses local `path` rows to
the provider-bearing repo packages plus its own `rgh_host` package whose
CLI-I/O rows are typed in-process `kind: "rust"` rows supplied by the
example's Rust binary. Provider artifacts are rebuilt with plain cargo
using the pinned `1.100.0` toolchain and the target/flags/channel recipes
in [building provider artifacts with
cargo](../docs/src/reference/providers.md#building-provider-artifacts-with-cargo);
pack, `rut-wasmcheck` at boot, and the boot row join validate the
committed bytes, and the `rut` CLI has no provider-artifact build/check
command.

## Conventions

- `.rut` syntax and modules: one file is one module; `src/index.rut` is
  the root and own-package import edges stage the child files.
- Manifests are JSONC with strict keys: `name`, `version`, `registry`,
  `deps`, `dev-deps`, `style`, `builtin`, `host`.
- Capability is declared as an `interface` and adopted by naming it on a
  type's head; see the docs book for the full law.
