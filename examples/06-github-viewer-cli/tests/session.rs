//! Example 06 offline session gate: the wasi http component and the
//! in-process rust rgh_host rows over a local loopback HTTP server (no
//! external network).

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;

use rut_driver::{Bundle, Pkg};
use rut_host::{HostEngine, Limits, ProviderPolicy, RutStringHandle};

#[path = "../src/rgh.rs"]
mod rgh;
#[path = "../src/world.rs"]
mod world;

const SRC: &str = include_str!("../src/index.rut");
const TREE_JSON: &str = include_str!("fixtures/tree.json");
const BOUNDARY_JSON: &str = include_str!("fixtures/tree-boundaries.json");
const BINARY_BODY: &[u8] = include_bytes!("fixtures/binary.jpg");
const NOTFOUND_BODY: &[u8] = include_bytes!("fixtures/notfound.json");

struct Server {
    port: u16,
}

impl Server {
    fn serve(routes: BTreeMap<String, (u16, Vec<u8>)>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                let path = head
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .trim_start_matches('/')
                    .split(['?', '#'])
                    .next()
                    .unwrap_or("")
                    .to_string();
                let (status, body) = routes
                    .get(&path)
                    .cloned()
                    .unwrap_or((404, NOTFOUND_BODY.to_vec()));
                let reason = if status == 200 { "OK" } else { "Not Found" };
                let head = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            }
        });
        Server { port }
    }
}

struct Sinks {
    _dir: rut_testkit::Scratch,
    out: PathBuf,
    err: PathBuf,
    exit: PathBuf,
}

impl Sinks {
    fn new() -> Sinks {
        let dir = rut_testkit::Scratch::new("rgh-session");
        Sinks {
            out: dir.join("out"),
            err: dir.join("err"),
            exit: dir.join("exit"),
            _dir: dir,
        }
    }
    fn lines(path: &PathBuf) -> Vec<String> {
        std::fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }
    fn code(path: &PathBuf) -> Option<i32> {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| s.trim().parse().ok())
    }
}

struct Run {
    out: Vec<String>,
    err: Vec<String>,
    code: i32,
}

fn run(src: &str, args: &[&str]) -> Run {
    run_with_sinks(src, args, Sinks::new())
}

fn run_with_sinks(src: &str, args: &[&str], sinks: Sinks) -> Run {
    std::env::set_var("RUT_RGH_OUT", &sinks.out);
    std::env::set_var("RUT_RGH_ERR", &sinks.err);
    std::env::set_var("RUT_RGH_EXIT", &sinks.exit);
    let world = world::load_project().expect("load world");
    let manifest = rut_driver::parse_manifest(include_str!("../rut.jsonc")).unwrap();
    let mut builder = Bundle::builder().root("rgh");
    for p in world.pkgs() {
        if p.name() != "rgh" {
            builder = builder.pkg(p.clone());
        }
    }
    let brain = Pkg::builder("rgh", src).manifest(manifest).build();
    let bundle = builder.pkg(brain).build();
    let compiled = rut_driver::Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .expect("compile brain");
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    let rust_targets = compiled.rust_provider_targets().to_vec();
    let limits = Limits {
        fuel: 250_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(64 * 1024 * 1024),
    };
    let target = rust_targets
        .iter()
        .find(|t| t.package_name == "rgh_host")
        .expect("rgh_host rust provider target");
    let mut engine = rut_wasmtime::Engine::builder(compiled.into_engine_input().unwrap())
        .provider_policy(ProviderPolicy::new())
        .rust_provider_for(target.package_hash, rgh::provider())
        .limits(limits)
        .build()
        .expect("engine");
    let joined = args.join("\n");
    let _ = engine.call_offer::<_, ()>("boot", (RutStringHandle::from(joined),));
    let _ = engine.drive(rut_host::Wait::Block);
    let code = Sinks::code(&sinks.exit).expect("brain exited");
    let out = Sinks::lines(&sinks.out);
    let err = Sinks::lines(&sinks.err);
    Run { out, err, code }
}

fn local_src(port: u16) -> String {
    SRC.replace(
        "https://data.jsdelivr.com",
        &format!("http://127.0.0.1:{port}/data.jsdelivr.com"),
    )
    .replace(
        "https://cdn.jsdelivr.net",
        &format!("http://127.0.0.1:{port}/cdn.jsdelivr.net"),
    )
}

#[test]
fn usage_errors_exit_two() {
    for (args, needle) in [
        (&[][..], "missing --repo=owner/name"),
        (&["--repo=o/r", "--ref=v1"], "missing a subcommand"),
        (&["--repo=plain", "--ref=v1", "list"], "not owner/name"),
    ] {
        let r = run(SRC, args);
        assert_eq!(r.code, 2, "{args:?}");
        assert!(
            r.err.first().is_some_and(|l| l.contains(needle)),
            "{args:?}: {:?}",
            r.err
        );
        assert!(r.out.is_empty());
    }
}

#[test]
fn list_boundary_tree_exact() {
    let mut routes = BTreeMap::new();
    // brain builds host URLs; local server keys full path including host.
    routes.insert(
        "data.jsdelivr.com/v1/packages/gh/acme/widgets@1.0.0".to_string(),
        (200, BOUNDARY_JSON.as_bytes().to_vec()),
    );
    let server = Server::serve(routes);
    let r = run(
        &local_src(server.port),
        &["--repo=acme/widgets", "--ref=1.0.0", "list"],
    );
    assert_eq!(r.code, 0, "err: {:?}", r.err);
    assert_eq!(
        r.out,
        [
            "a/one.txt\t0 B\tAAAA0AAA",
            "a/deep/two.bin\t1023 B\tBBBB1023",
            "a/deep/gate.bin\t1 MiB\tCCCC1MIB",
            "a/deep/gate1.bin\t1.0 MiB\tDDDD1M0B",
            "b/three.md\t1 KiB\tEEEE1KIB",
            "b/nohash.dat\t1.5 KiB\t-",
            "c/gib.txt\t1 GiB\tFFFF1GIB",
            "c/gibhalf.txt\t1.5 GiB\tGGGG1G5B",
            "top.txt\t7 B\tHHHH7B7B",
        ]
    );
}

#[test]
fn list_real_tree_and_download_binary() {
    let mut routes = BTreeMap::new();
    routes.insert(
        "data.jsdelivr.com/v1/packages/gh/jquery/jquery@3.7.1".to_string(),
        (200, TREE_JSON.as_bytes().to_vec()),
    );
    routes.insert(
        "cdn.jsdelivr.net/gh/jquery/jquery@3.7.1/test/data/1x1.jpg".to_string(),
        (200, BINARY_BODY.to_vec()),
    );
    let server = Server::serve(routes);
    let src = local_src(server.port);
    let r = run(&src, &["--repo=jquery/jquery", "--ref=3.7.1", "list"]);
    assert_eq!(r.code, 0, "{:?}", r.err);
    assert!(r.out.iter().any(|l| l.starts_with("test/data/text.txt\t")));
    assert!(r.out.iter().any(|l| l.starts_with("test/data/1x1.jpg\t")));

    let dest_scratch = rut_testkit::Scratch::new("rgh-dest");
    let dest = dest_scratch.join("1x1.jpg");
    let dest_arg = dest.to_string_lossy().into_owned();
    let r = run(
        &src,
        &[
            "--repo=jquery/jquery",
            "--ref=3.7.1",
            "download",
            "test/data/1x1.jpg",
            &dest_arg,
        ],
    );
    assert_eq!(r.code, 0, "{:?}", r.err);
    let got = std::fs::read(&dest).unwrap_or_default();
    assert_eq!(got, BINARY_BODY);
}
