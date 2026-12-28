//! `runtime-build` — the pinned self-contained artifact build lane:
//! assemble `glue.wat` with `wat`, merge it with the compiled no_std core
//! module using `wasmparser`/`wasm-encoder`, insert the stack-pointer
//! guard after every `__stack_pointer` global.set, emit the merged
//! `rut_runtime.wasm` and optionally compare it byte-for-byte with the
//! committed artifact (`--compare`).
#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod tool {
    use std::collections::{HashMap, HashSet};
    use std::path::PathBuf;

    use wasm_encoder::reencode::{utils, Error as ReErr, Reencode};
    use wasm_encoder::{
        BlockType, CodeSection, DataCountSection, DataSection, EntityType, ExportKind,
        ExportSection, Function as EncFunction, FunctionSection, GlobalSection, ImportSection,
        Instruction, MemoryType, Module, RefType, TableType, TypeSection,
    };
    use wasmparser::{
        CompositeInnerType, ExternalKind, GlobalType as PGlobalType, Import, Operator, Parser,
        Payload, TypeRef, ValType as PValType,
    };

    #[derive(Clone)]
    enum ImpKind {
        Func(u32),
        Memory,
        Table,
        Global,
        Other,
    }

    #[derive(Clone)]
    struct ImpSum {
        module: String,
        name: String,
        kind: ImpKind,
    }

    #[derive(Clone)]
    struct ExpSum {
        name: String,
        kind: ExternalKind,
        index: u32,
    }

    #[derive(Clone)]
    struct GlobalSum {
        init_i32: Option<i32>,
        ty: PGlobalType,
    }

    #[derive(Default)]
    struct Summary {
        type_count: u32,
        type_sigs: Vec<(Vec<PValType>, Vec<PValType>)>,
        imports: Vec<ImpSum>,
        func_types: Vec<u32>,
        globals: Vec<GlobalSum>,
        exports: Vec<ExpSum>,
        defined_memories: u32,
        defined_tables: u32,
        has_start: bool,
        has_data_count: bool,
        data_segments: u32,
    }

    fn const_i32(expr: &wasmparser::ConstExpr<'_>) -> Option<i32> {
        let mut r = expr.get_operators_reader();
        let v = match r.read().ok()? {
            Operator::I32Const { value } => value,
            _ => return None,
        };
        match r.read().ok()? {
            Operator::End => Some(v),
            _ => None,
        }
    }

    fn parse_layout_hex(line: &str, key: &str) -> Result<u32, String> {
        let rest = line
            .split_once(key)
            .map(|(_, r)| r)
            .ok_or_else(|| format!("runtime.ld missing {key}"))?;
        let value = rest
            .split(|c: char| c == ',' || c.is_whitespace())
            .find(|t| !t.is_empty() && *t != "=")
            .ok_or_else(|| format!("runtime.ld missing {key} value"))?;
        let value = value.trim_start_matches("=?");
        let digits = value
            .strip_prefix("0x")
            .or_else(|| value.strip_prefix("0X"));
        match digits {
            Some(h) => u32::from_str_radix(h, 16).map_err(|e| format!("runtime.ld {key}: {e}")),
            None => value
                .parse::<u32>()
                .map_err(|e| format!("runtime.ld {key}: {e}")),
        }
    }

    /// `runtime.ld` is the readable layout contract; wasm-ld has no `-T`
    /// support, so the pinned flags in `scripts/wasm-flags.env` pin the same
    /// stack/data ranges and this check keeps both in lockstep.
    fn validate_layout(path: &std::path::Path) -> Result<(), String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("read runtime.ld {}: {e}", path.display()))?;
        let check = |name: &str, origin: u32, length: u32| -> Result<(), String> {
            let line = text
                .lines()
                .find(|l| l.trim_start().starts_with(name))
                .ok_or_else(|| format!("runtime.ld missing {name} region"))?;
            let got_origin = parse_layout_hex(line, "ORIGIN")?;
            let got_length = parse_layout_hex(line, "LENGTH")?;
            if got_origin != origin || got_length != length {
                return Err(format!(
                "runtime.ld {name} region drift: got {got_origin:#x}+{got_length:#x}, want {origin:#x}+{length:#x}"
            ));
            }
            Ok(())
        };
        check(
            "STACK",
            rut_abi::layout::RUNTIME_STACK_BASE,
            rut_abi::layout::RUNTIME_STACK_BYTES,
        )?;
        check(
            "DATA",
            rut_abi::layout::RUNTIME_DATA_BASE,
            rut_abi::layout::RUNTIME_DATA_BYTES,
        )?;
        Ok(())
    }

    fn parse_summary(bytes: &[u8]) -> Result<Summary, String> {
        let mut s = Summary::default();
        for payload in Parser::new(0).parse_all(bytes) {
            let payload = payload.map_err(|e| format!("parse: {e}"))?;
            match payload {
                Payload::TypeSection(sec) => {
                    for rg in sec {
                        let rg = rg.map_err(|e| format!("type: {e}"))?;
                        for ty in rg.types() {
                            s.type_count += 1;
                            if let CompositeInnerType::Func(ft) = &ty.composite_type.inner {
                                s.type_sigs
                                    .push((ft.params().to_vec(), ft.results().to_vec()));
                            } else {
                                s.type_sigs.push((Vec::new(), Vec::new()));
                            }
                        }
                    }
                }
                Payload::ImportSection(sec) => {
                    for imp in sec {
                        let imp: Import<'_> = imp.map_err(|e| format!("import: {e}"))?;
                        let kind = match imp.ty {
                            TypeRef::Func(t) => ImpKind::Func(t),
                            TypeRef::Memory(_) => ImpKind::Memory,
                            TypeRef::Table(_) => ImpKind::Table,
                            TypeRef::Global(_) => ImpKind::Global,
                            TypeRef::Tag(_) => ImpKind::Other,
                        };
                        s.imports.push(ImpSum {
                            module: imp.module.to_string(),
                            name: imp.name.to_string(),
                            kind,
                        });
                    }
                }
                Payload::FunctionSection(sec) => {
                    for t in sec {
                        s.func_types.push(t.map_err(|e| format!("func: {e}"))?);
                    }
                }
                Payload::TableSection(sec) => {
                    for t in sec {
                        t.map_err(|e| format!("table: {e}"))?;
                        s.defined_tables += 1;
                    }
                }
                Payload::MemorySection(sec) => {
                    for m in sec {
                        m.map_err(|e| format!("memory: {e}"))?;
                        s.defined_memories += 1;
                    }
                }
                Payload::GlobalSection(sec) => {
                    for g in sec {
                        let g = g.map_err(|e| format!("global: {e}"))?;
                        s.globals.push(GlobalSum {
                            init_i32: const_i32(&g.init_expr),
                            ty: g.ty,
                        });
                    }
                }
                Payload::ExportSection(sec) => {
                    for e in sec {
                        let e = e.map_err(|e| format!("export: {e}"))?;
                        s.exports.push(ExpSum {
                            name: e.name.to_string(),
                            kind: e.kind,
                            index: e.index,
                        });
                    }
                }
                Payload::StartSection { .. } => s.has_start = true,
                Payload::DataCountSection { .. } => s.has_data_count = true,
                Payload::DataSection(sec) => {
                    s.data_segments += sec.count();
                }
                _ => {}
            }
        }
        Ok(s)
    }

    fn find_export<'a>(s: &'a Summary, name: &str, kind: ExternalKind) -> Option<&'a ExpSum> {
        s.exports.iter().find(|e| e.name == name && e.kind == kind)
    }

    struct Remap {
        types: Vec<u32>,
        funcs: Vec<u32>,
        globals: Vec<u32>,
        memories: Vec<u32>,
        tables: Vec<u32>,
    }

    impl Reencode for Remap {
        type Error = String;

        fn type_index(&mut self, ty: u32) -> Result<u32, ReErr<String>> {
            self.types
                .get(ty as usize)
                .copied()
                .ok_or_else(|| ReErr::UserError(format!("bad type index {ty}")))
        }
        fn function_index(&mut self, f: u32) -> Result<u32, ReErr<String>> {
            self.funcs
                .get(f as usize)
                .copied()
                .ok_or_else(|| ReErr::UserError(format!("bad func index {f}")))
        }
        fn global_index(&mut self, g: u32) -> Result<u32, ReErr<String>> {
            self.globals
                .get(g as usize)
                .copied()
                .ok_or_else(|| ReErr::UserError(format!("bad global index {g}")))
        }
        fn memory_index(&mut self, m: u32) -> Result<u32, ReErr<String>> {
            self.memories
                .get(m as usize)
                .copied()
                .ok_or_else(|| ReErr::UserError(format!("bad memory index {m}")))
        }
        fn table_index(&mut self, t: u32) -> Result<u32, ReErr<String>> {
            self.tables
                .get(t as usize)
                .copied()
                .ok_or_else(|| ReErr::UserError(format!("bad table index {t}")))
        }
    }

    struct GuardCfg {
        sp: u32,
        terminal_fault: u32,
        stack_top: i32,
    }

    fn emit_guard(f: &mut EncFunction, g: &GuardCfg) {
        let tf = g.terminal_fault;
        let sp = g.sp;
        f.instruction(&Instruction::GlobalGet(sp));
        f.instruction(&Instruction::I32Const(0));
        f.instruction(&Instruction::I32LtS);
        f.instruction(&Instruction::If(BlockType::Empty));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::Call(tf));
        f.instruction(&Instruction::Unreachable);
        f.instruction(&Instruction::End);
        f.instruction(&Instruction::GlobalGet(sp));
        f.instruction(&Instruction::I32Const(g.stack_top));
        f.instruction(&Instruction::I32GtU);
        f.instruction(&Instruction::If(BlockType::Empty));
        f.instruction(&Instruction::I32Const(1));
        f.instruction(&Instruction::Call(tf));
        f.instruction(&Instruction::Unreachable);
        f.instruction(&Instruction::End);
    }

    fn encode_body(
        code: &mut CodeSection,
        body: wasmparser::FunctionBody<'_>,
        reenc: &mut Remap,
        guard: &GuardCfg,
        fatal_trap: u32,
        rewrite_core_fmt: bool,
    ) -> Result<(), String> {
        if rewrite_core_fmt {
            let mut probe = body
                .get_operators_reader()
                .map_err(|e| format!("operators: {e}"))?;
            let mut has_indirect = false;
            while !probe.eof() {
                if matches!(
                    probe.read().map_err(|e| format!("operator: {e}"))?,
                    Operator::CallIndirect { .. }
                ) {
                    has_indirect = true;
                    break;
                }
            }
            if has_indirect {
                // The Rust core's only indirect calls are core::fmt's
                // panic-only Display function pointers. We own no table
                // entries/partition, so replace those functions with a
                // direct fatal_trap(Panic) + unreachable stub.
                let mut f = EncFunction::new([]);
                f.instruction(&Instruction::I32Const(6));
                f.instruction(&Instruction::Call(fatal_trap));
                f.instruction(&Instruction::Unreachable);
                f.instruction(&Instruction::End);
                code.function(&f);
                return Ok(());
            }
        }
        let mut f = reenc
            .new_function_with_parsed_locals(&body)
            .map_err(|e| format!("locals: {e}"))?;
        let mut reader = body
            .get_operators_reader()
            .map_err(|e| format!("operators: {e}"))?;
        while !reader.eof() {
            let op = reader.read().map_err(|e| format!("operator: {e}"))?;
            let hit_sp = match &op {
                Operator::GlobalSet { global_index } => {
                    reenc
                        .global_index(*global_index)
                        .map_err(|e| format!("{e}"))?
                        == guard.sp
                }
                _ => false,
            };
            let inst = reenc.instruction(op).map_err(|e| format!("{e}"))?;
            f.instruction(&inst);
            if hit_sp {
                emit_guard(&mut f, guard);
            }
        }
        code.function(&f);
        Ok(())
    }

    fn expected_exports() -> HashSet<String> {
        let mut set = HashSet::new();
        for e in rut_abi::runtime::RUNTIME_EXPORTS
            .iter()
            .chain(rut_abi::runtime::values::VALUES.iter())
            .chain(rut_abi::runtime::values::FLOAT_EXPORTS.iter())
        {
            set.insert(e.name.to_string());
        }
        for b in rut_abi::runtime::builtins::BUILTINS.iter() {
            set.insert(b.entry.name.to_string());
        }
        for l in rut_abi::runtime::launchers::LAUNCHERS.iter() {
            set.insert(l.entry.name.to_string());
        }
        set.insert(rut_abi::runtime::FUEL_GLOBAL.to_string());
        set.insert(rut_abi::runtime::FUEL_USED_GLOBAL.to_string());
        set
    }

    pub fn run(args: &[String]) -> Result<(), String> {
        let mut core_path: Option<PathBuf> = None;
        let mut glue_path: Option<PathBuf> = None;
        let mut layout_path: Option<PathBuf> = None;
        let mut out_path: Option<PathBuf> = None;
        let mut compare: Option<PathBuf> = None;
        let mut write_if_different = false;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--core" => {
                    i += 1;
                    core_path = Some(PathBuf::from(args.get(i).ok_or("missing --core value")?));
                }
                "--glue" => {
                    i += 1;
                    glue_path = Some(PathBuf::from(args.get(i).ok_or("missing --glue value")?));
                }
                "--layout" => {
                    i += 1;
                    layout_path = Some(PathBuf::from(args.get(i).ok_or("missing --layout value")?));
                }
                "--out" => {
                    i += 1;
                    out_path = Some(PathBuf::from(args.get(i).ok_or("missing --out value")?));
                }
                "--compare" => {
                    i += 1;
                    compare = Some(PathBuf::from(args.get(i).ok_or("missing --compare value")?));
                }
                "--write-if-different" => write_if_different = true,
                other => return Err(format!("unknown argument {other}")),
            }
            i += 1;
        }
        let core_path = core_path.ok_or("missing --core")?;
        let glue_path = glue_path.ok_or("missing --glue")?;
        if let Some(layout_path) = layout_path {
            validate_layout(&layout_path)?;
        }
        let out_path = out_path.ok_or("missing --out")?;
        let core = std::fs::read(&core_path).map_err(|e| format!("read core: {e}"))?;
        let wat = std::fs::read_to_string(&glue_path).map_err(|e| format!("read glue: {e}"))?;
        let glue = wat::parse_str(&wat).map_err(|e| format!("wat: {e}"))?;

        let cs = parse_summary(&core)?;
        let gs = parse_summary(&glue)?;
        if gs.has_start {
            return Err("glue start section refused".into());
        }
        if cs.defined_memories != 0 || gs.defined_memories != 0 {
            return Err("runtime core/glue must not define memory".into());
        }

        for imp in cs.imports.iter().chain(gs.imports.iter()) {
            if matches!(imp.kind, ImpKind::Func(_))
                && imp.module != "rut:engine"
                && imp.module != "rut:glue"
            {
                return Err(format!(
                    "unexpected func import {}::{}",
                    imp.module, imp.name
                ));
            }
            if imp.module == "rut:mem" {
                return Err("unexpected mem import".into());
            }
        }
        // memory/table imports: core env.memory / glue rut:memory.memory;
        // table glue rut:table.table.
        for imp in gs.imports.iter() {
            if matches!(imp.kind, ImpKind::Memory)
                && !(imp.module == "rut:memory" && imp.name == "memory")
            {
                return Err(format!(
                    "unexpected glue memory import {}::{}",
                    imp.module, imp.name
                ));
            }
            if matches!(imp.kind, ImpKind::Table)
                && !(imp.module == "rut:table" && imp.name == "table")
            {
                return Err(format!(
                    "unexpected glue table import {}::{}",
                    imp.module, imp.name
                ));
            }
        }

        // engine imports unified by (module,name), in first-seen order.
        let mut engine_imports: Vec<(String, String, u32)> = Vec::new();
        let mut engine_sigs: Vec<(Vec<PValType>, Vec<PValType>)> = Vec::new();
        let mut engine_index: HashMap<(String, String), u32> = HashMap::new();
        fn add_engine(
            imports: &mut Vec<(String, String, u32)>,
            sigs: &mut Vec<(Vec<PValType>, Vec<PValType>)>,
            index: &mut HashMap<(String, String), u32>,
            module: &str,
            name: &str,
            ty_idx: u32,
            sig: &(Vec<PValType>, Vec<PValType>),
        ) -> Result<u32, String> {
            let key = (module.to_string(), name.to_string());
            if let Some(&idx) = index.get(&key) {
                if sigs[idx as usize] != *sig {
                    return Err(format!("engine import {}::{} type mismatch", module, name));
                }
                return Ok(idx);
            }
            let idx = imports.len() as u32;
            imports.push((module.to_string(), name.to_string(), ty_idx));
            sigs.push(sig.clone());
            index.insert(key, idx);
            Ok(idx)
        }

        let core_import_funcs: Vec<&ImpSum> = cs
            .imports
            .iter()
            .filter(|i| matches!(i.kind, ImpKind::Func(_)))
            .collect();
        let glue_import_funcs: Vec<&ImpSum> = gs
            .imports
            .iter()
            .filter(|i| matches!(i.kind, ImpKind::Func(_)))
            .collect();
        let ncore_types = cs.type_count;
        let ncore_defs = cs.func_types.len() as u32;
        let n_imp_funcs = engine_imports.len() as u32;
        // First pass: core func imports (engine gets index now; glue deferred).
        let mut core_import_targets: Vec<Result<u32, String>> = Vec::new();
        for imp in &core_import_funcs {
            let t = match imp.kind {
                ImpKind::Func(t) => t,
                _ => unreachable!(),
            };
            if imp.module == "rut:engine" {
                let idx = add_engine(
                    &mut engine_imports,
                    &mut engine_sigs,
                    &mut engine_index,
                    &imp.module,
                    &imp.name,
                    t,
                    &cs.type_sigs[t as usize],
                )?;
                core_import_targets.push(Ok(idx));
            } else if imp.module == "rut:glue" {
                core_import_targets.push(Err(imp.name.clone()));
            } else {
                return Err(format!(
                    "unexpected core func import {}::{}",
                    imp.module, imp.name
                ));
            }
        }
        // Second pass: glue func imports (all engine).
        let mut glue_import_targets: Vec<u32> = Vec::new();
        for imp in &glue_import_funcs {
            let t = match imp.kind {
                ImpKind::Func(t) => t,
                _ => unreachable!(),
            };
            if imp.module != "rut:engine" {
                return Err(format!(
                    "unexpected glue func import {}::{}",
                    imp.module, imp.name
                ));
            }
            let idx = add_engine(
                &mut engine_imports,
                &mut engine_sigs,
                &mut engine_index,
                &imp.module,
                &imp.name,
                t + ncore_types,
                &gs.type_sigs[t as usize],
            )?;
            glue_import_targets.push(idx);
        }
        let n_imp_funcs_final = engine_imports.len() as u32;
        let _ = n_imp_funcs;

        // Glue func map (imports + defined).
        let mut glue_func_map: Vec<u32> = glue_import_targets.clone();
        for j in 0..gs.func_types.len() as u32 {
            glue_func_map.push(n_imp_funcs_final + ncore_defs + j);
        }
        // Resolve core glue imports via glue exports.
        for slot in core_import_targets.iter_mut() {
            if let Err(name) = slot {
                let exp = find_export(&gs, name, ExternalKind::Func)
                    .ok_or_else(|| format!("glue export {name} missing"))?;
                let mapped = *glue_func_map
                    .get(exp.index as usize)
                    .ok_or_else(|| format!("glue func index {} bad", exp.index))?;
                *slot = Ok(mapped);
            }
        }
        let mut core_func_map: Vec<u32> = core_import_targets
            .into_iter()
            .collect::<Result<Vec<_>, _>>()?;
        for j in 0..ncore_defs {
            core_func_map.push(n_imp_funcs_final + j);
        }

        // Globals: core defined first, glue defined after.
        let n_core_globals = cs.globals.len() as u32;
        let mut glue_global_map: Vec<u32> = Vec::new();
        let glue_global_imports = gs
            .imports
            .iter()
            .filter(|i| matches!(i.kind, ImpKind::Global))
            .count();
        if glue_global_imports != 0 {
            return Err("glue must not import globals".into());
        }
        for j in 0..gs.globals.len() as u32 {
            glue_global_map.push(n_core_globals + j);
        }
        let mut core_global_map: Vec<u32> = Vec::new();
        for imp in cs
            .imports
            .iter()
            .filter(|i| matches!(i.kind, ImpKind::Global))
        {
            if imp.module != "rut:glue" {
                return Err(format!(
                    "unexpected core global import {}::{}",
                    imp.module, imp.name
                ));
            }
            let exp = find_export(&gs, &imp.name, ExternalKind::Global)
                .ok_or_else(|| format!("glue global export {} missing", imp.name))?;
            let mapped = *glue_global_map
                .get(exp.index as usize)
                .ok_or_else(|| "glue global index bad".to_string())?;
            core_global_map.push(mapped);
        }
        for j in 0..n_core_globals {
            core_global_map.push(j);
        }

        // Stack pointer = core mutable i32 global initialized to stack top.
        let stack_top = rut_abi::layout::RUNTIME_STACK_TOP as i32;
        let sp_local = cs
            .globals
            .iter()
            .position(|g| {
                g.ty.mutable
                    && matches!(g.ty.content_type, PValType::I32)
                    && g.init_i32 == Some(stack_top)
            })
            .ok_or("stack pointer global not found")? as u32;
        let sp_final = sp_local;
        let tf_orig = find_export(&gs, "__rut_terminal_fault", ExternalKind::Func)
            .ok_or("glue __rut_terminal_fault export missing")?
            .index;
        let tf_final = *glue_func_map
            .get(tf_orig as usize)
            .ok_or("terminal fault index bad")?;

        let guard = GuardCfg {
            sp: sp_final,
            terminal_fault: tf_final,
            stack_top,
        };
        let fatal_trap_final = *engine_index
            .get(&("rut:engine".to_string(), "fatal_trap".to_string()))
            .ok_or("fatal_trap import missing")?;

        let mut core_reenc = Remap {
            types: (0..ncore_types).collect(),
            funcs: core_func_map,
            globals: core_global_map,
            memories: vec![0],
            tables: vec![0],
        };
        let mut glue_reenc = Remap {
            types: (0..gs.type_count).map(|t| t + ncore_types).collect(),
            funcs: glue_func_map,
            globals: glue_global_map,
            memories: vec![0],
            tables: vec![0],
        };

        let mut module = Module::new();

        // Types: core then glue.
        let mut types = TypeSection::new();
        for payload in Parser::new(0).parse_all(&core) {
            if let Payload::TypeSection(sec) = payload.map_err(|e| format!("core parse: {e}"))? {
                utils::parse_type_section(&mut core_reenc, &mut types, sec)
                    .map_err(|e| format!("core types: {e}"))?;
            }
        }
        for payload in Parser::new(0).parse_all(&glue) {
            if let Payload::TypeSection(sec) = payload.map_err(|e| format!("glue parse: {e}"))? {
                utils::parse_type_section(&mut glue_reenc, &mut types, sec)
                    .map_err(|e| format!("glue types: {e}"))?;
            }
        }
        module.section(&types);

        // Imports: memory, table, then unified engine funcs.
        let mut imports = ImportSection::new();
        imports.import(
            "rut:memory",
            "memory",
            MemoryType {
                minimum: 0,
                maximum: None,
                memory64: false,
                shared: false,
                page_size_log2: None,
            },
        );
        imports.import(
            "rut:table",
            "table",
            TableType {
                element_type: RefType::FUNCREF,
                table64: false,
                minimum: 0,
                maximum: None,
                shared: false,
            },
        );
        for (m, n, t) in &engine_imports {
            imports.import(m, n, EntityType::Function(*t));
        }
        module.section(&imports);

        // Function types: core defined then glue defined.
        let mut funcs = FunctionSection::new();
        for &t in &cs.func_types {
            funcs.function(t);
        }
        for &t in &gs.func_types {
            funcs.function(t + ncore_types);
        }
        module.section(&funcs);

        // Globals: core then glue (with reencoded init exprs).
        let mut globals = GlobalSection::new();
        for payload in Parser::new(0).parse_all(&core) {
            if let Payload::GlobalSection(sec) = payload.map_err(|e| format!("core: {e}"))? {
                utils::parse_global_section(&mut core_reenc, &mut globals, sec)
                    .map_err(|e| format!("core globals: {e}"))?;
            }
        }
        for payload in Parser::new(0).parse_all(&glue) {
            if let Payload::GlobalSection(sec) = payload.map_err(|e| format!("glue: {e}"))? {
                utils::parse_global_section(&mut glue_reenc, &mut globals, sec)
                    .map_err(|e| format!("glue globals: {e}"))?;
            }
        }
        module.section(&globals);

        // Exports: filtered union of expected names.
        let expected = expected_exports();
        let mut exports = ExportSection::new();
        let mut seen = HashSet::new();
        let mut add_export = |name: &str, kind: ExternalKind, index: u32| -> Result<bool, String> {
            if !expected.contains(name) {
                return Ok(false);
            }
            if !seen.insert(name.to_string()) {
                return Err(format!("duplicate export {name}"));
            }
            let (ek, idx) = match kind {
                ExternalKind::Func => (ExportKind::Func, index),
                ExternalKind::Global => (ExportKind::Global, index),
                _ => return Err(format!("unexpected export kind for {name}")),
            };
            exports.export(name, ek, idx);
            Ok(true)
        };
        for e in &cs.exports {
            match e.kind {
                ExternalKind::Func => {
                    let mapped = *core_reenc
                        .funcs
                        .get(e.index as usize)
                        .ok_or_else(|| format!("core export {} bad func idx", e.name))?;
                    add_export(&e.name, e.kind, mapped)?;
                }
                ExternalKind::Global => {
                    let mapped = *core_reenc
                        .globals
                        .get(e.index as usize)
                        .ok_or_else(|| format!("core export {} bad global idx", e.name))?;
                    add_export(&e.name, e.kind, mapped)?;
                }
                _ => {}
            }
        }
        for e in &gs.exports {
            match e.kind {
                ExternalKind::Func => {
                    let mapped = *glue_reenc
                        .funcs
                        .get(e.index as usize)
                        .ok_or_else(|| format!("glue export {} bad func idx", e.name))?;
                    add_export(&e.name, e.kind, mapped)?;
                }
                ExternalKind::Global => {
                    let mapped = *glue_reenc
                        .globals
                        .get(e.index as usize)
                        .ok_or_else(|| format!("glue export {} bad global idx", e.name))?;
                    add_export(&e.name, e.kind, mapped)?;
                }
                _ => {}
            }
        }
        for name in &expected {
            if !seen.contains(name) {
                return Err(format!("missing expected export {name}"));
            }
        }
        module.section(&exports);

        // Elements: the runtime owns no table entries/partition; the Rust
        // core's only table entries were panic-fmt Display pointers whose
        // indirect-call functions are replaced by stubs above.
        if gs.exports.iter().any(|e| e.name == "__rut_call_thunk1") {
            // glue trampolines use call_indirect over the host/guest table
        }

        // DataCount (if source had one): count core data segments.
        if cs.has_data_count {
            let count = count_data_segments(&core)?;
            module.section(&DataCountSection { count });
        }

        // Code.
        let mut code = CodeSection::new();
        for payload in Parser::new(0).parse_all(&core) {
            if let Payload::CodeSectionEntry(body) = payload.map_err(|e| format!("core: {e}"))? {
                encode_body(
                    &mut code,
                    body,
                    &mut core_reenc,
                    &guard,
                    fatal_trap_final,
                    true,
                )?;
            }
        }
        for payload in Parser::new(0).parse_all(&glue) {
            if let Payload::CodeSectionEntry(body) = payload.map_err(|e| format!("glue: {e}"))? {
                encode_body(
                    &mut code,
                    body,
                    &mut glue_reenc,
                    &guard,
                    fatal_trap_final,
                    false,
                )?;
            }
        }
        module.section(&code);

        // Data (core only).
        if gs.data_segments != 0 {
            return Err("glue must not carry data segments".into());
        }
        let mut data = DataSection::new();
        for payload in Parser::new(0).parse_all(&core) {
            if let Payload::DataSection(sec) = payload.map_err(|e| format!("core: {e}"))? {
                utils::parse_data_section(&mut core_reenc, &mut data, sec)
                    .map_err(|e| format!("core data: {e}"))?;
            }
        }
        module.section(&data);

        let bytes = module.finish();
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("mkdir: {e}"))?;
        }
        std::fs::write(&out_path, &bytes).map_err(|e| format!("write out: {e}"))?;

        if let Some(cmp) = compare {
            let existing = std::fs::read(&cmp).unwrap_or_default();
            if existing != bytes {
                if write_if_different {
                    if let Some(parent) = cmp.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| format!("mkdir: {e}"))?;
                    }
                    std::fs::write(&cmp, &bytes).map_err(|e| format!("write compare: {e}"))?;
                    eprintln!(
                        "runtime-build: wrote {} bytes to {}",
                        bytes.len(),
                        cmp.display()
                    );
                } else {
                    return Err(format!(
                        "artifact mismatch: rebuilt {} bytes differ from committed {}",
                        bytes.len(),
                        cmp.display()
                    ));
                }
            }
        }
        Ok(())
    }

    fn count_data_segments(bytes: &[u8]) -> Result<u32, String> {
        let mut n = 0u32;
        for payload in Parser::new(0).parse_all(bytes) {
            if let Payload::DataSection(sec) = payload.map_err(|e| format!("parse: {e}"))? {
                n += sec.count();
            }
        }
        Ok(n)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = tool::run(&args) {
        eprintln!("runtime-build: {e}");
        std::process::exit(1);
    }
}
