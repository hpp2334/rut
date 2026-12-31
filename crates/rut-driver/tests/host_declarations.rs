//! The driver's host-declaration query reads the parsed package docs:
//! a package declares host rows when any clean module's root items carry a
//! `Linkage::Host` function — the browser mount check uses this instead of
//! a compiler query.

use std::collections::BTreeMap;

use rut_driver::bundle::ModuleText;
use rut_driver::Pkg;

fn pkg(root: &str, children: &[(&str, &str)]) -> Pkg {
    let children: BTreeMap<String, ModuleText> = children
        .iter()
        .map(|(path, text)| {
            (
                path.to_string(),
                ModuleText {
                    text: text.to_string(),
                    module_path: path.to_string(),
                },
            )
        })
        .collect();
    Pkg::builder("app", root).children(children).build()
}

#[test]
fn host_rows_are_declared_on_root_or_child_modules() {
    assert!(pkg("export host function ping() -> int32;\n", &[]).declares_host_rows());
    assert!(pkg("export host async function ping() -> int32;\n", &[]).declares_host_rows());
    assert!(pkg(
        "export function root_fn() -> int32 { return 0; }\n",
        &[("child.rut", "export host function ping() -> int32;\n")],
    )
    .declares_host_rows());
    assert!(!pkg(
        "export function root_fn() -> int32 { return 0; }\n",
        &[(
            "child.rut",
            "export function child_fn() -> int32 { return 1; }\n"
        )],
    )
    .declares_host_rows());
}

#[test]
fn a_broken_module_contributes_no_host_rows() {
    assert!(!pkg("export host function ping() -> int32;\nlet = ;\n", &[],).declares_host_rows());
    assert!(pkg(
        "export host function ping() -> int32;\n",
        &[(
            "child.rut",
            "export host function gone() -> int32;\nlet = ;\n"
        )],
    )
    .declares_host_rows());
}
