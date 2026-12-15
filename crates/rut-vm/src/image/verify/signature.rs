//! The signature lane: every declared type id in a function's signature
//! (registers, params, return) must name a mounted row — per-block
//! bounds (the id law): the image's ref scans index the table with all
//! of them.
use rut_ir::program::FuncCode;
use rut_ir::types::Block;

use super::check_ty;

pub(super) fn check(blocks: &[Option<Block>], f: &FuncCode) -> Result<(), String> {
    for (i, &t) in f.regs.iter().enumerate() {
        check_ty(blocks, t).map_err(|m| format!("register r{i}: {m}"))?;
    }
    for (i, &t) in f.params.iter().enumerate() {
        check_ty(blocks, t).map_err(|m| format!("param #{i}: {m}"))?;
    }
    check_ty(blocks, f.ret).map_err(|m| format!("return: {m}"))?;
    Ok(())
}
