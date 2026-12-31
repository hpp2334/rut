//! Shared parsed-package test helper for the compiler integration suite:
//! a package is built outside the compiler from `Doc::parse` + a package
//! `Interner`, implementing `PackageInput` exactly as the driver model does.
#![allow(dead_code)]

use std::sync::Arc;

use rut_ast::Doc;
use rut_ast::Interner;
use rut_compiler::{Compilation, Compiler, PackageInput, Spec};

/// One parsed test module (path + shared doc).
#[derive(Clone)]
pub struct TestFile {
    pub module_path: String,
    pub doc: Arc<Doc>,
}

/// A parsed test package implementing the compiler's input contract.
#[derive(Clone)]
pub struct TestPkg {
    pub spec: Spec,
    pub files: Vec<TestFile>,
    pub names: Arc<Interner>,
    pub deps: Vec<String>,
    pub dev_deps: Vec<String>,
    pub capabilities: Vec<String>,
    pub declared_by: Option<Spec>,
    pub engine_builtin: bool,
}

impl TestPkg {
    /// Root-only package, parsed once into its own name table.
    pub fn new(name: &str, hash: u64, root: &str) -> TestPkg {
        let spec = Spec::new(name, hash);
        let mut names = Interner::new();
        let doc = Doc::parse(root.to_string(), &mut names);
        TestPkg {
            spec,
            files: vec![TestFile {
                module_path: "index.rut".to_string(),
                doc: Arc::new(doc),
            }],
            names: Arc::new(names),
            deps: Vec::new(),
            dev_deps: Vec::new(),
            capabilities: Vec::new(),
            declared_by: None,
            engine_builtin: false,
        }
    }

    /// Append one parsed child module.
    pub fn with_file(mut self, module_path: &str, text: &str) -> TestPkg {
        let names = Arc::make_mut(&mut self.names);
        let doc = Doc::parse(text.to_string(), names);
        self.files.push(TestFile {
            module_path: module_path.to_string(),
            doc: Arc::new(doc),
        });
        self
    }

    /// Set the manifest dependency heads.
    pub fn with_deps(mut self, deps: &[&str]) -> TestPkg {
        self.deps = deps.iter().map(|d| d.to_string()).collect();
        self
    }

    /// Set the engine marker.
    pub fn with_engine(mut self, engine_builtin: bool) -> TestPkg {
        self.engine_builtin = engine_builtin;
        self
    }
}

impl PackageInput for TestPkg {
    fn spec(&self) -> &Spec {
        &self.spec
    }

    fn modules(&self) -> impl Iterator<Item = (&str, &Doc)> + '_ {
        self.files.iter().map(|m| (m.module_path.as_str(), &*m.doc))
    }

    fn names(&self) -> &Interner {
        &self.names
    }

    fn deps(&self) -> impl Iterator<Item = &str> + '_ {
        self.deps.iter().map(String::as_str)
    }

    fn dev_deps(&self) -> impl Iterator<Item = &str> + '_ {
        self.dev_deps.iter().map(String::as_str)
    }

    fn capabilities(&self) -> impl Iterator<Item = &str> + '_ {
        self.capabilities.iter().map(String::as_str)
    }

    fn declared_by(&self) -> Option<&Spec> {
        self.declared_by.as_ref()
    }

    fn engine_builtin(&self) -> bool {
        self.engine_builtin
    }
}

/// Compile a parsed test world through the static-dispatch entry.
pub fn compile(pkgs: &[TestPkg], root: &Spec) -> Compilation {
    Compiler::compile(pkgs, root)
}

/// Render structured compile diagnostics through the one caret renderer
/// against the test packages' parsed docs (the compiler returns data only;
/// the source map is the driver's).
pub fn render_diags(compilation: &Compilation, packages: &[TestPkg]) -> String {
    let mut name_counts = std::collections::BTreeMap::<&str, usize>::new();
    for p in packages {
        *name_counts.entry(p.spec.pkg()).or_default() += 1;
    }
    let mut sources = std::collections::BTreeMap::<String, String>::new();
    for p in packages {
        let label = if name_counts.get(p.spec.pkg()).copied().unwrap_or(0) == 1 {
            p.spec.pkg().to_string()
        } else {
            p.spec.to_string()
        };
        for f in &p.files {
            let module_name = rut_compiler::ModuleEdges::name_of(&f.module_path);
            let key = if module_name.is_empty() {
                label.clone()
            } else {
                format!("{label}/{module_name}")
            };
            let text = f.doc.text(rut_ast::lexer::span::Span::new(0, f.doc.len()));
            sources.insert(key, text.to_string());
        }
    }
    let source_refs: std::collections::BTreeMap<String, &str> = sources
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str()))
        .collect();
    let diags: Vec<rut_ast::lexer::diag::Diag> = compilation
        .diags()
        .iter()
        .map(|d| {
            let diag = rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(d.start, d.end),
                d.message.clone(),
            );
            if d.file.is_empty() {
                diag
            } else {
                diag.in_file(d.file.clone())
            }
        })
        .collect();
    rut_ast::lexer::diag::render_diags_grouped(&diags, &source_refs, None)
}

/// A package with root + `(module_path, text)` children.
pub fn pkg(name: &str, hash: u64, root: &str, children: &[(&str, &str)]) -> TestPkg {
    let mut p = TestPkg::new(name, hash, root);
    for (path, text) in children {
        p = p.with_file(path, text);
    }
    p
}
