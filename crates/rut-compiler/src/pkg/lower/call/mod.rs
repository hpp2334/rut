//! Call lowering lanes: free, method, intrinsic, host, interface and fn-value.

mod builtin;
mod fn_value;
mod free;
mod host;
mod iface;
mod intrinsic;
mod method;

pub(crate) use builtin::builtin_member_ty;
pub(crate) use method::member_name_text;
