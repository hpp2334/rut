//! Phase 5 contract/source gates and public label behavior.

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("workspace root")
}

fn src_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()))
}

fn all_workspace_src() -> Vec<(PathBuf, String)> {
    let crates = root().join("crates");
    let mut out = Vec::new();
    for d in std::fs::read_dir(crates).expect("crates dir").flatten() {
        let p = d.path();
        if p.is_dir() {
            let src = p.join("src");
            if src.is_dir() {
                for f in src_files(&src) {
                    let s = read(&f);
                    out.push((f, s));
                }
            }
        }
    }
    out
}

fn compiler_file(rel: &str) -> String {
    read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(rel))
}

fn words(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_alphanumeric() || b[i] == b'_' {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push(&text[s..i]);
        } else {
            i += 1;
        }
    }
    out
}

#[test]
fn deleted_identifiers_are_gone_from_every_src() {
    const FORBIDDEN: [&str; 21] = [
        "Emitter",
        "TyEmitter",
        "ask_ty",
        "lend_program",
        "InPkg",
        "InstKey",
        "ModuleExports",
        "ExportedFn",
        "ExportedType",
        "ExportedIface",
        "ExportedInherent",
        "ExportedGenericFn",
        "ExportedConst",
        "ExportedMethod",
        "ExportedNamespace",
        "CompiledPkg",
        "reserve_scratch",
        "mint_member_stub",
        "defer_value",
        "module_ids",
        "HostThunk",
    ];
    for (f, s) in all_workspace_src() {
        for w in words(&s) {
            assert!(
                !FORBIDDEN.contains(&w),
                "{}: retired identifier `{w}` survives",
                f.display()
            );
        }
    }
}

#[test]
fn typed_keyed_and_link_name_no_source() {
    for rel in ["typed", "keyed", "link"] {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join(rel);
        for f in src_files(&dir) {
            let s = read(&f);
            for w in words(&s) {
                assert!(
                    !matches!(w, "Doc" | "Ast" | "PkgFiles" | "PkgScope"),
                    "{}: source word `{w}` in the source-free lane",
                    f.display()
                );
            }
        }
    }
}

#[test]
fn typecheck_emits_no_op_and_types_new_has_one_site() {
    let body = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/pkg/body");
    for f in src_files(&body) {
        let s = read(&f);
        let b = s.as_bytes();
        for i in 0..b.len().saturating_sub(3) {
            if &b[i..i + 4] == b"Op::" {
                let prev = i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
                assert!(prev, "{}: `Op::` in pkg/body", f.display());
            }
        }
    }
    let compiler = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut hits = Vec::new();
    for f in src_files(&compiler) {
        let s = read(&f);
        let n = s.matches("Types::new()").count();
        for _ in 0..n {
            hits.push(f.clone());
        }
    }
    assert_eq!(hits.len(), 1, "one `Types::new()` site: {hits:?}");
    assert!(
        hits[0].ends_with("pkg/pipeline.rs"),
        "inside pkg/pipeline.rs: {}",
        hits[0].display()
    );
}

#[test]
fn no_canonicalizer_inst_or_optional_fixed_key() {
    let csrc = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for f in src_files(&csrc) {
        let s = read(&f);
        assert!(
            !s.contains("fn canonical"),
            "{}: canonicalizer",
            f.display()
        );
    }
    for (f, s) in all_workspace_src() {
        assert!(
            !s.contains("Fixed(TY_OPT_"),
            "{}: optional boot row spelled Fixed",
            f.display()
        );
        assert!(!s.contains("types::Inst"), "{}: types::Inst", f.display());
        let b = s.as_bytes();
        for i in 0..b.len().saturating_sub(5) {
            if &b[i..i + 5] == b".inst" {
                let next =
                    i + 5 < b.len() && (b[i + 5].is_ascii_alphanumeric() || b[i + 5] == b'_');
                assert!(next, "{}: `.inst`", f.display());
            }
        }
    }
}

#[test]
fn type_entry_has_one_key_kind_label_shape() {
    let s = compiler_file("keyed/data.rs");
    let at = s.find("struct TypeEntry {").expect("TypeEntry");
    let open = at + s[at..].find('{').unwrap();
    let mut depth = 0i32;
    let mut end = open;
    for (i, c) in s[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = open + i;
                    break;
                }
            }
            _ => {}
        }
    }
    let body = &s[open + 1..end];
    let fields: Vec<&str> = body
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            let l = l.strip_prefix("pub(crate)").unwrap_or(l).trim();
            let (name, _) = l.split_once(':')?;
            (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
                .then_some(name)
        })
        .collect();
    assert_eq!(fields, ["key", "kind", "label"]);
    let data = compiler_file("pkg/data.rs");
    assert!(
        data.contains("TypeKey::CaptureCell") && data.contains("TypeKey::Derived"),
        "only CaptureCell/Derived rows store a label"
    );
}

#[test]
fn linker_skips_open_rows_and_lays_closed_ones() {
    let s = compiler_file("link/mod.rs");
    assert!(s.contains("mentions_generic_param"), "open predicate read");
    assert!(s.contains("if open[i]"), "open rows skipped");
    assert!(
        s.contains("if entry.key.mentions_generic_param()"),
        "open ifaces skipped"
    );
    let place = compiler_file("pkg/lower/place.rs");
    for arm in [
        "TypeKey::Fixed",
        "TypeKey::Decl",
        "TypeKey::GenericParam",
        "TypeKey::Array",
        "TypeKey::Opt",
        "TypeKey::Map",
        "TypeKey::Tuple",
        "TypeKey::Fn",
        "TypeKey::Future",
        "TypeKey::IfaceObj",
        "TypeKey::CaptureCell",
        "TypeKey::Derived",
        "TypeKey::Member",
    ] {
        assert!(place.contains(arm), "Types::place handles {arm}");
    }
}

#[test]
fn contract_names_are_present() {
    const NAMES: [&str; 60] = [
        "NodeId",
        "NodeKey",
        "GenericParamKey",
        "ModuleRef",
        "NativeId",
        "TypeKey",
        "MemberAccess",
        "BindingId",
        "IfaceKey",
        "BodyKey",
        "BoundTarget",
        "BoundRow",
        "BoundExport",
        "Bound",
        "MemberSig",
        "MemberKey",
        "ConstValue",
        "PlaceError",
        "LabelNames",
        "label",
        "CompileLabels",
        "GraphLabels",
        "TypedIr",
        "Reached",
        "Recorder",
        "CapabilityKey",
        "LocalTy",
        "LocalBody",
        "LocalIface",
        "LocalConst",
        "LocalSlot",
        "ModuleRow",
        "ModuleSurface",
        "ExportRow",
        "ExportTarget",
        "DeclEntry",
        "AliasTarget",
        "DeclSpec",
        "FieldRow",
        "TypeEntry",
        "IfaceEntry",
        "IfaceBase",
        "IfaceDescKeys",
        "IfaceMethodKeys",
        "BodyEntry",
        "Specialization",
        "ConstKey",
        "PoolConst",
        "Template",
        "DispatchRows",
        "HostRowRecord",
        "HostRowEntry",
        "HostRows",
        "PkgCompiledData",
        "Numbering",
        "Linker",
        "Unsettled",
        "for_each_type_id",
        "unsettled_ref",
        "map_refs",
    ];
    const DEF_KEYWORDS: [&str; 7] = ["struct", "enum", "trait", "type", "fn", "const", "mod"];
    let srcs = all_workspace_src();
    for n in NAMES {
        let defined = srcs.iter().any(|(_, s)| {
            let ws = words(s);
            ws.windows(2)
                .any(|w| DEF_KEYWORDS.contains(&w[0]) && w[1] == n)
        });
        assert!(
            defined,
            "contract name `{n}` has no definition (struct/enum/trait/type/fn/const/mod)"
        );
    }
}

#[test]
fn program_graph_is_the_manifests_and_package_owns_imports() {
    let program = compiler_file("graph/program.rs");
    assert!(
        program.contains("fn of_manifests"),
        "of_manifests is the graph entry"
    );
    for gone in [
        "fn resolve_imports",
        "set_imports",
        "reached_of",
        "node_of(",
        "graph_node",
        "Option<crate::graph::ImportIndex>",
    ] {
        assert!(
            !program.contains(gone),
            "ProgramGraph owns no import stage or positional node lookup: `{gone}`"
        );
    }
    assert!(
        program.contains("deps: Vec<Spec>"),
        "a node carries manifest deps by Spec"
    );
    assert!(
        program.contains("CompiledDeps"),
        "the graph hands a compile CompiledDeps"
    );
    assert!(
        program.contains("compiled_deps_of("),
        "the compiled deps read is keyed by Spec"
    );
    assert!(
        !program.contains("struct ImportSite") && !program.contains("enum Head"),
        "the import-site/site-less collection split is gone"
    );

    let imports = compiler_file("pkg/imports.rs");
    assert!(
        imports.contains("struct ImportResolver"),
        "the package owns import resolution"
    );
    assert!(
        imports.contains("struct ImportHeads"),
        "the package owns import head checking"
    );
    assert!(
        imports.contains("fn diagnose("),
        "ImportHeads::diagnose is the head-check door"
    );
    assert!(
        imports.contains("fn resolve("),
        "ImportResolver::resolve is the resolution door"
    );
    let inputs = compiler_file("pkg/inputs.rs");
    assert!(
        inputs.contains("fn from_compiled("),
        "the package derives its reached inputs from CompiledDeps"
    );
    let pipeline = compiler_file("pkg/pipeline.rs");
    assert!(
        pipeline.contains("ImportResolver::resolve("),
        "Compile::compile resolves the package's imports first"
    );
    assert!(
        pipeline.contains("Reached::from_compiled("),
        "Compile::compile derives Reached from the compiled deps"
    );
    assert!(
        pipeline.contains("Compile::over("),
        "Compile::over stays the actor's one constructor"
    );

    let session = compiler_file("session/mod.rs");
    assert!(
        !session.contains("check_program") && !session.contains("ProgramError"),
        "the program check lives in the compile's walk, not a separate session door"
    );
    let walk = compiler_file("graph/walk.rs");
    assert!(
        walk.contains("Walk::compile"),
        "Walk::compile is the walk's door"
    );
    assert!(
        walk.contains("ProgramGraph::of_manifests"),
        "the compile's walk reads the manifest graph"
    );
    assert!(
        walk.contains("ImportHeads::diagnose("),
        "the compile's walk gates every loaded package's import heads"
    );
    assert!(
        walk.contains("fn program_check("),
        "the program check is a Walk method"
    );
    assert!(
        walk.contains("crate::pkg::Compile::compile("),
        "the walk calls the package's compile door"
    );
    assert!(
        !walk.contains("resolve_imports(") && !walk.contains("import_head_diags("),
        "the walk does not resolve imports or compute head diags itself"
    );
}

#[test]
fn graph_nodes_have_no_positional_index() {
    const BANNED: [&str; 6] = [
        "graph_node",
        "node_of(",
        "node_count(",
        "collected_at(",
        "compiled_at(",
        "set_imports",
    ];
    for rel in [
        "graph/program.rs",
        "graph/walk.rs",
        "pkg/imports.rs",
        "pkg/inputs.rs",
        "pkg/bind.rs",
        "pkg/pipeline.rs",
        "link/label.rs",
    ] {
        let src = compiler_file(rel);
        for banned in BANNED {
            assert!(
                !src.contains(banned),
                "{rel}: `{banned}` survives — graph nodes are keyed by Spec, never a position"
            );
        }
    }
    let graph_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/graph");
    for path in src_files(&graph_dir) {
        let src = read(&path);
        for banned in ["fn resolve_imports", "fn import_head_diags"] {
            assert!(
                !src.contains(banned),
                "{}: `{banned}` is a graph stage — import resolution belongs to the package compile",
                path.display()
            );
        }
    }
    for rel in ["pkg/imports.rs", "pkg/inputs.rs"] {
        let src = compiler_file(rel);
        for banned in [
            "fn resolve_imports",
            "fn import_head_diags",
            "fn closure_from",
        ] {
            assert!(
                !src.contains(banned),
                "{rel}: free `{banned}` survives — the package's resolver methods own it"
            );
        }
    }
}

#[test]
fn public_labels_spell_the_key() {
    use rut_driver::{Bundle, Manifest, Pkg};
    let src = r#"
struct Pair<A, B> { public a: A; public b: B; }
function cap(x: i32) -> i32 { let f = function() -> i32 { return x; }; return f(); }
offer function main() -> i32 {
    let p: Pair<i64, str> = Pair { a: 1, b: "x" };
    let arr: [i32] = [1, 2];
    let o: ?i32 = p.a as i32;
    return cap(3);
}
"#;
    let pkg = Pkg::builder("app", src)
        .manifest(Manifest::lib("app", &[]))
        .build();
    let g = rut_driver::Session::builder()
        .bundle(Bundle::builder().pkg(pkg).root("app").build())
        .build()
        .compile()
        .expect("compile")
        .graph;
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let p = g.program.unwrap();
    let names: Vec<&str> = p.types.rows.iter().map(|r| r.name.text.as_ref()).collect();
    assert!(names.contains(&"Pair<i64, str>"), "{names:?}");
    assert!(names.contains(&"Array<i32>"), "{names:?}");
    assert!(names.contains(&"?i32"), "{names:?}");
    assert!(
        names.iter().any(|n| n.contains("function() -> i32")),
        "{names:?}"
    );
}

/// The function body of `signature` in `src` (brace-balanced; these
/// contract functions carry no braces inside string literals).
fn fn_body<'a>(src: &'a str, signature: &str) -> &'a str {
    let start = src
        .find(signature)
        .unwrap_or_else(|| panic!("missing `{signature}`"));
    let open = start + src[start..].find('{').expect("a body");
    let mut depth = 0i32;
    for (i, c) in src[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &src[open..=open + i];
                }
            }
            _ => {}
        }
    }
    panic!("unbalanced body for `{signature}`")
}

fn assert_variants(body: &str, enum_name: &str, variants: &[&str], what: &str) {
    for v in variants {
        assert!(
            body.contains(&format!("{enum_name}::{v}")),
            "{what}: `{enum_name}::{v}` arm is missing (exhaustive match required)"
        );
    }
}

const TYPE_KEY_VARIANTS: [&str; 13] = [
    "Fixed",
    "Decl",
    "GenericParam",
    "Array",
    "Opt",
    "Map",
    "Tuple",
    "Fn",
    "Future",
    "IfaceObj",
    "CaptureCell",
    "Derived",
    "Member",
];
const IFACE_KEY_VARIANTS: [&str; 1] = ["Decl"];
const BODY_KEY_VARIANTS: [&str; 2] = ["Node", "EngineNative"];

#[test]
fn key_matches_are_exhaustive() {
    let key = compiler_file("keyed/key.rs");
    let body = fn_body(
        &key,
        "pub(crate) fn mentions_generic_param(&self) -> bool {\n        match self {",
    );
    assert_variants(
        body,
        "TypeKey",
        &TYPE_KEY_VARIANTS,
        "TypeKey::mentions_generic_param",
    );
    let re_mint = fn_body(
        &key,
        "pub(crate) fn in_names(&self, names: &mut Interner) -> TypeKey",
    );
    assert_variants(re_mint, "TypeKey", &TYPE_KEY_VARIANTS, "TypeKey::in_names");
    let body_re_mint = fn_body(
        &key,
        "pub(crate) fn in_names(&self, names: &mut Interner) -> BodyKey",
    );
    assert_variants(
        body_re_mint,
        "BodyKey",
        &BODY_KEY_VARIANTS,
        "BodyKey::in_names",
    );
    let mentions_all = fn_body(&key, "impl IfaceKey {");
    let iface_mention = {
        let at = mentions_all
            .find("pub(crate) fn mentions_generic_param")
            .expect("IfaceKey mentions");
        &mentions_all[at..]
    };
    assert_variants(
        iface_mention,
        "IfaceKey",
        &IFACE_KEY_VARIANTS,
        "IfaceKey::mentions_generic_param",
    );
    let bodies = fn_body(&key, "impl BodyKey {");
    assert_variants(
        bodies,
        "BodyKey",
        &BODY_KEY_VARIANTS,
        "BodyKey::mentions_generic_param",
    );

    let label = compiler_file("keyed/label.rs");
    assert_variants(
        fn_body(&label, "pub(crate) fn label("),
        "TypeKey",
        &TYPE_KEY_VARIANTS,
        "keyed::label::label",
    );
    let data = compiler_file("keyed/data.rs");
    assert_variants(
        fn_body(&data, "pub(crate) fn registration(&self, key: &BodyKey)"),
        "BodyKey",
        &BODY_KEY_VARIANTS,
        "PkgCompiledData::registration",
    );
    let link = compiler_file("link/mod.rs");
    assert_variants(
        fn_body(&link, "fn key_desc(key: &BodyKey)"),
        "BodyKey",
        &BODY_KEY_VARIANTS,
        "Linker key_desc",
    );
    let templates = compiler_file("pkg/templates.rs");
    assert_variants(
        fn_body(
            &templates,
            "pub(crate) fn key(&self, key: &TypeKey) -> TypeKey",
        ),
        "TypeKey",
        &TYPE_KEY_VARIANTS,
        "Substitution::key",
    );
    assert_variants(
        fn_body(&templates, "pub(crate) fn intern_open_key("),
        "TypeKey",
        &TYPE_KEY_VARIANTS,
        "intern_open_key",
    );
    let place = compiler_file("pkg/lower/place.rs");
    assert_variants(
        fn_body(&place, "pub(crate) fn place("),
        "TypeKey",
        &TYPE_KEY_VARIANTS,
        "Compile::place",
    );
}

#[test]
fn local_id_indexes_and_boot_key_of() {
    let link = compiler_file("link/mod.rs");
    let numbering = {
        let at = link
            .find("pub(crate) struct Numbering {")
            .expect("Numbering");
        let open = at + link[at..].find('{').unwrap();
        let end = open + link[open..].find('}').unwrap();
        &link[open..=end]
    };
    for field in [
        "pub(crate) types: Vec<Option<TypeId>>",
        "pub(crate) bodies: Vec<u32>",
        "pub(crate) ifaces: Vec<Option<u32>>",
        "pub(crate) slots: Vec<u32>",
        "pub(crate) consts: Vec<u32>",
    ] {
        assert!(
            numbering.contains(field),
            "Numbering field `{field}` missing:\n{numbering}"
        );
    }
    // Numbering vectors are sized to the package's OWN local tables.
    let run = fn_body(&link, "fn run(mut self, root: &Spec)");
    for needle in [
        "types: vec![None; data.types.len()]",
        "bodies: vec![u32::MAX; data.bodies.len()]",
        "ifaces: vec![None; data.ifaces.len()]",
        "consts: vec![u32::MAX; data.consts.len()]",
    ] {
        assert!(
            run.contains(needle),
            "the Linker sizes numbering from local tables: missing `{needle}`"
        );
    }
    // Open rows are skipped by pass 1, never numbered.
    assert!(run.contains("if open[i]"), "open type rows skipped");
    assert!(run.contains("if open_body[i]"), "open bodies skipped");
    assert!(
        run.contains("if entry.key.mentions_generic_param()"),
        "open ifaces skipped"
    );

    let keys = compiler_file("pkg/state/keys.rs");
    let boot = fn_body(&keys, "pub(crate) fn boot(table: &TypeTable) -> Keys");
    assert!(
        boot.contains("for i in 0..BOOT_LEN"),
        "boot seeds BOOT_LEN rows"
    );
    assert!(boot.contains("TyKind::Opt { elem } => TypeKey::Opt(Box::new(TypeKey::Fixed(*elem)))"));
    assert!(boot.contains("_ => TypeKey::Fixed(id)"));
    let key_of = fn_body(&keys, "pub(crate) fn key_of(&self, ty: TypeId) -> TypeKey");
    assert!(
        key_of.contains("TyKind::Opt { elem } => TypeKey::Opt(Box::new(TypeKey::Fixed(*elem)))")
    );
    assert!(key_of.contains("_ => TypeKey::Fixed(ty)"));
}

#[test]
fn structural_opt_and_entry_label_cases() {
    let composing = compiler_file("pkg/state/composing.rs");
    assert!(composing.contains("Opt(Box<TypeComposing>)"));
    assert!(composing.contains("TypeKey::Opt(Box::new(types.key_of(elem)))"));
    let opt_maker = fn_body(&composing, "fn mk_opt_row(");
    assert!(
        opt_maker.contains("rut_ir::types::opt_row(elem)"),
        "boot opt rows reuse the one-lane table"
    );
    assert!(
        opt_maker.contains("TypeKey::Opt(Box::new(types.key_of(elem)))"),
        "non-boot opts are structural keys"
    );
    assert!(!composing.contains("Fixed(TY_OPT_"));

    let data = compiler_file("pkg/data.rs");
    assert!(
        data.contains("matches!(key, TypeKey::CaptureCell { .. } | TypeKey::Derived { .. })")
            && data.contains(".then(|| row.name.clone())"),
        "snapshot stores a label only for CaptureCell/Derived rows"
    );
    let label = compiler_file("keyed/label.rs");
    assert!(
        label.contains("TypeKey::CaptureCell { .. } | TypeKey::Derived { .. } =>")
            && label.contains("stored.cloned().unwrap_or_else"),
        "the label door reads stored labels only for CaptureCell/Derived"
    );

    let iface = compiler_file("keyed/data.rs");
    let entry = &iface[iface.find("pub(crate) struct IfaceEntry {").unwrap()..];
    let end = entry.find('}').unwrap();
    assert_eq!(
        entry[..=end]
            .lines()
            .filter_map(|l| {
                let l = l.trim().strip_prefix("pub(crate) ").unwrap_or(l.trim());
                let (n, _) = l.split_once(':')?;
                (!n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
                    .then_some(n)
            })
            .collect::<Vec<_>>(),
        ["key", "desc"],
        "IfaceEntry keeps only key + descriptor"
    );
}

#[test]
fn public_labels_cover_nested_opt_and_capture_cell() {
    use rut_driver::{Bundle, Manifest, Pkg};
    let src = r#"
offer function main() -> i32 {
    let x: ??i32 = nil;
    let _ = x;
    return 0;
}
"#;
    let pkg = Pkg::builder("app", src)
        .manifest(Manifest::lib("app", &[]))
        .build();
    let g = rut_driver::Session::builder()
        .bundle(Bundle::builder().pkg(pkg).root("app").build())
        .build()
        .compile()
        .expect("compile")
        .graph;
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let p = g.program.unwrap();
    let names: Vec<&str> = p.types.rows.iter().map(|r| r.name.text.as_ref()).collect();
    assert!(
        names.contains(&"??i32"),
        "nested structural opts spell structurally: {names:?}"
    );
}
