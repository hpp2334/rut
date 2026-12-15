//! Record and enum accessors on a cell: the field read and the member tag.
use super::*;

impl CellVal {
    /// Option/Result payload: (tag 0=some/ok 1=none/err, payload)
    pub fn as_enum_member(&self) -> Option<u32> {
        match &self.data {
            CellData::Enum { member } => Some(*member),
            _ => None,
        }
    }
    pub fn record_get(&self, field: u32) -> Option<Slot> {
        match &self.data {
            CellData::Record { fields } => fields.borrow().get(field as usize),
            _ => None,
        }
    }
}
