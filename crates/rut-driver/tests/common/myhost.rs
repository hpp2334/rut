//! The `myhost` fixture's test helper: the fixture package now lives
//! under `crates/rut-testkit/tests/data/provider-fixtures/myhost/` and
//! its rows are provider artifacts (no static host bodies).

use std::sync::OnceLock;

/// The fixture's SOURCE ZIP bytes through the one packer, parked in a
/// static and borrowed `&'static` for `Package::source`.
pub fn zip() -> &'static [u8] {
    static ZIP: OnceLock<Vec<u8>> = OnceLock::new();
    ZIP.get_or_init(|| {
        let dir = rut_testkit::fixture_package_dir("myhost");
        rut_native::pack_dir(&dir).expect("pack the myhost fixture")
    })
    .as_slice()
}

/// The fixture package as a library member: its source zip (provider
/// artifacts ride inside the zip).
pub fn pkg() -> rut_driver::Package {
    rut_driver::Package::source(zip())
}

/// The fixture's `Bundle` directly (manifest + sources + provider files).
pub fn bundle() -> rut_driver::Bundle {
    rut_driver::Bundle::parse(zip()).expect("the myhost fixture zip parses")
}
