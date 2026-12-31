//! Host-row visibility contract: a host row is a package-internal demand
//! regardless of `export`/`public` — a provider implementation requires no
//! `pub` — while `export` only adds the row to the package's rut-facing
//! export surface.

mod common;

const SERVER: &str = "\
host function local_hash(x: string) -> uint64;

export host function public_hash(x: string) -> uint64;

export function hash(x: string) -> uint64 {
    return local_hash(x);
}
";

fn compile(server: &str, app: &str) -> Result<rut_driver::CompiledRun, rut_driver::RunError> {
    let program = rut_driver::Bundle::builder()
        .pkg(rut_driver::Pkg::builder("server", server).build())
        .pkg(
            rut_driver::Pkg::builder("app", app)
                .manifest(rut_driver::Manifest::lib("app", &["server"]))
                .build(),
        )
        .root("app")
        .build();
    rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
}

#[test]
fn private_and_exported_host_rows_both_emit_provider_demands() {
    let app = "\
import { public_hash, hash } from \"server\";

offer function main() -> uint64 {
    return public_hash(\"a\") + hash(\"b\");
}
";
    let compiled = compile(SERVER, app).expect("composes");
    assert!(
        compiled.diags().is_empty(),
        "server and consumer compile clean: {:?}",
        compiled.diags()
    );
    let demands = &compiled.emitted().expect("emitted").host_demands;
    let server_leaves: Vec<&str> = demands
        .iter()
        .filter(|d| d.package_name == "server")
        .map(|d| d.leaf.as_str())
        .collect();
    assert!(
        server_leaves.contains(&"local_hash"),
        "the private row still lays its demand: {server_leaves:?}"
    );
    assert!(
        server_leaves.contains(&"public_hash"),
        "the exported row lays its demand too: {server_leaves:?}"
    );
}

#[test]
fn consumers_import_exported_rows_and_refuse_the_private_one() {
    let ok = compile(
        SERVER,
        "import { public_hash, hash } from \"server\";\noffer function main() -> uint64 { return public_hash(\"a\") + hash(\"b\"); }\n",
    )
    .expect("composes");
    assert!(
        ok.diags().is_empty(),
        "exported host row and ordinary exported fn are importable: {:?}",
        ok.diags()
    );

    let refused = compile(
        SERVER,
        "import { local_hash } from \"server\";\noffer function main() -> nil { let _ = local_hash(\"a\"); }\n",
    )
    .expect("the compile carries the diag");
    assert!(
        refused
            .diags()
            .iter()
            .any(|d| d.message.contains("`local_hash`") && d.message.contains("not exported")),
        "a private host row is not importable from outside: {:?}",
        refused.diags()
    );
}

#[test]
fn a_public_free_host_row_still_lays_its_provider_demand() {
    let server = "\
host function hidden(x: int64) -> int64;

export function wrapper(x: int64) -> int64 {
    return hidden(x);
}
";
    let app = "import { wrapper } from \"server\";\noffer function main() -> int64 { return wrapper(3); }\n";
    let compiled = compile(server, app).expect("composes");
    assert!(
        compiled.diags().is_empty(),
        "the public-free row compiles clean: {:?}",
        compiled.diags()
    );
    let demands = &compiled.emitted().expect("emitted").host_demands;
    assert!(
        demands
            .iter()
            .any(|d| d.package_name == "server" && d.leaf == "hidden"),
        "no `export`/`public` is required for the provider demand: {:?}",
        demands
    );
}
