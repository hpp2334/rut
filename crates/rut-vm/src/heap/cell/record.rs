//! Record and enum accessors on a cell: the field read and the member tag.
use super::*;

impl CellVal {
    /// Option/Result payload: (tag 0=some/ok 1=none/err, payload)
    ///
    /// The audit keeps the `Option`: the reflect lane's member row
    /// (`host/reflect/value.rs::reflect_value_enum_member_row`)
    /// classifies the cell at run time and answers nil on a miss — the
    /// engine's own readers (the three `BrTable` arms, `render`) are
    /// static and extract with `let .. else unreachable!`.
    pub fn as_enum_member(&self) -> Option<u32> {
        match &self.data {
            CellData::Enum { member } => Some(*member),
            _ => None,
        }
    }
    /// Field `field` of a record cell — the trusted form: the caller's
    /// fact names the record and the field (a shape fact is established
    /// before execution), so a violated fact panics instead of
    /// answering a neutral slot.
    pub fn record_get(&self, field: u32) -> Slot {
        let CellData::Record { fields } = &self.data else {
            unreachable!("record_get on a non-record cell (compiler-guaranteed)");
        };
        fields.borrow().as_slice()[field as usize]
    }
}
