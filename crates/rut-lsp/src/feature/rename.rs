//! Rename — the walk's own edit set, or a refusal. **A rename edits
//! exactly the spellings the one walk owns; what the walk does not own
//! is refused, never half-renamed.**
//!
//! One walk, one set: the edit set is the references scan at the caret
//! with `include_decl = true` ([`crate::feature::references::scan`]) —
//! no second index, no token sweep. A site joins iff the walk's answer
//! there is exactly the single target declaration; a site whose answer
//! names the target AND something else refuses the whole rename (the
//! ambiguity is a write hazard, never a pick).
//!
//! One classification: the prepared range, the target, and the caret
//! all come from [`crate::resolve::cursor`] →
//! [`crate::resolve::walk::resolve`]; the prepared range is the
//! caret's own ident, never the declaration's.
//!
//! Ownership is the legality test ([`legal_target`]): bindings, free
//! fns, type declarations, module consts, fields, enum members, and impl
//! methods no interface contract names are renameable. Specifiers,
//! interface signatures, impl-method
//! names any interface declares, and anything declared in the prelude
//! or a dependency are refused.
//!
//! The write is the host's: this module answers DATA (the edit rows
//! beside the declaration's existing spelling) and never writes.

use std::collections::HashSet;

use rut_ast::{MethodDeclNode, StructNode};

use crate::doc::Span;
use crate::feature::definition::definition_silent;
use crate::feature::references::{loc_key, scan, sort_locations, Scan};
use crate::resolve::cursor::{self, cursor_span, Cursor, ImportAt};
use crate::resolve::def::{Def, DefLocation};
use crate::resolve::walk;
use crate::world::ty::TyForm;
use crate::world::{FileId, Lane, World};

/// the prepared rename at `pos` — the range the caret's own ident
/// occupies and the declaration's existing spelling as the
/// placeholder. `None` when the caret names no single declaration
/// (the name gate lives in [`edits`], because VS Code's
/// `prepareRename` has no reject channel). A specifier cursor names a
/// file — never an ident range.
pub(crate) fn prepare(w: &World, file: FileId, pos: u32) -> Option<(Span, String)> {
    let c = cursor::cursor(w, file, pos);
    if definition_silent(w, file, pos, &c) {
        return None;
    }
    if matches!(
        &c,
        Cursor::Import {
            at: ImportAt::Specifier,
            ..
        }
    ) {
        return None; // the specifier names a file — rename the file instead
    }
    let targets = distinct(walk::resolve(w, file, &c));
    let [target] = targets.as_slice() else {
        return None;
    };
    // a module target is a file rename, not an ident range
    if matches!(target, Def::Module { .. }) {
        return None;
    }
    Some((cursor_span(w, file, &c), target.name(w).to_string()))
}

/// the declaration's existing spelling beside the edit rows, or a
/// refusal. The rows are sorted (uri then position, the references
/// order) and include the declaring ident.
pub(crate) fn edits(
    w: &World,
    file: FileId,
    pos: u32,
    new_name: &str,
) -> Result<(String, Vec<DefLocation>), String> {
    validate_name(new_name)?;
    let c = cursor::cursor(w, file, pos);
    if definition_silent(w, file, pos, &c) {
        return Err("rut: nothing to rename here".to_string());
    }
    let targets = distinct(walk::resolve(w, file, &c));
    let target = match targets.as_slice() {
        [] => return Err("rut: nothing to rename here".to_string()),
        [one] => one.clone(),
        _ => return Err("rut: the name is ambiguous — no single declaration".to_string()),
    };
    let old_name = target.name(w).to_string();
    if new_name == old_name {
        return Err("rut: the name is unchanged".to_string());
    }
    legal_target(w, file, &target, &old_name)?;

    let Scan { sites, .. } = scan(w, file, pos, true);
    let mut out: Vec<DefLocation> = Vec::new();
    let mut seen: HashSet<(String, u32, u32, u32, u32)> = HashSet::new();
    for (site_id, loc, answer) in sites {
        let answer = distinct(answer);
        if !answer.contains(&target) {
            continue;
        }
        if answer.len() != 1 {
            return Err(format!(
                "rut: '{old_name}' is ambiguous at {}:{}",
                loc.uri,
                loc.range.start.line + 1
            ));
        }
        // a site in a read-only lane refuses — a defensive arm for a
        // workspace target, never an edit into the global store
        if matches!(w.file(site_id).stamp.lane, Lane::Prelude | Lane::Dep) {
            return Err(format!(
                "rut: '{old_name}' is referenced in a read-only file"
            ));
        }
        if seen.insert(loc_key(&loc)) {
            out.push(loc);
        }
    }
    sort_locations(&mut out);
    Ok((old_name, out))
}

/// the new-name gate — one lexer identifier, not a reserved word.
fn validate_name(new_name: &str) -> Result<(), String> {
    if !rut_ast::lexer::is_ident(new_name) {
        return Err(format!("rut: '{new_name}' is not a valid identifier"));
    }
    if rut_ast::parser::is_reserved_kw(new_name) {
        return Err(format!("rut: '{new_name}' is a reserved word"));
    }
    Ok(())
}

/// ownership is the legality test: the target must be a spelling the
/// one walk owns and may edit (D2/D3).
fn legal_target(w: &World, query: FileId, target: &Def, name: &str) -> Result<(), String> {
    match w.file(target.file()).stamp.lane {
        Lane::Prelude => {
            return Err(format!(
                "rut: '{name}' is declared in the prelude (read-only)"
            ));
        }
        Lane::Dep => {
            return Err(format!(
                "rut: '{name}' is declared in a dependency (read-only)"
            ));
        }
        Lane::Workspace | Lane::Scratch => {}
    }
    let (decl_file, node) = match target {
        // a binding row is a spelling the walk owns
        Def::Binding { .. } => return Ok(()),
        Def::Module { .. } => {
            return Err(format!(
                "rut: '{name}' names a file — rename the file instead"
            ));
        }
        Def::Node { file, node } => (*file, *node),
    };
    if node.is::<MethodDeclNode>() {
        let in_type_body = w
            .file(decl_file)
            .index
            .parent(node)
            .is_some_and(|p| p.is::<StructNode>());
        if !in_type_body {
            return Err(format!("rut: '{name}' is an interface signature"));
        }
        let id = target
            .ident(w)
            .expect("a node target declares an interner id");
        if contract_named(w, query, id) {
            return Err(format!(
                "rut: '{name}' participates in an interface contract"
            ));
        }
    }
    Ok(())
}

/// does any interface declaration in the query's world window name
/// `name`? The window is [`World::chain`] — the queried document first
/// (a scratch document's own interface still counts) then every
/// non-scratch world file. Conformance is declared (the head's impl
/// list) — the compiler unifies a declared impl's member with the
/// interface signature; the editor refuses the impl side
/// conservatively (the contract-name gate) rather than leave the
/// other side stale.
fn contract_named(w: &World, query: FileId, id: rut_ast::IdentId) -> bool {
    w.chain(query).any(|fid| {
        w.file(fid).types().into_iter().any(|t| {
            t.form() == TyForm::Interface && t.methods().into_iter().any(|m| m.ident() == id)
        })
    })
}

/// the walk's answers with duplicate def identities collapsed (the
/// one-name candidate lists may repeat a row).
fn distinct(defs: Vec<Def>) -> Vec<Def> {
    let mut out: Vec<Def> = Vec::new();
    for d in defs {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out
}
