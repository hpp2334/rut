//! The dump domain: the AST + IR readbacks for one file. The operation
//! answers the whole `== AST == … == IR == …` text in its [`Report`];
//! diagnostics ride [`DumpError`], so the face owns the streams and the
//! exit code.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use rut_ast::lexer::diag::{render_diags_grouped, Diag};
use rut_ast::lexer::lexer::canonical;
use rut_ast::lexer::span::Span;
use rut_ast::{AstPrinter, Interner};

use crate::logic::deps;
use crate::logic::Failure;

/// Why a dump refused: a read/input/gate refusal is usage; every
/// diagnostic render is runtime.
#[derive(Debug, thiserror::Error)]
pub enum DumpError {
    #[error("dump: cannot read {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("{0}")]
    Gate(String),
    #[error("{0}")]
    Input(String),
    #[error("{0}")]
    Ast(String),
    #[error("{0}")]
    Shape(String),
    #[error("{0}")]
    Diags(String),
}

impl From<DumpError> for Failure {
    fn from(e: DumpError) -> Failure {
        if matches!(
            &e,
            DumpError::Read { .. } | DumpError::Gate(_) | DumpError::Input(_)
        ) {
            Failure::usage(e.to_string())
        } else {
            Failure::runtime(e.to_string())
        }
    }
}

/// The module name the single-source lane mounts under.
const MODULE: &str = "main";

/// One dump request: the `.rut` file.
pub struct Request<'a> {
    pub path: &'a str,
}

/// What one dump read back: the AST render, then the IR render.
pub struct Report {
    pub text: String,
}

/// `rut dump <file.rut>` — a file inside a package (nearest ancestor
/// `rut.jsonc`) compiles through the package world; a loose file keeps
/// the single-module lane. A read refusal is usage, a parse/compile/graph
/// diagnostic is runtime.
pub fn execute(req: &Request<'_>) -> Result<Report, DumpError> {
    let input = req.path;
    let abs = lexical_absolute(input)
        .map_err(|e| DumpError::Input(format!("dump: cannot resolve {input}: {e}")))?;
    let raw = std::fs::read_to_string(&abs).map_err(|source| DumpError::Read {
        path: input.to_string(),
        source,
    })?;
    let src = canonical(&raw).into_owned();
    if let Some(root) = manifest_ancestor(&abs) {
        if let Some(module_path) = module_path_under(&root, &abs) {
            return execute_package(input, &root, &module_path, &src);
        }
    }
    execute_single(input, &src)
}

/// Resolve the target to an absolute lexical path: `.` and `..` resolve
/// against the current directory, repeated separators and trailing
/// slashes disappear, and no filesystem probe is needed.
fn lexical_absolute(target: &str) -> std::io::Result<PathBuf> {
    let raw = Path::new(target);
    let mut out = if raw.is_absolute() {
        PathBuf::new()
    } else {
        std::env::current_dir()?
    };
    for component in raw.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(std::path::MAIN_SEPARATOR_STR),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    Ok(out)
}

/// The nearest ancestor directory carrying `rut.jsonc`, stopping at the
/// filesystem root.
fn manifest_ancestor(file: &Path) -> Option<PathBuf> {
    let mut dir = file.parent()?.to_path_buf();
    loop {
        if std::fs::metadata(dir.join(rut_driver::MANIFEST_NAME))
            .map(|m| m.is_file())
            .unwrap_or(false)
        {
            return Some(dir);
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// The target's module path (relative under the package's `src/`) when
/// it is a `.rut` module file of that package.
fn module_path_under(root: &Path, abs: &Path) -> Option<String> {
    let rel = abs.strip_prefix(root.join("src")).ok()?;
    if rel.extension()? != "rut" {
        return None;
    }
    let mut parts = Vec::new();
    for component in rel.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            _ => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

/// The single-free-file lane: parse the target, compile it as the one
/// module, render the two readbacks.
fn execute_single(input: &str, src: &str) -> Result<Report, DumpError> {
    let p = rut_ast::parser::parse_with_recover(src.to_string(), &mut Interner::new());
    if !p.ast().is_clean() {
        let diags: Vec<Diag> = p
            .ast()
            .errors()
            .iter()
            .map(|d| Diag {
                span: d.span,
                message: d.message.clone(),
                file: None,
            })
            .collect();
        let mut sources = BTreeMap::new();
        sources.insert(input.to_string(), src);
        return Err(DumpError::Ast(render_diags_grouped(
            &diags,
            &sources,
            Some(input),
        )));
    }
    let ast_dump = AstPrinter::text_of(&p);
    let compiled = match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module(MODULE, src).build())
        .build()
        .compile()
    {
        Ok(c) => c,
        Err(e) => {
            let diag = [Diag::new(Span::new(0, 0), e.message)];
            let mut sources = BTreeMap::new();
            sources.insert(input.to_string(), src);
            return Err(DumpError::Shape(render_diags_grouped(
                &diag,
                &sources,
                Some(input),
            )));
        }
    };
    if !compiled.diags().is_empty() {
        let diags: Vec<Diag> = compiled
            .diags()
            .iter()
            .map(|d| Diag {
                span: Span::new(d.start, d.end),
                message: d.message.clone(),
                file: None,
            })
            .collect();
        let mut sources = BTreeMap::new();
        sources.insert(input.to_string(), src);
        return Err(DumpError::Diags(render_diags_grouped(
            &diags,
            &sources,
            Some(input),
        )));
    }
    Ok(Report {
        text: format!("== AST ==\n{ast_dump}== WASM ==\n{}", compiled.dump()),
    })
}

/// The package-aware lane: the target's manifest ancestor is the package
/// root, its url deps ride the install-first gate, the packed source
/// compiles through the session world, and the target module's AST rides
/// beside the package's wasm readback.
fn execute_package(
    input: &str,
    root: &Path,
    module_path: &str,
    src: &str,
) -> Result<Report, DumpError> {
    let p = rut_ast::parser::parse_with_recover(src.to_string(), &mut Interner::new());
    if !p.ast().is_clean() {
        let diags: Vec<Diag> = p
            .ast()
            .errors()
            .iter()
            .map(|d| Diag {
                span: d.span,
                message: d.message.clone(),
                file: None,
            })
            .collect();
        let mut sources = BTreeMap::new();
        sources.insert(input.to_string(), src);
        return Err(DumpError::Ast(render_diags_grouped(
            &diags,
            &sources,
            Some(input),
        )));
    }
    let ast_dump = AstPrinter::text_of(&p);

    let closure = deps::walk::UrlDepClosure::of(root);
    if let Err(e) = deps::store::ensure_cached(&closure) {
        let refusal = deps::store::ensure_refusal(&e);
        return Err(DumpError::Gate(format!("dump: {refusal}")));
    }
    let root_key = rut_native::resolve_cwd(root)
        .map_err(|e| DumpError::Input(format!("dump: cannot resolve {}: {e}", root.display())))?;
    let fs = rut_native::Disk::new();
    let mut depot_fs = rut_native::Disk::new();
    let depot =
        deps::store::depot(&mut depot_fs).map_err(|e| DumpError::Input(format!("dump: {e}")))?;
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&root_key)
        .map_err(|e| match e {
            rut_driver::PackError::Source(text) => DumpError::Diags(text),
            rut_driver::PackError::Io { path, source } => DumpError::Read { path, source },
            rut_driver::PackError::Manifest(m) => DumpError::Input(format!("dump: {m}")),
            other => {
                let text = other.to_string();
                let mut rest = text.as_str();
                while let Some(stripped) = rest.strip_prefix("pack: ") {
                    rest = stripped;
                }
                DumpError::Input(format!("dump: {rest}"))
            }
        })?;
    let bundle = rut_driver::Bundle::parse(packed.bytes())
        .map_err(|e| DumpError::Input(format!("dump: {e}")))?;

    // the driver's diagnostic labels (`label` for a root module,
    // `label/module-name` for a child) mapped to real file paths for the
    // root package and to the loaded normalized source texts.
    let mut name_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for pkg in bundle.pkgs() {
        *name_counts.entry(pkg.name()).or_default() += 1;
    }
    let root_spec = bundle.root_spec().cloned();
    let root_label = root_spec.as_ref().and_then(|spec| {
        let pkg = bundle.pkgs().iter().find(|p| p.spec() == spec)?;
        let count = name_counts.get(pkg.name()).copied().unwrap_or(0);
        Some(if count == 1 {
            pkg.name().to_string()
        } else {
            spec.to_string()
        })
    });
    let target_key = root_label.as_ref().map(|label| {
        let module_name = rut_compiler::ModuleEdges::name_of(module_path);
        if module_name.is_empty() {
            label.clone()
        } else {
            format!("{label}/{module_name}")
        }
    });
    let mut label_of: BTreeMap<String, String> = BTreeMap::new();
    let mut sources: BTreeMap<String, String> = BTreeMap::new();
    for pkg in bundle.pkgs() {
        let count = name_counts.get(pkg.name()).copied().unwrap_or(0);
        let label = if count == 1 {
            pkg.name().to_string()
        } else {
            pkg.spec().to_string()
        };
        let is_root = root_spec.as_ref() == Some(pkg.spec());
        let mut rows = Vec::new();
        rows.push(("index.rut".to_string(), pkg.src().to_string()));
        for (path, file) in pkg.children() {
            rows.push((path, file.text));
        }
        for (path, text) in rows {
            let module_name = rut_compiler::ModuleEdges::name_of(&path);
            let key = if module_name.is_empty() {
                label.clone()
            } else {
                format!("{label}/{module_name}")
            };
            let display = if is_root {
                if target_key.as_deref() == Some(key.as_str()) {
                    input.to_string()
                } else {
                    root.join("src").join(&path).to_string_lossy().into_owned()
                }
            } else {
                key.clone()
            };
            label_of.insert(key, display.clone());
            sources.insert(display, canonical(&text).into_owned());
        }
    }
    sources.insert(input.to_string(), src.to_string());

    let compiled = match rut_driver::Session::builder()
        .bundle(bundle)
        .build()
        .compile()
    {
        Ok(c) => c,
        Err(e) => {
            let diag = [Diag::new(Span::new(0, 0), e.message)];
            let mut single = BTreeMap::new();
            single.insert(input.to_string(), src);
            return Err(DumpError::Shape(render_diags_grouped(
                &diag,
                &single,
                Some(input),
            )));
        }
    };
    if !compiled.diags().is_empty() {
        let diags: Vec<Diag> = compiled
            .diags()
            .iter()
            .map(|d| Diag {
                span: Span::new(d.start, d.end),
                message: d.message.clone(),
                file: if d.file.is_empty() {
                    None
                } else {
                    Some(
                        label_of
                            .get(&d.file)
                            .cloned()
                            .unwrap_or_else(|| d.file.clone()),
                    )
                },
            })
            .collect();
        let refs: BTreeMap<String, &str> = sources
            .iter()
            .map(|(key, text)| (key.clone(), text.as_str()))
            .collect();
        return Err(DumpError::Diags(render_diags_grouped(&diags, &refs, None)));
    }
    Ok(Report {
        text: format!("== AST ==\n{ast_dump}== WASM ==\n{}", compiled.dump()),
    })
}
