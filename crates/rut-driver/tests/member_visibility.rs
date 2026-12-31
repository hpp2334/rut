//! Member visibility (L3) on the foreign inherent-method lanes: the
//! declared member dial rides every carried `GenMethodRow`, and the two
//! foreign entry doors (`compile_foreign_method_call` and
//! `project_foreign_member`) gate it before arity/signature work — across
//! instance calls, static calls, member values, generic structs, and the
//! end-to-end source-zip flow.

use std::path::Path;

use rut_driver::bundle::ModuleText;
use rut_driver::Pkg;

mod common;
use common as rut_vm;

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("member-vis-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn modpkg(spec: &str, root: &str, mods: Vec<(&str, &str)>) -> Pkg {
    Pkg::builder(spec, root)
        .children(
            mods.into_iter()
                .map(|(p, t)| {
                    let file = if p.ends_with(".rut") {
                        p.to_string()
                    } else {
                        format!("{p}.rut")
                    };
                    (
                        file.clone(),
                        ModuleText {
                            text: t.to_string(),
                            module_path: file,
                        },
                    )
                })
                .collect(),
        )
        .build()
}

fn compile_with_diags(pkgs: &[Pkg], entry: &str) -> Vec<String> {
    let mut program = rut_driver::Bundle::builder().root(entry);
    for p in pkgs {
        let heads: Vec<&str> = if p.name() == entry {
            pkgs.iter()
                .map(|q| q.name())
                .filter(|s| *s != p.name())
                .collect()
        } else {
            Vec::new()
        };
        program = program.pkg(
            p.clone()
                .with_manifest(rut_driver::Manifest::lib(p.name(), &heads)),
        );
    }
    let c = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile carries the diags");
    c.diags().iter().map(|d| d.message.clone()).collect()
}

/// The declaring package `shelf`: a plain struct with every member dial
/// on both instance and struct methods, and a generic struct carrying
/// the same matrix.
const SHELF: &str = "\
export struct Vault {
    n: int32;

    public function new() -> Vault { return Vault { n: 0 }; }
    public function value(self) -> int32 { return self.n + 1; }
    public(pkg) function pkg_m(self) -> int32 { return self.n + 2; }
    function secret(self) -> int32 { return self.n + 3; }
    public function public_new() -> Vault { return Vault { n: 1 }; }
    public(pkg) function pkg_new() -> Vault { return Vault { n: 2 }; }
    function secret_new() -> Vault { return Vault { n: 3 }; }
}
export function make() -> Vault { return Vault { n: 41 }; }
export struct Chest<T> {
    v: T;

    public function new(v: T) -> Self { return Self { v: v }; }
    public function get(self) -> T { return self.v; }
    public(pkg) function pkg_get(self) -> T { return self.v; }
    function secret_get(self) -> T { return self.v; }
    public function public_open(v: T) -> Self { return Self { v: v }; }
    public(pkg) function pkg_open(v: T) -> Self { return Self { v: v }; }
    function secret_open(v: T) -> Self { return Self { v: v }; }
}
export function make_chest(v: int32) -> Chest<int32> { return Chest::<int32>::new(v); }
";

fn shelf() -> Pkg {
    modpkg("shelf", SHELF, vec![])
}

fn assert_diag(diags: &[String], needle: &str) {
    assert!(
        diags.iter().any(|d| d.contains(needle)),
        "expected `{needle}` in {diags:?}"
    );
}

const SECRET_INSTANCE: &str =
    "`Vault.secret` — `secret` is private to package `shelf` — declare it `public` to cross";
const PKG_INSTANCE: &str = "`Vault.pkg_m` — `pkg_m` is `public(pkg)` — visible only inside package `shelf`; declare it `public` to cross";
const SECRET_STATIC: &str = "`Vault.secret_new` — `secret_new` is private to package `shelf` — declare it `public` to cross";
const PKG_STATIC: &str = "`Vault.pkg_new` — `pkg_new` is `public(pkg)` — visible only inside package `shelf`; declare it `public` to cross";
const SECRET_VALUE: &str =
    "`Vault.secret` — `secret` is private to package `shelf` — declare it `public` to cross";
const PKG_VALUE: &str = "`Vault.pkg_m` — `pkg_m` is `public(pkg)` — visible only inside package `shelf`; declare it `public` to cross";
const SECRET_GENERIC: &str = "`Chest.secret_get` — `secret_get` is private to package `shelf` — declare it `public` to cross";
const PKG_GENERIC: &str = "`Chest.pkg_get` — `pkg_get` is `public(pkg)` — visible only inside package `shelf`; declare it `public` to cross";
const SECRET_GENERIC_OPEN: &str = "`Chest.secret_open` — `secret_open` is private to package `shelf` — declare it `public` to cross";
const PKG_GENERIC_OPEN: &str = "`Chest.pkg_open` — `pkg_open` is `public(pkg)` — visible only inside package `shelf`; declare it `public` to cross";

#[test]
fn instance_calls_gate_on_member_dial() {
    // public crosses clean
    let src = "import { make } from \"shelf\";\n\
               offer function main() -> int32 { let v = make(); return v.value(); }\n";
    let diags = compile_with_diags(&[shelf(), modpkg("app", src, vec![])], "app");
    assert!(diags.is_empty(), "public method crosses: {diags:?}");

    for (call, expect) in [("v.secret()", SECRET_INSTANCE), ("v.pkg_m()", PKG_INSTANCE)] {
        let src = format!(
            "import {{ make }} from \"shelf\";\n\
             offer function main() -> int32 {{ let v = make(); return {call}; }}\n"
        );
        let diags = compile_with_diags(&[shelf(), modpkg("app", &src, vec![])], "app");
        assert_eq!(diags.len(), 1, "`{call}` refuses once: {diags:?}");
        assert_diag(&diags, expect);
    }

    // the visibility gate precedes arity/self work: a private method
    // called with the wrong arity still reports visibility
    let src = "import { make } from \"shelf\";\n\
               offer function main() -> int32 { let v = make(); return v.secret(1, 2); }\n";
    let diags = compile_with_diags(&[shelf(), modpkg("app", src, vec![])], "app");
    assert_eq!(
        diags.len(),
        1,
        "bad arity still reports visibility: {diags:?}"
    );
    assert_diag(&diags, SECRET_INSTANCE);
    assert!(
        !diags.iter().any(|d| d.contains("call arity")),
        "arity must not win over visibility: {diags:?}"
    );
}

#[test]
fn static_calls_gate_on_member_dial() {
    let src = "import { Vault } from \"shelf\";\n\
               offer function main() -> int32 { return Vault::public_new().value(); }\n";
    let diags = compile_with_diags(&[shelf(), modpkg("app", src, vec![])], "app");
    assert!(diags.is_empty(), "public static crosses: {diags:?}");

    for (call, expect) in [
        ("Vault::secret_new()", SECRET_STATIC),
        ("Vault::pkg_new()", PKG_STATIC),
    ] {
        let src = format!(
            "import {{ Vault }} from \"shelf\";\n\
             offer function main() -> int32 {{ let _ = {call}; return 0; }}\n"
        );
        let diags = compile_with_diags(&[shelf(), modpkg("app", &src, vec![])], "app");
        assert_eq!(diags.len(), 1, "`{call}` refuses once: {diags:?}");
        assert_diag(&diags, expect);
    }
}

#[test]
fn member_values_gate_on_member_dial() {
    let src = "import { Vault } from \"shelf\";\n\
               offer function main() -> int32 { let f = Vault::value; let v = Vault::new(); return f(v); }\n";
    let diags = compile_with_diags(&[shelf(), modpkg("app", src, vec![])], "app");
    assert!(diags.is_empty(), "public member value crosses: {diags:?}");

    for (value, expect) in [("Vault::secret", SECRET_VALUE), ("Vault::pkg_m", PKG_VALUE)] {
        let src = format!(
            "import {{ Vault }} from \"shelf\";\n\
             offer function main() -> nil {{ let _f = {value}; }}\n"
        );
        let diags = compile_with_diags(&[shelf(), modpkg("app", &src, vec![])], "app");
        assert_eq!(diags.len(), 1, "`{value}` refuses once: {diags:?}");
        assert_diag(&diags, expect);
    }
}

#[test]
fn generic_struct_methods_gate_on_member_dial() {
    // public generic method + public generic static cross clean
    let src = "import { make_chest, Chest } from \"shelf\";\n\
               offer function main() -> int32 {\n\
               \x20   let c = make_chest(41);\n\
               \x20   let d = Chest::<int32>::public_open(1);\n\
               \x20   return c.get() + d.get();\n\
               }\n";
    let diags = compile_with_diags(&[shelf(), modpkg("app", src, vec![])], "app");
    assert!(diags.is_empty(), "public generic method crosses: {diags:?}");

    for (call, expect) in [
        ("c.secret_get()", SECRET_GENERIC),
        ("c.pkg_get()", PKG_GENERIC),
        ("Chest::<int32>::secret_open(1).get()", SECRET_GENERIC_OPEN),
        ("Chest::<int32>::pkg_open(1).get()", PKG_GENERIC_OPEN),
    ] {
        let src = format!(
            "import {{ make_chest, Chest }} from \"shelf\";\n\
             offer function main() -> int32 {{ let c = make_chest(41); return {call}; }}\n"
        );
        let diags = compile_with_diags(&[shelf(), modpkg("app", &src, vec![])], "app");
        assert_eq!(diags.len(), 1, "`{call}` refuses once: {diags:?}");
        assert_diag(&diags, expect);
    }
}

/// The member visibility law end to end over the real walk flow: the
/// declaring package rides a source zip, `public` members run, and
/// `public(pkg)`/private refuse with the declaring package named.
#[test]
fn member_visibility_methods_cross_package_runs() {
    use common::{empty, load, pack_zip, Table};
    use std::collections::BTreeMap;

    let shelf_zip = |root: &Path| {
        let dep = root.join("shelf");
        write(&dep, "rut.jsonc", r#"{ "name": "shelf" }"#);
        write(&dep, "src/index.rut", SHELF);
        pack_zip(&dep, &empty()).expect("pack the shelf dep")
    };
    let app_with = |body: &str, root: &Path| {
        let app = root.join("app");
        write(
            &app,
            "rut.jsonc",
            r#"{ "name": "app", "deps": { "shelf": { "url": "https://cdn.example/x/shelf.zip" } } }"#,
        );
        write(&app, "src/index.rut", body);
        app
    };
    let mount = |app: &Path, zip: &[u8]| {
        let sha: String = {
            use sha2::{Digest, Sha256};
            let mut h = Sha256::new();
            h.update(zip);
            h.finalize().iter().map(|b| format!("{b:02x}")).collect()
        };
        write(
            app,
            "rut.lock",
            &format!(
                r#"{{ "format": "rutlock", "format_version": 2, "deps": [{{ "pkg": "shelf", "url": "https://cdn.example/x/shelf.zip", "sha256": "{sha}" }}] }}"#
            ),
        );
        let mut map = BTreeMap::new();
        map.insert("https://cdn.example/x/shelf.zip".to_string(), zip.to_vec());
        load(app, &Table::from(map).depot()).expect("mount the shelf zip")
    };
    let run_go = |program: rut_driver::Bundle| -> i32 {
        let g = rut_driver::Session::builder()
            .bundle(program)
            .build()
            .compile()
            .expect("compile the walk");
        assert!(
            common::GraphOutput::from_compiled(g.clone())
                .diags
                .is_empty(),
            "{:?}",
            common::GraphOutput::from_compiled(g.clone())
                .diags
                .iter()
                .map(|d| &d.message)
                .collect::<Vec<_>>()
        );
        let flat = common::GraphOutput::from_compiled(g.clone())
            .program
            .expect("linked program");
        let mut vm = rut_vm::interp::Vm::builder()
            .program(std::rc::Rc::new(flat))
            .limits(rut_vm::interp::Limits {
                fuel: Some(2_000_000),
                heap_limit_bytes: Some(16 * 1024 * 1024),
            })
            .hosts(rut_vm::interp::HostRegistry::new())
            .build()
            .expect("vm");
        vm.call::<_, i32>("go", ()).expect("run go")
    };

    let root = scratch("xpkg-run");
    let zip = shelf_zip(&root);

    // `public` methods run across the package door — instance, static,
    // and generic
    let app = app_with(
        "import { make, make_chest, Vault } from \"shelf\";\n\
         offer function go() -> int32 {\n\
         \x20   let v = make();\n\
         \x20   let c = make_chest(41);\n\
         \x20   return v.value() + c.get() + Vault::public_new().value();\n\
         }\n",
        &root,
    );
    assert_eq!(run_go(mount(&app, &zip)), 85, "public methods run across");

    for (call, expect) in [
        (
            "v.secret()",
            "`Vault.secret` — `secret` is private to package `shelf` — declare it `public` to cross",
        ),
        (
            "v.pkg_m()",
            "`Vault.pkg_m` — `pkg_m` is `public(pkg)` — visible only inside package `shelf`; declare it `public` to cross",
        ),
        (
            "Vault::secret_new().value()",
            "`Vault.secret_new` — `secret_new` is private to package `shelf` — declare it `public` to cross",
        ),
        (
            "Vault::pkg_new().value()",
            "`Vault.pkg_new` — `pkg_new` is `public(pkg)` — visible only inside package `shelf`; declare it `public` to cross",
        ),
    ] {
        let body = format!(
            "import {{ make, Vault }} from \"shelf\";\n\
             offer function go() -> int32 {{ let v = make(); return {call}; }}\n"
        );
        let app = app_with(&body, &root);
        let loaded = mount(&app, &zip);
        let g = rut_driver::Session::builder()
            .bundle(loaded)
            .build()
            .compile()
            .expect("compile carries the diags");
        let diags: Vec<String> = common::GraphOutput::from_compiled(g)
            .diags
            .iter()
            .map(|d| d.message.clone())
            .collect();
        assert_diag(&diags, expect);
    }
}
