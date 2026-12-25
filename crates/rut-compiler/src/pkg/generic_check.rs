//! The generic-body check (Law 4): every exported generic body is
//! compiled ONCE, in its owner, against its `#<param>` placeholder
//! rows — and what the check records is the package's. The bodies
//! compile into a SCRATCH [`Build`]: the diagnostics join the
//! package's ONE list, and everything else the compile emitted (the
//! bound-member stubs, the ledger rows, the graph asks) dies with
//! the scratch — nothing is written to the program: no window, no
//! rows, no stubs, no fid range. Beside the check, the closed-union
//! export enumeration (its own schedule step — it mints) compiles the
//! every-parameter-closed generic bodies concretely, and its answer is
//! the ids the check skips.

use rut_ast::AnyHandle;
use rut_ir::program::ModuleExports;
use rut_ir::types::TypeId;
use rut_ir::IdentId;
use std::collections::HashSet;

use crate::filed::InPkg;
use crate::graph::Emitter;
use crate::pkg::build::Build;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{FnKey, Inst, TcResult, Types};
use rut_ir::Interner;

use super::mono;
use super::roots::TemplateDecl;

/// ---- the closed-union export enumeration ----
///
/// An exported generic function whose EVERY parameter carries a closed
/// union bound has finitely many instantiations: the pack compiles
/// each member HERE (concrete substitution — the bodies are
/// ordinary functions) and the delivery law's
/// FIRST lane answers every consumer ask from the pack-time ledger.
/// No placeholder compile — which is the
/// point: a closed-union body may branch on the member
/// (`is_same_type<T, f32>()`, the per-width dispatch), and a fold
/// baked into
/// a placeholder template would lie for all but one width. The union
/// bound's admission at every call site keeps the instantiation set
/// inside the enumeration, so a ledger miss for these names is
/// impossible in a sound bundle (an out-of-union instantiation is the
/// loud refusal).
///
/// Answers the enumerated export ids — the generic-body check skips
/// exactly these decls (a closed-union fn rides the ledger; no
/// placeholder compile).
pub(crate) fn enumerate_closed_unions<'a>(
    scope: &PkgScope<'a>,
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    types: &mut Types,
    build: &mut Build<'a, '_>,
    exports: &ModuleExports,
) -> TcResult<HashSet<IdentId>> {
    let mut enumerated: HashSet<IdentId> = HashSet::new();
    if !exports.fn_generics.is_empty() {
        let mut combos_inst: Vec<Inst> = Vec::new();
        for g in &exports.fn_generics {
            let Some((_local_name, node)) = scope.fn_decl_at_path(g.name.id, &g.module) else {
                continue;
            };
            // the function's bounds resolve in the FUNCTION's file — the filed
            // bound node carries it (`resolve_bound_members`' entry
            // contract is the node itself, no walk change)
            let bounds: Vec<(rut_ir::IdentId, crate::filed::InFile<rut_ast::TyRef>)> = node
                .get(scope.files())
                .bounds
                .iter()
                .map(|(g, t)| (g.ident, crate::filed::InFile::new(node.file, *t)))
                .collect();
            // every parameter must carry a bound whose members are ALL
            // concrete (a trait member admits infinitely many
            // satisfiers — that decl stays on the check lane)
            let mut per_param: Vec<Vec<TypeId>> = Vec::new();
            let mut closed = true;
            for p in &g.params {
                let Some((_, bnode)) = bounds.iter().find(|(b, _)| *b == p.id) else {
                    closed = false;
                    break;
                };
                let Some(members) = types.bound_concrete_members(scope, build, names, emit, *bnode)
                else {
                    closed = false;
                    break;
                };
                if members.is_empty() {
                    closed = false;
                    break;
                }
                per_param.push(members);
            }
            if !closed {
                continue;
            }
            // the cartesian product over the members (calc's shape is
            // one union-bound param — the product is its member list)
            let mut combos: Vec<Vec<TypeId>> = vec![Vec::new()];
            for members in &per_param {
                let mut next = Vec::new();
                for combo in &combos {
                    for &m in members {
                        let mut c = combo.clone();
                        c.push(m);
                        next.push(c);
                    }
                }
                combos = next;
            }
            for combo in combos {
                let subst: Vec<(rut_ir::Name, TypeId)> =
                    g.params.iter().cloned().zip(combo).collect();
                // the key names the DECLARATION — the node the
                // mod-qualified export row resolved back to (`fn_decl_at_path`),
                // filed under this package
                combos_inst.push(Inst {
                    key: FnKey::Free(scope.in_pkg(node)),
                    subst,
                    iface_origins: vec![],
                });
            }
            enumerated.insert(g.name.id);
        }
        if !combos_inst.is_empty() {
            for inst in combos_inst {
                let _ = mono::ensure_inst(scope, types, build, inst.clone());
            }
            mono::drain(scope, names, emit, types, build)?;
        }
    }
    Ok(enumerated)
}

/// ---- the generic-body check (Law 4) ----
///
/// Every exported generic decl compiles ONCE here, against its
/// `#<param>` placeholder rows, into a scratch [`Build`]. What the
/// check records is the package's: a diagnostic stays in
/// `Build.diags` and fails the package exactly as the same error in a
/// non-generic body would — Diagnostics non-empty → `Err(())`, like
/// any stage. The check EMITS NOTHING: the scratch's bodies, stubs,
/// ledger rows and graph asks drop with it; nothing rides the
/// program. A body the old trial's lane could not emit as a
/// placeholder-stable template is not a refusal, because nothing is
/// emitted from the check — there is no lane limitation left.
pub(crate) fn check<'a>(
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    scope: &PkgScope<'a>,
    exports: &ModuleExports,
    enumerated: &HashSet<IdentId>,
    types: &mut Types,
    build: &mut Build<'a, '_>,
) -> TcResult<()> {
    let generic_surface = !exports.fn_generics.is_empty()
        || exports
            .inherents
            .iter()
            .any(|ih| ih.methods.iter().any(|m| m.fid == 0));
    if !generic_surface {
        return Ok(());
    }
    let decls = crate::pkg::roots::templates(scope, exports, enumerated);
    if decls.is_empty() {
        return Ok(());
    }
    // the scratch: the check's own emit sink, over a PRIVATE program
    // carrying the real program's `host_sigs` alone (the lay resolved
    // the shapes once — a checked body's `host fn` call reads them
    // here, exactly as it would in the real sink). The schedule's ONE
    // list takes only the diagnostics; the scratch's code, ledger and
    // instantiation map die with the check.
    let mut scratch_program = build.scratch_program();
    let mut scratch = Build::scratch(scope.pkg(), &mut scratch_program);
    // the check's own rows: everything minted from here on (the
    // placeholder-arg scratch rows, their instantiations and memos)
    // lives and dies with the check — put the package's `Types` back to
    // this mark after the drain, on both the Ok and the Err path (Law
    // 4: the substitution lives and dies with the check). Rows minted
    // before the check (the declarations' parameter rows above all)
    // stay.
    let mark = types.mark();
    // mint the placeholder substitutions and queue every root —
    // ensure_inst appends in decl order. The substitution's values are
    // the DECLARATION's own placeholder rows (Law 5's parameter
    // clause): the very rows the export row spells, asked of the decl's
    // AST slot, never a name scan.
    for decl in &decls {
        // the substitution's values are the DECLARATION's own
        // placeholder rows (Law 5's parameter clause): the very rows
        // the export row spells — a method root keys its STRUCT's
        // parameters under the struct's declaration, its OWN generics
        // under the method's — never a name scan.
        let params: Vec<(&InPkg<AnyHandle>, &rut_ir::Name)> = match decl {
            TemplateDecl::Free { slot, generics, .. } => {
                generics.iter().map(|p| (slot, p)).collect()
            }
            TemplateDecl::Method {
                struct_slot,
                slot,
                generics,
                struct_generics,
                ..
            } => generics
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    (
                        if i < *struct_generics {
                            struct_slot
                        } else {
                            slot
                        },
                        p,
                    )
                })
                .collect(),
        };
        let subst: Vec<(rut_ir::Name, TypeId)> = params
            .iter()
            .map(|(slot, p)| {
                (
                    (*p).clone(),
                    types.param_placeholder((*slot).clone(), (*p).clone()),
                )
            })
            .collect();
        // the key names the DECLARATION — the node the template
        // carries, filed under this package
        let key = match decl {
            TemplateDecl::Free { node, .. } => FnKey::Free(scope.in_pkg(*node)),
            TemplateDecl::Method { mnode, .. } => FnKey::Method(scope.in_pkg(*mnode)),
        };
        let inst = Inst {
            key,
            subst,
            iface_origins: vec![],
        };
        mono::ensure_inst(scope, types, &mut scratch, inst);
    }
    let failed = mono::drain(scope, names, emit, types, &mut scratch).is_err();
    // the check's record IS the package's: its diagnostics join the
    // one list; its emissions drop with the scratch. An instantiation
    // whose arguments name parameters (`Box<#A>` inside `Pair`'s
    // method) laid its scratch row here — its ledger row and its graph
    // asks die with the sink; nothing is filed on the graph.
    // The rows and memos the check minted die with it too.
    let diags = scratch.take_diags();
    let scratch_had_diags = !diags.is_empty();
    types.rollback(mark);
    build.extend_diags(diags);
    if failed || scratch_had_diags {
        return Err(());
    }
    Ok(())
}
