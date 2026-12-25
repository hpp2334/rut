//! The compilation roots — the ONE root-admission predicate (the
//! package-pipeline law's admission half): which bodies this package
//! compiles eagerly. `published` answers the pre-snapshot band (the
//! ids other packages bind), `private` the dead-code-checking tail, and
//! `templates` the exported generic declarations the generic-body
//! check compiles. The rule each predicate carries is the rule
//! `bodies.rs`' doc states; the tables are read by id, and no whole
//! table is ever cloned.
use rut_ast::Vis;
use rut_ir::types::TyKind;

use crate::filed::{InFile, InPkg};
use crate::graph::Emitter;
use crate::pkg::build::Build;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{FnKey, Inst, Types};
use rut_ast::{AnyHandle, Handle};
use rut_ir::IdentId;
use rut_ir::Interner;
use std::collections::HashSet;

/// One template declaration: the exported generic function, or the exported
/// generic method (a generic struct's member, or a generic method on a
/// plain struct). The generic-body check mints the `#<param>`
/// placeholder substitution per decl and compiles the body once.
/// `slot` is the DECLARATION's own AST slot — the parameter rows are
/// asked of it (Law 5's parameter clause), so the check's substitution
/// spells the very rows the export row does. `node`/`mnode` carry the
/// declaration itself, FILED — the body key names the declaration
/// (L7), so the check's roots key by the node in hand.
pub(crate) enum TemplateDecl {
    Free {
        slot: InPkg<AnyHandle>,
        node: InFile<Handle<rut_ast::FnNode>>,
        generics: Vec<rut_ir::Name>,
    },
    Method {
        /// the STRUCT's declaration slot — its own parameters key here
        /// (the rows the template's fields and the export row spell)
        struct_slot: InPkg<AnyHandle>,
        /// the METHOD's declaration slot — its own generics key here
        slot: InPkg<AnyHandle>,
        /// the method's decl node, FILED — the body key's half
        mnode: InFile<Handle<rut_ast::MethodDeclNode>>,
        generics: Vec<rut_ir::Name>,
        /// how many of `generics` head the STRUCT (they key under
        /// `struct_slot`; the tail keys under `slot`)
        struct_generics: usize,
    },
}

/// Is `function node`'s decl an exported, compilable function — `export`, and not a
/// host row (a host row's thunk is the package lay's `HostThunk` inst —
/// the row never roots as a body, and its export row carries none).
fn exported_fn(scope: &PkgScope, node: InFile<Handle<rut_ast::FnNode>>) -> bool {
    let fd = node.get(scope.files());
    fd.vis() == Vis::Pub && !matches!(fd.linkage(), rut_ast::Linkage::Host)
}

/// The compilation roots: every `offer function` — the host-callable
/// surface. A module may have none (pure library shape);
/// `main` is an ordinary name, never a root by convention. Beside
/// them, every non-generic `export function` (its body compiles even when
/// nothing local calls it — usable from a consumer), then every
/// non-generic data's `public` methods.
pub(crate) fn published(scope: &PkgScope) -> Vec<Inst> {
    let mut roots: Vec<Inst> = Vec::new();
    for name in scope.offers() {
        if let Some(node) = scope.fn_decl(name.id) {
            roots.push(Inst::plain(FnKey::Free(scope.in_pkg(node))));
        }
    }
    // library surface: every non-generic `export function` is usable, so its body
    // must be compiled even when nothing local calls it. PRIVATE free
    // fns join the roots at the TAIL (see the dead-code-checking block
    // before the final drain) — the pre-snapshot root set stays exactly
    // what the published envelopes were packed with, so every id a
    // consumer may already have bound keeps its local.
    for (_name, node) in scope.fn_nodes_iter() {
        if !exported_fn(scope, node) {
            continue;
        }
        if !node.get(scope.files()).generics.is_empty() {
            continue;
        }
        // a `export async function` roots too (plan10 phase 3): the export
        // materializes its woven body eagerly — the export row needs
        // the woven layout (the start wrapper mints frames of it), and
        // an uncalled export must cross exactly like a called one.
        // GENERIC async functions skipped above stay uncrossed (the weave
        // refuses generics; the import line speaks the gap).
        roots.push(Inst::plain(FnKey::Free(scope.in_pkg(node))));
    }
    // library surface, struct half: every
    // non-generic data's pub methods are callable from a
    // consumer, so their bodies compile even when nothing local calls
    // them — the inherent export rows carry the function ids. Generic
    // structs monomorphize per instantiation (the emitter emits their
    // bodies beside their owner). An async METHOD roots for the
    // refusal only — an async method is refused in this build, dead or
    // called, and the export rows still carry none; generic METHODS
    // stay call-site shapes and cross in no export row. Private methods join
    // at the tail (the dead-code-checking block).
    for (_dname, d) in scope.datas_iter() {
        if !d.generics.is_empty() {
            continue;
        }
        for (_mname, mnode) in &d.methods {
            let md = mnode.get(scope.files());
            let exported = md.vis() == Some(Vis::Pub);
            if !exported || !md.generics.is_empty() {
                continue;
            }
            roots.push(Inst::plain(FnKey::Method(scope.in_pkg(*mnode))));
        }
    }
    roots
}

/// The dead-code-checking roots: every PRIVATE non-generic
/// free function and every private concrete struct method compiles too
/// — the fused typecheck+codegen walk must see real source whether or
/// not anything calls it (a bogus body in dead code is a real
/// diagnostic, and rut-lsp rides this lane). They run after the
/// exports snapshot: their bodies mint
/// type rows, and a row minted before the snapshot would shift every
/// later local and stale the ids a consumer already bound — the
/// exports must keep byte-matching this compile. Appended tail ids
/// ride no export row; the reserved-slot dedup keeps a private fn an
/// earlier root's call site already reached compiling exactly once.
///
/// A body is call-site-shaped only when its Inst key NEEDS a call
/// site: a generic substitution, or a trait-object parameter's
/// `iface_origins`. A private FREE fn with box params stays
/// call-site-shaped: the call mints its Inst with one concrete origin
/// per box param (the specialization law — the origins ride the KEY),
/// so an origin-less eager root would be a SECOND instantiation whose
/// boxed lanes refuse (the origin law). Its body checks at its call
/// sites, where the origins are known. Methods need no such gate —
/// their Inst keys never carry origins — and a generic body stays
/// call-site-shaped everywhere (no substitution roots it). `async`
/// is neither a substitution nor an origin: a non-generic free function is
/// a compile root whatever its modifiers, so a dead async body
/// checks right here, exactly like a sync one. An async METHOD
/// roots the same way — for the refusal only: its compile refuses
/// at the landing (`async methods are not woven in this build`).
pub(crate) fn private(
    scope: &PkgScope,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
) -> Vec<Inst> {
    let mut late_roots: Vec<Inst> = Vec::new();
    let nodes: Vec<(rut_ir::Name, InFile<Handle<rut_ast::FnNode>>)> =
        scope.fn_nodes_iter().collect();
    for (_name, node) in nodes {
        if exported_fn(scope, node) {
            continue;
        }
        let fd = node.get(scope.files());
        if !fd.generics.is_empty() {
            continue;
        }
        // a host row's thunk is the package lay's `HostThunk` inst — the
        // lay minted it; a Free root here would stub it over
        if matches!(fd.linkage(), rut_ast::Linkage::Host) {
            continue;
        }
        // the signature resolves in the fn's module — the filed
        // node's own file, an explicit argument to the resolve
        let module = scope.mod_of(node.span(scope.files()));
        let boxed = fd.params.iter().any(|&p| match p {
            rut_ast::ParamRef::Param(ph) => match ph.get(scope.ast(module)).ty {
                Some(t) => {
                    let ty = types.resolve(build, scope, names, emit, module, t, &[], None);
                    matches!(types.table().kind(ty), TyKind::IfaceObj { .. })
                }
                None => false,
            },
            _ => false,
        });
        if boxed {
            continue;
        }
        late_roots.push(Inst::plain(FnKey::Free(scope.in_pkg(node))));
    }
    let datas: Vec<_> = scope.datas_iter().collect();
    for (_dname, d) in datas {
        if !d.generics.is_empty() {
            continue;
        }
        for (_mname, mnode) in &d.methods {
            let md = mnode.get(scope.files());
            let exported = md.vis() == Some(Vis::Pub);
            if exported || !md.generics.is_empty() {
                continue;
            }
            late_roots.push(Inst::plain(FnKey::Method(scope.in_pkg(*mnode))));
        }
    }
    late_roots
}

/// The generic-body check's roots: every exported generic function the
/// closed-union enumeration did not take (its export row resolved back
/// to the package-local function decl — the export spells MOD-QUALIFIED, the
/// package's function table the bare leaf), then every exported generic method.
/// `enumerated` carries the closed-union ids the enumeration minted —
/// those ride the ledger, no placeholder compile. An export row that
/// resolves to no local function decl roots nothing: its check compile is
/// the empty body (an unknown fn — already diagnosed at the row's
/// own lane).
pub(crate) fn templates(
    scope: &PkgScope,
    exports: &rut_ir::program::ModuleExports,
    enumerated: &HashSet<IdentId>,
) -> Vec<TemplateDecl> {
    let mut decls: Vec<TemplateDecl> = Vec::new();
    for g in &exports.fn_generics {
        // a closed-union fn rides the ledger (the enumeration) — no
        // placeholder compile
        if enumerated.contains(&g.name.id) {
            continue;
        }
        if let Some((_, node)) = scope.fn_decl_at_path(g.name.id, &g.module) {
            decls.push(TemplateDecl::Free {
                slot: scope.in_pkg(node.map(|h| h.any())),
                node,
                generics: g.params.clone(),
            });
        }
    }
    for (_dname, d) in scope.datas_iter() {
        for (_mname, mnode) in &d.methods {
            let md = mnode.get(scope.files());
            if md.vis() != Some(Vis::Pub) || md.is_async() {
                continue;
            }
            if d.generics.is_empty() && md.generics.is_empty() {
                continue;
            }
            let struct_generics = d.generics.len();
            let mut generics = d.generics.clone();
            generics.extend(md.generics.iter().map(|g| scope.ir_name(mnode.file, *g)));
            decls.push(TemplateDecl::Method {
                struct_slot: scope.in_pkg(d.node.map(|r| r.any())),
                slot: scope.in_pkg(mnode.map(|h| h.any())),
                mnode: *mnode,
                generics,
                struct_generics,
            });
        }
    }
    decls
}
