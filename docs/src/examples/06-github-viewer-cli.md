# 06 — GitHub viewer CLI

`rgh` lists and downloads files from public GitHub repositories over
the jsDelivr CDN — no GitHub API, no tokens. Its **brain is a rut
async free function**: argv carving, the URL building, the tree JSON
decode, the human-size formatter, every message and exit code run in
the guest core-wasm module. The Rust half is a pure embedder: pack the
local package closure, compile it to one guest module + metadata,
convert to `EngineInput`, boot the wasmtime engine under the default
provider policy, register the example-local `rgh_host` in-process Rust
provider by exact package `Spec` hash, launch the brain, ride the
driving loop to idle, exit with the brain's int32 (`0` ok, `1` runtime
error, `2` usage). This is the worked example for the `http` package —
`HttpClient`, builder-style construction, and async-only send with true
streaming, implemented by its portable WASI 0.3 component (`wasi:http`)
on the native engine — and for a `kind: "rust"` package (`rgh_host`)
whose typed rows the embedding binary registers on the native engine
builder.

## Run it

```sh
cargo run -p rgh -- --repo=jquery/jquery --ref=3.7.1 list
cargo run -p rgh -- --repo=jquery/jquery --ref=3.7.1 download test/data/1x1.jpg
cargo nextest run -p rgh                  # the offline suite — zero network
```

`list` prints one line per file, depth-first in the API's own order
(directories are walked, never printed):

```text
<repo path>\t<human size>\t<hash8>
```

The size ladder is `N B` under 1024, then KiB/MiB/GiB with one
decimal only when the remainder is nonzero (`1536` → `1.5 KiB`,
`1048577` → `1.0 MiB`); the last column is the first 8 characters of
the entry's base64 integrity hash, or `-` when absent. The offline
suite points the brain at a **local loopback HTTP server** serving the
fixture files in `tests/fixtures/` — zero external network — and covers
every usage error, the boundary tree's exact output, streamed binary
downloads verified byte-verbatim, wire deaths, and status mappings.
Test output and exit codes are observed through env-named sink files
(`RUT_RGH_OUT`, `RUT_RGH_ERR`, `RUT_RGH_EXIT`); the real binary writes
stdout/stderr and exits with the brain's code.

## Code tour

### The brain is async; the host launches and the engine drives

`src/index.rut` — the offer surface is one `boot` function: the host crosses argv
in as a single `\n`-joined `string` handle (`args.as_str()` borrows the
receiver-side snapshot; a `[string]` argument would also cross as a
`RutArrayHandle`, but the example keeps one joined string),
and `boot` launches the brain with the standard launcher
([launched futures](../reference/launched-futures.md)):

```rut
offer function boot(args: string) -> nil {
    launch_future(rgh_main(args));
}
```

The embedder then rides the engine's driving loop — the host names
only its waiting policy, `Wait::Block`: the engine drains ready tasks,
advances the clock to timers, and waits only on real wake sources while
the component `http` provider's host worker settles host futures, and the
process's one-way `exit` row fires mid-drive ([the embedder's driving
contract](../reference/embedding.md#the-embedders-driving-contract)).
`src/main.rs` is:

```rust
use rut_host::{HostEngine, Limits, ProviderPolicy, RutStringHandle, Wait};

let program = world::load_project()?;
let compiled = rut_driver::Session::builder()
    .bundle(program)
    .build()
    .compile()?;
if !compiled.diags().is_empty() {
    eprint!("{}", compiled.render_diags());
    std::process::exit(1);
}
let rust_targets = compiled.rust_provider_targets().to_vec();
let limits = Limits {
    fuel: 250_000_000,
    cancel_fuel: 1_000_000,
    heap_limit_bytes: Some(64 * 1024 * 1024),
};
let input = compiled.into_engine_input()?;
let target = rust_targets
    .iter()
    .find(|t| t.package_name == "rgh_host")
    .expect("rgh_host rust provider target");
let mut engine = rut_wasmtime::Engine::builder(input)
    .provider_policy(ProviderPolicy::new())
    .rust_provider_for(target.package_hash, rgh::provider())
    .limits(limits)
    .build()?;
if let Err(t) = engine.call_offer::<_, ()>("boot", (RutStringHandle::from(args),)) {
    eprintln!("rgh: boot function: {:?} — {}", t.kind, t.message);
    std::process::exit(1);
}
match engine.drive(Wait::Block) {
    Ok(rut_host::DriveOutcome::Idle) => {
        eprintln!("rgh: the brain retired without exit (a brain bug)");
        std::process::exit(1);
    }
    Ok(_) => {
        eprintln!("rgh: unexpected drive state");
        std::process::exit(1);
    }
    Err(t) => {
        eprintln!("rgh: trap: {:?} — {}", t.kind, t.message);
        std::process::exit(1);
    }
}
```

The awaits live at the fetch sites and only there — everything else
(argv carving with a `code_at` walk over its own whitespace struct
table, flags, JSON, formatting) is ordinary sync code.

### The http face: build a request, await the send

The `http` package is **async-only and unsuffixed**: only the
operations that really wait are async points, everything else is sync
construction sugar. The five verbs are build sugars (`get`/`post`/
`put`/`patch`/`del` — the DELETE verb spells `del`; the wire still
sees canonical `DELETE`), and `send()` is THE async point, resolving **at
headers** — the wire body stays unread
([the async model](../core-concepts/async-model.md)):

```rut
async function do_list(client: HttpClient, owner: string, repo: string, rf: string) -> int32 {
    let url = f"https://data.jsdelivr.com/v1/packages/gh/{owner}/{repo}@{rf}";
    let (resp, err) = await client.get(url).build().send();
    if (err != nil) {
        let why: string = err!.reason;
        eprint(f"rgh: network error: {why}");
        return 1;
    }
    let err = map_response(resp!, "no such repo or ref", "data.jsdelivr.com");
    if (err != nil) {
        let why: string = err!;
        eprint(why);
        return 1;
    }
    let (tree, e) = decode_root_bytes::<Root>(await resp!.body());
```

`list` is the **drain** lane: one `body()` await pulls the whole
tree, and the JSON decode goes through the `json` package's reader
through this file's LOCAL shim `decode_root_bytes` — json's
generic-function bodies are owner-anchored, so the canonical entries could
never be seeded for this pkg's types (the example's README discloses
the gap and the shims) — with `decode` spelled on `Entry`'s own body in
this file. The send answers the **answer channel** (`(resp, err)`,
exactly one side nil): the transport case is the err side — `err.reason`
carries the text — and never reaches the status mapping, which is one
function over a real status: 404 names the host that was checked, 403 is
the rate-limit note, anything else non-2xx is the bare status.

### The download: true streaming, chunk by chunk

`download` walks a `ByteStream` — `next()` answers one chunk per
await (nil = EOF-or-failed; the sticky `error()` names which), and
each chunk lands through the **sync** `append_file` host row. The
destination is truncated once first, so a stale file never leaks its
tail into a fresh download:

```rut
    let stream = resp.byte_stream();
    let total: int32 = 0;
    while (true) {
        let c = await stream.next();
        if (c == nil) {
            // EOF — or a mid-read failure? the sticky error names it
            let rerr = stream.error();
            if (rerr != nil) {
                let why: string = rerr;
                eprint(f"rgh: {dest}: {why}");
                return 1;
            }
            break;
        }
        let chunk: bytes = c;
        let werr: ?string = append_file(dest, chunk);
        if (werr != nil) {
            let why: string = werr;
            eprint(f"rgh: {dest}: {why}");
            return 1;
        }
        total += chunk.length();
    }
```

Bounded memory end to end, and every failure on the data path is a
message plus an exit code — never a panic, never a trap. The lane's
one-shot law is worth knowing: per response it is `body()` **xor**
`byte_stream()`, and a late/second taker degrades (an empty drain, a
dead reader) rather than trapping.

### The readbacks, on the response handle

The `Response` struct wraps the host's opaque handle with sync
readbacks — status, the 2xx test, and the sticky mid-read failure
([builtin and the packages](../reference/packages.md)); the transport
failure never gets here — `send()` answers it on the channel before a
response exists:

```rut
struct Response {
    public function status(self) -> int32 { return http_status(self.r); }

    public function ok(self) -> boolean {
        let s = self.status();
        return s >= 200 && s < 300;
    }

    public function read_error(self) -> ?string { return http_read_err(self.r); }
```

### The embedder's provider setup

`src/world.rs` shows the whole load half — the project directory packed
through the one packer over an empty closed-world depot (all deps are
local `path` rows in `rut.jsonc`):

```rust
pub fn load_project() -> Result<rut_driver::Bundle, String> {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let fs = rut_native::Disk::new();
    let depot = rut_native::MemDepot::new();
    let root = rut_native::resolve_cwd(base).map_err(|e| e.to_string())?;
    let packed = rut_driver::Packer::builder(&fs, &depot).build()
        .pack(&root).map_err(|e| e.to_string())?;
    rut_driver::Bundle::parse(packed.bytes()).map_err(|e| e.to_string())
}
```

`rut.jsonc` declares local path rows to `rgh_host` and the repo packages
`json`, `http`, `ink`. `rgh_host`'s own manifest declares
`{ "kind": "rust", "abi": 1 }` — a declaration with no artifact file or
provider crate; its rows live in `src/rgh.rs`'s `rgh::provider()`
(`RustProvider::new("rgh_host")` with `sync_row` entries for `out` /
`eprint` / `write_file` / `append_file` / `exit`). `http` and `ink` ship
their own declared `wasi` 0.3 component (`host/wasi/wasm32-wasip3/…`) and
`web-wasm` artifacts. The embedder writes no host bodies:
`ProviderPolicy::new()` grants the `http` component's `wasi:http`
capability under the default catalog v2 grants, while
`CompiledRun::rust_provider_targets()` enumerates the `kind: "rust"`
declarations and the embedder registers `rgh::provider()` by exact package
`Spec` hash with `.rust_provider_for(target.package_hash, rgh::provider())`.
`Session::compile` / `Engine::builder` validate the provider contracts
against the compiled demands before the first row runs
([providers](../reference/providers.md)). Because the CLI has no Rust
provider registration door, `rut run` cannot host `rgh` itself (its rust
provider would fail boot with the missing-registration error), while
ordinary `http` programs run under plain `rut run` (the portable
component needs no registration).

## Takeaways

- **An async rut program in production shape**: the brain awaits at
  the fetch sites only; the embedder launches, rides the engine's
  driving loop to idle, and exits with the brain's code.
- **Headers-first send + one-shot body/stream** is the whole mental
  model of the `http` lane — drain JSON in one await, stream files
  chunk by chunk.
- **Failures are values end to end**: transport errors, 404s, wire
  deaths, and io errors all become messages plus exit codes.
- **The offline suite is the test gate**: a local loopback HTTP server
  serves the fixture files, exercising the same WASI `http` component
  and in-process `rgh_host` rows with zero external network.
- **Providers are manifest-declared**: `http` and `ink` ship `wasi`
  components and `web-wasm` artifacts, while `rgh_host` declares
  `{ "kind": "rust", "abi": 1 }` and the embedder registers its typed rows
  by exact package `Spec` — never static host bodies.

The `http` package's declarations live in `pkgs/http/rut`; for the
runner behind `rut run`, see [the rut CLI](../reference/cli.md).
