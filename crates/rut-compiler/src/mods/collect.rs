//! The compile lane's module check (the mod law's consumer half): the
//! declared/staged edges agree, read off the package's `PkgFiles` map —
//! the load paid the parse once (the parsed-once law).

use crate::filed::InFile;
use rut_ast::ItemRef;

use crate::session::Pkg;

/// The module check's loud half, read off the pkg's `PkgFiles` map — no
/// parse here. Answers the problems (a declared child with no staged
/// module, a staged module nothing declares) — the caller folds each
/// into its diagnostics. A pkg with no mod children answers none.
/// The parse gate has already refused any package whose tree did not
/// parse clean, so every module file here is readable.
pub(crate) fn check_modules(label: &str, pkg: &Pkg) -> Vec<String> {
    let files = &pkg.files;
    let modules = &pkg.modules;
    let mut problems: Vec<String> = Vec::new();
    let child_file = "mod.rut";
    // every DECLARED child must be staged (the loader's law; a
    // hand-offered pkg that disagrees is named, never guessed around) —
    // the declaring file's record spells the refusal
    for m in files.modules() {
        let ast = files.ast(m);
        for &it in files.items(m) {
            let ItemRef::ModDecl(h) = it else {
                continue;
            };
            let name = files.text(InFile::new(m, h.get(ast).name.span)).to_string();
            if modules.child(m, &name).is_none() {
                let parent_key = modules.key(m);
                let child = if parent_key.is_empty() {
                    name.clone()
                } else {
                    format!("{parent_key}/{name}")
                };
                problems.push(format!(
                    "`mod {name};` in `{label}`'s {} — no `{child}` module is staged \
                     (the loader stages `{child}/{child_file}` beside it)",
                    modules.display(m),
                ));
            }
        }
    }
    // and every STAGED child must be declared — declarations are the
    // graph, never a directory listing (a parent that did not parse
    // has its own problem already reported above)
    for module in files.modules().skip(1) {
        let Some(parent) = modules.parent(module) else {
            continue;
        };
        let name = modules.name(module);
        let ast = files.ast(parent);
        let declared = files.items(parent).iter().any(|&it| match it {
            ItemRef::ModDecl(h) => files.text(InFile::new(parent, h.get(ast).name.span)) == name,
            _ => false,
        });
        if !declared {
            problems.push(format!(
                "`{label}`'s `{}` is staged but no `mod {name};` declares it — \
                 declarations are the graph: spell `mod {name};` in {}",
                modules.display(module),
                modules.display(parent),
            ));
        }
    }
    problems
}
