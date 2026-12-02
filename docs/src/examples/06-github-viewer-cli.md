# 06 — GitHub viewer CLI

`rgh` lists and downloads files from public GitHub repositories over
the jsDelivr CDN — no GitHub API, no tokens. Its **brain is a rut
async free fn**: argv carving, the URL building, the tree JSON
decode, the human-size formatter, every message and exit code run in
the VM. The Rust half is a pure embedder: mount packages, bind host
bodies, launch the brain, ride the engine's driving loop to idle,
exit with the brain's i32 (`0` ok, `1` runtime error, `2` usage). This is the
worked example for the std `http` lane's redesigned face —
`HttpClient`, builder-style construction, and async-only send with
true streaming.

## Run it

```sh
cargo run -p rgh -- --repo=jquery/jquery --ref=3.7.1 list
cargo run -p rgh -- --repo=jquery/jquery --ref=3.7.1 download test/data/1x1.jpg
cargo test -p rgh                  # the offline suite — zero network
RGH_LIVE=1 cargo test -p rgh live_smoke   # opt-in live CDN check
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
suite rides a **fixture lane** keyed on method + URL with a virtual
clock — the fixture map's keys ARE the assertions — and covers every
usage error, the boundary tree's exact output, streamed binary
downloads verified byte-verbatim, wire deaths, and status mappings.

## Code tour

### The brain is async; the host launches and the engine drives

`src/mod.rut` — the entry point is one `boot` fn: the host crosses argv
in as a single `\n`-joined string (no arg lists in the crossing set),
and `boot` launches the brain with the standard launcher
([launched futures](../reference/launched-futures.md)):

```rut
entry fn boot(args: str) -> nil {
    launch_future(rgh_main(args));
}
```

The embedder then rides the engine's driving loop — the host names
only its parking policy, `Wait::Block`: the engine drains ready
frames, jumps the virtual clock, and parks on the wake cell while
real reqwest workers settle the completers from their threads, and
the process's one-way `exit` row fires mid-drive
([the embedder's driving contract](../reference/embedding.md#the-embedders-driving-contract)):

```rust
if let Err(t) = vm.call::<_, ()>("boot", (args,)) {
    eprintln!("rgh: boot fn: {} — {}", t.name(), t.msg);
    std::process::exit(1);
}
match vm.run_until_idle(rut_vm::interp::Wait::Block) {
    Ok(rut_vm::interp::Idle::Drained) => {
        // the brain retired WITHOUT exiting — a brain bug: loud
        eprintln!("rgh: the brain retired without exit (a brain bug)");
        std::process::exit(1);
    }
    Ok(rut_vm::interp::Idle::WouldBlock) => unreachable!("Block never answers WouldBlock"),
    Err(t) => {
        eprintln!("rgh: trap: {} — {}", t.name(), t.msg);
        std::process::exit(1);
    }
}
```

The awaits live at the fetch sites and only there — everything else
(argv carving with a `code_at` walk over its own whitespace class
table, flags,
JSON, formatting) is the same sync code it always was.

### The http face: build a request, await the send

The std `http` package is **async-only and unsuffixed**: only the
operations that really wait are async points, everything else is sync
construction sugar. The five verbs are build sugars (`get`/`post`/
`put`/`patch`/`del` — the DELETE verb spells `del`; the wire still
sees canonical `DELETE`), and `send()` is THE async point, resolving **at
headers** — the wire body stays unread
([the async model](../core-concepts/async-model.md)):

```rut
async fn do_list(client: HttpClient, owner: str, repo: str, rf: str) -> i32 {
    let url = f"https://data.jsdelivr.com/v1/packages/gh/{owner}/{repo}@{rf}";
    let (resp, err) = await client.get(url).build().send();
    if (err != nil) {
        let why: str = err!.reason;
        eprint(f"rgh: network error: {why}");
        return 1;
    }
    let err = map_response(resp!, "no such repo or ref", "data.jsdelivr.com");
    if (err != nil) {
        let why: str = err!;
        eprint(why);
        return 1;
    }
    let (tree, e) = decode_root_bytes<Root>(await resp!.body());
```

`list` is the **drain** lane: one `body()` await pulls the whole
tree, and the JSON decode goes through the std `json` package's
reader through this file's LOCAL shim `decode_root_bytes` — json's
generic-fn bodies are owner-anchored, so the canonical entries could
never be seeded for this pkg's types (the example's README discloses
the gap and the shims) — with `decode` spelled on `Entry`'s own
inherent impl in this
file. The shim's tail is the cursor's terminal door: `let f =
r.finish();` answers the sticky failure or the trailing-input check,
so the inlined trailing block is gone. The send answers the **answer
channel** (`(resp, err)`, exactly one side nil): the transport case is
the err side — `err.reason` carries the text — and never reaches the
status mapping, which is one function over a real status: 404 names the
host that was checked, 403 is the rate-limit note, anything else
non-2xx is the bare status.

### The download: true streaming, chunk by chunk

`download` walks a `ByteStream` — `next()` answers one chunk per
await (nil = EOF-or-failed; the sticky `error()` names which), and
each chunk lands through the **sync** `append_file` host row. The
destination is truncated once first, so a stale file never leaks its
tail into a fresh download:

```rut
    let stream = resp.byte_stream();
    let total: i32 = 0;
    while (true) {
        let c = await stream.next();
        if (c == nil) {
            // EOF — or a mid-read failure? the sticky error names it
            let rerr = stream.error();
            if (rerr != nil) {
                let why: str = rerr;
                eprint(f"rgh: {dest}: {why}");
                return 1;
            }
            break;
        }
        let chunk: bytes = c;
        let werr: ?str = append_file(dest, chunk);
        if (werr != nil) {
            let why: str = werr;
            eprint(f"rgh: {dest}: {why}");
            return 1;
        }
        total += chunk.len();
    }
```

Bounded memory end to end, and every failure on the data path is a
message plus an exit code — never a panic, never a trap. The lane's
one-shot law is worth knowing: per response it is `body()` **xor**
`byte_stream()`, and a late/second taker degrades (an empty drain, a
dead reader) rather than trapping.

### The readbacks, on the response handle

The `Response` class wraps the host's opaque handle with sync
readbacks — status, the 2xx test, and the sticky mid-read failure
([the std
packages](../reference/stdlib.md)); the transport failure never gets
here — `send()` answers it on the channel before a response exists:

```rut
class Response {
    /// the HTTP status word — always a real status here: the channel's
    /// resp side never carries a failed mint (0 stays the host
    /// protocol's internal reservation, documented on the host side)
    pub fn status(self) -> i32 { return http_status(self.r); }

    /// the 2xx test
    pub fn ok(self) -> bool {
        let s = self.status();
        return s >= 200 && s < 300;
    }

    /// the sticky mid-read failure — nil until one fails, then
    /// non-nil forever; meaningful after awaiting `body()`/`next()`
    pub fn read_error(self) -> ?str { return http_read_err(self.r); }
```

### The embedder's offer list

`src/main.rs` shows the whole program closure in one chain — the walk
feeds the program value, the async pair and `calc` ride beside it, and
the host bodies install through `world::host_pkgs(..)` — the
example's ONE world (`src/world.rs`), the same home the offline suite
and the live smoke read:

```rust
let (loaded, rgh_host) = load_rgh()?;          // the walk + the example-local rows
let root = loaded.root().to_string();

let mut program = rut_driver::Bundle::builder();
for p in loaded.pkgs() {
    program = program.pkg(p.clone());
}
for p in world::walk_pkgs(base.join("../../rut/futures"))?.pkgs() {
    program = program.pkg(p.clone());          // the async pair `boot` drives
}
for p in rgh_host.pkgs() {
    program = program.pkg(p.clone());          // the example's own CLI-I/O rows
}
program = program.pkg(rut_native::tree_pkg("calc_host")?);  // the host-install base
let program = program.build();

let mut chain = rut_driver::Session::builder().bundle(program);
// the ONE world's body installs (src/world.rs): math, nmap, strbuild
// (json's writer rides it), async_host — and the http lane the binary
// names itself (the real reqwest side)
for hp in world::host_pkgs(rut_std::http::pkg()) {
    chain = chain.host(hp);
}
let compiled = chain.entrypoint(&root).build().compile()?;
```

The walk pulls json's own `deps` along — `strbuild`, `pouch`,
`nmapset` — so the whole serde surface, wrapper families included, is
in the closure ([Dependency
kinds](../reference/dependency-kinds.md)); the `strbuild_host` rows
the writer declares are bound in the same home (`strbuild::pkg()`).
The HTTP
bodies install through `http::pkg()` (the reqwest lane);
the example's own rows are CLI I/O only — `out` (stdout), `eprint`,
the file pair, and `exit` — declared in
the example-local `rgh_host` decl package and verified against the
bindings at boot ([Host fns and declaration
files](../reference/host-fns.md)). One consequence: `rut run` cannot
host rgh itself — its rows are example-local — but ordinary HTTP
programs do run under `rut run`, which offers the std http pair by
presence.

## Takeaways

- **An async rut program in production shape**: the brain awaits at
  the fetch sites only; the embedder launches, rides the engine's
  driving loop to idle, and exits with the brain's code.
- **Headers-first send + one-shot body/stream** is the whole mental
  model of the std http lane — drain JSON in one await, stream files
  chunk by chunk.
- **Failures are values end to end**: transport errors, 404s, wire
  deaths, and io errors all become messages plus exit codes.
- **The fixture lane is the test gate**: recorded replies keyed on
  method + URL, deterministic chunks on a virtual clock, zero
  network.
- The closure is load-bearing here: json's `Vec<T>` serde wrappers are
  json's own source, compiled where json compiles — the container
  packages ride along as json's plain deps.

The lane's declarations live in the std tree; for the runner behind
`rut run`, see [the rut CLI](../reference/cli.md).
