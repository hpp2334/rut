//! The single op table: one row per real `Op` variant.
//!
//! Every derived view of the op vocabulary — the tag constants, the
//! exhaustive `tag_of`, the `Machine` trait's op methods, the native
//! handler functions and table, the portable wasm match, and `rut-vm`'s
//! `Machine` delegates — is generated from this one list through the
//! callback mechanism below.
//!
//! A row is `(TAG_IDENT, number, op_method_ident, t_body_ident, Op-pattern)`.
//! Adding an `Op` variant without a row fails compilation in `tag_of`
//! (exhaustive over the real ops plus the unreachable `Op::Pad` pin).
//!
//! There is no weak row, no `Phantom`/retired row, and no `Pad` row; the
//! withdrawn tag numbers remain gaps and the newest tags are appended at
//! 89–92 (the future family).

/// Invoke `$cb! { ... }` once with the full row list.
///
/// The callback receives the rows as
/// `(TAG_IDENT, number, op_method_ident, t_body_ident, Op-pattern)` tuples
/// and emits whatever view it owns. The macro is exported at the crate root
/// so downstream crates (`rut-vm-threaded`, `rut-vm`) can generate their own
/// views from the same list.
#[macro_export]
macro_rules! op_table {
    ($cb:ident) => {
        $cb! {
            (T_MOV, 1, op_mov, t_mov, Op::Mov { .. }),
            (T_CONSTRAW, 2, op_constraw, t_constraw, Op::ConstRaw { .. }),
            (T_NOT, 3, op_not, t_not, Op::Not { .. }),
            (T_ADDI, 4, op_addi, t_addi, Op::AddI { .. }),
            (T_SUBI, 5, op_subi, t_subi, Op::SubI { .. }),
            (T_WADDI, 6, op_waddi, t_waddi, Op::WAddI { .. }),
            (T_WSUBI, 7, op_wsubi, t_wsubi, Op::WSubI { .. }),
            (T_WMULI, 8, op_wmuli, t_wmuli, Op::WMulI { .. }),
            (T_LTI, 9, op_lti, t_lti, Op::LtI { .. }),
            (T_ADDF, 10, op_addf, t_addf, Op::AddF { .. }),
            (T_SUBF, 11, op_subf, t_subf, Op::SubF { .. }),
            (T_MULF, 12, op_mulf, t_mulf, Op::MulF { .. }),
            (T_BR, 13, op_br, t_br, Op::Br { .. }),
            (T_JMP, 14, op_jmp, t_jmp, Op::Jmp { .. }),
            (T_LOOPHEAD, 15, op_loophead, t_loophead, Op::LoopHead),
            (T_ARRGET, 16, op_arr_get, t_arr_get, Op::ArrGet { .. }),
            (T_ARRSET, 17, op_arr_set, t_arr_set, Op::ArrSet { .. }),
            (T_ARRGETF, 18, op_arr_get_f, t_arr_get_f, Op::ArrGetF { .. }),
            (T_ARRSETF, 19, op_arr_set_f, t_arr_set_f, Op::ArrSetF { .. }),
            (T_GETF, 20, op_getf, t_getf, Op::GetF { .. }),
            (T_SETF, 21, op_setf, t_setf, Op::SetF { .. }),
            (T_CALL, 22, op_call, t_call, Op::Call { .. }),
            (T_CALLI, 24, op_call_i, t_call_i, Op::CallI { .. }),
            (T_CALLFN, 25, op_call_fn, t_call_fn, Op::CallFn { .. }),
            (T_CALLNAT, 26, op_call_nat, t_call_nat, Op::CallNat { .. }),
            (T_RET, 27, op_ret, t_ret, Op::Ret { .. }),
            (T_MULI, 28, op_muli, t_muli, Op::MulI { .. }),
            (T_DIVI, 29, op_divi, t_divi, Op::DivI { .. }),
            (T_MODI, 30, op_modi, t_modi, Op::ModI { .. }),
            (T_ANDI, 33, op_andi, t_andi, Op::AndI { .. }),
            (T_ORI, 34, op_ori, t_ori, Op::OrI { .. }),
            (T_XORI, 35, op_xori, t_xori, Op::XorI { .. }),
            (T_SHLI, 36, op_shli, t_shli, Op::ShlI { .. }),
            (T_SHRI, 37, op_shri, t_shri, Op::ShrI { .. }),
            (T_WRAPSHLI, 38, op_wrapshli, t_wrapshli, Op::WrapShlI { .. }),
            (T_EQI, 39, op_eqi, t_eqi, Op::EqI { .. }),
            (T_NEI, 40, op_nei, t_nei, Op::NeI { .. }),
            (T_GTI, 41, op_gti, t_gti, Op::GtI { .. }),
            (T_LEI, 42, op_lei, t_lei, Op::LeI { .. }),
            (T_GEI, 43, op_gei, t_gei, Op::GeI { .. }),
            (T_NEGI, 44, op_negi, t_negi, Op::NegI { .. }),
            (T_DIVF, 45, op_divf, t_divf, Op::DivF { .. }),
            (T_MODF, 46, op_modf, t_modf, Op::ModF { .. }),
            (T_NEGF, 47, op_negf, t_negf, Op::NegF { .. }),
            (T_EQF, 48, op_eqf, t_eqf, Op::EqF { .. }),
            (T_NEF, 49, op_nef, t_nef, Op::NeF { .. }),
            (T_LTF, 50, op_ltf, t_ltf, Op::LtF { .. }),
            (T_GTF, 51, op_gtf, t_gtf, Op::GtF { .. }),
            (T_LEF, 52, op_lef, t_lef, Op::LeF { .. }),
            (T_GEF, 53, op_gef, t_gef, Op::GeF { .. }),
            (T_MOVREF, 54, op_movref, t_movref, Op::MovRef { .. }),
            (T_CONST, 55, op_const, t_const, Op::Const { .. }),
            (T_STRCMP, 56, op_strcmp, t_strcmp, Op::StrCmp { .. }),
            (T_ARRAYCMP, 57, op_arraycmp, t_arraycmp, Op::ArrayCmp { .. }),
            (T_REFEQ, 58, op_refeq, t_refeq, Op::RefEq { .. }),
            (T_OPTCMP, 84, op_optcmp, t_optcmp, Op::OptCmp { .. }),
            (T_BRTABLE, 59, op_brtable, t_brtable, Op::BrTable { .. }),
            (T_NEWCELL, 60, op_newcell, t_newcell, Op::NewCell { .. }),
            (T_MAKERECORD, 61, op_makerecord, t_makerecord, Op::MakeRecord { .. }),
            (T_OWN, 62, op_own, t_own, Op::Own { .. }),
            (T_ARRNEW, 63, op_arrnew, t_arrnew, Op::ArrNew { .. }),
            (T_ARRLIT, 64, op_arrlit, t_arrlit, Op::ArrLit { .. }),
            (T_ENUMNEW, 65, op_enumnew, t_enumnew, Op::EnumNew { .. }),
            (T_HOLDS, 74, op_holds, t_holds, Op::Holds { .. }),
            (T_UNBOX, 77, op_unbox, t_unbox, Op::Unbox { .. }),
            (T_BOX, 78, op_box, t_box, Op::Box { .. }),
            (T_MAKECLOSURE, 79, op_makeclosure, t_makeclosure, Op::MakeClosure { .. }),
            (T_PANIC, 80, op_panic, t_panic, Op::Panic { .. }),
            (T_CONV, 82, op_conv, t_conv, Op::Conv { .. }),
            (T_STRCODEAT, 83, op_strcodeat, t_strcodeat, Op::StrCodeAt { .. }),
            (T_MAKEOPT, 85, op_makeopt, t_makeopt, Op::MakeOpt { .. }),
            (T_DECODEUTF8, 86, op_decodeutf8, t_decodeutf8, Op::DecodeUtf8 { .. }),
            (T_MAPNEW, 87, op_mapnew, t_mapnew, Op::MapNew { .. }),
            (T_MAPENTRIES, 88, op_mapentries, t_mapentries, Op::MapEntries { .. }),
            (T_MAKEFUTURE, 89, op_makefuture, t_make_future, Op::MakeFuture { .. }),
            (T_MAKEFUTUREI, 90, op_makefuturei, t_make_future_i, Op::MakeFutureI { .. }),
            (T_AWAIT, 91, op_await, t_await, Op::Await { .. }),
            (T_HOSTFUTURE, 92, op_hostfuture, t_host_future, Op::HostFuture { .. }),
        }
    };
}

use super::Op; // the rows' `Op::…` patterns resolve here, at the defining site

/// The number of op tag slots (including withdrawn gaps).
pub const NTAGS: usize = 93;

macro_rules! op_tags {
    ($(($tag:ident, $num:literal, $op:ident, $t:ident, $pat:pat)),* $(,)?) => {
        /// The dispatch tag of every real op — the numbers the rows spell.
        pub mod tags { $(pub const $tag: u8 = $num;)* }
    };
}
crate::op_table!(op_tags);
pub use tags::*;

macro_rules! op_tag_of {
    ($(($tag:ident, $num:literal, $op:ident, $t:ident, $pat:pat)),* $(,)?) => {
        /// The tag for a real op. Exhaustive over every `Op` variant; the
        /// layout pin is never constructed and panics loudly if it is.
        pub fn tag_of(op: &Op) -> u8 {
            match op {
                $($pat => $tag,)*
                Op::Pad { .. } => {
                    unreachable!("Op::Pad is the layout pin and is never constructed")
                }
            }
        }
    };
}
crate::op_table!(op_tag_of);
