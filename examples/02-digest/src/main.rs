//! 02-digest — a Rust app embedding rut.
//!
//! `index.rut` is the application: byte-level encodings (hex, base64),
//! crypto digests (MD5, SHA-1, SHA-256, SHA-512), hashmap hash keys
//! (CRC-32, FNV-1a 32/64, djb2, sdbm), and a JSON codec — everything
//! flowing over `bytes`/`string`/`opaque`, the shapes that
//! cross the host boundary.
//!
//! This file is the embedder AND the oracle: every rut result below is
//! checked against independent Rust — the RustCrypto hash crates,
//! `base64`, `crc32fast`, and `serde_json` (plus three-line references
//! for FNV/djb2/sdbm, which have no canonical crate) — and the demo
//! prints the verdict per row. Nothing in `index.rut` knows about the
//! crates; only the host compares.

use base64::Engine as _;
use md5::Digest as _;
use rut_host::{HostEngine, Limits, ProviderPolicy, RutBytesHandle, RutStringHandle};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
fn md5_hex(b: &[u8]) -> String {
    hex(&md5::Md5::digest(b))
}
fn sha1_hex(b: &[u8]) -> String {
    hex(&sha1::Sha1::digest(b))
}
fn sha256_hex(b: &[u8]) -> String {
    hex(&sha2::Sha256::digest(b))
}
fn sha512_hex(b: &[u8]) -> String {
    hex(&sha2::Sha512::digest(b))
}

// the hash-key trio with no canonical crate: three-line references
fn fnv1a32(b: &[u8]) -> u32 {
    let mut h = 0x811c9dc5u32;
    for &x in b {
        h ^= x as u32;
        h = h.wrapping_mul(16777619);
    }
    h
}
fn fnv1a64(b: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}
fn djb2(b: &[u8]) -> u64 {
    let mut h = 5381u64;
    for &x in b {
        h = h.wrapping_mul(33).wrapping_add(x as u64);
    }
    h
}
fn sdbm(b: &[u8]) -> u64 {
    let mut h = 0u64;
    for &x in b {
        h = (x as u64).wrapping_add(h.wrapping_mul(65599));
    }
    h
}

// offer shorthands (the session pattern from 00-todolist / 01-sort)
fn rut_hex_enc(vm: &mut rut_wasmtime::Engine, data: &[u8]) -> String {
    let out: RutStringHandle = vm
        .call_offer("hex_enc", (RutBytesHandle::from(data),))
        .unwrap();
    out.to_string()
}

fn rut_b64_enc(vm: &mut rut_wasmtime::Engine, data: &[u8], url: bool) -> String {
    let out: RutStringHandle = vm
        .call_offer("b64_enc", (RutBytesHandle::from(data), url))
        .unwrap();
    out.to_string()
}

fn rut_crc32(vm: &mut rut_wasmtime::Engine, data: &[u8]) -> u32 {
    vm.call_offer("crc32", (RutBytesHandle::from(data),))
        .unwrap()
}

fn rut_fnv1a32(vm: &mut rut_wasmtime::Engine, data: &[u8]) -> u32 {
    vm.call_offer("fnv1a32", (RutBytesHandle::from(data),))
        .unwrap()
}

fn rut_fnv1a64(vm: &mut rut_wasmtime::Engine, data: &[u8]) -> u64 {
    vm.call_offer("fnv1a64", (RutBytesHandle::from(data),))
        .unwrap()
}

fn rut_djb2(vm: &mut rut_wasmtime::Engine, data: &[u8]) -> u64 {
    vm.call_offer("djb2", (RutBytesHandle::from(data),))
        .unwrap()
}

fn rut_sdbm(vm: &mut rut_wasmtime::Engine, data: &[u8]) -> u64 {
    vm.call_offer("sdbm", (RutBytesHandle::from(data),))
        .unwrap()
}

/// The embedder's ENTIRE load half — the packer's one door: pack the
/// directory over the two seams and parse the bytes back. The project
/// is this directory; the deps ride the DEPOT — the conventional
/// embedder depot, `FileDepot::at(&mut fs, &rut_home_key()?)` (install-first:
/// `rut install` fills it; a miss is the loud install recipe, never a
/// network call).
fn load(base: &std::path::Path) -> Result<rut_driver::Bundle, rut_driver::RunError> {
    let fs = rut_native::Disk::new();
    let root = rut_native::resolve_cwd(base).map_err(|e| {
        rut_driver::RunError::law(format!("cannot resolve {}: {e}", base.display()))
    })?;
    let home = rut_native::rut_home_key()
        .map_err(|e| rut_driver::RunError::law(format!("cannot resolve the rut home: {e}")))?;
    let mut depot_fs = rut_native::Disk::new();
    let depot = rut_driver::FileDepot::at(&mut depot_fs, &home);
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&root)
        .map_err(|e| rut_driver::RunError::law(e.to_string()))?;
    rut_driver::Bundle::parse(packed.bytes())
}

fn main() {
    // the manifest lane: this dir's `rut.jsonc` carries the deps
    // (`json` as a CDN bundle — the LIGHT consumer world; the
    // manifest header owns that story), the packer mounts exactly the
    // declared closure — then the run chain (the core prelude auto-rides;
    // the host bodies ride the binding lane), verify, drive
    let program =
        load(std::path::Path::new(env!("CARGO_MANIFEST_DIR"))).expect("load the module dir");
    let chain = rut_driver::Session::builder().bundle(program);
    let compiled = chain.build().compile().expect("compile the module dir");
    if !compiled.diags().is_empty() {
        eprint!("{}", compiled.render_diags());
        std::process::exit(1);
    }
    let limits = Limits {
        fuel: 50_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(64 * 1024 * 1024),
    };
    let mut vm = rut_wasmtime::Engine::builder(compiled.into_engine_input().expect("input"))
        .provider_policy(ProviderPolicy::new())
        .limits(limits)
        .build()
        .unwrap();

    // ---- hex + base64 read-back -------------------------------------
    let msg = b"rut!";
    println!("hex({msg:?}) = {}", rut_hex_enc(&mut vm, msg));
    for (data, url) in [
        (b"foobar" as &[u8], false),
        (b"foobar" as &[u8], true),
        (b"ru" as &[u8], false),
    ] {
        let rut = rut_b64_enc(&mut vm, data, url);
        let want = if url {
            base64::engine::general_purpose::URL_SAFE.encode(data)
        } else {
            base64::engine::general_purpose::STANDARD.encode(data)
        };
        println!("b64({data:?}, url={url}) = {rut}  {}", verdict(rut == want));
    }

    // ---- the oracle table: rut vs the crates ------------------------
    let blob = lcg(1024, 42);
    let inputs: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("\"abc\"", b"abc".to_vec()),
        ("1 KiB lcg(42)", blob),
    ];
    println!("digests, rut vs crates:");
    let mut all_ok = true;
    for (label, data) in &inputs {
        for (algo, want) in [
            ("md5", md5_hex(data)),
            ("sha1", sha1_hex(data)),
            ("sha256", sha256_hex(data)),
            ("sha512", sha512_hex(data)),
        ] {
            let before = vm.fuel_used();
            // v1.1 error convention: `(T, err)` — the tuple crosses typed
            let (got, _err): (RutBytesHandle, RutStringHandle) = vm
                .call_offer(
                    "digest",
                    (
                        RutStringHandle::from(algo),
                        RutBytesHandle::from(data.as_slice()),
                    ),
                )
                .unwrap();
            let got = hex(got.as_slice());
            let ok = got == want;
            all_ok &= ok;
            println!(
                "  {algo:<7} {label:<13} fuel {:>7}  {}  {}",
                vm.fuel_used() - before,
                got,
                verdict(ok)
            );
        }
    }

    // ---- hash keys over real data: a JSON document ------------------
    let json_text: RutStringHandle = vm.call_offer("sample_doc", ()).unwrap();
    println!("sample_doc -> {}", json_text.as_str());
    println!(
        "serde_json parses it: {}",
        verdict(serde_json::from_str::<serde_json::Value>(json_text.as_str()).is_ok())
    );
    let data = json_text.as_str().as_bytes();
    println!("hash keys over that JSON text:");
    let rows: Vec<(&str, u64, u64)> = vec![
        (
            "crc32",
            u64::from(rut_crc32(&mut vm, data)),
            crc32fast::hash(data) as u64,
        ),
        (
            "fnv1a32",
            u64::from(rut_fnv1a32(&mut vm, data)),
            fnv1a32(data) as u64,
        ),
        ("fnv1a64", rut_fnv1a64(&mut vm, data), fnv1a64(data)),
        ("djb2", rut_djb2(&mut vm, data), djb2(data)),
        ("sdbm", rut_sdbm(&mut vm, data), sdbm(data)),
    ];
    let wide = rows
        .iter()
        .any(|(n, _, _)| *n != "crc32" && *n != "fnv1a32");
    for (name, got, want) in rows {
        all_ok &= got == want;
        let fmt = |x: u64| {
            if wide && name != "crc32" && name != "fnv1a32" {
                format!("{x:016x}")
            } else {
                format!("{x:08x}")
            }
        };
        println!("  {name:<7} {}  {}", fmt(got), verdict(got == want));
    }

    // ---- JSON round-trip --------------------------------------------
    let tricky = r#"{"a":[1,2.5,-3e2],"s":"quote \" back \\ nl \n end","n":null,"t":true,"f":false,"o":{"x":[]}}"#;
    let (rt, _err): (RutStringHandle, RutStringHandle) = vm
        .call_offer("json_roundtrip", (RutStringHandle::from(tricky),))
        .unwrap();
    let equal = serde_json::from_str::<serde_json::Value>(rt.as_str()).unwrap()
        == serde_json::from_str::<serde_json::Value>(tricky).unwrap();
    all_ok &= equal;
    println!("json_roundtrip(tricky) = {}", rt.as_str());
    println!("  semantically equal to serde_json: {}", verdict(equal));

    // ---- error paths are values, not traps --------------------------
    let (_v, err): (RutBytesHandle, RutStringHandle) = vm
        .call_offer("hex_dec", (RutStringHandle::from("zz"),))
        .unwrap();
    println!("hex_dec(\"zz\")   = {:?}", err.as_str());
    let (_v, err): (RutBytesHandle, RutStringHandle) = vm
        .call_offer("b64_dec", (RutStringHandle::from("!*"), false))
        .unwrap();
    println!("b64_dec(\"!*\")   = {:?}", err.as_str());
    // the offer-err shape: json_dec crosses as `(?string, string)` — the
    // failure leg is (None, why), the success leg (Some(text), "") — the
    // nil-flattened decode, pinned by this demo
    let (o, err): (Option<RutStringHandle>, RutStringHandle) = vm
        .call_offer("json_dec", (RutStringHandle::from("{,}"),))
        .unwrap();
    assert!(
        o.is_none() && !err.is_empty(),
        "a failed json_dec is (nil, why)"
    );
    println!("json_dec(\"{{,}}\") = {:?}", err.as_str());
    let (o, err): (Option<RutStringHandle>, RutStringHandle) = vm
        .call_offer("json_dec", (RutStringHandle::from(r#"{"a":1}"#),))
        .unwrap();
    assert!(
        o.is_some() && err.is_empty(),
        "a good json_dec is (Some, \"\") — exactly-one-non-nil"
    );
    println!("json_dec(\"{{\\\"a\\\":1}}\") = ok ({})", err.is_empty());

    println!("fuel used: {} of 50000000", vm.fuel_used());
    println!("all cross-checks: {}", verdict(all_ok));
}

fn verdict(ok: bool) -> &'static str {
    if ok {
        "OK"
    } else {
        "MISMATCH"
    }
}

/// deterministic LCG bytes — the same generator `fill` uses in 01-sort
fn lcg(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed | 1;
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        out.push((x >> 16) as u8);
    }
    out
}
