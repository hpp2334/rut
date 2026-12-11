//! The signature lane: every declared type id in a function's signature
//! (registers, params, return) must name a real table row — the image's
//! ref scans index the table with all of them.
use rut_core::binary::FuncCode;

pub(super) fn check(f: &FuncCode, ntypes: u32) -> Result<(), String> {
    for (i, &t) in f.regs.iter().enumerate() {
        if t >= ntypes {
            return Err(format!(
                "register r{i} type id {t} out of range ({ntypes} rows)"
            ));
        }
    }
    for (i, &t) in f.params.iter().enumerate() {
        if t >= ntypes {
            return Err(format!(
                "param #{i} type id {t} out of range ({ntypes} rows)"
            ));
        }
    }
    if f.ret >= ntypes {
        return Err(format!(
            "return type id {} out of range ({ntypes} rows)",
            f.ret
        ));
    }
    Ok(())
}
