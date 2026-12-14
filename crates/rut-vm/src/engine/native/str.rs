//! String natives: `str`/`concat` (the `f""`
//! desugaring), `string_len` (the char count), the
//! host print sink, and per-type `render`.
use super::*;

impl Vm {
    pub(super) fn call_str_nat(
        &mut self,
        nat: Nat,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        match nat {
            Nat::Str => {
                let v = self.reg(args[0]);
                let ty = self.regs_ty(args[0]);
                // a string already formats to itself — alias the cell instead
                // of re-rendering a copy (the `f"{s}"` identity; this is the
                // bulk of the cost in string-churn workloads like fasta).
                // Gate on the *static* type: the slot of a non-string arg is
                // not a cell handle, so `cell_of` must not touch it.
                if matches!(self.prog.types.kind(ty), TyKind::Str) {
                    if let Some(d) = dst {
                        self.heap.retain(v);
                        let old = self.cursor.cur.regs[d as usize];
                        self.cursor.cur.regs[d as usize] = v;
                        self.heap.release(old);
                    }
                    return Ok(());
                }
                let s = self.render(v, args[0])?;
                let c = self.heap.alloc_str(s)?;
                self.store_result(dst, c)?;
            }
            Nat::StrFromCode => {
                // str.from_code(n) — the 1-codepoint str for the u32
                // codepoint (the char exorcism: the old Nat::Str arm keyed
                // on the now-dead PrimTy::Char static type; the native says
                // what the u32 is instead). Lossy on out-range codes.
                let v = self.reg(args[0]);
                let c = self.heap.alloc_char(unsafe { v.i } as u32)?;
                self.store_result(dst, c)?;
            }
            Nat::Concat => {
                // a one-part concat is the identity — alias the existing cell
                // instead of allocating a copy of it.
                if args.len() == 1 {
                    let v = self.reg(args[0]);
                    if let Some(d) = dst {
                        self.heap.retain(v);
                        let old = self.cursor.cur.regs[d as usize];
                        self.cursor.cur.regs[d as usize] = v;
                        self.heap.release(old);
                    }
                    return Ok(());
                }
                // `dst` IS the first part and that cell is uniquely owned:
                // append in place rather than copying the growing prefix.
                // The `bytes_decode` lowering is `out = out + c` per code
                // point, so copying would be quadratic. `rc == 1` means no
                // other slot aliases the cell; a later part must not either.
                if let Some(d) = dst {
                    let target = self.reg(d);
                    let tref = unsafe { target.r };
                    if d == args[0]
                        && !tref.is_null()
                        && cell_of(target).refs.get() == 1
                        // an owned cell only: appending through a VIEW
                        // would write into its parent
                        && matches!(&cell_of(target).data, CellData::Str(_))
                        && !args[1..].iter().any(|a| unsafe { self.reg(*a).r } == tref)
                    {
                        // one growth decision for ALL parts, then cheap
                        // appends — the amortized O(1) accumulator path
                        let total: usize = args[1..]
                            .iter()
                            .map(|a| cell_of(self.reg(*a)).as_bytes().len())
                            .sum();
                        self.heap.reserve_append(target, total)?;
                        for a in &args[1..] {
                            let extra = cell_of(self.reg(*a)).as_bytes();
                            self.heap.append_bytes(target, extra)?;
                        }
                        return Ok(());
                    }
                }
                // size once — the parts' byte lengths are all known
                let total: usize = args
                    .iter()
                    .map(|a| cell_of(self.reg(*a)).as_bytes().len())
                    .sum();
                let mut out = Vec::with_capacity(total);
                for a in args {
                    out.extend_from_slice(cell_of(self.reg(*a)).as_bytes());
                }
                let c = self.heap.alloc_str_bytes(out)?;
                self.store_result(dst, c)?;
            }
            Nat::StrLen => {
                // ASCII is the common case: the flag is cached on the cell,
                // so `len` is the byte length with no UTF-8 walk at all.
                let n = cell_of(self.reg(recv.unwrap())).char_len() as i64;
                if let Some(d) = dst {
                    self.cursor.cur.regs[d as usize] = Slot::int(n);
                }
            }
            Nat::StrStartsWith => {
                // s.starts_with(head) — the prefix test at the string's
                // start, compared host-side (no per-char cells). The old
                // `from` offset argument retired with the fused scan
                // native (the ambient-vocabulary flip); offset cases
                // spell `slice(pos, len)` and test the window's start.
                let s = self.reg(recv.unwrap());
                let scell = cell_of(s);
                if !matches!(&scell.data, CellData::Str(_) | CellData::StrView { .. }) {
                    return Err(Trap::new(TrapKind::Invalid, "starts_with on non-string"));
                }
                if args.is_empty() {
                    return Err(Trap::new(
                        TrapKind::Invalid,
                        "starts_with: head must be a string",
                    ));
                }
                let hcell = cell_of(self.reg(args[0]));
                if !matches!(&hcell.data, CellData::Str(_) | CellData::StrView { .. }) {
                    return Err(Trap::new(
                        TrapKind::Invalid,
                        "starts_with: head must be a string",
                    ));
                }
                let head = hcell.as_str();
                let text = scell.as_str();
                let ok = if scell.str_ascii() && hcell.str_ascii() {
                    let b = text.as_bytes();
                    let h = head.as_bytes();
                    b.len() >= h.len() && &b[..h.len()] == h
                } else {
                    text.chars().take(head.chars().count()).eq(head.chars())
                };
                if let Some(d) = dst {
                    self.cursor.cur.regs[d as usize] = Slot::bool(ok);
                }
            }
            Nat::StrSlice => {
                // s.slice(from, to) — an O(1) window: codepoint
                // bounds here, byte offsets inside. The view retains the
                // root owned str; view-of-view flattens onto the root.
                let s = self.reg(recv.unwrap());
                let from = unsafe { self.reg(args[0]).i };
                let to = unsafe { self.reg(args[1]).i };
                let cell = cell_of(s);
                if !matches!(&cell.data, CellData::Str(_) | CellData::StrView { .. }) {
                    return Err(Trap::new(TrapKind::Invalid, "slice on non-string"));
                }
                let clen = cell.char_len() as i64;
                if from < 0 || to < from || to > clen {
                    return Err(Trap::new(
                        TrapKind::IndexOutOfBounds,
                        format!("slice {from}..{to} out of bounds (len {clen})"),
                    ));
                }
                // flatten onto the root owned str
                let mut parent = s;
                let mut base = 0u32;
                let root_ascii = loop {
                    let c = cell_of(parent);
                    match &c.data {
                        CellData::StrView { parent: p, off, .. } => {
                            base += *off;
                            parent = *p;
                        }
                        CellData::Str(v) => break v.ascii,
                        _ => return Err(Trap::new(TrapKind::Invalid, "slice on non-string")),
                    }
                };
                // codepoint bounds -> byte offsets within the window
                let (bfrom, bto) = if cell.str_ascii() {
                    (from as usize, to as usize)
                } else {
                    let text = cell.as_str();
                    (
                        text.char_indices()
                            .nth(from as usize)
                            .map(|(k, _)| k)
                            .unwrap_or(text.len()),
                        text.char_indices()
                            .nth(to as usize)
                            .map(|(k, _)| k)
                            .unwrap_or(text.len()),
                    )
                };
                let c = self.heap.alloc_str_view(
                    parent,
                    base + bfrom as u32,
                    (bto - bfrom) as u32,
                    root_ascii,
                )?;
                self.store_result(dst, c)?;
            }
            Nat::StrJoin => {
                // join every element of an `Array<str>`: one sizing pass,
                // then one copy into a single allocation.
                let arr = self.reg(args[0]);
                let total = match &cell_of(arr).data {
                    crate::heap::CellData::Array { items, .. } => {
                        let items = items.borrow();
                        let mut n = 0usize;
                        for i in 0..items.len() {
                            if let Some(s) = items.get(i) {
                                n += cell_of(s).as_str().len();
                            }
                        }
                        n
                    }
                    _ => return Err(Trap::new(TrapKind::Invalid, "str::join on non-array")),
                };
                let mut out = Vec::with_capacity(total);
                if let crate::heap::CellData::Array { items, .. } = &cell_of(arr).data {
                    let items = items.borrow();
                    for i in 0..items.len() {
                        if let Some(s) = items.get(i) {
                            out.extend_from_slice(cell_of(s).as_bytes());
                        }
                    }
                }
                let c = self.heap.alloc_str_bytes(out)?;
                self.store_result(dst, c)?;
            }
            _ => unreachable!("call_str_nat: non-string native"),
        }
        Ok(())
    }

    /// Per-type formatting — the table. The register's static
    /// type says how to read the slot.
    pub(super) fn render(&self, v: Slot, reg: Reg) -> Result<String, Trap> {
        let ty = self.regs_ty(reg);
        match self.prog.types.kind(ty) {
            TyKind::Prim(PrimTy::F32) => Ok(format!("{}", unsafe { v.f } as f32)),
            TyKind::Prim(PrimTy::F64) => Ok(format!("{}", unsafe { v.f })),
            TyKind::Prim(PrimTy::Bool) => Ok(if v.as_bool() {
                "true".into()
            } else {
                "false".into()
            }),
            TyKind::Prim(p) => Ok(match p {
                // unsigned widths must format unsigned — the slot is an i64,
                // so a u64 with bit 63 set would otherwise print negative
                PrimTy::U8 => (unsafe { v.i } as u8).to_string(),
                PrimTy::U16 => (unsafe { v.i } as u16).to_string(),
                PrimTy::U32 => (unsafe { v.i } as u32).to_string(),
                PrimTy::U64 => (unsafe { v.i } as u64).to_string(),
                _ => unsafe { v.i }.to_string(),
            }),
            TyKind::Str => Ok(cell_of(v).as_str().to_string()),
            TyKind::Enum { members } => {
                let Some(member) = cell_of(v).as_enum_member() else {
                    return Err(Trap::new(TrapKind::Invalid, "render on non-enum"));
                };
                Ok(self.prog.name_of(members[member as usize].0).to_string())
            }
            _ => Err(Trap::new(
                TrapKind::Invalid,
                "this type is not formattable inside f\"...\"",
            )),
        }
    }
}
