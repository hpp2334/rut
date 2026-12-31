//! Driver-side structured wasm/text summary derived from `Emitted` metadata
//! (never reparses wasm bytes).

use rut_compiler::Emitted;

/// Format the structured wasm summary: module size, static/table metadata,
/// offers and host demands.
pub(crate) fn dump_of(emitted: &Emitted) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "wasm: {} bytes, static_end={:#x}, table_size={}\n",
        emitted.module.len(),
        emitted.static_end,
        emitted.table_size
    ));
    for offer in &emitted.offers {
        out.push_str(&format!(
            "offer {} -> {} ({} params)\n",
            offer.name,
            offer.export_symbol,
            offer.params.len()
        ));
    }
    for d in &emitted.host_demands {
        out.push_str(&format!(
            "demand {}::{} h{:08x}\n",
            d.package_name, d.leaf, d.binding_id
        ));
    }
    out
}
