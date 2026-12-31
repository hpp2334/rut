# rut

**rut** is a small, statically typed, embeddable scripting language with
Rust-flavored syntax, implemented in Rust. It is designed as the
scripting layer of host applications — typically UI apps — replacing
JavaScript engines with a language whose type system is *not erased*:
types exist at runtime, drive specialization and layout, and make the
host boundary fully checked.

Syntax feels like TypeScript (simple `enum`, the `struct` shape,
anonymous functions), with Go-flavored interfaces (`interface` +
declared conformance — a type names its contracts on its own head) and
Kotlin-style structured concurrency (`async`/`await` over pull-based
futures). The compiler emits one **structured core wasm** guest module
plus metadata per program: native execution runs it under **wasmtime JIT**
with WASI 0.3 (`wasmtime-wasi` p3) component providers, and browser
execution runs it under **wasmi** inside one `rut-wasm` outer module.
Host rows are backed by manifest-declared, package-local, exact-`Spec`
providers of three kinds — the portable `wasi` WASI 0.3 component, the
browser `web-wasm` core module, or the in-process declaration-only `rust`
provider — loaded under host policy.

```rut
import { Logger } from "ink";

function sieve(limit: int32) -> [int32] {
    let marks: [uint8] = [0; limit + 1];
    let primes: [int32] = [];
    for (let i = 2; i <= limit; i += 1) {
        if (marks[i] == 0) {
            primes.push(i);
            let m = i * i;
            while (m <= limit) {
                marks[m] = 1;
                m += i;
            }
        }
    }
    return primes;
}

offer function main() {
    let log = Logger::new("sieve");
    let primes = sieve(100);
    let v = primes.length(); let v2 = primes[primes.length() - 1]; log.info(f"{v} primes up to 100, last={v2}");
}
```

## Where to go next

| If you want to… | Read |
|---|---|
| Use rut in your Rust project (and the temporary-run CLI) | [Quick Start](quick-start/installation.md) |
| Learn the language hands-on | the [Tutorial](tutorial/values-and-variables.md) |
| Understand *why* the language is shaped this way | [Core Concepts](core-concepts/design-goals.md) |
| Study complete programs | [Examples](examples/index.md) |
| Look up exact rules | the [Reference](reference/lexical-structure.md) |

The book is also served live at **<https://rut.hpp2334.com>**, and the
wasm playground — where every snippet on this site runs in the browser —
lives at **<https://playground.rut.hpp2334.com>**.

## The repo

```
crates/     the implementation: ast, compiler, IR vocabulary, ABI,
            runtime, host, engines (wasmtime/wasmi), provider SDK,
            driver, native CLI support, CLI, fmt, LSP, wasm faces
pkgs/       the user packages (flow, http, ink, json, sse —
            each one directory with its `rut/` source and, when it
            declares host rows, its package-local provider artifacts
            and source crate)
examples/   four runnable end-to-end projects (00, 01, 02, 06)
demo/       the wasm playground (React + rspack over `rut-wasm`)
docs/       this book (built with mdbook)
```

Build the CLI binary from a checkout:

```sh
cargo build --release -p rut-cli   # the `rut` binary: run / new / install / publish / fmt / pack / dump
```

No checkout? `cargo install --git https://github.com/hpp2334/rut.git --locked rut-cli` puts the same binary on your
`PATH` ([Quick Start](quick-start/installation.md)).

That binary is the **temporary-run** lane — running package
directories and source zips, `fmt`, `dump`, `pack`, `new`, `install`,
`publish`. To *use* rut in your own project, depend on the engine crates
as a git dependency — the crates are not on crates.io
([Quick Start](quick-start/installation.md)).

## License

MITNC-1.1 — the
[MIT + No Capture License](https://github.com/the-shop/mitnc/blob/v1.1/LICENSE): MIT-style
terms for everyone except Excluded Parties under its conduct-based capture rule. It is
source-available, not OSI open source.
The full text is the repository's root
[`LICENSE`](https://github.com/hpp2334/rut/blob/main/LICENSE).
