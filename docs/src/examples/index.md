# Examples index

The repo ships two kinds of example material. The `examples/` directory
holds **four runnable Cargo projects** (console programs). Alongside
them, `demo/src/examples/` holds the **playground classics** — short,
self-contained programs the web playground runs in the browser, the same
programs the repo's gates compile and run in CI. Each project has its
own page in this chapter; the classics share [The playground corpus](playground-corpus.md).

| Project | Run | What it demonstrates |
|---|---|---|
| [00 — Todolist](00-todolist.md) | `cargo run -p todolist` | an `offer function` surface over a rut `struct` — a self-contained CRUD demo rendered to a string |
| [01 — Sort](01-sort.md) | `cargo run -p sort` | five sorting algorithms behind one dispatcher offer function; `when` on strings, the const-binding law, fuel budgets |
| [02 — Digest](02-digest.md) | `cargo run -p digests` | byte-level codecs and hashes (MD5/SHA/base64/CRC/FNV), the host as independent test oracle, over the pure-rut `json` package |
| [06 — GitHub viewer CLI](06-github-viewer-cli.md) | `cargo run -p rgh -- --repo=… --ref=… list` | an async rut brain over the `http` package's WASI 0.3 component (`wasi:http`) and the example-local `kind: "rust"` `rgh_host` provider registered by the embedder; headers-then-stream downloads, offline fixture tests |
| [The playground corpus](playground-corpus.md) | `cd demo && npm run smoke` | the classics: runnable programs, compiled and run by the native and wasm gates |

All Cargo commands run from the repository root. The cutover removed
host→guest reentrancy together with its earlier re-entrant plugin and
web examples and their CLI test; examples 00/01/02/06, `benches/probe`,
the formatter's semantic-equivalence oracle, and the LSP carriages were
migrated onto the `Session` → `EngineInput` → engine lane. Every example
uses the same source-only pipeline: the project is a package directory with
`rut.jsonc`, packed to a deterministic source zip, parsed as a `Bundle`,
compiled to one guest core-wasm module plus metadata, converted to
`EngineInput`, and executed by the native wasmtime engine under a
`ProviderPolicy` and `Limits` — so the pages cross-link often:
[00 — Todolist](00-todolist.md) establishes the pattern and
[06 — GitHub viewer CLI](06-github-viewer-cli.md) stretches it the
farthest.

## The two dependency tables

Every package carries a `rut.jsonc` manifest (see [Project structure and
rut.jsonc](../reference/project-structure.md)), and a manifest relates a
package to other packages through **two tables**, all visible in the
examples:

- **`deps`** — the transitively mounted dependencies, and the
  declaration table: a pkg may import exactly the names its own
  manifest declares (`path`, `url`, or registry `version` rows).
  06's `rut.jsonc` declares local `path` rows to `rgh_host` and the repo
  packages `json`/`http`/`ink`; 02 declares `json` and `ink` (path rows
  from the checkout).
- **`dev-deps`** — mounted only while building the package itself,
  never in a consumer's world; the rows are `path`-only.

There is no third table: the grammar is strict at the top level, so a
retired key or flag refuses as the unknown key it now is.

The full rules — the declaration-scoped nameability law, the source-zip
closure with provider artifacts — are on [Dependency kinds](../reference/dependency-kinds.md), [Providers](../reference/providers.md),
and [the source zip](../reference/source-zip.md).

## Reading order

New to the language: read [00 — Todolist](00-todolist.md) and
[01 — Sort](01-sort.md) for the embedding shape, then
[The playground corpus](playground-corpus.md) for the language surface
in small doses. [02 — Digest](02-digest.md) takes the same shape to
bytes and the pure-rut `json` package; [06 — GitHub viewer CLI](06-github-viewer-cli.md) is the async + provider counterpart.
