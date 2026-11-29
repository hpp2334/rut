//! The mod-mount laws — [`mount_mod_children`]'s declaration-order
//! mount, the two child spellings and their loud ambiguity, the cycle
//! guard, the `rut.mods` rows codec, and [`collect_module_set`]'s
//! decl-row collection over host and source trees. Moved verbatim from
//! `src/mods.rs`'s `#[cfg(test)]` module; only the imports went
//! explicit. The [`FakeFs`] helper rides along — the child lookup is
//! a closure seam, so the FS is a map, no disk anywhere.

use std::collections::BTreeMap;

use rut_ast::parser::Mode;
use rut_ast::Vis;
use rut_driver::mods::{mount_rows, parse_rows, rows_json, DeclKind};
use rut_driver::{
    collect_module_set, mount_mod_children, ChildLookup, ModSource, Mounted, MountedBody,
};

/// A fake FS: mod path → the file text, with canonical identities
/// aliased through `aliases` (mod path → canon) to simulate
/// symlinks. Everything else answers Missing.
struct FakeFs {
    files: BTreeMap<String, String>,
    aliases: BTreeMap<String, String>,
}

impl FakeFs {
    fn lookup(&mut self, parent: &str, name: &str) -> Result<ChildLookup, String> {
        self.lookup_as(parent, name, "mod.rut")
    }

    /// the flavor-aware twin: `file` is the directory form's file
    /// name the found child reports (`mod.rut`, the Decl test's
    /// `mod.d.rut`)
    fn lookup_as(&mut self, parent: &str, name: &str, file: &str) -> Result<ChildLookup, String> {
        let child = if parent.is_empty() {
            name.to_string()
        } else {
            format!("{parent}/{name}")
        };
        match self.files.get(&child) {
            Some(text) => {
                let canon = self
                    .aliases
                    .get(&child)
                    .cloned()
                    .unwrap_or_else(|| child.clone());
                Ok(ChildLookup::Found {
                    text: text.clone(),
                    canon,
                    file: format!("{child}/{file}"),
                })
            }
            None => Ok(ChildLookup::Missing),
        }
    }

    /// the single-file spelling: the file's record is the sibling
    /// `NAME.rut` (the map keyed by the logical mod path)
    fn lookup_file_form(&mut self, parent: &str, name: &str) -> Result<ChildLookup, String> {
        let dir = if parent.is_empty() {
            name.to_string()
        } else {
            format!("{parent}/{name}")
        };
        match self.files.get(&dir) {
            Some(text) => Ok(ChildLookup::Found {
                text: text.clone(),
                canon: dir.clone(),
                file: format!("{dir}.rut"),
            }),
            None => Ok(ChildLookup::Missing),
        }
    }
}

#[test]
fn mounts_two_levels_in_declaration_order() {
    let mut fs = FakeFs {
        files: BTreeMap::from([
            (
                "layout".into(),
                "pub mod grid;\npub fn span() -> i32 { return 1; }\n".into(),
            ),
            (
                "layout/grid".into(),
                "pub fn cell() -> i32 { return 2; }\n".into(),
            ),
        ]),
        aliases: BTreeMap::new(),
    };
    let mods = mount_mod_children(
        "mod layout;\nentry fn main() {}\n",
        "root",
        Mode::Impl,
        "mod.rut",
        &mut |p, n| fs.lookup(p, n),
    )
    .unwrap();
    assert_eq!(
        mods.keys().collect::<Vec<_>>(),
        vec!["layout", "layout/grid"]
    );
    assert_eq!(mods["layout"].vis, Vis::Self_);
    assert_eq!(mods["layout/grid"].vis, Vis::Pub);
    assert!(mods["layout"].text.starts_with("pub mod grid;"));
}

#[test]
fn missing_child_names_both_spellings() {
    let mut fs = FakeFs {
        files: BTreeMap::new(),
        aliases: BTreeMap::new(),
    };
    let err = mount_mod_children("mod grid;", "root", Mode::Impl, "mod.rut", &mut |p, n| {
        fs.lookup(p, n)
    })
    .unwrap_err();
    assert_eq!(err, "`mod grid;` in mod.rut — no `grid/mod.rut` beside it");
    // a nested declaration names the declaring file
    let mut fs = FakeFs {
        files: BTreeMap::from([("layout".into(), "mod grid;\n".into())]),
        aliases: BTreeMap::new(),
    };
    let err = mount_mod_children("mod layout;", "root", Mode::Impl, "mod.rut", &mut |p, n| {
        fs.lookup(p, n)
    })
    .unwrap_err();
    assert_eq!(
        err,
        "`mod grid;` in layout/mod.rut — no `grid/mod.rut` beside it"
    );
}

#[test]
fn a_file_child_mounts_and_the_diagnostics_spell_its_name() {
    // the single-file spelling: `mod imp;` mounts `imp.rut` — and
    // a declaration INSIDE it names `imp.rut` as the declaring
    // file, never the directory-form guess
    let mut fs = FakeFs {
        files: BTreeMap::from([
            (
                "imp".into(),
                "pub fn one() -> i32 { return 1; }\nmod deep;\n".into(),
            ),
            (
                "imp/deep".into(),
                "pub fn two() -> i32 { return 2; }\n".into(),
            ),
        ]),
        aliases: BTreeMap::new(),
    };
    let mods = mount_mod_children(
        "mod imp;\nentry fn main() {}\n",
        "root",
        Mode::Impl,
        "mod.rut",
        &mut |p, n| fs.lookup_file_form(p, n),
    )
    .unwrap();
    assert_eq!(mods.keys().collect::<Vec<_>>(), vec!["imp", "imp/deep"]);
    // the missing-child error inside the file child names ITS file
    // (the found child's root-relative record)
    let mut fs = FakeFs {
        files: BTreeMap::from([("imp".into(), "mod gone;\n".into())]),
        aliases: BTreeMap::new(),
    };
    let err = mount_mod_children("mod imp;", "root", Mode::Impl, "mod.rut", &mut |p, n| {
        fs.lookup_file_form(p, n)
    })
    .unwrap_err();
    assert_eq!(err, "`mod gone;` in imp.rut — no `gone/mod.rut` beside it");
}

#[test]
fn both_spellings_are_the_loud_ambiguity() {
    let mut fs = FakeFs {
        files: BTreeMap::new(),
        aliases: BTreeMap::new(),
    };
    let err = mount_mod_children("mod imp;", "root", Mode::Impl, "mod.rut", &mut |p, n| {
        if p.is_empty() {
            Ok(ChildLookup::Ambiguous)
        } else {
            fs.lookup(p, n)
        }
    })
    .unwrap_err();
    assert_eq!(
        err,
        "`mod imp;` in mod.rut — both `imp/mod.rut` and `imp.rut` exist; \
         the mount is ambiguous — keep one"
    );
    // a nested declaration names the declaring file (here the
    // single-file child's own spelling)
    let err = mount_mod_children("mod layout;", "root", Mode::Impl, "mod.rut", &mut |p, n| {
        if p == "layout" {
            Ok(ChildLookup::Ambiguous)
        } else if p.is_empty() {
            Ok(ChildLookup::Found {
                text: "mod grid;\n".into(),
                canon: "layout".into(),
                file: "layout.rut".to_string(),
            })
        } else {
            fs.lookup(p, n)
        }
    })
    .unwrap_err();
    assert_eq!(
        err,
        "`mod grid;` in layout.rut — both `grid/mod.rut` and `grid.rut` exist; \
         the mount is ambiguous — keep one"
    );
}

#[test]
fn cyclic_mount_names_the_alias() {
    // a/mod.rut declares `mod b;`; the b file aliases a's file —
    // the canonical identity repeats inside the chain: the loud cycle
    let mut fs = FakeFs {
        files: BTreeMap::from([
            ("a".into(), "mod b;\n".into()),
            ("a/b".into(), "mod b;\n".into()),
        ]),
        aliases: BTreeMap::from([("a/b".into(), "a".into())]),
    };
    let err = mount_mod_children("mod a;", "root", Mode::Impl, "mod.rut", &mut |p, n| {
        fs.lookup(p, n)
    })
    .unwrap_err();
    assert_eq!(
        err,
        "cyclic mod: `b` (a/b/mod.rut) is already being mounted"
    );
}

#[test]
fn first_mount_wins_on_a_repeated_declaration() {
    let mut fs = FakeFs {
        files: BTreeMap::from([("a".into(), "pub fn one() -> i32 { return 1; }\n".into())]),
        aliases: BTreeMap::new(),
    };
    let mods = mount_mod_children(
        "mod a;\nmod a;\n",
        "root",
        Mode::Impl,
        "mod.rut",
        &mut |p, n| fs.lookup(p, n),
    )
    .unwrap();
    assert_eq!(mods.len(), 1, "the second `mod a;` mounts nothing new");
}

#[test]
fn a_broken_file_mounts_childless_and_the_compile_reports_it() {
    // the child's syntax error is the compile's loud half; the
    // mount itself stays silent (decl-walking a broken file would
    // guess)
    let mut fs = FakeFs {
        files: BTreeMap::from([("a".into(), "fn broken( {{".into())]),
        aliases: BTreeMap::new(),
    };
    let mods = mount_mod_children("mod a;", "root", Mode::Impl, "mod.rut", &mut |p, n| {
        fs.lookup(p, n)
    })
    .unwrap();
    assert_eq!(mods.len(), 1);
}

#[test]
fn decl_flavor_mounts_mod_d_rut_and_names_it() {
    // the host surface tree: the same core over the Decl flavor —
    // `NAME/mod.d.rut` is the module file, and every diagnostic
    // names that spelling
    let mut fs = FakeFs {
        files: BTreeMap::from([
            (
                "net".into(),
                "pub mod tls;\npub host fn connect(url: str) -> opaque;\n".into(),
            ),
            (
                "net/tls".into(),
                "pub host fn handshake(c: opaque) -> opaque;\n".into(),
            ),
        ]),
        aliases: BTreeMap::new(),
    };
    let mods = mount_mod_children(
        "pub mod net;\npub host fn legacy_ping() -> bool;\n",
        "root",
        Mode::Decl,
        "mod.d.rut",
        &mut |p, n| fs.lookup_as(p, n, "mod.d.rut"),
    )
    .unwrap();
    assert_eq!(mods.keys().collect::<Vec<_>>(), vec!["net", "net/tls"]);
    assert_eq!(mods["net"].vis, Vis::Pub);
    assert!(mods["net/tls"].text.contains("handshake"));
    // the missing-child error names `mod.d.rut`, the declaring file included
    let mut fs = FakeFs {
        files: BTreeMap::new(),
        aliases: BTreeMap::new(),
    };
    let err = mount_mod_children(
        "pub mod net;\n",
        "root",
        Mode::Decl,
        "mod.d.rut",
        &mut |p, n| fs.lookup_as(p, n, "mod.d.rut"),
    )
    .unwrap_err();
    assert_eq!(
        err,
        "`mod net;` in mod.d.rut — no `net/mod.d.rut` beside it"
    );
    // a nested declaration names the declaring child file
    let mut fs = FakeFs {
        files: BTreeMap::from([("net".into(), "pub mod tls;\n".into())]),
        aliases: BTreeMap::new(),
    };
    let err = mount_mod_children(
        "pub mod net;\n",
        "root",
        Mode::Decl,
        "mod.d.rut",
        &mut |p, n| fs.lookup_as(p, n, "mod.d.rut"),
    )
    .unwrap_err();
    assert_eq!(
        err,
        "`mod tls;` in net/mod.d.rut — no `tls/mod.d.rut` beside it"
    );
}

#[test]
fn rows_round_trip_and_laws() {
    let mut mods = BTreeMap::new();
    mods.insert(
        "layout".to_string(),
        ModSource {
            path: String::new(),
            vis: Vis::Self_,
            text: "pub fn span() -> i32 { return 1; }\n".into(),
            file: "layout/mod.rut".into(),
        },
    );
    let json = rows_json("mod layout;\n", &mods);
    let (root, rows) = parse_rows(&json).unwrap();
    assert_eq!(root, "mod layout;\n");
    assert_eq!(rows.keys().collect::<Vec<_>>(), vec!["layout"]);
    let mounted = mount_rows(&root, &rows, Mode::Impl, "mod.rut").unwrap();
    assert_eq!(mounted["layout"].text, mods["layout"].text);

    // no root row: loud
    let err = parse_rows(r#"{"layout": "x"}"#).unwrap_err();
    assert!(err.contains("no `\"\"` row"), "{err}");
    // a bad path key: loud
    let err = parse_rows(r#"{"": "x", "a/b/": "y"}"#).unwrap_err();
    assert!(err.contains("is not a module path"), "{err}");
    // a non-string row: loud
    let err = parse_rows(r#"{"": "x", "a": 3}"#).unwrap_err();
    assert!(err.contains("expected the module's source text"), "{err}");
    // a carried-but-undeclared row: loud (declarations are the graph)
    let (_, rows) = parse_rows(r#"{"": "mod a;\n", "a": "y", "b": "z"}"#).unwrap();
    let err = mount_rows("mod a;\n", &rows, Mode::Impl, "mod.rut").unwrap_err();
    assert!(err.contains("no `mod b;` declares it"), "{err}");
    // the Decl flavor names `mod.d.rut` in the undeclared-row error
    let (_, rows) = parse_rows(r#"{"": "pub mod net;\n", "net": "y", "tls": "z"}"#).unwrap();
    let err = mount_rows("pub mod net;\n", &rows, Mode::Decl, "mod.d.rut").unwrap_err();
    assert!(
        err.contains("`tls/mod.d.rut` is carried but no `mod tls;` declares it"),
        "{err}"
    );
    // and the Decl mount itself rides the tree
    let (_, rows) =
        parse_rows(r#"{"": "pub mod net;\n", "net": "pub host fn c() -> opaque;\n"}"#).unwrap();
    let mounted = mount_rows("pub mod net;\n", &rows, Mode::Decl, "mod.d.rut").unwrap();
    assert_eq!(mounted.keys().collect::<Vec<_>>(), vec!["net"]);
}

/// A host-body pkg from a root surface + mounted tree — the shape
/// `lower_decl_module` yields (the dep tables read it as found).
fn host_pkg(root: &str, children: &[(&str, Vis, &str)]) -> Mounted {
    let mut mods = BTreeMap::new();
    for (path, vis, text) in children {
        mods.insert(
            path.to_string(),
            ModSource {
                path: path.to_string(),
                vis: *vis,
                text: text.to_string(),
                file: format!("{path}/mod.d.rut"),
            },
        );
    }
    Mounted {
        spec: "myhost".to_string(),
        body: MountedBody::Host {
            host_funcs: vec![],
            consts: vec![],
            native_types: vec![],
            native_fns: vec![],
            native_impls: vec![],
            root_surface: Some(root.to_string()),
        },
        mods,
        ..Default::default()
    }
}

#[test]
fn a_host_tree_collects_its_decl_rows() {
    // the phase-2 collection: the root surface parses Decl, the
    // children parse Decl (`mod.d.rut` files), and the `host fn`
    // rows ride the per-module decl rows as `HostFn` — the
    // qualified-use leaf gate's input
    let pkg = host_pkg(
        "pub mod net;\npub host fn legacy_ping() -> bool;\n",
        &[
            (
                "net",
                Vis::Pub,
                "pub mod tls;\npub host fn connect(url: str) -> opaque;\n",
            ),
            (
                "net/tls",
                Vis::Pub,
                "host fn private_probe();\npub host fn handshake(c: opaque) -> opaque;\n",
            ),
        ],
    );
    let (set, problems) = collect_module_set("myhost", &pkg);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(set.paths(), vec!["", "net", "net/tls"]);
    // the root: the mod edge + the flat row
    let root = &set.units[0].decls;
    assert_eq!(root[0].name, "net");
    assert_eq!(root[0].kind, DeclKind::Mod);
    assert_eq!(root[0].vis, Vis::Pub);
    assert_eq!(root[1].name, "legacy_ping");
    assert_eq!(root[1].kind, DeclKind::HostFn);
    assert_eq!(root[1].vis, Vis::Pub, "`pub host fn` carries its pub");
    // the net child: its edge + its row
    let net = &set.units[1].decls;
    assert_eq!(net[0].kind, DeclKind::Mod);
    assert_eq!(net[1].name, "connect");
    assert_eq!(net[1].kind, DeclKind::HostFn);
    assert_eq!(net[1].vis, Vis::Pub);
    // net/tls: a bare `host fn` keeps its privacy — the leaf gate
    // reads `vis` off the row
    let tls = &set.units[2].decls;
    assert_eq!(tls[0].name, "private_probe");
    assert_eq!(tls[0].kind, DeclKind::HostFn);
    assert_eq!(tls[0].vis, Vis::Self_, "a bare `host fn` is private");
    assert_eq!(tls[1].name, "handshake");
    assert_eq!(tls[1].vis, Vis::Pub);
}

#[test]
fn the_host_tree_checks_speak_the_mod_d_rut_spelling() {
    // the collection's loud half names `mod.d.rut` on the Decl
    // flavor — the files the errors point at are the ones that
    // exist
    let pkg = host_pkg("pub mod net;\n", &[]);
    let (_, problems) = collect_module_set("myhost", &pkg);
    assert!(
        problems
            .iter()
            .any(|p| p.contains("`mod net;` in `myhost`'s mod.d.rut")
                && p.contains("the loader mounts `net/mod.d.rut` beside it")),
        "{problems:?}"
    );
    // a mounted child nothing declares — the reverse law, same flavor
    let pkg = host_pkg(
        "pub host fn legacy_ping() -> bool;\n",
        &[("net", Vis::Pub, "")],
    );
    let (_, problems) = collect_module_set("myhost", &pkg);
    assert!(
        problems
            .iter()
            .any(|p| p.contains("`net/mod.d.rut` is mounted but no `mod net;` declares it")),
        "{problems:?}"
    );
    // a child that fails to parse names its `.d.rut` file
    let pkg = host_pkg(
        "pub mod net;\n",
        &[("net", Vis::Pub, "pub host fn broken( {{")],
    );
    let (_, problems) = collect_module_set("myhost", &pkg);
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with("`myhost` (net/mod.d.rut):")),
        "{problems:?}"
    );
}

#[test]
fn a_source_tree_collects_exactly_as_before() {
    // the lib shape is untouched by the host arm: Impl children,
    // `mod.rut` spellings, no host rows
    let mut pkg = Mounted::source("app", "mod layout;\nentry fn main() {}\n");
    pkg.mods.insert(
        "layout".to_string(),
        ModSource {
            path: "layout".into(),
            vis: Vis::Pub,
            text: "pub fn span() -> i32 { return 1; }\n".into(),
            file: "layout/mod.rut".into(),
        },
    );
    let (set, problems) = collect_module_set("app", &pkg);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(set.paths(), vec!["", "layout"]);
    assert!(set.units[1]
        .decls
        .iter()
        .any(|d| d.kind == DeclKind::Fn && d.name == "span"));
}

#[test]
fn a_pub_use_joins_the_module_surface_a_private_use_does_not() {
    // the re-export law: a `pub use`'s imported names ride the
    // module's decl rows (the use's declared vis on each — the leaf
    // gates read them like any decl), while a private `use` stays
    // an import: no row, nothing crosses
    let pkg = Mounted::source(
        "mid",
        "pub use util::{ helper, Widget };\n\
         use util::{ hidden };\n\
         pub(pkg) use util::{ scoped };\n",
    );
    let (set, problems) = collect_module_set("mid", &pkg);
    assert!(problems.is_empty(), "{problems:?}");
    let rows = &set.units[0].decls;
    let row = |name: &str| rows.iter().find(|d| d.name == name);
    assert_eq!(
        row("helper").map(|d| (d.kind, d.vis)),
        Some((DeclKind::Use, Vis::Pub)),
        "a `pub use` leaf is a pub re-export row"
    );
    assert_eq!(
        row("Widget").map(|d| (d.kind, d.vis)),
        Some((DeclKind::Use, Vis::Pub)),
        "every leaf of the one `pub use` rides"
    );
    assert_eq!(
        row("scoped").map(|d| (d.kind, d.vis)),
        Some((DeclKind::Use, Vis::Pkg)),
        "the scoped spelling carries its own vis — the gates read it"
    );
    assert!(
        row("hidden").is_none(),
        "a private `use` imports only: no row"
    );
}
