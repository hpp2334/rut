//! The dump domain: the AST + IR readbacks for one file. The operation
//! answers the whole `== AST == … == IR == …` text in its [`Report`];
//! diagnostics ride [`Failure`]s, so the face owns the streams and the
//! exit code.

use std::path::Path;

use crate::logic::Failure;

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
pub(crate) fn execute(req: &Request<'_>) -> Result<Report, Failure> {
    let path = req.path;
    let src = load(path)?;
    // the recovering entry: always a tree; the AST render slices the
    // Doc's own normalized text (the artifact law)
    let p = rut_ast::parser::parse_with_recover(src.clone(), mode_of(path));
    let ast_dump = rut_ast::AstPrinter::text_of(p.ast(), p.text(p.span()));
    if !p.ast().is_clean() {
        return Err(Failure::runtime(render(&src, p.ast().errors())));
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
            return Err(Failure::runtime(render(
                &src,
                &[rut_lexer::diag::Diag::new(
                    rut_lexer::span::Span::new(0, 0),
                    e.msg,
                )],
            )));
        }
    };
    if !compiled.graph.diags.is_empty() {
        return Err(Failure::runtime(render(&src, &compiled.graph.diags)));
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
fn render(src: &str, diags: &[rut_lexer::diag::Diag]) -> String {
    if diags.iter().all(|d| d.file.is_none()) {
        return rut_lexer::diag::render_diags(src, diags);
    }
    let mut sources = std::collections::BTreeMap::new();
    sources.insert(String::new(), src);
    sources.insert(MODULE.to_string(), src);
    rut_lexer::diag::render_diags_grouped(diags, &sources, None)
}

/// One file is one module unit — there is no include form (use paths
/// are inter-module), so loading is a plain read.
fn load(path: &str) -> Result<String, Failure> {
    std::fs::read_to_string(Path::new(path))
        .map_err(|e| Failure::usage(format!("cannot read {path}: {e}")))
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
