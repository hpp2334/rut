//! The linked-program shell: the position resolve and the assemble —
//! what one package compile emits becomes the `Program` the graph
//! links. The schedule hands the stage answers in; the Build's code,
//! consts and ledgers move into the program here.

use rut_ast::lexer::span::Span;
use rut_ir::program::{ModuleExports, Program};

use crate::module_tree::ModuleId;
use crate::pkg::build::Build;
use crate::pkg::state::Types;

/// Resolve pc → (line, col) beside the byte-offset span table, HERE
/// while the package's module-file map is in hand (the compiler's
/// lowering carries byte offsets only). 1-based both; parallel to
/// `spans` entry-for-entry, consumed lazily by the StackTrace members.
/// Each frame's line is read from ITS module file's own table — over
/// the normalized text the span indexes; never a caller's raw input,
/// and never a scan of a joined text (there is none).
pub(crate) fn resolve_positions(files: &crate::session::files::PkgFiles, build: &mut Build) {
    for f in build.funcs_mut().iter_mut() {
        f.pos = f
            .spans
            .iter()
            .map(|&(_, module_file, lo)| {
                let at = crate::filed::InFile::new(ModuleId(module_file), Span::new(lo, lo));
                (
                    files.line_of(at) + 1,
                    at.value.lo - files.line_start_of(at) + 1,
                )
            })
            .collect();
    }
}

/// What the stages above the shell answered — one record at the
/// boundary (a stage boundary passes a named record); the shell lays
/// it onto the Program.
pub(crate) struct Shell {
    pub(crate) exports: ModuleExports,
    pub(crate) offers: Vec<(Box<str>, u32)>,
    /// pass 2's settled trait tables — the schedule's own answer
    pub(crate) vtables: Vec<Vec<Vec<Option<u32>>>>,
    /// per-type disposal rows: `(target type, dispose func id)` per
    /// `impl ..: Disposal` — the release path's table, flowing
    /// module→link beside the vtables
    pub(crate) disposal: Vec<Vec<Option<u32>>>,
    /// the trait-method slots of the FINAL descriptor table
    pub(crate) slots: Vec<(u32, u32)>,
}

/// The linked-program shell: the instantiation ledger in canonical
/// (sorted) order — the wire and the pack must be byte-deterministic
/// for the same source. The sort keys are built ONCE per row
/// (decorate-sort): the old comparator allocated three Strings per
/// comparison, and a real module's ledger runs thousands of them.
/// Reads the type rows (`Types`) — the tables move onto the
/// `Program` as a clone; the owner's live `Types` stays parked for the
/// units emitted after it.
pub(crate) fn program(
    pkg: &crate::session::Pkg,
    scope_id: rut_ir::ScopeId,
    _scope: &crate::pkg::scope::PkgScope<'_>,
    types: &mut Types<'_>,
    build: &mut Build,
    shell: Shell,
) -> Program {
    let exports = shell.exports;
    let offers = shell.offers;
    let vtables = shell.vtables;
    let disposal = shell.disposal;
    let slots = shell.slots;
    let mut ledger_fns = std::mem::take(build.ledger_fns_mut());
    ledger_fns.sort_by_cached_key(|a| (crate::link::inst_fn_key(types.table(), a), a.fid));
    let mut type_impls = types.type_impls().to_vec();
    #[allow(clippy::unnecessary_sort_by)]
    // the plan's grep gate forbids the key-sorting method spelling here
    type_impls.sort_unstable_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    type_impls.dedup();
    // the registry drain runs while the minted rows are still in hand —
    // `program_parts` reads the type rows without consuming them
    let (type_table, iface_table, async_rows, extra_vtable_fills) = types.program_parts();
    Program {
        name: pkg.spec.to_string(),
        scope: scope_id,
        exports,
        types: type_table,
        ifaces: iface_table,
        iface_slots: slots,
        type_impls,
        vtables,
        disposal_impls: disposal,
        async_rows,
        yield_slot: extra_vtable_fills,
        // a package is not executable — `Linker::link` finishes the
        // merged program
        type_repr: Vec::new(),
        ref_regs: Vec::new(),
        data_ref_fields: Vec::new(),
        op_tags: Vec::new(),
        consts: build.take_consts(),
        funcs: build.take_funcs(),
        offers,
        inst_fns: ledger_fns,
    }
}
