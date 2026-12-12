//! The dump domain: the AST + IR readbacks for one file. The operation
//! answers the whole `== AST == … == IR == …` text in its [`Report`];
//! diagnostics ride [`DumpError`], so the face owns the streams and the
//! exit code.

use std::path::Path;

use crate::logic::Failure;

/// Why a dump refused: a read refusal is usage; every diagnostic render
/// is runtime.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DumpError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("{0}")]
    Ast(String),
    #[error("{0}")]
    Shape(String),
    #[error("{0}")]
    Diags(String),
}

impl From<DumpError> for Failure {
    fn from(e: DumpError) -> Failure {
        if matches!(&e, DumpError::Read { .. }) {
            Failure::usage(e.to_string())
        } else {
            Failure::runtime(e.to_string())
        }
    }
}

/// The module name the single-source lane mounts under — the label the
/// graph's own diags carry (`--> main:2:11`).
const MODULE: &str = "main";

/// One dump request: the `.rut` file.
pub(crate) struct Request<'a> {
    pub(crate) path: &'a str,
}

/// What one dump read back: the AST render, then the IR render.
pub(crate) struct Report {
    pub(crate) text: String,
}

/// `rut dump <file.rut>` — load, parse, compile, and render the two
/// readbacks; a read refusal is usage, a parse/compile/graph diagnostic
/// is runtime.
pub(crate) fn execute(req: &Request<'_>) -> Result<Report, DumpError> {
    let path = req.path;
    let src = load(path)?;
    // the recovering entry: always a tree; the AST render slices the
    // Doc's own normalized text (the artifact law)
    let p = rut_ast::parser::parse_with_recover(src.clone(), mode_of(path));
    let ast_dump = rut_ast::AstPrinter::text_of(p.ast(), p.text(p.span()));
    if !p.ast().is_clean() {
        return Err(DumpError::Ast(render(&src, p.ast().errors())));
    }
    let compiled = match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module(MODULE, &src, mode_of(path)).build())
        .build()
        .compile()
    {
        Ok(c) => c,
        // a shape/closure refusal is one span-0 diagnostic (the old
        // envelope's only channel, kept)
        Err(e) => {
            return Err(DumpError::Shape(render(
                &src,
                &[rut_ast::lexer::diag::Diag::new(
                    rut_ast::lexer::span::Span::new(0, 0),
                    e.msg,
                )],
            )));
        }
    };
    if !compiled.graph.diags.is_empty() {
        return Err(DumpError::Diags(render(&src, &compiled.graph.diags)));
    }
    Ok(Report {
        text: format!("== AST ==\n{ast_dump}== IR ==\n{}", compiled.ir_dump()),
    })
}

/// Render the diag list against the loaded text. The compile diags are
/// attributed to the mounted module ([`MODULE`]) while the CLI holds the
/// file's source, so key it under that label — the renderer then shows
/// line/column and the snippet. Parse diags carry no file (the `""`
/// single-file lane) and keep that rendering.
fn render(src: &str, diags: &[rut_ast::lexer::diag::Diag]) -> String {
    if diags.iter().all(|d| d.file.is_none()) {
        return rut_ast::lexer::diag::render_diags(src, diags);
    }
    let mut sources = std::collections::BTreeMap::new();
    sources.insert(String::new(), src);
    sources.insert(MODULE.to_string(), src);
    rut_ast::lexer::diag::render_diags_grouped(diags, &sources, None)
}

/// One file is one module unit — there is no include form (use paths
/// are inter-module), so loading is a plain read.
fn load(path: &str) -> Result<String, DumpError> {
    std::fs::read_to_string(Path::new(path)).map_err(|e| DumpError::Read {
        path: path.to_string(),
        source: e,
    })
}

/// `.d.rut` parses in declaration mode — a surface, not a runnable
/// module. The mode rides the parse AND the mount:
/// [`rut_driver::BundleBuilder::module`]'s `mode` parameter carries it
/// into the graph mount, so the surface mounts Decl rather than being
/// refused as an implementation file.
fn mode_of(path: &str) -> rut_ast::parser::Mode {
    if path.ends_with(".d.rut") {
        rut_ast::parser::Mode::Decl
    } else {
        rut_ast::parser::Mode::Impl
    }
}
