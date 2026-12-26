# rut

**rut** is a small, statically typed, embeddable scripting language with
Rust-flavored syntax, implemented in Rust. It is designed to be the
scripting layer of host applications — typically UI apps — replacing
JavaScript engines with a language whose type system is *not erased*:
types exist at runtime, drive bytecode specialization, and make the host
boundary fully checked.

Syntax feels like TypeScript (simple `enum`, the `struct` shape, anonymous
functions), with Go-flavored interfaces (`interface` +
declared conformance — a type names its contracts on its own head) and
Kotlin-style structured
concurrency (`async`/`await` over poll-based futures). The runtime is a
bytecode VM with **no JIT** — deterministic, fuel-metered, and small
enough to embed everywhere a wasm binary fits.

```rut
import { Logger } from "ink";

function sieve(limit: i32) -> [i32] {
    let marks: [u8] = [0; limit + 1];
    let primes: [i32] = [];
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
    log.info(f"{primes.len()} primes up to 100, last={primes[primes.len() - 1]}");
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
crates/     the implementation: lexer, parser, compiler, VM, CLI, wasm
pkgs/       the user packages (flow, http, ink, json, sse —
            each one directory with its `rut/` source; a `host/`
            crate rides only beside host rows)
examples/   six runnable end-to-end projects
demo/       the wasm playground
docs/       this book (built with mdbook)
```

Build the CLI binary from a checkout:

```sh
cargo build --release -p rut-cli   # the `rut` binary: run / fmt / pack / dump
```

No checkout? `cargo +nightly-2026-07-15 install --git https://github.com/hpp2334/rut.git --locked rut-cli` puts the same binary on your
`PATH` ([Quick Start](quick-start/installation.md)).

That binary is the **temporary-run** lane — running package
directories and source zips, `fmt`, `dump`, `pack`. To *use* rut in your
own project, depend on the engine crates as a git dependency — the
crates are not on crates.io
([Quick Start](quick-start/installation.md)).

## License

MITNC-1.1 — the
[MIT + No Capture License](https://github.com/the-shop/mitnc/blob/v1.1/LICENSE): MIT-style
terms for everyone except Excluded Parties under its conduct-based capture rule. It is
source-available, not OSI open source.
The full text is the repository's root
[`LICENSE`](https://github.com/hpp2334/rut/blob/main/LICENSE).
