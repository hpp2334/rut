# 06-github-viewer-cli — `rgh`, a GitHub viewer whose brain is rut

`rgh` lists and downloads files from public GitHub repositories over the
jsDelivr CDN using the `http` package's native provider for transport and
the example-local `rgh_host` provider for CLI I/O.

```
cargo run -p rgh -- --repo=jquery/jquery --ref=3.7.1 list
cargo run -p rgh -- --repo=jquery/jquery --ref=3.7.1 download test/data/1x1.jpg
cargo run -p rgh -- --repo=jquery/jquery --ref=3.7.1 download test/data/text.txt ./keep.txt
```

The brain is `src/index.rut`: argv carving, URL building, tree JSON
decode, human-size formatting, messages and exit codes. `src/main.rs` is
the embedder: it packs the project directory (local `path` rows to
`pkgs/json/rut`, `pkgs/http/rut`, `pkgs/ink/rut`, and the local
`rgh_host` package), compiles through `Session`, converts `CompiledRun` to
`EngineInput`, applies `ProviderPolicy` (allowing the declared native
providers by exact `Spec` hash + artifact sha256), calls `boot`, and
drives the stackless turn loop to idle. The brain exits through the
`rgh_host` provider's `exit` row.

`rgh_host/rut.jsonc` declares its native provider row; the crate under
`rgh_host/provider/` implements `out`, `eprint`, `write_file`,
`append_file`, `exit`, with its committed artifact under
`rgh_host/host/native/x86_64-unknown-linux-gnu/`.

## Offline tests

`cargo test -p rgh` runs with zero external network: the tests point the
brain at a local loopback HTTP server serving the fixture files in
`tests/fixtures/`, exercising usage errors, list output (the human-size
boundaries and the real jsDelivr tree), and binary file downloads through
the same native `http` and `rgh_host` providers. Test output and exit codes
are observed through env-named sink files (`RUT_RGH_OUT`, `RUT_RGH_ERR`,
`RUT_RGH_EXIT`); the real CLI writes stdout/stderr and exits with the
brain's code.
